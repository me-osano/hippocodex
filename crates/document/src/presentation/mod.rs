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
    let parts = crate::zipguard::extract_parts(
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
pub fn model_word_blocks(model: &PresentationModel) -> Vec<WordBlock> {
    let mut blocks: Vec<WordBlock> = Vec::new();
    let push = |blocks: &mut Vec<WordBlock>, kind: WordBlockKind, text: &str| {
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() && blocks.len() < crate::docx::MAX_BLOCKS {
            blocks.push(WordBlock {
                kind,
                text: text.chars().take(crate::docx::MAX_BLOCK_CHARS).collect(),
            });
        }
    };
    let para_text = |body: &TextBody| -> Vec<String> {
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
    };
    for slide in &model.slides {
        let heading = if slide.title.trim().is_empty() {
            format!("Slide {}", slide.number)
        } else {
            slide.title.clone()
        };
        push(&mut blocks, WordBlockKind::Heading, &heading);
        for el in &slide.elements {
            match el {
                SlideElement::TextShape { text, .. } => {
                    for line in para_text(text) {
                        push(&mut blocks, WordBlockKind::Paragraph, &line);
                    }
                }
                SlideElement::Table { rows, .. } => {
                    for row in rows {
                        for cell in &row.cells {
                            for line in para_text(&cell.text) {
                                push(&mut blocks, WordBlockKind::Paragraph, &line);
                            }
                        }
                    }
                }
                SlideElement::Chart { chart, .. } => {
                    if !chart.title.trim().is_empty() {
                        push(&mut blocks, WordBlockKind::Paragraph, &chart.title);
                    }
                    for s in &chart.series {
                        for v in &s.values {
                            push(&mut blocks, WordBlockKind::Paragraph, &format!("{v}"));
                        }
                    }
                }
                _ => {}
            }
        }
        for line in slide.notes.lines() {
            push(&mut blocks, WordBlockKind::Paragraph, line);
        }
        if blocks.len() >= crate::docx::MAX_BLOCKS {
            break;
        }
    }
    blocks
}
