//! lopdf-based plain-text extraction over PDF bytes.
//!
//! Shared by the document tools (`pdf_to_text`/`pdf_to_markdown`) so
//! the per-page `extract_text` loop lives in one place. The viewer's
//! primary path is PDFium geometry extraction (`pdf.rs`); this is the
//! dependency-light fallback for batch/conversion contexts that must
//! not spin up the single PDFium worker. Feature-gated on `lopdf`.

/// Extract one text string per page, in page order (empty string for
/// pages lopdf cannot extract). Encrypted PDFs are rejected.
pub fn page_texts(bytes: &[u8]) -> Result<Vec<String>, String> {
    let doc = lopdf::Document::load_mem(bytes).map_err(|e| format!("could not parse PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("encrypted PDFs are not supported".to_string());
    }
    let mut pages = Vec::with_capacity(doc.get_pages().len());
    for page_no in doc.get_pages().keys() {
        pages.push(doc.extract_text(&[*page_no]).unwrap_or_default());
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_non_pdf_bytes() {
        assert!(super::page_texts(b"not a pdf").is_err());
    }
}
