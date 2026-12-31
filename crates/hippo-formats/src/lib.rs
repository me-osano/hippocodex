//! Guarded ZIP/XML text extraction for EPUB/DOCX/XLSX (Hippocodex v1
//! `zipguard` lineage): entry-name validation and per-part size caps
//! before anything is decompressed for parsing. Extraction is text-only
//! (search indexing + plain-text viewing); no rendering of office layouts.

mod archive;
mod docx;
mod epub;
mod xlsx;
mod xml;

use archive::ZResult;
use docx::extract_docx;
use epub::extract_epub;
use xlsx::extract_xlsx;

pub fn extract_text(bytes: &[u8], filename: &str) -> ZResult<Vec<(u32, String)>> {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "epub" => extract_epub(bytes),
        "docx" => extract_docx(bytes),
        "xlsx" => extract_xlsx(bytes),
        "md" | "markdown" => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let doc = hippo_md::parse_markdown(&text);
            Ok(vec![(0, hippo_md::document_plain_text(&doc))])
        }
        "txt" | "text" => Ok(vec![(0, String::from_utf8_lossy(bytes).into_owned())]),
        _ => Err(format!("unsupported format: .{ext}")),
    }
}

/// Best-effort extraction for search indexing: any failure yields no pages.
pub fn extract_for_index(bytes: &[u8], filename: &str) -> Vec<(u32, String)> {
    extract_text(bytes, filename).unwrap_or_default()
}

/// Whether `filename` is a format this crate can extract text from.
pub fn is_supported(filename: &str) -> bool {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "epub" | "docx" | "xlsx" | "md" | "markdown" | "txt" | "text"
    )
}
