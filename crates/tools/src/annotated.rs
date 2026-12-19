//! Annotated PDF export: write sidecar marks into a *copy* of a PDF
//! (live markup annotations or flattened content), never touching the
//! original bytes. Pure byte-in/byte-out, like the rest of `hippo-tools`;
//! the desktop shell owns storage lookup and destination writing.
//!
//! Moved here from the desktop shell (`pdf_export.rs`) so lopdf
//! surgery lives in one crate; annotation *reading* stays in
//! `hippo-document`.

use hippo_core::{Annotation, AnnotationKind, NormalizedQuad};
use std::io::Cursor;

/// Export `bytes` with `annotations` applied. Returns the new PDF
/// bytes and the number of marks written.
pub fn export_annotated_pdf(
    bytes: &[u8],
    annotations: &[Annotation],
    flattened: bool,
) -> Result<(Vec<u8>, u64), String> {
    let mut doc = lopdf::Document::load_mem(bytes)
        .map_err(|e| format!("could not open the PDF copy: {e}"))?;
    let pages = doc.get_pages();
    let written = if flattened {
        flatten_annotations(&mut doc, &pages, annotations)?
    } else {
        write_live_annotations(&mut doc, &pages, annotations)?
    };
    if written == 0 {
        return Err("No marks could be written into the PDF.".to_string());
    }
    let mut out = Cursor::new(Vec::new());
    doc.save_to(&mut out)
        .map_err(|e| format!("cannot write export: {e}"))?;
    Ok((out.into_inner(), written))
}

// --- Annotated/flattened PDF export -----------------------------------
// Writes sidecar marks into a *copy* of the PDF (original blob stays
// immutable): live mode adds standard markup annotations
// (/Highlight etc. with QuadPoints); flatten mode paints the marks
// into page content streams with ExtGState alpha and adds no
// annotations. Returns the number of marks written.

pub(crate) fn parse_hex_color(s: &str) -> (f64, f64, f64) {
    let h = s.trim_start_matches('#');
    if h.len() == 6
        && let Ok(v) = u32::from_str_radix(h, 16)
    {
        return (
            ((v >> 16) & 0xff) as f64 / 255.0,
            ((v >> 8) & 0xff) as f64 / 255.0,
            (v & 0xff) as f64 / 255.0,
        );
    }
    (0.5, 0.5, 0.5)
}

pub(crate) fn pdf_string(s: &str) -> lopdf::Object {
    if s.is_ascii() {
        lopdf::Object::String(s.as_bytes().to_vec(), lopdf::StringFormat::Literal)
    } else {
        // UTF-16BE with BOM, hex-encoded (PDFDocEncoding can't hold it).
        let mut bytes = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            bytes.extend(u.to_be_bytes());
        }
        lopdf::Object::String(bytes, lopdf::StringFormat::Hexadecimal)
    }
}

/// PDF date string `D:YYYYMMDDHHmmSSZ` from unix seconds (UTC).
fn pdf_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil-from-days (Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("D:{y:04}{m:02}{d:02}{hh:02}{mm:02}{ss:02}Z")
}

fn dict_box(dict: &lopdf::Dictionary, key: &[u8]) -> Option<(f64, f64, f64, f64)> {
    let arr = dict.get(key).ok()?.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    let num = |o: &lopdf::Object| -> Option<f64> {
        match o {
            lopdf::Object::Real(r) => Some(*r as f64),
            lopdf::Object::Integer(i) => Some(*i as f64),
            _ => None,
        }
    };
    let (x0, y0, x1, y1) = (num(&arr[0])?, num(&arr[1])?, num(&arr[2])?, num(&arr[3])?);
    Some((x0, y0, (x1 - x0).abs(), (y1 - y0).abs()))
}

/// Effective page box (CropBox preferred, else MediaBox), walking the
/// Parent chain for inherited entries. Returns (x0, y0, w, h) points.
pub(crate) fn export_page_box(
    doc: &lopdf::Document,
    page_id: lopdf::ObjectId,
) -> (f64, f64, f64, f64) {
    let mut cur = Some(page_id);
    let (mut media, mut crop) = (None, None);
    for _ in 0..12 {
        let Some(id) = cur else { break };
        let Ok(obj) = doc.get_object(id) else { break };
        let Ok(dict) = obj.as_dict() else { break };
        if crop.is_none() {
            crop = dict_box(dict, b"CropBox");
        }
        if media.is_none() {
            media = dict_box(dict, b"MediaBox");
        }
        if crop.is_some() && media.is_some() {
            break;
        }
        cur = match dict.get(b"Parent") {
            Ok(lopdf::Object::Reference(r)) => Some(*r),
            _ => None,
        };
    }
    crop.or(media).unwrap_or((0.0, 0.0, 612.0, 792.0))
}

