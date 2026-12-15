//! Annotated PDF export: writes sidecar marks into a *copy* of the PDF
//! (live annotations or flattened), never touching the original blob.

use super::{AppState, err_string};
use crate::blobs::*;
use crate::library::*;
use hippo_core::*;
use std::sync::Arc;
use tauri::State;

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
pub(crate) fn pdf_date(secs: i64) -> String {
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

pub(crate) fn dict_box(dict: &lopdf::Dictionary, key: &[u8]) -> Option<(f64, f64, f64, f64)> {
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

pub(crate) fn norm_to_pdf(x: f64, y: f64, b: PdfBox) -> (f64, f64) {
    (b.0 + x * b.2, b.1 + (1.0 - y) * b.3)
}

pub(crate) fn quad_pdf_points(q: &NormalizedQuad, b: PdfBox) -> [(f64, f64); 4] {
    [
        norm_to_pdf(q.x1 as f64, q.y1 as f64, b),
        norm_to_pdf(q.x2 as f64, q.y2 as f64, b),
        norm_to_pdf(q.x3 as f64, q.y3 as f64, b),
        norm_to_pdf(q.x4 as f64, q.y4 as f64, b),
    ]
}

pub(crate) fn annotation_quads(ann: &Annotation) -> Vec<NormalizedQuad> {
    if ann.quads.is_empty() {
        vec![NormalizedQuad::from_rect(&ann.rect)]
    } else {
        ann.quads.clone()
    }
}

pub(crate) fn pdf_num(v: f64) -> lopdf::Object {
    lopdf::Object::Real(v as f32)
}

pub(crate) fn append_annot_ref(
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

pub(crate) fn write_live_annotations(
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
    for ((page, key), rows) in &groups {
        let Some(&page_id) = pages.get(&(page + 1)) else {
            continue;
        };
        let first = rows[0];
        let b = export_page_box(doc, page_id);
        let kind = first.kind;
        if kind == AnnotationKind::Drawing {
            continue;
        }
        let mut dict = lopdf::Dictionary::new();
        dict.set("Type", lopdf::Object::Name(b"Annot".to_vec()));
        let subtype: &[u8] = match kind {
            AnnotationKind::Highlight => b"Highlight",
            AnnotationKind::Underline => b"Underline",
            AnnotationKind::Strikethrough => b"StrikeOut",
            AnnotationKind::Squiggly => b"Squiggly",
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

pub(crate) fn flatten_ops_for(ann: &Annotation, b: PdfBox, gs_name: &str) -> String {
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
        AnnotationKind::Drawing => {}
    }
    ops.push_str("Q\n");
    ops
}

pub(crate) fn flatten_annotations(
    doc: &mut lopdf::Document,
    pages: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    anns: &[Annotation],
) -> Result<u64, String> {
    use std::collections::BTreeMap;
    let mut by_page: BTreeMap<u32, Vec<&Annotation>> = BTreeMap::new();
    for ann in anns {
        if ann.kind == AnnotationKind::Drawing {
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

#[tauri::command]
pub async fn export_annotated_pdf(
    document_id: String,
    dest: String,
    flattened: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<u64, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let anns = {
            let storage = state.storage.lock().unwrap();
            storage
                .list_annotations(&document_id, None)
                .map_err(err_string)?
        };
        let visible: Vec<Annotation> = anns
            .into_iter()
            .filter(|a| a.kind != AnnotationKind::Drawing)
            .collect();
        if visible.is_empty() {
            return Err("No marks to export yet.".to_string());
        }
        let bytes = read_blob_bytes_capped(&state, &document_id, MAX_THUMB_SOURCE_BYTES)?;
        let mut doc = lopdf::Document::load_mem(&bytes)
            .map_err(|e| format!("could not open the PDF copy: {e}"))?;
        let pages = doc.get_pages();
        let written = if flattened {
            flatten_annotations(&mut doc, &pages, &visible)?
        } else {
            write_live_annotations(&mut doc, &pages, &visible)?
        };
        if written == 0 {
            return Err("No marks could be written into the PDF.".to_string());
        }
        let mut file =
            std::fs::File::create(&dest).map_err(|e| format!("cannot write export: {e}"))?;
        doc.save_to(&mut file)
            .map_err(|e| format!("cannot write export: {e}"))?;
        Ok(written)
    })
    .await
    .map_err(|e| e.to_string())?
}
