//! Watermark / page-number stamping via content-stream overlays.

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::annotate::{export_page_box, num};
use super::load_pdf;
use crate::PdfError;

/// Stamp `text` rotated 45° across every page (grey, `opacity` 0..1).
pub fn watermark_pdf(bytes: &[u8], text: &str, opacity: f32) -> Result<Vec<u8>, PdfError> {
    stamp_pages(
        bytes,
        Stamp::Watermark {
            text: text.to_string(),
            opacity,
        },
    )
}

/// Stamp page numbers on every page using `format` with `{n}` and
/// `{total}` placeholders (e.g. "{n} / {total}").
pub fn page_numbers_pdf(bytes: &[u8], format: &str) -> Result<Vec<u8>, PdfError> {
    stamp_pages(
        bytes,
        Stamp::PageNumbers {
            format: format.to_string(),
        },
    )
}

enum Stamp {
    Watermark { text: String, opacity: f32 },
    PageNumbers { format: String },
}

fn stamp_pages(bytes: &[u8], stamp: Stamp) -> Result<Vec<u8>, PdfError> {
    let err = |m: String| PdfError::Invalid(m);
    let mut doc = load_pdf(bytes).map_err(err)?;
    let pages: Vec<(u32, ObjectId)> = doc.get_pages().iter().map(|(n, id)| (*n, *id)).collect();
    let total = pages.len() as u32;
    if total == 0 {
        return Err(PdfError::Invalid("no pages to stamp".into()));
    }
    let font_id = doc.new_object_id();
    let mut font = Dictionary::new();
    font.set("Type", Object::Name(b"Font".to_vec()));
    font.set("Subtype", Object::Name(b"Type1".to_vec()));
    font.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
    font.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    doc.set_object(font_id, Object::Dictionary(font));

    let opacity = match &stamp {
        Stamp::Watermark { opacity, .. } => opacity.clamp(0.05, 1.0),
        Stamp::PageNumbers { .. } => 1.0,
    };
    let gs_id = if opacity < 1.0 {
        let id = doc.new_object_id();
        let mut gs = Dictionary::new();
        gs.set("Type", Object::Name(b"ExtGState".to_vec()));
        gs.set("ca", num(f64::from(opacity)));
        gs.set("CA", num(f64::from(opacity)));
        doc.set_object(id, Object::Dictionary(gs));
        Some(id)
    } else {
        None
    };

    for (page_num, page_id) in &pages {
        let b = export_page_box(&doc, *page_id);
        let (content, _label) = match &stamp {
            Stamp::Watermark { text, .. } => {
                // 45 degrees about the page centre; text width is estimated
                // (Helvetica average advance ~0.52em) for centering.
                let size = 48.0f64;
                let width_est = text.chars().count() as f64 * size * 0.52;
                let cx = b.0 + b.2 / 2.0;
                let cy = b.1 + b.3 / 2.0;
                let (cos, sin) = (
                    std::f64::consts::FRAC_1_SQRT_2,
                    std::f64::consts::FRAC_1_SQRT_2,
                );
                let neg_sin = -sin;
                let x = cx - width_est / 2.0;
                let y = cy - size * 0.35;
                let e = cx - (cos * x - sin * y);
                let f = cy - (sin * x + cos * y);
                (
                    format!(
                        "q {cos:.4} {sin:.4} {neg_sin:.4} {cos:.4} {e:.1} {f:.1} cm BT /HippoHelv {size:.0} Tf 0.6 g ({}) Tj ET Q\n",
                        escape_pdf_string(text)
                    ),
                    text.clone(),
                )
            }
            Stamp::PageNumbers { format } => {
                let label = format
                    .replace("{n}", &page_num.to_string())
                    .replace("{total}", &total.to_string());
                let size = 11.0f64;
                let width_est = label.chars().count() as f64 * size * 0.52;
                let x = b.0 + (b.2 - width_est) / 2.0;
                let y = b.1 + 28.0;
                (
                    format!(
                        "q 1 0 0 1 {x:.1} {y:.1} cm BT /HippoHelv {size:.0} Tf 0 g ({}) Tj ET Q\n",
                        escape_pdf_string(&label)
                    ),
                    label,
                )
            }
        };
        let mut ops = String::new();
        if gs_id.is_some() {
            ops.push_str("/HippoCA gs\n");
        }
        ops.push_str(&content);
        append_content_stream(&mut doc, *page_id, font_id, gs_id, &ops)?;
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| PdfError::Invalid(format!("cannot write stamped PDF: {e}")))?;
    Ok(out)
}

fn escape_pdf_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