pub(crate) type PdfBox = (f64, f64, f64, f64);

fn norm_to_pdf(x: f64, y: f64, b: PdfBox) -> (f64, f64) {
    (b.0 + x * b.2, b.1 + (1.0 - y) * b.3)
}

fn quad_pdf_points(q: &NormalizedQuad, b: PdfBox) -> [(f64, f64); 4] {
    [
        norm_to_pdf(q.x1 as f64, q.y1 as f64, b),
        norm_to_pdf(q.x2 as f64, q.y2 as f64, b),
        norm_to_pdf(q.x3 as f64, q.y3 as f64, b),
        norm_to_pdf(q.x4 as f64, q.y4 as f64, b),
    ]
}

fn annotation_quads(ann: &Annotation) -> Vec<NormalizedQuad> {
    if ann.quads.is_empty() {
        vec![NormalizedQuad::from_rect(&ann.rect)]
    } else {
        ann.quads.clone()
    }
}

fn pdf_num(v: f64) -> lopdf::Object {
    lopdf::Object::Real(v as f32)
}

fn append_annot_ref(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    annot_id: lopdf::ObjectId,
) -> Result<(), String> {
    let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
    let dict = page_obj
        .as_dict_mut()
        .map_err(|_| "page is not a dictionary".to_string())?;
    match dict.get(b"Annots").cloned() {
        Ok(lopdf::Object::Array(mut arr)) => {
            arr.push(lopdf::Object::Reference(annot_id));
            dict.set("Annots", lopdf::Object::Array(arr));
        }
        Ok(lopdf::Object::Reference(_)) => {
            // Single-ref Annots: wrap into an array via a fresh object
            // is overkill — replace with a two-element array using the
            // existing reference value.
            let existing = dict.get(b"Annots").cloned().unwrap_or(lopdf::Object::Null);
            dict.set(
                "Annots",
                lopdf::Object::Array(vec![existing, lopdf::Object::Reference(annot_id)]),
            );
        }
        _ => {
            dict.set(
                "Annots",
                lopdf::Object::Array(vec![lopdf::Object::Reference(annot_id)]),
            );
        }
    }
    Ok(())
}

