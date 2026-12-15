//! Native PowerPoint (.pptx) model parser for the presentation viewer.
//!
//! Security posture mirrors the other format parsers: the package goes
//! through the guarded ZIP extractor (allowlisted parts only, central
//! directory preflighted before inflation), XML is capped by node/depth
//! counts, external relationships are never fetched, and every output
//! collection is bounded. Presentation order comes from
//! `presentation.xml`'s `sldIdLst` (numeric filename order is only a
//! fallback). Visual inheritance follows PowerPoint's layering
//! (defaults → master → layout → slide → shape), with theme colours
//! resolved through the master's colour map. Charts render from their
//! cached values; SmartArt renders from the saved drawing cache.
//! Unsupported media (EMF/WMF/TIFF, oversized images) and unknown
//! chart types degrade to labelled placeholders rather than failing
//! the whole deck.
//!
//! Module map: `dom` (bounded XML tree), `package` (relationships/
//! media), `color` (theme palette), `text` (run/level styles),
//! `geometry` (transforms + preset geometry), `parser` (slide/theme
//! assembly). Split from the former monolithic `presentation.rs`.

pub mod color;
pub mod dom;
pub mod geometry;
pub mod package;
pub mod parser;
pub mod text;

use color::{Palette, Theme};
use dom::{attr_f64, build_dom, child_path};
use hippo_core::*;
use parser::{Parser, StyleCtx, default_clr_map};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use text::parse_lst_style;

pub(super) const EMU_PER_PT: f64 = 12700.0;
pub(super) const MAX_SLIDES: usize = 500;
pub(super) const MAX_ELEMENTS_PER_SLIDE: usize = 1000;
pub(super) const MAX_DOM_NODES: usize = 60_000;
pub(super) const MAX_DOM_DEPTH: usize = 96;
pub(super) const MAX_MEDIA_TOTAL_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_CHART_SERIES: usize = 16;

pub(super) fn emu_pt(v: f64) -> f32 {
    (v / EMU_PER_PT) as f32
}

