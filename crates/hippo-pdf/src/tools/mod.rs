//! PDF page tools over lopdf: merge, split, reorganize (keep/delete/
//! reorder), rotate, compress. Byte-in/byte-out; encrypted inputs are
//! rejected. Adapted from Hippocodex v1 `crates/tools/src/pdf.rs`
//! (MIT OR Apache-2.0, same licence as this crate) — the fresh-skeleton +
//! object-copier approach with inherited page attributes materialised.

mod annotate;
mod pages;
mod stamp;

use std::io::Cursor;

use lopdf::Document;

use crate::PdfError;

pub use annotate::{AnnotationSpec, export_annotated_pdf};
pub use stamp::{page_numbers_pdf, watermark_pdf};

pub const MAX_FILES: usize = 64;
pub const MAX_PAGES: u32 = 5000;
pub(crate) const MAX_OUTPUTS: usize = 500;

pub(crate) fn load_pdf(bytes: &[u8]) -> Result<Document, String> {
    let doc =
        Document::load_from(Cursor::new(bytes)).map_err(|e| format!("could not parse PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("encrypted PDFs are not supported by document tools".to_string());
    }
    Ok(doc)
}

pub(crate) fn save_pdf(doc: &mut Document) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("could not write PDF: {e}"))?;
    Ok(out)
}

pub fn pdf_page_count(bytes: &[u8]) -> Result<u32, String> {
    let doc = load_pdf(bytes)?;
    Ok(doc.get_pages().len() as u32)
}

pub fn merge_pdfs(inputs: &[Vec<u8>]) -> Result<Vec<u8>, PdfError> {
    pages::merge_pdfs_impl(inputs).map_err(PdfError::Invalid)
}

/// Split into one output per (start, end) range (1-based, inclusive).
pub fn split_pdf(bytes: &[u8], ranges: &[(u32, u32)]) -> Result<Vec<Vec<u8>>, PdfError> {
    pages::split_impl(bytes, ranges).map_err(PdfError::Invalid)
}

/// Keep `order` pages (1-based, in new sequence) with per-page clockwise
/// quarter-turn rotations. Delete = order excludes pages.
pub fn reorganize_pdf(
    bytes: &[u8],
    order: &[u32],
    rotations: &[(u32, u8)],
) -> Result<Vec<u8>, PdfError> {
    pages::organize_impl(bytes, order, rotations).map_err(PdfError::Invalid)
}

/// Lossless stream compression + prune of unreachable objects.
pub fn compress_pdf(bytes: &[u8]) -> Result<Vec<u8>, PdfError> {
    pages::compress_impl(bytes).map_err(PdfError::Invalid)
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