fn write_live_annotations(
    doc: &mut lopdf::Document,
    pages: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    anns: &[Annotation],
) -> Result<u64, String> {
    use std::collections::BTreeMap;
    // Group by (page, group key): one PDF annotation per mark.
    let mut groups: BTreeMap<(u32, String), Vec<&Annotation>> = BTreeMap::new();
    for ann in anns {
        let key = ann.group_id.clone().unwrap_or_else(|| ann.id.clone());
        groups.entry((ann.page, key)).or_default().push(ann);
    }
    let mut written = 0u64;
    let mut box_cache: std::collections::HashMap<lopdf::ObjectId, PdfBox> =
        std::collections::HashMap::new();
    for ((page, key), rows) in &groups {
        let Some(&page_id) = pages.get(&(page + 1)) else {
            continue;
        };
        let first = rows[0];
        let b = *box_cache
            .entry(page_id)
            .or_insert_with(|| export_page_box(doc, page_id));
        let kind = first.kind;
        if kind == AnnotationKind::Drawing && rows.iter().all(|r| r.strokes.is_empty()) {
            continue;
        }
        let mut dict = lopdf::Dictionary::new();
        dict.set("Type", lopdf::Object::Name(b"Annot".to_vec()));
        let subtype: &[u8] = match kind {
            AnnotationKind::Highlight => b"Highlight",
            AnnotationKind::Underline => b"Underline",
            AnnotationKind::Strikethrough => b"StrikeOut",
            AnnotationKind::Squiggly => b"Squiggly",
            AnnotationKind::Drawing => b"Ink",
            _ => b"Text",
        };
        dict.set("Subtype", lopdf::Object::Name(subtype.to_vec()));
        // Envelope rect in PDF coords.
        let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in rows {
            let (x0, y1) = norm_to_pdf(r.rect.x as f64, r.rect.y as f64, b);
            let (x1, y0) = norm_to_pdf(
                (r.rect.x + r.rect.width) as f64,
                (r.rect.y + r.rect.height) as f64,
                b,
            );
            minx = minx.min(x0.min(x1));
            maxx = maxx.max(x0.max(x1));
            miny = miny.min(y0.min(y1));
            maxy = maxy.max(y0.max(y1));
        }
        dict.set(
            "Rect",
            lopdf::Object::Array(vec![
                pdf_num(minx),
                pdf_num(miny),
                pdf_num(maxx),
                pdf_num(maxy),
            ]),
        );
        if matches!(
            kind,
            AnnotationKind::Highlight
                | AnnotationKind::Underline
                | AnnotationKind::Strikethrough
                | AnnotationKind::Squiggly
        ) {
            let mut points = Vec::new();
            for r in rows {
                for q in annotation_quads(r) {
                    for (x, y) in quad_pdf_points(&q, b) {
                        points.push(pdf_num(x));
                        points.push(pdf_num(y));
                    }
                }
            }
            dict.set("QuadPoints", lopdf::Object::Array(points));
        }
        if kind == AnnotationKind::Drawing {
            let mut flat: Vec<lopdf::Object> = Vec::new();
            for r in rows {
                for p in &r.strokes {
                    let (x, y) = norm_to_pdf(p.x as f64, p.y as f64, b);
                    flat.push(pdf_num(x));
                    flat.push(pdf_num(y));
                }
            }
            if !flat.is_empty() {
                dict.set(
                    "InkList",
                    lopdf::Object::Array(vec![lopdf::Object::Array(flat)]),
                );
                let mut bs = lopdf::Dictionary::new();
                bs.set("W", pdf_num(1.5));
                dict.set("BS", lopdf::Object::Dictionary(bs));
            }
        }
        let (cr, cg, cb) = parse_hex_color(&first.color);
        dict.set(
            "C",
            lopdf::Object::Array(vec![pdf_num(cr), pdf_num(cg), pdf_num(cb)]),
        );
        dict.set("CA", pdf_num(first.opacity.clamp(0.0, 1.0)));
        let contents = first
            .note
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| first.text.clone())
            .unwrap_or_default();
        if !contents.is_empty() {
            dict.set("Contents", pdf_string(&contents));
        }
        dict.set("NM", pdf_string(key));
        dict.set("T", pdf_string("Hippocodex"));
        dict.set("M", pdf_string(&pdf_date(first.updated_at)));
        dict.set("F", lopdf::Object::Integer(4));
        if kind == AnnotationKind::StickyNote || kind == AnnotationKind::Note {
            dict.set("Name", lopdf::Object::Name(b"Comment".to_vec()));
            dict.set("Open", lopdf::Object::Boolean(false));
        }
        let annot_id = doc.add_object(lopdf::Object::Dictionary(dict));
        append_annot_ref(doc, page_id, annot_id)?;
        written += 1;
    }
    Ok(written)
}

pub(crate) fn fmt_pt(v: f64) -> String {
    format!("{v:.2}")
}

