//! PDF page tools over lopdf: merge, split, reorganize (keep/delete/
//! reorder), rotate, compress. Byte-in/byte-out; encrypted inputs are
//! rejected. Adapted from Hippocodex v1 `crates/tools/src/pdf.rs`
//! (MIT OR Apache-2.0, same licence as this crate) — the fresh-skeleton +
//! object-copier approach with inherited page attributes materialised.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::PdfError;

pub const MAX_FILES: usize = 64;
pub const MAX_PAGES: u32 = 5000;
const MAX_OUTPUTS: usize = 500;

fn load_pdf(bytes: &[u8]) -> Result<Document, String> {
    let doc =
        Document::load_from(Cursor::new(bytes)).map_err(|e| format!("could not parse PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("encrypted PDFs are not supported by document tools".to_string());
    }
    Ok(doc)
}

fn save_pdf(doc: &mut Document) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("could not write PDF: {e}"))?;
    Ok(out)
}

pub fn pdf_page_count(bytes: &[u8]) -> Result<u32, String> {
    let doc = load_pdf(bytes)?;
    Ok(doc.get_pages().len() as u32)
}

/// Copy reachable objects from `src` into `target`, remapping references.
/// Each source gets a fresh copier, so shared resources are duplicated per
/// source document (correct, occasionally larger than a deduplicating merge).
struct Copier<'a> {
    src: &'a Document,
    target: &'a mut Document,
    map: HashMap<ObjectId, ObjectId>,
}

impl Copier<'_> {
    fn copy_object(&mut self, id: ObjectId) -> Result<ObjectId, String> {
        if let Some(&mapped) = self.map.get(&id) {
            return Ok(mapped);
        }
        let new_id = self.target.new_object_id();
        self.map.insert(id, new_id);
        let obj = self
            .src
            .get_object(id)
            .map_err(|e| format!("could not read PDF object: {e}"))?
            .clone();
        let remapped = self.remap_owned(obj)?;
        self.target.set_object(new_id, remapped);
        Ok(new_id)
    }

    /// Consume the (already cloned-from-source) object, moving
    /// sub-objects instead of cloning stream bytes a second time.
    fn remap_owned(&mut self, obj: Object) -> Result<Object, String> {
        match obj {
            Object::Reference(id) => Ok(Object::Reference(self.copy_object(id)?)),
            Object::Dictionary(dict) => {
                let mut out = Dictionary::new();
                for (key, value) in dict {
                    let mapped = self.remap_owned(value)?;
                    out.set(key, mapped);
                }
                Ok(Object::Dictionary(out))
            }
            Object::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.remap_owned(item)?);
                }
                Ok(Object::Array(out))
            }
            Object::Stream(mut stream) => {
                let dict_obj = std::mem::replace(&mut stream.dict, Dictionary::new());
                if let Object::Dictionary(remapped) =
                    self.remap_owned(Object::Dictionary(dict_obj))?
                {
                    stream.dict = remapped;
                }
                Ok(Object::Stream(stream))
            }
            other => Ok(other),
        }
    }
}

/// Inheritable page attributes (nearest ancestor wins), raw from `src`.
fn inherited_attrs(src: &Document, page_id: ObjectId) -> Vec<(Vec<u8>, Object)> {
    let keys: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    let mut found: Vec<(Vec<u8>, Object)> = Vec::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut current = Some(page_id);
    while let Some(id) = current {
        let Ok(dict) = src.get_dictionary(id) else {
            break;
        };
        for key in keys {
            if !seen.contains(key)
                && let Ok(value) = dict.get(key)
            {
                found.push((key.to_vec(), value.clone()));
                seen.insert(key.to_vec());
            }
        }
        current = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    found
}

/// Fresh skeleton document (catalog + empty Pages node); returns the
/// document and the Pages object id to append page kids into.
fn empty_pages_document() -> (Document, ObjectId) {
    let mut target = Document::new();
    let pages_id = target.new_object_id();
    let catalog_id = target.new_object_id();
    let mut pages_dict = Dictionary::new();
    pages_dict.set("Type", Object::Name(b"Pages".to_vec()));
    pages_dict.set("Kids", Object::Array(Vec::new()));
    pages_dict.set("Count", Object::Integer(0));
    target.set_object(pages_id, Object::Dictionary(pages_dict));
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_id));
    target.set_object(catalog_id, Object::Dictionary(catalog));
    target.trailer.set("Root", Object::Reference(catalog_id));
    (target, pages_id)
}

