//! Background text indexing: queued per-document extraction into storage
//! (page texts + FTS rows) on a dedicated thread.

use super::AppState;
use crate::blobs::*;
use crate::formats::*;
use crate::protocols::*;
use crate::startup::*;
use crate::vault::*;
use hippo_core::*;
use std::path::Path;
use std::sync::Arc;

/// Whether a document still needs background text indexing: a PDF with
/// a known page count, not password-protected, whose stored page texts
/// do not yet cover every page — or a corpus-format document (Word,
/// CSV, Excel, EPUB, HTML) with no stored corpus row yet.
/// Corpus formats index at import; this backfills rows that arrived
/// without one (bundles) instead of assuming.
pub(crate) fn needs_indexing(
    kind: DocumentKind,
    needs_password: bool,
    page_count: u32,
    stored_texts: usize,
) -> bool {
    if needs_password {
        return false;
    }
    match kind {
        // PDFs and presentations index per page/slide; the counts must
        // cover every page (legacy pptx-v1 page-0 rows additionally
        // fail the version check at the call sites below).
        DocumentKind::Pdf | DocumentKind::Pptx => {
            page_count > 0 && stored_texts != page_count as usize
        }
        DocumentKind::Word
        | DocumentKind::Csv
        | DocumentKind::Xlsx
        | DocumentKind::Epub
        | DocumentKind::Html => stored_texts == 0,
        _ => false,
    }
}

/// Queue documents for background indexing (deduplicated).
pub(crate) fn enqueue_index(state: &Arc<AppState>, ids: impl IntoIterator<Item = String>) {
    let mut queue = state.index_queue.lock().unwrap();
    for id in ids {
        if !queue.contains(&id) {
            queue.push_back(id);
        }
    }
}

/// Legacy pptx rows saved under the old page-0 corpus scheme
/// (`pptx-v1`) need reindexing into per-slide rows (`pptx-v2`) even
/// when their row count happens to match the slide count.
fn pptx_version_stale(
    storage: &hippo_storage::Storage,
    id: &str,
    kind: DocumentKind,
    stored_texts: usize,
) -> bool {
    kind == DocumentKind::Pptx
        && stored_texts > 0
        && storage
            .page_texts_parser_version(id)
            .ok()
            .flatten()
            .as_deref()
            != Some(hippo_storage::PPTX_PARSER_VERSION)
}

/// Queue every library document whose stored texts are incomplete.
pub(crate) fn scan_unindexed(state: &Arc<AppState>) {
    if vault_is_locked(state) {
        return;
    }
    let ids: Vec<String> = {
        let storage = state.storage.lock().unwrap();
        let Ok(docs) = storage.list_library() else {
            return;
        };
        docs.into_iter()
            .filter(|d| {
                if d.deleted_at_unix.is_some() {
                    return false;
                }
                let stored = storage.count_page_texts(&d.id).unwrap_or(0);
                needs_indexing(d.kind, d.needs_password, d.page_count, stored)
                    || pptx_version_stale(&storage, &d.id, d.kind, stored)
            })
            .map(|d| d.id)
            .collect()
    };
    if !ids.is_empty() {
        if debug_enabled() {
            eprintln!("[indexer] queueing {} unindexed document(s)", ids.len());
        }
        enqueue_index(state, ids);
    }
}

/// Extract per-page text + quality scores from a PDF file with lopdf
/// (pure Rust; the PDFium worker is busy with the open document and is
/// deliberately not disturbed by background indexing).
pub(crate) type ExtractedTexts = (Vec<(u32, String)>, Vec<(u32, f64)>);

pub(crate) fn extract_pdf_texts(
    path: &Path,
    on_progress: &dyn Fn(usize),
) -> Result<ExtractedTexts, String> {
    let doc = lopdf::Document::load(path)
        .map_err(|e| format!("could not parse PDF for indexing: {e}"))?;
    if doc.is_encrypted() {
        return Err("encrypted PDF cannot be indexed in the background".to_string());
    }
    let mut pages: Vec<(u32, String)> = Vec::new();
    let mut qualities: Vec<(u32, f64)> = Vec::new();
    for (i, object_id) in doc.get_pages().values().cloned().enumerate() {
        // lopdf's extract_text takes 1-based page numbers.
        let text = doc.extract_text(&[(i + 1) as u32]).unwrap_or_default();
        let (mut w, mut h) = (612.0f32, 792.0f32);
        let mediabox = doc
            .get_object(object_id)
            .ok()
            .and_then(|o| o.as_dict().ok())
            .and_then(|d| d.get(b"MediaBox").ok());
        if let Some(lopdf::Object::Array(vals)) = mediabox
            && vals.len() >= 4
        {
            let num = |o: &lopdf::Object| -> f32 {
                match o {
                    lopdf::Object::Real(r) => *r,
                    lopdf::Object::Integer(n) => *n as f32,
                    _ => 0.0,
                }
            };
            let x1 = num(&vals[0]);
            let y1 = num(&vals[1]);
            let x2 = num(&vals[2]);
            let y2 = num(&vals[3]);
            if x2 > x1 && y2 > y1 {
                w = x2 - x1;
                h = y2 - y1;
            }
        }
        let quality = hippo_storage::extraction_quality_of(&text, w, h);
        pages.push((i as u32, text));
        qualities.push((i as u32, quality));
        if (i + 1) % 16 == 0 {
            on_progress(i + 1);
        }
    }
    Ok((pages, qualities))
}