fn flatten_ops_for(ann: &Annotation, b: PdfBox, gs_name: &str) -> String {
    let (r, g, bl) = parse_hex_color(&ann.color);
    let mut ops = format!("q /{gs_name} gs {r:.3} {g:.3} {bl:.3} ");
    let quads = annotation_quads(ann);
    match ann.kind {
        AnnotationKind::Highlight => {
            ops.push_str("rg ");
            for q in &quads {
                let [ul, ur, lr, ll] = quad_pdf_points(q, b);
                ops.push_str(&format!(
                    "{} {} m {} {} l {} {} l {} {} l h f ",
                    fmt_pt(ul.0),
                    fmt_pt(ul.1),
                    fmt_pt(ur.0),
                    fmt_pt(ur.1),
                    fmt_pt(lr.0),
                    fmt_pt(lr.1),
                    fmt_pt(ll.0),
                    fmt_pt(ll.1),
                ));
            }
        }
        AnnotationKind::Underline | AnnotationKind::Strikethrough | AnnotationKind::Squiggly => {
            ops.push_str("RG ");
            for q in &quads {
                let [ul, ur, lr, ll] = quad_pdf_points(q, b);
                let h = ((ul.1 - ll.1).abs() + (ur.1 - lr.1).abs()) / 2.0;
                let lw = (h * 0.07).clamp(0.6, 3.0);
                let (sx, sy, ex, ey) = match ann.kind {
                    AnnotationKind::Underline => (ll.0, ll.1 + h * 0.12, lr.0, lr.1 + h * 0.12),
                    _ => (
                        (ul.0 + ll.0) / 2.0,
                        (ul.1 + ll.1) / 2.0,
                        (ur.0 + lr.0) / 2.0,
                        (ur.1 + lr.1) / 2.0,
                    ),
                };
                if ann.kind == AnnotationKind::Squiggly {
                    let dx = ex - sx;
                    let dy = ey - sy;
                    let len = (dx * dx + dy * dy).sqrt().max(0.001);
                    let (nx, ny) = (-dy / len, dx / len);
                    let amp = (h * 0.08).clamp(0.5, 1.6);
                    let steps = ((len / 5.0).ceil() as usize).clamp(2, 200);
                    ops.push_str(&format!(
                        "{} w {} {} m ",
                        fmt_pt(lw),
                        fmt_pt(sx),
                        fmt_pt(sy)
                    ));
                    for i in 1..=steps {
                        let t = i as f64 / steps as f64;
                        let off = ((t * len / 6.0) * std::f64::consts::TAU).sin() * amp;
                        ops.push_str(&format!(
                            "{} {} l ",
                            fmt_pt(sx + dx * t + nx * off),
                            fmt_pt(sy + dy * t + ny * off)
                        ));
                    }
                    ops.push_str("S ");
                } else {
                    ops.push_str(&format!(
                        "{} w {} {} m {} {} l S ",
                        fmt_pt(lw),
                        fmt_pt(sx),
                        fmt_pt(sy),
                        fmt_pt(ex),
                        fmt_pt(ey)
                    ));
                }
            }
        }
        AnnotationKind::StickyNote | AnnotationKind::Note => {
            let (x0, y1) = norm_to_pdf(ann.rect.x as f64, ann.rect.y as f64, b);
            let (x1, y0) = norm_to_pdf(
                (ann.rect.x + ann.rect.width) as f64,
                (ann.rect.y + ann.rect.height) as f64,
                b,
            );
            ops.push_str(&format!(
                "rg RG {} {} {} {} re B ",
                fmt_pt(x0.min(x1)),
                fmt_pt(y0.min(y1)),
                fmt_pt((x1 - x0).abs()),
                fmt_pt((y1 - y0).abs())
            ));
        }
        AnnotationKind::Drawing => {
            ops.push_str("RG 1.50 w 1 J 1 j ");
            let mut points: Vec<(f64, f64)> = ann
                .strokes
                .iter()
                .map(|p| norm_to_pdf(p.x as f64, p.y as f64, b))
                .collect();
            if points.len() == 1 {
                let (x, y) = points[0];
                points.push((x + 1.0, y));
            }
            for (i, (x, y)) in points.iter().enumerate() {
                ops.push_str(&format!(
                    "{} {} {} ",
                    fmt_pt(*x),
                    fmt_pt(*y),
                    if i == 0 { "m" } else { "l" }
                ));
            }
            ops.push_str("S ");
        }
    }
    ops.push_str("Q\n");
    ops
}