/// Parse a PowerPoint package into the viewer model.
pub fn parse_pptx_model(bytes: &[u8]) -> Result<PresentationModel, String> {
    // Media parts get a larger per-part cap (16 MiB: phone-photo
    // decks) and never-inflated entries (embedded video etc.) skip
    // the per-entry checks; XML parts keep the strict 8 MiB cap.
    let limits = crate::zipguard::ExtractLimits {
        max_extracted_bytes: 64 * 1024 * 1024,
        max_total_declared_bytes: 2 * 1024 * 1024 * 1024,
        skip_non_candidate_checks: true,
        ..Default::default()
    };
    let parts = crate::zipguard::extract_parts_with_limits(
        bytes,
        "PowerPoint presentation",
        &|name| {
            name == "ppt/presentation.xml"
                || name == "ppt/_rels/presentation.xml.rels"
                || (name.starts_with("ppt/slides/")
                    && name.ends_with(".xml")
                    && !name[11..].contains('/'))
                || (name.starts_with("ppt/slides/_rels/") && name.ends_with(".rels"))
                || (name.starts_with("ppt/slidelayouts/")
                    && name.ends_with(".xml")
                    && !name[17..].contains('/'))
                || (name.starts_with("ppt/slidelayouts/_rels/") && name.ends_with(".rels"))
                || (name.starts_with("ppt/slidemasters/")
                    && name.ends_with(".xml")
                    && !name[17..].contains('/'))
                || (name.starts_with("ppt/slidemasters/_rels/") && name.ends_with(".rels"))
                || (name.starts_with("ppt/theme/") && name.ends_with(".xml"))
                || (name.starts_with("ppt/notesslides/")
                    && name.ends_with(".xml")
                    && !name[16..].contains('/'))
                || (name.starts_with("ppt/charts/")
                    && name.ends_with(".xml")
                    && !name[11..].contains('/'))
                || (name.starts_with("ppt/diagrams/")
                    && name.ends_with(".xml")
                    && !name[14..].contains('/'))
                || (name.starts_with("ppt/media/")
                    && matches!(
                        name.rsplit('.').next().unwrap_or(""),
                        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg"
                    ))
        },
        &["ppt/presentation.xml"],
        &limits,
        &|name| {
            if name.starts_with("ppt/media/") {
                Some(16 * 1024 * 1024)
            } else {
                None
            }
        },
    )?;
    let pres_xml = parts
        .get("ppt/presentation.xml")
        .ok_or_else(|| "this PowerPoint document could not be read".to_string())?;
    let pres_root = build_dom(pres_xml)
        .ok_or_else(|| "this PowerPoint document could not be read".to_string())?;
    let pres = pres_root
        .child("presentation")
        .cloned()
        .ok_or_else(|| "this PowerPoint document could not be read".to_string())?;

    let (mut width, mut height) = (960.0f32, 540.0f32);
    if let Some(sz) = pres.child("sldSz") {
        width = emu_pt(attr_f64(sz, "cx").unwrap_or(0.0));
        height = emu_pt(attr_f64(sz, "cy").unwrap_or(0.0));
        if width <= 0.0 {
            width = 960.0;
        }
        if height <= 0.0 {
            height = 540.0;
        }
    }

    // Theme via presentation → master → theme rels (fallback: any theme part).
    let mut parser = parser::Parser {
        parts: parts.clone(),
        theme: Theme {
            colors: HashMap::new(),
            major_font: "Calibri".to_string(),
            minor_font: "Calibri".to_string(),
            fills: Vec::new(),
            lines: Vec::new(),
            effects: Vec::new(),
        },
        palette: Palette {
            colors: HashMap::new(),
            clr_map: default_clr_map(),
        },
        rels_cache: RefCell::new(HashMap::new()),
        media_used: Cell::new(0),
    };
    let pres_rels = parser.rels_for("ppt/presentation.xml");
    let theme_path = Parser::rel_by_type(&pres_rels, "/slideMaster").and_then(|mrel| {
        let mrels = parser.rels_for(&mrel.target);
        Parser::rel_by_type(&mrels, "/theme").map(|r| r.target.clone())
    });
    parser.theme = parser::parse_theme(&parts, theme_path.as_deref());
    parser.palette.colors = parser.theme.colors.clone();

    // Deck-level text styles.
    let mut style_ctx = StyleCtx::default();
    if let Some(dts) = pres.child("defaultTextStyle") {
        style_ctx.defaults = parse_lst_style(Some(dts), &parser);
    }
    if let Some(master_rel) = Parser::rel_by_type(&pres_rels, "/slideMaster")
        && let Some(mxml) = parts.get(&master_rel.target)
        && let Some(mroot) = build_dom(mxml)
        && let Some(txstyles) = child_path(&mroot, &["sldMaster", "txStyles"])
    {
        style_ctx.master_title = parse_lst_style(txstyles.child("titleStyle"), &parser);
        style_ctx.master_body = parse_lst_style(txstyles.child("bodyStyle"), &parser);
        style_ctx.master_other = parse_lst_style(txstyles.child("otherStyle"), &parser);
    }

    // Slide order.
    let mut slide_keys: Vec<String> = Vec::new();
    if let Some(lst) = pres.child("sldIdLst") {
        for sld_id in lst.children_named("sldId") {
            if let Some(id) = sld_id.attr("id")
                && let Some(rel) = pres_rels.iter().find(|r| r.id == id)
            {
                slide_keys.push(rel.target.clone());
            }
        }
    }
    if slide_keys.is_empty() {
        let mut numbered: Vec<(u32, String)> = parts
            .keys()
            .filter(|k| {
                k.starts_with("ppt/slides/")
                    && k[11..].strip_prefix("slide").is_some_and(|rest| {
                        rest.strip_suffix(".xml")
                            .is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit()))
                    })
            })
            .map(|k| {
                let n: u32 = k[11..]
                    .strip_prefix("slide")
                    .unwrap()
                    .strip_suffix(".xml")
                    .unwrap()
                    .parse()
                    .unwrap_or(u32::MAX);
                (n, k.clone())
            })
            .collect();
        numbered.sort();
        slide_keys = numbered.into_iter().map(|(_, k)| k).collect();
    }
    if slide_keys.is_empty() {
        return Err("this PowerPoint document contains no readable slides".to_string());
    }
    let truncated = slide_keys.len() > MAX_SLIDES;
    slide_keys.truncate(MAX_SLIDES);

    let mut slides = Vec::new();
    for (i, key) in slide_keys.iter().enumerate() {
        slides.push(parser::parse_slide(
            &mut parser,
            &style_ctx,
            &parts,
            key,
            (i + 1) as u32,
        ));
    }
    Ok(PresentationModel {
        width,
        height,
        slides,
        notice: truncated
            .then(|| format!("Showing the first {MAX_SLIDES} slides of this presentation.")),
    })
}

