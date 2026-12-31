//! Annotated export: markup annotations written into a copy of the PDF
//! (adapted from Hippocodex v1 annotated.rs conventions).

use std::collections::HashMap;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::load_pdf;
use crate::PdfError;

#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationSpec {
    /// 0-based page.
    pub page: u32,
    /// Line rects in normalized page coordinates (top-left origin).
    pub rects: Vec<hippo_core::NormRect>,
    pub kind: hippo_core::MarkKind,
    /// "#rrggbb" or a common colour name (yellow/red/green/blue/...).
    pub color: String,
    pub opacity: f32,
    pub contents: Option<String>,
}

fn parse_color(s: &str) -> (f32, f32, f32) {
    let named = |r: u8, g: u8, b: u8| (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    match s.trim().to_ascii_lowercase().as_str() {
        "yellow" => return named(255, 235, 59),
        "red" => return named(244, 67, 54),
        "green" => return named(76, 175, 80),
        "blue" => return named(33, 150, 243),
        "orange" => return named(255, 152, 0),
        "purple" => return named(156, 39, 176),
        "pink" => return named(233, 30, 99),
        "black" => return named(0, 0, 0),
        "white" => return named(255, 255, 255),
        _ => {}
    }
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6
        && let Ok(v) = u32::from_str_radix(h, 16)
    {
        return (
            ((v >> 16) & 0xff) as f32 / 255.0,
            ((v >> 8) & 0xff) as f32 / 255.0,
            (v & 0xff) as f32 / 255.0,
        );
    }
    (0.5, 0.5, 0.5)
}

fn pdf_string(s: &str) -> Object {
    if s.is_ascii() {
        Object::String(s.as_bytes().to_vec(), lopdf::StringFormat::Literal)
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            bytes.extend(u.to_be_bytes());
        }
        Object::String(bytes, lopdf::StringFormat::Hexadecimal)
    }
}

fn pdf_date_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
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

type PdfBox = (f64, f64, f64, f64); // (x0, y0, w, h) in points

fn dict_box(dict: &Dictionary, key: &[u8]) -> Option<PdfBox> {
    let arr = dict.get(key).ok()?.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    let num = |o: &Object| -> Option<f64> {
        match o {
            Object::Real(r) => Some(f64::from(*r)),
            Object::Integer(i) => Some(*i as f64),
            _ => None,
        }
    };
    let (x0, y0, x1, y1) = (num(&arr[0])?, num(&arr[1])?, num(&arr[2])?, num(&arr[3])?);
    Some((x0, y0, (x1 - x0).abs(), (y1 - y0).abs()))
}

/// Effective page box (CropBox preferred, inherited via Parent chain).
pub(crate) fn export_page_box(doc: &Document, page_id: ObjectId) -> PdfBox {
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
        cur = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    crop.or(media).unwrap_or((0.0, 0.0, 612.0, 792.0))
}

fn norm_to_pdf(x: f64, y: f64, b: PdfBox) -> (f64, f64) {
    (b.0 + x * b.2, b.1 + (1.0 - y) * b.3)
}

pub(crate) fn num(v: f64) -> Object {
    Object::Real(v as f32)
}

/// Write live markup annotations into a copy of `bytes` (original untouched).
/// Returns (new_bytes, annotations_written).
pub fn export_annotated_pdf(
    bytes: &[u8],
    annotations: &[AnnotationSpec],
) -> Result<(Vec<u8>, u64), PdfError> {
    let err = |m: String| PdfError::Invalid(m);
    let mut doc = load_pdf(bytes).map_err(err)?;
    let pages = doc.get_pages();
    let mut written: u64 = 0;
    let mut box_cache: HashMap<ObjectId, PdfBox> = HashMap::new();

    for ann in annotations {
        if written >= 10_000 {
            break;
        }
        let Some(&page_id) = pages.get(&(ann.page + 1)) else {
            continue;
        };
        if ann.rects.is_empty() {
            continue;
        }
        let b = *box_cache
            .entry(page_id)
            .or_insert_with(|| export_page_box(&doc, page_id));
        let subtype: &[u8] = match ann.kind {
            hippo_core::MarkKind::Highlight => b"Highlight",
            hippo_core::MarkKind::Underline => b"Underline",
            hippo_core::MarkKind::Strikethrough => b"StrikeOut",
            hippo_core::MarkKind::Squiggle => b"Squiggly",
        };
        let mut dict = Dictionary::new();
        dict.set("Type", Object::Name(b"Annot".to_vec()));
        dict.set("Subtype", Object::Name(subtype.to_vec()));

        let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let mut points = Vec::new();
        for r in &ann.rects {
            // Corners in normalized coords: UL, UR, LL, LR.
            let corners = [
                (f64::from(r.x), f64::from(r.y)),
                (f64::from(r.x + r.w), f64::from(r.y)),
                (f64::from(r.x), f64::from(r.y + r.h)),
                (f64::from(r.x + r.w), f64::from(r.y + r.h)),
            ];
            for (nx, ny) in corners {
                let (x, y) = norm_to_pdf(nx, ny, b);
                minx = minx.min(x);
                maxx = maxx.max(x);
                miny = miny.min(y);
                maxy = maxy.max(y);
                points.push(num(x));
                points.push(num(y));
            }
        }
        dict.set(
            "Rect",
            Object::Array(vec![num(minx), num(miny), num(maxx), num(maxy)]),
        );
        dict.set("QuadPoints", Object::Array(points));
        let (cr, cg, cb) = parse_color(&ann.color);
        dict.set(
            "C",
            Object::Array(vec![
                num(f64::from(cr)),
                num(f64::from(cg)),
                num(f64::from(cb)),
            ]),
        );
        if ann.opacity < 1.0 {
            dict.set("CA", num(f64::from(ann.opacity)));
        }
        if let Some(contents) = &ann.contents
            && !contents.is_empty()
        {
            dict.set("Contents", pdf_string(contents));
        }
        dict.set("M", pdf_string(&pdf_date_now()));
        dict.set("F", Object::Integer(4));

        let annot_id = doc.new_object_id();
        doc.set_object(annot_id, Object::Dictionary(dict));
        append_annot_ref(&mut doc, page_id, annot_id).map_err(err)?;
        written += 1;
    }

    if written == 0 {
        return Err(PdfError::Invalid("no marks could be written".into()));
    }
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| PdfError::Invalid(format!("cannot write export: {e}")))?;
    Ok((out, written))
}

fn append_annot_ref(
    doc: &mut Document,
    page_id: ObjectId,
    annot_id: ObjectId,
) -> Result<(), String> {
    let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
    let dict = page_obj
        .as_dict_mut()
        .map_err(|_| "page is not a dictionary")?;
    match dict.get(b"Annots").cloned() {
        Ok(Object::Array(mut arr)) => {
            arr.push(Object::Reference(annot_id));
            dict.set("Annots", Object::Array(arr));
        }
        Ok(existing @ Object::Reference(_)) => {
            dict.set(
                "Annots",
                Object::Array(vec![existing, Object::Reference(annot_id)]),
            );
        }
        _ => {
            dict.set("Annots", Object::Array(vec![Object::Reference(annot_id)]));
        }
    }
    Ok(())
}

// ---- Watermark / page-number stamping (content-stream overlay) ----