fn flatten_annotations(
    doc: &mut lopdf::Document,
    pages: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    anns: &[Annotation],
) -> Result<u64, String> {
    use std::collections::BTreeMap;
    let mut by_page: BTreeMap<u32, Vec<&Annotation>> = BTreeMap::new();
    for ann in anns {
        if ann.kind == AnnotationKind::Drawing && ann.strokes.is_empty() {
            continue;
        }
        by_page.entry(ann.page).or_default().push(ann);
    }
    let mut written = 0u64;
    for (page, rows) in &by_page {
        let Some(&page_id) = pages.get(&(page + 1)) else {
            continue;
        };
        let b = export_page_box(doc, page_id);
        // Distinct opacities → ExtGState resources on this page.
        let mut alphas: Vec<f64> = Vec::new();
        for r in rows {
            let a = (r.opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if !alphas.contains(&a) {
                alphas.push(a);
            }
        }
        let gs_name = |opacity: f64| -> String {
            let a = (opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            let idx = alphas.iter().position(|x| *x == a).unwrap_or(0);
            format!("GS{idx}")
        };
        if !alphas.is_empty() {
            let inherited = doc
                .get_page_resources(page_id)
                .ok()
                .and_then(|(d, _)| d.cloned())
                .unwrap_or_default();
            let mut res = inherited;
            let mut gs_dict = lopdf::Dictionary::new();
            for (i, alpha) in alphas.iter().enumerate() {
                let mut gsd = lopdf::Dictionary::new();
                gsd.set("Type", lopdf::Object::Name(b"ExtGState".to_vec()));
                gsd.set("ca", pdf_num(*alpha));
                gsd.set("CA", pdf_num(*alpha));
                let gid = doc.add_object(lopdf::Object::Dictionary(gsd));
                gs_dict.set(format!("GS{i}"), lopdf::Object::Reference(gid));
            }
            res.set("ExtGState", lopdf::Object::Dictionary(gs_dict));
            let res_id = doc.add_object(lopdf::Object::Dictionary(res));
            let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
            page_obj
                .as_dict_mut()
                .map_err(|_| "page is not a dictionary".to_string())?
                .set("Resources", lopdf::Object::Reference(res_id));
        }
        let mut ops = Vec::new();
        for r in rows {
            ops.extend_from_slice(flatten_ops_for(r, b, &gs_name(r.opacity)).as_bytes());
            written += 1;
        }
        let mut stream_dict = lopdf::Dictionary::new();
        stream_dict.set("Length", lopdf::Object::Integer(ops.len() as i64));
        let stream_id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(stream_dict, ops)));
        let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
        let dict = page_obj
            .as_dict_mut()
            .map_err(|_| "page is not a dictionary".to_string())?;
        match dict.get(b"Contents").cloned() {
            Ok(lopdf::Object::Reference(old)) => {
                dict.set(
                    "Contents",
                    lopdf::Object::Array(vec![
                        lopdf::Object::Reference(old),
                        lopdf::Object::Reference(stream_id),
                    ]),
                );
            }
            Ok(lopdf::Object::Array(mut arr)) => {
                arr.push(lopdf::Object::Reference(stream_id));
                dict.set("Contents", lopdf::Object::Array(arr));
            }
            Ok(lopdf::Object::Stream(old)) => {
                // Inline content streams are rare; recreate from decompressed bytes.
                let old_content = old
                    .decompressed_content()
                    .unwrap_or_else(|_| old.content.clone());
                let mut od = lopdf::Dictionary::new();
                od.set("Length", lopdf::Object::Integer(old_content.len() as i64));
                let old_ref =
                    doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(od, old_content)));
                let page_obj2 = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
                page_obj2
                    .as_dict_mut()
                    .map_err(|_| "page is not a dictionary".to_string())?
                    .set(
                        "Contents",
                        lopdf::Object::Array(vec![
                            lopdf::Object::Reference(old_ref),
                            lopdf::Object::Reference(stream_id),
                        ]),
                    );
            }
            _ => {
                dict.set("Contents", lopdf::Object::Reference(stream_id));
            }
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippo_core::NormalizedRect;

    fn export_test_doc() -> lopdf::Document {
        let mut doc = lopdf::Document::new();
        let pages_id = doc.new_object_id();
        let catalog_id = doc.new_object_id();
        let content_id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            b"BT ET".to_vec(),
        )));
        let mut page = lopdf::Dictionary::new();
        page.set("Type", lopdf::Object::Name(b"Page".to_vec()));
        page.set("Parent", lopdf::Object::Reference(pages_id));
        page.set(
            "MediaBox",
            lopdf::Object::Array(vec![
                lopdf::Object::Integer(0),
                lopdf::Object::Integer(0),
                lopdf::Object::Integer(612),
                lopdf::Object::Integer(792),
            ]),
        );
        page.set("Contents", lopdf::Object::Reference(content_id));
        page.set(
            "Resources",
            lopdf::Object::Dictionary(lopdf::Dictionary::new()),
        );
        let page_id = doc.add_object(lopdf::Object::Dictionary(page));
        let mut pages_dict = lopdf::Dictionary::new();
        pages_dict.set("Type", lopdf::Object::Name(b"Pages".to_vec()));
        pages_dict.set(
            "Kids",
            lopdf::Object::Array(vec![lopdf::Object::Reference(page_id)]),
        );
        pages_dict.set("Count", lopdf::Object::Integer(1));
        doc.set_object(pages_id, lopdf::Object::Dictionary(pages_dict));
        let mut catalog = lopdf::Dictionary::new();
        catalog.set("Type", lopdf::Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", lopdf::Object::Reference(pages_id));
        doc.set_object(catalog_id, lopdf::Object::Dictionary(catalog));
        doc.trailer
            .set("Root", lopdf::Object::Reference(catalog_id));
        doc
    }

    fn export_test_ann() -> Annotation {
        let rect = NormalizedRect {
            x: 0.1,
            y: 0.1,
            width: 0.5,
            height: 0.03,
        };
        Annotation {
            id: "ann-1".into(),
            document_id: "doc".into(),
            page: 0,
            kind: AnnotationKind::Highlight,
            rect,
            color: "#FF8A80".into(),
            opacity: 0.6,
            text: Some("Hello".into()),
            note: Some("check".into()),
            group_id: Some("g1".into()),
            quads: vec![NormalizedQuad::from_rect(&rect)],
            strokes: Vec::new(),
            created_at: 1_700_000_000,
            updated_at: 1_700_000_100,
        }
    }

    fn drawing_ann() -> Annotation {
        let mut ann = export_test_ann();
        ann.id = "draw-1".into();
        ann.kind = AnnotationKind::Drawing;
        ann.group_id = None;
        ann.quads = Vec::new();
        ann.strokes = vec![
            hippo_core::NormalizedPoint { x: 0.1, y: 0.2 },
            hippo_core::NormalizedPoint { x: 0.4, y: 0.25 },
            hippo_core::NormalizedPoint { x: 0.3, y: 0.4 },
        ];
        ann
    }

    #[test]
    fn export_live_annotations_round_trip() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = write_live_annotations(&mut doc, &pages, &[export_test_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let annots = reloaded.get_page_annotations(page_id).unwrap();
        assert_eq!(annots.len(), 1);
        let subtype = annots[0].get(b"Subtype").unwrap();
        assert_eq!(subtype.as_name().unwrap(), b"Highlight");
        let quads = annots[0].get(b"QuadPoints").unwrap().as_array().unwrap();
        assert_eq!(quads.len(), 8);
        // QuadPoints are PDF coords: UL (61.2, 712.8) for rect(0.1,0.1).
        match &quads[0] {
            lopdf::Object::Real(v) => assert!((v - 61.2).abs() < 0.01),
            other => panic!("unexpected quad value {other:?}"),
        }
        assert!(annots[0].get(b"Contents").is_ok());
    }

    #[test]
    fn export_flattened_paints_content() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = flatten_annotations(&mut doc, &pages, &[export_test_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let content = reloaded.get_page_content(page_id).unwrap();
        let text = String::from_utf8_lossy(&content).into_owned();
        assert!(text.contains("/GS0 gs"), "missing ExtGState use: {text}");
        assert!(
            text.contains(" re ") || text.contains(" m "),
            "missing paint ops: {text}"
        );
        // Flattened marks are content, not annotations.
        assert!(reloaded.get_page_annotations(page_id).unwrap().is_empty());
    }

    #[test]
    fn drawing_exports_as_live_ink() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = write_live_annotations(&mut doc, &pages, &[drawing_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let annots = reloaded.get_page_annotations(page_id).unwrap();
        assert_eq!(annots.len(), 1);
        assert_eq!(
            annots[0].get(b"Subtype").unwrap().as_name().unwrap(),
            b"Ink"
        );
        let ink_list = annots[0].get(b"InkList").unwrap().as_array().unwrap();
        assert_eq!(ink_list.len(), 1);
        assert_eq!(ink_list[0].as_array().unwrap().len(), 6);
    }

    #[test]
    fn drawing_flattens_to_stroked_path() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = flatten_annotations(&mut doc, &pages, &[drawing_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let content =
            String::from_utf8_lossy(&reloaded.get_page_content(page_id).unwrap()).into_owned();
        assert!(content.contains(" m "), "{content}");
        assert!(content.contains(" l "), "{content}");
        assert!(content.contains("S "), "{content}");
        assert!(reloaded.get_page_annotations(page_id).unwrap().is_empty());
    }

    #[test]
    fn export_annotated_pdf_round_trips_bytes() {
        let mut doc = export_test_doc();
        let mut src = Vec::new();
        doc.save_to(&mut src).unwrap();
        let (out, written) = export_annotated_pdf(&src, &[export_test_ann()], false).unwrap();
        assert_eq!(written, 1);
        let reloaded = lopdf::Document::load_mem(&out).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        assert_eq!(reloaded.get_page_annotations(page_id).unwrap().len(), 1);
    }
}