/// Flatten a presentation model to word blocks for the FTS corpus
/// (title heading per slide, then one paragraph-block per text /
/// table-cell paragraph, then speaker-notes lines).
fn push_block(blocks: &mut Vec<WordBlock>, kind: WordBlockKind, text: &str) {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_empty() && blocks.len() < crate::docx::MAX_BLOCKS {
        blocks.push(WordBlock {
            kind,
            text: text.chars().take(crate::docx::MAX_BLOCK_CHARS).collect(),
        });
    }
}

fn slide_word_blocks(slide: &PresentationSlide) -> Vec<WordBlock> {
    fn para_text(body: &TextBody) -> Vec<String> {
        body.paras
            .iter()
            .map(|p| {
                p.runs
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .filter(|t| !t.trim().is_empty())
            .collect()
    }
    let mut blocks: Vec<WordBlock> = Vec::new();
    let heading = if slide.title.trim().is_empty() {
        format!("Slide {}", slide.number)
    } else {
        slide.title.clone()
    };
    push_block(&mut blocks, WordBlockKind::Heading, &heading);
    for el in &slide.elements {
        match el {
            SlideElement::TextShape { text, .. } => {
                for line in para_text(text) {
                    push_block(&mut blocks, WordBlockKind::Paragraph, &line);
                }
            }
            SlideElement::Table { rows, .. } => {
                for row in rows {
                    for cell in &row.cells {
                        for line in para_text(&cell.text) {
                            push_block(&mut blocks, WordBlockKind::Paragraph, &line);
                        }
                    }
                }
            }
            SlideElement::Chart { chart, .. } => {
                if !chart.title.trim().is_empty() {
                    push_block(&mut blocks, WordBlockKind::Paragraph, &chart.title);
                }
                for s in &chart.series {
                    for v in &s.values {
                        push_block(&mut blocks, WordBlockKind::Paragraph, &format!("{v}"));
                    }
                }
            }
            _ => {}
        }
    }
    for line in slide.notes.lines() {
        push_block(&mut blocks, WordBlockKind::Paragraph, line);
    }
    blocks
}

/// Flatten a presentation model to word blocks for the FTS corpus
/// (title heading per slide, then one paragraph-block per text /
/// table-cell paragraph, then speaker-notes lines).
pub fn model_word_blocks(model: &PresentationModel) -> Vec<WordBlock> {
    let mut blocks: Vec<WordBlock> = Vec::new();
    for slide in &model.slides {
        for block in slide_word_blocks(slide) {
            if blocks.len() >= crate::docx::MAX_BLOCKS {
                return blocks;
            }
            blocks.push(block);
        }
    }
    blocks
}

/// Per-slide corpus texts (0-based page = slide index) for per-slide
/// FTS rows, so search hits can jump to the responsible slide.
pub fn model_slide_texts(model: &PresentationModel) -> Vec<(u32, String)> {
    model
        .slides
        .iter()
        .enumerate()
        .map(|(i, slide)| {
            (
                i as u32,
                crate::docx::blocks_to_text(&slide_word_blocks(slide)),
            )
        })
        .collect()
}

#[cfg(test)]
mod fixture_corpus_tests {
    use super::*;
    use std::io::Write as _;

    fn zip_deck(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    const PNG_1X1: [u8; 68] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 251, 207, 192, 0, 0, 3,
        0, 1, 0, 131, 201, 236, 107, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn slide_with(body: &str, extra_attrs: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0"?><p:sld{extra_attrs} xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree>{body}</p:spTree></p:cSld></p:sld>"#
        )
        .into_bytes()
    }

    fn text_shape(name: &str, x: i64, y: i64, text: &str, ph: Option<&str>) -> String {
        let ph_xml = ph
            .map(|t| format!(r#"<p:nvPr><p:ph type="{t}"/></p:nvPr>"#))
            .unwrap_or_default();
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="{name}"/><p:cNvSpPr/>{ph_xml}</p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="3657600" cy="914400"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="2400"/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
        )
    }

    fn rels_xml(rels: &[(&str, &str, &str)]) -> Vec<u8> {
        let items: String = rels
            .iter()
            .map(|(id, ty, target)| {
                format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{target}"/>"#)
            })
            .collect::<Vec<_>>()
            .join("");
        format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
        )
        .into_bytes()
    }

    const SLIDE_REL: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";

    fn deck(slides: &[Vec<u8>], extra: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let ids: String = slides
            .iter()
            .enumerate()
            .map(|(i, _)| format!(r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, i + 1))
            .collect();
        let pres = format!(
            r#"<?xml version="1.0"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="9144000" cy="5143500"/><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>"#
        )
        .into_bytes();
        let pres_rels: Vec<(String, String, String)> = slides
            .iter()
            .enumerate()
            .map(|(i, _)| {
                (
                    format!("rId{}", i + 1),
                    SLIDE_REL.to_string(),
                    format!("slides/slide{}.xml", i + 1),
                )
            })
            .collect();
        let pres_rels_refs: Vec<(&str, &str, &str)> = pres_rels
            .iter()
            .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
            .collect();
        let mut entries: Vec<(&str, Vec<u8>)> = vec![
            ("ppt/presentation.xml", pres),
            ("ppt/_rels/presentation.xml.rels", rels_xml(&pres_rels_refs)),
        ];
        for (i, s) in slides.iter().enumerate() {
            // Leak per-slide buffers into &'static via Box::leak would be
            // ugly; instead entries own names only — store slides first.
            let _ = (i, s);
        }
        let mut owned: Vec<(String, Vec<u8>)> = entries
            .into_iter()
            .map(|(n, d)| (n.to_string(), d))
            .collect();
        for (i, s) in slides.iter().enumerate() {
            owned.push((format!("ppt/slides/slide{}.xml", i + 1), s.clone()));
        }
        for (n, d) in extra {
            owned.push((n.to_string(), d.clone()));
        }
        let refs: Vec<(&str, Vec<u8>)> =
            owned.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
        zip_deck(&refs)
    }

    #[test]
    fn corpus_shapes_table_chart_hidden_notes() {
        let s1_body = format!(
            "{}{}",
            text_shape("Title", 457200, 228600, "Fixture Title", Some("title")),
            text_shape("Body", 457200, 1828800, "Body text here", Some("body")),
        );
        let s2_body = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="Table 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="457200" y="457200"/><a:ext cx="7315200" cy="1828800"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid><a:gridCol w="3657600"/><a:gridCol w="3657600"/></a:tblGrid><a:tr h="914400"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>CellA</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>CellB</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#;
        let s3_body = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="Chart 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="457200" y="457200"/><a:ext cx="7315200" cy="4572000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId2"/></a:graphicData></a:graphic></p:graphicFrame>"#;
        let chart_xml = br#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:tx><c:strRef><c:strCache><c:v>Apples</c:v></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:v>Q1</c:v><c:v>Q2</c:v></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:v>3</c:v><c:v>5</c:v></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;
        let notes_xml = br#"<?xml version="1.0"?><p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="Notes"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Speaker note text</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#;
        let s4_body = text_shape("T", 457200, 228600, "Hidden slide", Some("title"));

        let slides = vec![
            slide_with(&s1_body, ""),
            slide_with(s2_body, ""),
            slide_with(s3_body, ""),
            slide_with(&s4_body, r#" show="0""#),
        ];
        let extra: Vec<(&str, Vec<u8>)> = vec![
            (
                "ppt/slides/_rels/slide3.xml.rels",
                rels_xml(&[(
                    "rId2",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart",
                    "../charts/chart1.xml",
                )]),
            ),
            ("ppt/charts/chart1.xml", chart_xml.to_vec()),
            (
                "ppt/slides/_rels/slide4.xml.rels",
                rels_xml(&[(
                    "rId2",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide",
                    "../notesSlides/notesSlide1.xml",
                )]),
            ),
            ("ppt/notesSlides/notesSlide1.xml", notes_xml.to_vec()),
        ];
        let model = parse_pptx_model(&deck(&slides, &extra)).unwrap();
        assert_eq!(model.slides.len(), 4);
        assert_eq!(model.slides[0].title, "Fixture Title");
        assert!(matches!(
            model.slides[1].elements.first(),
            Some(SlideElement::Table { .. })
        ));
        if let Some(SlideElement::Table { rows, .. }) = model.slides[1].elements.first() {
            let cell_text = &rows[0].cells[1].text.paras[0].runs[0].text;
            assert_eq!(cell_text, "CellB");
        }
        match &model.slides[2].elements.last() {
            Some(SlideElement::Chart { chart, .. }) => {
                assert_eq!(chart.kind, "bar");
                assert_eq!(chart.series[0].name, "Apples");
                assert_eq!(chart.series[0].values, vec![3.0, 5.0]);
                assert_eq!(chart.categories, vec!["Q1".to_string(), "Q2".to_string()]);
            }
            other => panic!("expected chart element, got {other:?}"),
        }
        assert!(model.slides[3].hidden);
        assert_eq!(model.slides[3].notes, "Speaker note text");
        // Corpus blocks carry the same content for FTS.
        let blocks = model_word_blocks(&model);
        let corpus = crate::docx::blocks_to_text(&blocks);
        for needle in ["Fixture Title", "CellB", "Speaker note text"] {
            assert!(corpus.contains(needle), "corpus missing {needle}: {corpus}");
        }
    }

    #[test]
    fn corpus_picture_and_rtl_text() {
        let pic_body = r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="Pic"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/><a:srcRect/></p:blipFill><p:spPr><a:xfrm><a:off x="457200" y="457200"/><a:ext cx="1828800" cy="1828800"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:pic>"#;
        let rtl_body = text_shape("T", 457200, 228600, "اردو عنوان", Some("title"));
        let slides = vec![slide_with(pic_body, ""), slide_with(&rtl_body, "")];
        let extra: Vec<(&str, Vec<u8>)> = vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels_xml(&[(
                    "rId2",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                    "../media/image1.png",
                )]),
            ),
            ("ppt/media/image1.png", PNG_1X1.to_vec()),
        ];
        let model = parse_pptx_model(&deck(&slides, &extra)).unwrap();
        match &model.slides[0].elements.first() {
            Some(SlideElement::Picture { image, .. }) => {
                assert!(
                    image.starts_with("data:image/png;base64,"),
                    "{}",
                    &image[..40]
                );
            }
            other => panic!("expected picture element, got {other:?}"),
        }
        assert_eq!(model.slides[1].title, "اردو عنوان");
    }

    #[test]
    fn corpus_oversized_media_is_allowed_xml_is_not() {
        // ~9 MiB of incompressible-ish media (above the old 8 MiB part
        // cap): the deck must now parse and carry the picture.
        let mut state: u32 = 0x1234_5678;
        let mut media = vec![0u8; 9 * 1024 * 1024];
        media[..8].copy_from_slice(&PNG_1X1[..8]);
        for b in &mut media[8..] {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (state >> 24) as u8;
        }
        let pic_body = r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="Pic"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:pic>"#;
        let slides = vec![slide_with(pic_body, "")];
        let extra: Vec<(&str, Vec<u8>)> = vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels_xml(&[(
                    "rId2",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                    "../media/big.png",
                )]),
            ),
            ("ppt/media/big.png", media),
            // A never-inflated embedded video entry must not fail the deck.
            ("ppt/media/movie.mp4", vec![7u8; 1024]),
        ];
        let model = parse_pptx_model(&deck(&slides, &extra))
            .expect("9 MiB media must parse under the raised media cap");
        assert!(matches!(
            model.slides[0].elements.first(),
            Some(SlideElement::Picture { .. })
        ));

        // Oversized XML still hard-fails (strict part cap + ratio guard).
        let mut fat_text = "a".repeat(9 * 1024 * 1024);
        let fat_body = text_shape("T", 0, 0, &fat_text, Some("title"));
        fat_text.clear();
        let slides = vec![slide_with(&fat_body, "")];
        assert!(parse_pptx_model(&deck(&slides, &[])).is_err());
    }
}