/// Index one document if it still needs it; tracks a `jobs` row like
/// open-time indexing so the library detail pane shows progress.
pub(crate) fn index_document_blocking(state: &Arc<AppState>, id: &str) {
    if vault_is_locked(state) {
        return;
    }
    let (page_count, blob, kind, original_name) = {
        let storage = state.storage.lock().unwrap();
        let Some(doc) = storage.get_document_by_hash(id).ok().flatten() else {
            return;
        };
        let stored_count = storage.get_page_texts(id).map(|t| t.len()).unwrap_or(0);
        if !needs_indexing(doc.kind, doc.needs_password, doc.page_count, stored_count)
            && !pptx_version_stale(&storage, id, doc.kind, stored_count)
        {
            return;
        }
        (
            doc.page_count,
            blob_path(&blobs_dir_of(state), &doc.id),
            doc.kind,
            doc.original_name.clone(),
        )
    };
    let job_id = {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let short: String = id.chars().take(8).collect();
        let candidate = format!("index-{short}-{millis}");
        let mut storage = state.storage.lock().unwrap();
        match storage.create_job(&candidate, id, "index", page_count) {
            Ok(()) => Some(candidate),
            Err(_) => None,
        }
    };
    let finish = |status: &str, error: Option<&str>| {
        if let Some(job) = &job_id {
            let _ = state.storage.lock().unwrap().finish_job(job, status, error);
        }
    };
    if kind == DocumentKind::Pptx {
        // Per-slide texts (page = slide index) so search hits jump to
        // the responsible slide, exactly like PDF pages.
        let result = read_blob_bytes(state, id)
            .and_then(|bytes| hippo_document::parse_pptx_model(&bytes));
        match result {
            Ok(model) => {
                let pages = hippo_document::model_slide_texts(&model);
                let qualities: Vec<(u32, f64)> = pages
                    .iter()
                    .map(|(page, text)| {
                        (
                            *page,
                            hippo_storage::extraction_quality_of(text, model.width, model.height),
                        )
                    })
                    .collect();
                let slide_count = pages.len() as u32;
                let saved = {
                    let mut storage = state.storage.lock().unwrap();
                    if slide_count != page_count && slide_count > 0 {
                        let _ = storage.set_document_page_count(id, slide_count);
                    }
                    storage.save_page_texts_versioned(
                        id,
                        &pages,
                        &qualities,
                        hippo_storage::PPTX_PARSER_VERSION,
                    )
                };
                match saved {
                    Ok(()) => finish("done", None),
                    Err(e) => finish("error", Some(&e.to_string())),
                }
            }
            Err(e) => finish("error", Some(&e)),
        }
        return;
    }
    if kind == DocumentKind::Pdf {
        let progress_state = state.clone();
        let progress_job = job_id.clone();
        let pdf_path = resolve_readable_blob_path(state, id).unwrap_or_else(|_| blob.clone());
        let result = extract_pdf_texts(&pdf_path, &move |done: usize| {
            if let Some(job) = &progress_job {
                let _ = progress_state
                    .storage
                    .lock()
                    .unwrap()
                    .update_job_progress(job, done as u32);
            }
        });
        match result {
            Ok((pages, qualities)) => {
                let saved = {
                    let mut storage = state.storage.lock().unwrap();
                    storage.save_page_texts(id, &pages, &qualities)
                };
                match saved {
                    Ok(()) => finish("done", None),
                    Err(e) => finish("error", Some(&e.to_string())),
                }
            }
            Err(e) => finish("error", Some(&e)),
        }
        return;
    }
    match read_blob_bytes(state, id)
        .and_then(|bytes| extract_corpus_from_bytes(&bytes, Path::new(&original_name)))
    {
        Ok((actual_kind, corpus)) => {
            let Some(version) = corpus_parser_version(actual_kind) else {
                finish("error", Some("document kind has no text corpus"));
                return;
            };
            let saved = {
                let mut storage = state.storage.lock().unwrap();
                if actual_kind != kind {
                    let _ = storage.set_document_kind(id, actual_kind);
                }
                storage.save_page_texts_versioned(id, &[(0, corpus)], &[(0, 1.0)], version)
            };
            match saved {
                Ok(()) => finish("done", None),
                Err(e) => finish("error", Some(&e.to_string())),
            }
        }
        Err(e) => finish("error", Some(&e)),
    }
}

/// Background indexer thread: startup scan, then drain the queue.
pub(crate) fn indexer_loop(state: Arc<AppState>) {
    // Let first paint win: the startup scan (and its storage-lock
    // passes over the library) begins just after the UI settles.
    std::thread::sleep(std::time::Duration::from_millis(750));
    scan_unindexed(&state);
    startup_log("indexer initial scan done");
    loop {
        let next = state.index_queue.lock().unwrap().pop_front();
        match next {
            Some(id) => index_document_blocking(&state, &id),
            None => std::thread::sleep(std::time::Duration::from_millis(400)),
        }
    }
}