/// Ensure the page has Resources with our font (and ExtGState), then append
/// a content stream. Inherited Resources are materialised onto the page.
fn append_content_stream(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    gs_id: Option<ObjectId>,
    ops: &str,
) -> Result<(), PdfError> {
    // Resolve/create the page's Resources dictionary object.
    let resources_id = ensure_page_resources(doc, page_id)?;
    {
        // Clone existing Font/ExtGState dicts first (immutable pass), then
        // mutate the resources object.
        let (existing_fonts, existing_states) = {
            let res_obj = doc
                .get_object(resources_id)
                .map_err(|e| PdfError::Invalid(e.to_string()))?;
            let res = res_obj
                .as_dict()
                .map_err(|_| PdfError::Invalid("resources not a dict".into()))?;
            let fonts = match res.get(b"Font").cloned() {
                Ok(Object::Dictionary(d)) => d,
                Ok(Object::Reference(id)) => doc
                    .get_object(id)
                    .ok()
                    .and_then(|o| o.as_dict().ok().cloned())
                    .unwrap_or_default(),
                _ => Dictionary::new(),
            };
            let states = match res.get(b"ExtGState").cloned() {
                Ok(Object::Dictionary(d)) => d,
                Ok(Object::Reference(id)) => doc
                    .get_object(id)
                    .ok()
                    .and_then(|o| o.as_dict().ok().cloned())
                    .unwrap_or_default(),
                _ => Dictionary::new(),
            };
            (fonts, states)
        };
        let mut fonts = existing_fonts;
        fonts.set("HippoHelv", Object::Reference(font_id));
        let mut states = existing_states;
        let res_obj = doc
            .get_object_mut(resources_id)
            .map_err(|e| PdfError::Invalid(e.to_string()))?;
        let res = res_obj
            .as_dict_mut()
            .map_err(|_| PdfError::Invalid("resources not a dict".into()))?;
        res.set("Font", Object::Dictionary(fonts));
        if let Some(gs) = gs_id {
            states.set("HippoCA", Object::Reference(gs));
            res.set("ExtGState", Object::Dictionary(states));
        }
    }

    let stream_id = doc.new_object_id();
    let mut stream = lopdf::Stream::new(Dictionary::new(), ops.as_bytes().to_vec());
    let _ = stream.compress();
    doc.set_object(stream_id, Object::Stream(stream));

    let page_obj = doc
        .get_object_mut(page_id)
        .map_err(|e| PdfError::Invalid(e.to_string()))?;
    let dict = page_obj
        .as_dict_mut()
        .map_err(|_| PdfError::Invalid("page is not a dictionary".into()))?;
    let new_ref = Object::Reference(stream_id);
    match dict.get(b"Contents").cloned() {
        Ok(Object::Array(mut arr)) => {
            arr.push(new_ref);
            dict.set("Contents", Object::Array(arr));
        }
        Ok(existing @ Object::Reference(_)) => {
            dict.set("Contents", Object::Array(vec![existing, new_ref]));
        }
        Ok(existing @ Object::Stream(_)) => {
            dict.set("Contents", Object::Array(vec![existing, new_ref]));
        }
        _ => {
            dict.set("Contents", new_ref);
        }
    }
    Ok(())
}

fn ensure_page_resources(doc: &mut Document, page_id: ObjectId) -> Result<ObjectId, PdfError> {
    // Walk Parent chain for an inherited Resources entry, cloning it onto
    // the page when needed (page dicts are mutated in place).
    let (existing, inherited) = {
        let page = doc
            .get_object(page_id)
            .map_err(|e| PdfError::Invalid(e.to_string()))?;
        let dict = page
            .as_dict()
            .map_err(|_| PdfError::Invalid("page is not a dictionary".into()))?;
        match dict.get(b"Resources").cloned() {
            Ok(Object::Reference(id)) => (Some(id), None),
            Ok(Object::Dictionary(d)) => {
                let id = doc.new_object_id();
                doc.set_object(id, Object::Dictionary(d));
                (Some(id), None)
            }
            _ => {
                // Inherited?
                let mut found = None;
                let mut cur = dict.get(b"Parent").cloned().ok();
                for _ in 0..12 {
                    match cur {
                        Some(Object::Reference(pid)) => {
                            let Ok(pobj) = doc.get_object(pid) else { break };
                            let Ok(pdict) = pobj.as_dict() else { break };
                            if let Ok(res) = pdict.get(b"Resources").cloned() {
                                found = Some(match res {
                                    Object::Reference(rid) => doc
                                        .get_object(rid)
                                        .ok()
                                        .and_then(|o| o.as_dict().ok().cloned())
                                        .unwrap_or_default(),
                                    Object::Dictionary(d) => d,
                                    _ => Dictionary::new(),
                                });
                                break;
                            }
                            cur = pdict.get(b"Parent").cloned().ok();
                        }
                        _ => break,
                    }
                }
                (None, found)
            }
        }
    };
    if let Some(id) = existing {
        // Attach inline-copied dict case: ensure page points at the object.
        let page = doc
            .get_object_mut(page_id)
            .map_err(|e| PdfError::Invalid(e.to_string()))?;
        let dict = page
            .as_dict_mut()
            .map_err(|_| PdfError::Invalid("page is not a dictionary".into()))?;
        dict.set("Resources", Object::Reference(id));
        return Ok(id);
    }
    let id = doc.new_object_id();
    doc.set_object(id, Object::Dictionary(inherited.unwrap_or_default()));
    let page = doc
        .get_object_mut(page_id)
        .map_err(|e| PdfError::Invalid(e.to_string()))?;
    let dict = page
        .as_dict_mut()
        .map_err(|_| PdfError::Invalid("page is not a dictionary".into()))?;
    dict.set("Resources", Object::Reference(id));
    Ok(id)
}
