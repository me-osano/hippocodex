//! Shared shell helpers: icon elements, filename classification, and
//! store import of single files.

use super::*;

pub(super) fn icon_el(name: &str, size: f32) -> AnyElement {
    svg()
        .path(crate::icons::icon(name))
        .w(px(size))
        .h(px(size))
        .text_color(theme().text)
        .into_any()
}

pub(super) fn doc_icon_img(path: gpui::SharedString, size: f32) -> AnyElement {
    img(ImageSource::Resource(Resource::Embedded(path)))
        .size(px(size))
        .into_any()
}

pub fn workspace_dir() -> PathBuf {
    hippo_store::data_root()
}

pub(super) fn ext_of(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

/// Primary display label for a library document: its (possibly renamed)
/// title when set, else the original filename. Mirrors v1's
/// `libraryDisplayName` precedence.
pub(super) fn doc_primary_name(doc: &DocumentRecord) -> String {
    doc.title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| doc.display_name.clone())
}

/// Human-readable byte size ("400 B", "1.5 KiB", "3.2 MiB").
pub(super) fn format_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    const UNITS: [&str; 3] = ["KiB", "MiB", "GiB"];
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub(super) fn mime_for(name: &str) -> &'static str {
    match ext_of(name).as_str() {
        "pdf" => "application/pdf",
        "epub" => "application/epub+zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "md" | "markdown" => "text/markdown",
        "txt" | "text" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub(super) fn is_pdf_name(name: &str) -> bool {
    ext_of(name) == "pdf"
}

/// Build an ephemeral notes document for non-PDF formats (session-only
/// view; the blob stays immutable and edits are not persisted as a note).
pub(super) fn ephemeral_document(bytes: &[u8], filename: &str) -> Option<hippo_notes::Document> {
    match ext_of(filename).as_str() {
        "md" | "markdown" => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            Some(hippo_notes::markdown::import_markdown(
                &hippo_md::parse_markdown(&text),
            ))
        }
        "epub" | "docx" | "xlsx" | "txt" | "text" => {
            let pages = hippo_formats::extract_text(bytes, filename).ok()?;
            let mut doc = hippo_notes::Document::empty();
            doc.root.content.clear();
            for (_page, text) in &pages {
                for para in text.split("\n\n") {
                    let para = para.trim();
                    if para.is_empty() {
                        continue;
                    }
                    let mut node = hippo_notes::Node::paragraph(para);
                    let id = doc.alloc_id();
                    node = node.with_id(&id);
                    doc.root.content.push(node);
                }
            }
            if doc.root.content.is_empty() {
                doc.root.content.push(hippo_notes::Node::paragraph(""));
            }
            doc.normalize_ids().ok()?;
            Some(doc)
        }
        _ => None,
    }
}

pub(super) fn import_one(
    store: &Arc<Mutex<Store>>,
    path: &PathBuf,
    display_name: String,
) -> Result<DocumentRecord, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (page_count, page_texts) = if is_pdf_name(&display_name) {
        let doc = hippo_pdf::PdfDocument::open_with_password(
            Arc::new(bytes.clone()),
            &std::env::var("HIPPO_PDF_PASSWORD").unwrap_or_default(),
        )
        .map_err(|error| format!("Could not extract PDF text: {error}"))?;
        let texts = (0..doc.page_count() as u32)
            .map(|page| {
                doc.page_text(page)
                    .map(|text| (page, text.text))
                    .ok_or_else(|| format!("Could not extract text from PDF page {}", page + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        (Some(doc.page_count() as u32), texts)
    } else if hippo_formats::is_supported(&display_name) {
        let pages = hippo_formats::extract_for_index(&bytes, &display_name)
            .map_err(|error| format!("Could not extract document text: {error}"))?;
        let count = (!pages.is_empty()).then_some(pages.len() as u32);
        (count, pages)
    } else {
        (None, Vec::new())
    };
    let mime = mime_for(&display_name).to_string();
    let mut guard = store.lock().map_err(|_| "store locked".to_string())?;
    // Dedupe by content: re-dropping/re-opening the same file reuses its
    // existing library document instead of creating a duplicate row.
    let (hash, _size) = guard.blobs().put(&bytes).map_err(|e| e.to_string())?;
    if let Ok(Some(existing)) = guard.document_by_hash(hash) {
        return Ok(existing);
    }
    guard
        .import_bytes(
            &bytes,
            hippo_store::ImportMeta {
                display_name,
                title: None,
                mime: Some(mime),
                page_count,
                page_texts,
            },
        )
        .map_err(|e| e.to_string())
}