/// Copy `page_numbers` (1-based) from `src` into `target`, appending
/// the new page references to `kids`.
fn append_source_pages(
    target: &mut Document,
    pages_id: ObjectId,
    src: &Document,
    page_numbers: &[u32],
    kids: &mut Vec<Object>,
) -> Result<(), String> {
    let pages_map = src.get_pages();
    let mut copier = Copier {
        src,
        target,
        map: HashMap::new(),
    };
    for &page_number in page_numbers {
        let Some(&src_page_id) = pages_map.get(&page_number) else {
            return Err(format!("page {page_number} is out of range"));
        };
        let inherited = inherited_attrs(src, src_page_id);
        let new_page_id = copier.copy_object(src_page_id)?;
        let inherited_mapped: Vec<(Vec<u8>, Object)> = inherited
            .into_iter()
            .map(|(k, v)| {
                let mapped = copier.remap_owned(v)?;
                Ok((k, mapped))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let page_obj = copier
            .target
            .get_object_mut(new_page_id)
            .map_err(|e| format!("could not fix copied page: {e}"))?;
        let dict = page_obj
            .as_dict_mut()
            .map_err(|_| "copied page is not a dictionary".to_string())?;
        dict.set("Parent", Object::Reference(pages_id));
        for (key, value) in inherited_mapped {
            if !dict.has(&key) {
                dict.set(key, value);
            }
        }
        kids.push(Object::Reference(new_page_id));
    }
    Ok(())
}

fn finish_pages_tree(
    target: &mut Document,
    pages_id: ObjectId,
    kids: Vec<Object>,
) -> Result<(), String> {
    let count = kids.len() as i64;
    let pages_obj = target
        .get_object_mut(pages_id)
        .map_err(|e| format!("could not finish pages tree: {e}"))?;
    let pages_dict = pages_obj
        .as_dict_mut()
        .map_err(|_| "pages root is not a dictionary".to_string())?;
    pages_dict.set("Kids", Object::Array(kids));
    pages_dict.set("Count", Object::Integer(count));
    Ok(())
}

/// Build a new document containing the given pages (1-based, in order)
/// copied from the given sources.
fn new_document_with_pages(sources: &[(&Document, Vec<u32>)]) -> Result<Document, String> {
    let (mut target, pages_id) = empty_pages_document();
    let mut kids: Vec<Object> = Vec::new();
    for (src, page_numbers) in sources {
        append_source_pages(&mut target, pages_id, src, page_numbers, &mut kids)?;
    }
    finish_pages_tree(&mut target, pages_id, kids)?;
    Ok(target)
}

fn merge_pdfs_impl(inputs: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    merge_pdfs_streaming(inputs.iter().map(Ok))
}

/// Merge PDFs pulled lazily from an iterator: each input's bytes and
/// parsed document are dropped before the next item is requested, so
/// peak memory stays at (output document + one input + one parsed
/// source) regardless of file count. The desktop shell uses this to
/// read picked/library files one at a time instead of materializing
/// every input up front.
fn merge_pdfs_streaming<I, B>(inputs: I) -> Result<Vec<u8>, String>
where
    I: Iterator<Item = Result<B, String>>,
    B: AsRef<[u8]>,
{
    let mut inputs = inputs.peekable();
    if inputs.peek().is_none() {
        return Err("choose at least one PDF to merge".to_string());
    }
    let (mut target, pages_id) = empty_pages_document();
    let mut kids: Vec<Object> = Vec::new();
    let mut total_pages: u32 = 0;
    let mut file_count: usize = 0;
    for item in inputs {
        file_count += 1;
        if file_count > MAX_FILES {
            return Err(format!("too many files to merge (max {MAX_FILES})"));
        }
        let bytes = item?;
        let doc = load_pdf(bytes.as_ref())?;
        let count = doc.get_pages().len() as u32;
        total_pages = total_pages.saturating_add(count);
        if total_pages > MAX_PAGES {
            return Err(format!(
                "combined document is too large (max {MAX_PAGES} pages)"
            ));
        }
        let page_numbers: Vec<u32> = (1..=count).collect();
        append_source_pages(&mut target, pages_id, &doc, &page_numbers, &mut kids)?;
    }
    finish_pages_tree(&mut target, pages_id, kids)?;
    save_pdf(&mut target)
}

fn split_impl(bytes: &[u8], ranges: &[(u32, u32)]) -> Result<Vec<Vec<u8>>, String> {
    let doc = load_pdf(bytes)?;
    let total = doc.get_pages().len() as u32;
    if ranges.is_empty() || ranges.len() > MAX_OUTPUTS {
        return Err("choose between 1 and 500 output ranges".to_string());
    }
    // Overlapping ranges re-copy pages per output; bound the total
    // copied pages so 500 ranges over a 5000-page document cannot
    // amplify into millions of object copies.
    let copied: u64 = ranges
        .iter()
        .map(|&(start, end)| u64::from(end.saturating_sub(start) + 1))
        .sum();
    if copied > u64::from(MAX_PAGES) {
        return Err(format!(
            "split ranges copy {copied} pages in total (max {MAX_PAGES})"
        ));
    }
    let mut out = Vec::with_capacity(ranges.len());
    for &(start, end) in ranges {
        if start == 0 || end < start || end > total {
            return Err(format!(
                "range {start}-{end} is outside the document (1-{total})"
            ));
        }
        let pages: Vec<u32> = (start..=end).collect();
        let mut part = new_document_with_pages(&[(&doc, pages)])?;
        out.push(save_pdf(&mut part)?);
    }
    Ok(out)
}

/// Reorder/keep pages (`order` = original 1-based numbers in new sequence)
/// and apply per-page clockwise quarter-turn deltas.
fn organize_impl(bytes: &[u8], order: &[u32], rotations: &[(u32, u8)]) -> Result<Vec<u8>, String> {
    let doc = load_pdf(bytes)?;
    let total = doc.get_pages().len() as u32;
    if order.is_empty() {
        return Err("keep at least one page".to_string());
    }
    let mut seen = HashSet::new();
    for &page in order {
        if page == 0 || page > total {
            return Err(format!("page {page} is out of range (1-{total})"));
        }
        if !seen.insert(page) {
            return Err(format!("page {page} appears twice"));
        }
    }
    for &(page, _) in rotations {
        if !seen.contains(&page) {
            return Err(format!("rotation refers to removed page {page}"));
        }
    }
    let mut target = new_document_with_pages(&[(&doc, order.to_vec())])?;
    let new_pages = target.get_pages();
    for &(original_page, quarters) in rotations {
        let Some(position) = order.iter().position(|&p| p == original_page) else {
            continue;
        };
        let Some(&page_id) = new_pages.get(&((position + 1) as u32)) else {
            continue;
        };
        let page_obj = target
            .get_object_mut(page_id)
            .map_err(|e| format!("could not rotate page: {e}"))?;
        let dict = page_obj
            .as_dict_mut()
            .map_err(|_| "page is not a dictionary".to_string())?;
        let current = dict.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
        let next = (current + i64::from(quarters % 4) * 90).rem_euclid(360);
        dict.set("Rotate", Object::Integer(next));
    }
    save_pdf(&mut target)
}

fn compress_impl(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = load_pdf(bytes)?;
    doc.compress();
    doc.prune_objects();
    save_pdf(&mut doc)
}

/// Merge PDFs (inputs in order) into one document.
pub fn merge_pdfs(inputs: &[Vec<u8>]) -> Result<Vec<u8>, PdfError> {
    merge_pdfs_impl(inputs).map_err(PdfError::Invalid)
}

/// Split into one output per (start, end) range (1-based, inclusive).
pub fn split_pdf(bytes: &[u8], ranges: &[(u32, u32)]) -> Result<Vec<Vec<u8>>, PdfError> {
    split_impl(bytes, ranges).map_err(PdfError::Invalid)
}

/// Keep `order` pages (1-based, in new sequence) with per-page clockwise
/// quarter-turn rotations. Delete = order excludes pages.
pub fn reorganize_pdf(
    bytes: &[u8],
    order: &[u32],
    rotations: &[(u32, u8)],
) -> Result<Vec<u8>, PdfError> {
    organize_impl(bytes, order, rotations).map_err(PdfError::Invalid)
}

/// Lossless stream compression + prune of unreachable objects.
pub fn compress_pdf(bytes: &[u8]) -> Result<Vec<u8>, PdfError> {
    compress_impl(bytes).map_err(PdfError::Invalid)
}

/// Parse a page-range spec like "1-3,7,9-11" (1-based) against `total`.
pub fn parse_ranges(spec: &str, total: u32) -> Result<Vec<u32>, PdfError> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let start: u32 = a
                .trim()
                .parse()
                .map_err(|_| PdfError::Invalid(format!("bad page range: {part}")))?;
            let end: u32 = b
                .trim()
                .parse()
                .map_err(|_| PdfError::Invalid(format!("bad page range: {part}")))?;
            if start == 0 || end < start || end > total {
                return Err(PdfError::Invalid(format!("range {part} outside 1-{total}")));
            }
            out.extend(start..=end);
        } else {
            let page: u32 = part
                .parse()
                .map_err(|_| PdfError::Invalid(format!("bad page: {part}")))?;
            if page == 0 || page > total {
                return Err(PdfError::Invalid(format!("page {page} outside 1-{total}")));
            }
            out.push(page);
        }
    }
    if out.is_empty() {
        return Err(PdfError::Invalid("no pages selected".into()));
    }
    Ok(out)
}

// ---- Annotated export (adapted from Hippocodex v1 annotated.rs conventions) ----

/// One markup annotation to write into a copy of the PDF.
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
fn export_page_box(doc: &Document, page_id: ObjectId) -> PdfBox {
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

fn num(v: f64) -> Object {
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
