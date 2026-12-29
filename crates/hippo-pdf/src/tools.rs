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
