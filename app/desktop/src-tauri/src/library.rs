//! Library commands: import/open/export, listing, trash, thumbnails,
//! collections/tags, bundles, and full-text search.

use super::{AppState, OpenResult, err_string};
use crate::blobs::*;
use crate::bundle;
use crate::formats::*;
use crate::indexer::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hippo_core::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};

use crate::reader::*;

#[tauri::command]
pub async fn open_any_document(
    path: String,
    state: State<'_, Arc<AppState>>,
) -> Result<OpenFileResult, String> {
    let canonical = PathBuf::from(&path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || open_any_blocking(&state, &canonical))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Clone, Serialize)]
pub struct LibraryOpenResult {
    pub kind: DocumentKind,
    pub pdf: Option<OpenResult>,
    pub file: Option<OpenFileResult>,
}

/// Import a local file into the library: copy its bytes into the managed
/// blob store, register it under its content hash, and open the managed
/// copy. Returns the opened document (PDF engine or file viewer payload).

/// Convert-on-import is active only when the setting is on AND a
/// system LibreOffice is detected (feature-detected, never bundled).
fn convert_pptx_on_import_enabled(state: &Arc<AppState>) -> bool {
    state.convert_pptx_on_import.load(Ordering::Relaxed)
        && crate::tools::libreoffice_path().is_some()
}

/// Store a LibreOffice-converted PDF as the managed blob for a
/// presentation, registering it as a PDF document under the
/// presentation's own content hash (stable identity/dedup; the blob
/// bytes are the PDF). Stale texts are cleared so the PDF indexer
/// repopulates per-page rows.
fn store_converted_pptx_pdf(
    state: &Arc<AppState>,
    pptx_hash: &str,
    stem: &str,
    pdf: &[u8],
) -> Result<String, String> {
    write_blob_bytes(state, pptx_hash, pdf)?;
    let page_count = lopdf::Document::load_from(pdf)
        .map(|d| d.get_pages().len() as u32)
        .unwrap_or(0);
    let info = DocumentInfo {
        id: pptx_hash.to_string(),
        title: None,
        author: None,
        page_count,
        page_sizes: Vec::new(),
        needs_password: false,
        source_path: None,
        kind: DocumentKind::Pdf,
    };
    let mut storage = state.storage.lock().unwrap();
    let id = storage
        .upsert_document(
            &info,
            pptx_hash,
            &format!("{stem}.pdf"),
            Some(pdf.len() as i64),
        )
        .map_err(err_string)?;
    storage.save_page_texts(&id, &[], &[]).map_err(err_string)?;
    Ok(id)
}

#[tauri::command]
pub async fn import_document(
    path: String,
    state: State<'_, Arc<AppState>>,
) -> Result<LibraryOpenResult, String> {
    let canonical = PathBuf::from(&path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Read;
        let mut head = Vec::new();
        if let Ok(file) = std::fs::File::open(&canonical) {
            let _ = file.take(512).read_to_end(&mut head);
        }
        if matches!(sniff_kind(&head), Sniffed::Pdf) {
            let result = open_document_blocking(&state, &canonical, None, true)?;
            return Ok(LibraryOpenResult {
                kind: DocumentKind::Pdf,
                pdf: Some(result),
                file: None,
            });
        }
        // Presentations convert to PDF on import when the Library
        // setting is on and LibreOffice is detected; on any failure
        // the original file is stored natively instead.
        if matches!(sniff_kind(&head), Sniffed::Zip)
            && convert_pptx_on_import_enabled(&state)
            && let Ok(bytes) = read_bounded(&canonical, MAX_PACKAGE_BYTES, "document package")
            && is_pptx_package(&bytes)
        {
            match crate::tools::libreoffice_convert(&bytes, "pptx", "PowerPoint presentation") {
                Ok(pdf) => {
                    let hash =
                        hash_of_file(&canonical).ok_or_else(|| "cannot access file".to_string())?;
                    let stem = file_title(&canonical).unwrap_or_else(|| "document".to_string());
                    let id = store_converted_pptx_pdf(&state, &hash, &stem, &pdf)?;
                    let blob = blob_path(&blobs_dir_of(&state), &id);
                    let result = open_document_blocking(&state, &blob, None, true)?;
                    return Ok(LibraryOpenResult {
                        kind: DocumentKind::Pdf,
                        pdf: Some(result),
                        file: None,
                    });
                }
                Err(e) => {
                    eprintln!(
                        "[import] LibreOffice presentation conversion failed, storing original: {e}"
                    );
                }
            }
        }
        let hash = hash_of_file(&canonical).ok_or_else(|| "cannot access file".to_string())?;
        let blobs = blobs_dir_of(&state);
        ensure_blob_state(&state, &canonical)
            .ok_or_else(|| "could not copy the file into the library".to_string())?;
        let mut result = open_any_blocking(&state, &canonical)?;
        let original_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document")
            .to_string();
        let byte_size = Some(result.file_size as i64);
        let page_sizes = match (result.width, result.height) {
            (Some(w), Some(h)) => vec![PageSize {
                width: w as f32,
                height: h as f32,
            }],
            _ => Vec::new(),
        };
        let info = DocumentInfo {
            id: hash.clone(),
            title: result.title.clone(),
            author: None,
            page_count: 1,
            page_sizes,
            needs_password: false,
            source_path: None,
            kind: result.kind,
        };
        {
            let mut storage = state.storage.lock().unwrap();
            storage
                .upsert_document(&info, &hash, &original_name, byte_size)
                .map_err(err_string)?;
            if is_corpus_kind(result.kind)
                && let (Some(text), Some(version)) = (
                    corpus_text_for_result(&result),
                    corpus_parser_version(result.kind),
                )
            {
                storage
                    .save_page_texts_versioned(&hash, &[(0, text)], &[(0, 1.0)], version)
                    .map_err(err_string)?;
            }
        }
        if result.kind == DocumentKind::Markdown
            && let Some(text) = &result.text
            && let Err(e) = register_document_note(&state, &hash, text)
        {
            eprintln!("[notes] could not register document {hash} as a note: {e}");
        }
        // Standalone images get an OCR text row from the background
        // indexer (no-op without an OCR build/tessdata).
        if result.kind == DocumentKind::Image {
            enqueue_index(&state, [hash.clone()]);
        }
        // Point the image protocol at the owned copy and report managed.
        if result.kind == DocumentKind::Image {
            let blob = resolve_readable_blob_path(&state, &hash)
                .unwrap_or_else(|_| blob_path(&blobs, &hash));
            let mime = {
                let current = state.current_file.lock().unwrap();
                current
                    .as_ref()
                    .map(|(_, m)| m.clone())
                    .unwrap_or_else(|| "application/octet-stream".to_string())
            };
            *state.current_file.lock().unwrap() = Some((blob, mime));
        }
        result.document_id = hash.clone();
        result.in_library = true;
        result.path = hash;
        let kind = result.kind;
        Ok(LibraryOpenResult {
            kind,
            pdf: None,
            file: Some(result),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open a library document by its content-hash id (ID-only boundary: no
/// filesystem path crosses to the frontend for managed documents).
#[tauri::command]
pub async fn open_library_document(
    id: String,
    password: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<LibraryOpenResult, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let blobs = blobs_dir_of(&state);
        let row = {
            let storage = state.storage.lock().unwrap();
            storage
                .get_document_by_hash(&id)
                .map_err(err_string)?
                .ok_or_else(|| "document not found in the library".to_string())?
        };
        let blob = blob_path(&blobs, &row.id);
        if !blob.exists() {
            return Err("the library copy of this document is missing".to_string());
        }
        match row.kind {
            DocumentKind::Pdf => {
                let result = open_document_blocking(&state, &blob, password.as_deref(), true)?;
                Ok(LibraryOpenResult {
                    kind: DocumentKind::Pdf,
                    pdf: Some(result),
                    file: None,
                })
            }
            kind => {
                let file = open_any_blocking(&state, &blob)?;
                Ok(LibraryOpenResult {
                    kind,
                    pdf: None,
                    file: Some(file),
                })
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Serialize)]
pub struct ImportPreviewItem {
    pub path: String,
    pub original_name: String,
    pub kind: Option<DocumentKind>,
    pub size: Option<u64>,
    /// "new" | "exists" | "unsupported" | "error"
    pub status: String,
    pub message: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct ImportFilesReport {
    pub imported: usize,
    pub existing: usize,
    pub failed: usize,
    /// Ids of newly inserted documents, in input order (existing/failed
    /// paths excluded) — lets the import dialog assign a collection.
    pub imported_ids: Vec<String>,
}

/// Title/author/page-count for import registration, read with lopdf only
/// (no engine disturbance: importing must not replace the open document).
pub(crate) fn pdf_import_metadata(path: &Path) -> (Option<String>, Option<String>, u32, bool) {
    let Ok(doc) = lopdf::Document::load(path) else {
        return (None, None, 0, false);
    };
    let encrypted = doc.is_encrypted();
    let pages = if encrypted {
        0
    } else {
        doc.get_pages().len() as u32
    };
    let text = |key: &[u8]| -> Option<String> {
        let info_ref = doc.trailer.get(b"Info").ok()?.as_reference().ok()?;
        let dict = doc.get_dictionary(info_ref).ok()?;
        let obj = dict.get(key).ok()?;
        let bytes = obj.as_str().ok()?;
        let decoded = String::from_utf8_lossy(bytes).into_owned();
        let cleaned = decoded.trim().trim_matches('\0').trim().to_string();
        (!cleaned.is_empty() && !cleaned.contains('\u{fffd}')).then_some(cleaned)
    };
    (text(b"Title"), text(b"Author"), pages, encrypted)
}

pub(crate) fn read_head(path: &Path, limit: u64) -> Vec<u8> {
    use std::io::Read;
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(limit).read_to_end(&mut head);
    }
    head
}

/// Presentation conversion for import: consult the batch
/// pre-convert cache (keyed by content hash) when present, else
/// convert singly through LibreOffice as before.
fn pptx_convert_cached(
    hash: &str,
    bytes: &[u8],
    preconverted: Option<&std::collections::HashMap<String, Result<Vec<u8>, String>>>,
) -> Result<Vec<u8>, String> {
    if let Some(cache) = preconverted
        && let Some(result) = cache.get(hash)
    {
        return result.clone();
    }
    crate::tools::libreoffice_convert(bytes, "pptx", "PowerPoint presentation")
}

/// Pre-convert every pptx in a batch import through ONE LibreOffice
/// process (instead of a multi-second soffice startup per deck).
/// Keyed by content hash, which is exactly the id `import_to_library`
/// converts under. Empty when the setting is off or LibreOffice is
/// absent; unreadable/non-pptx picks are skipped (the import loop
/// handles them as before).
fn build_pptx_preconvert_cache(
    state: &Arc<AppState>,
    paths: &[String],
) -> std::collections::HashMap<String, Result<Vec<u8>, String>> {
    let mut cache: std::collections::HashMap<String, Result<Vec<u8>, String>> =
        std::collections::HashMap::new();
    if !convert_pptx_on_import_enabled(state) || crate::tools::libreoffice_path().is_none() {
        return cache;
    }
    let mut items: Vec<(String, Vec<u8>)> = Vec::new();
    for raw in paths {
        let Ok(canonical) = Path::new(raw).canonicalize() else {
            continue;
        };
        let Ok(bytes) = read_bounded(&canonical, MAX_PACKAGE_BYTES, "document package") else {
            continue;
        };
        if !is_pptx_package(&bytes) {
            continue;
        }
        let Some(hash) = hash_of_file(&canonical) else {
            continue;
        };
        if cache.contains_key(&hash) || items.iter().any(|(h, _)| h == &hash) {
            continue;
        }
        items.push((hash, bytes));
    }
    if items.is_empty() {
        return cache;
    }
    let refs: Vec<(&[u8], &str, &str)> = items
        .iter()
        .map(|(_, bytes)| (bytes.as_slice(), "pptx", "PowerPoint presentation"))
        .collect();
    let results = crate::tools::libreoffice_convert_many(&refs);
    for ((hash, _), result) in items.into_iter().zip(results) {
        cache.insert(hash, result);
    }
    cache
}

/// Copy a file into the library (managed blob + row) without opening it.
/// Returns (document id, inserted_new).
pub(crate) fn import_to_library(
    state: &Arc<AppState>,
    canonical: &Path,
    preconverted: Option<&std::collections::HashMap<String, Result<Vec<u8>, String>>>,
) -> Result<(String, bool), String> {
    let metadata = std::fs::metadata(canonical).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    let head = read_head(canonical, 256 * 1024);
    let sniffed = sniff_kind(&head);
    if matches!(sniffed, Sniffed::Text) && head[..head.len().min(8192)].contains(&0) {
        return Err(
            "this file contains binary data, not text — it cannot be imported as a document"
                .to_string(),
        );
    }
    let hash = hash_of_file(canonical).ok_or_else(|| "cannot access file".to_string())?;
    let existing = {
        let storage = state.storage.lock().unwrap();
        storage.get_document_by_hash(&hash).map_err(err_string)?
    };
    if let Some(existing) = existing {
        // Native presentation rows convert in place when the Library
        // setting is on and LibreOffice is available.
        if existing.kind == DocumentKind::Pptx && convert_pptx_on_import_enabled(state) {
            if let Ok(bytes) = read_blob_bytes(state, &existing.id) {
                match pptx_convert_cached(&hash, &bytes, preconverted) {
                    Ok(pdf) => {
                        let stem = Path::new(&existing.original_name)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("document");
                        let _ = store_converted_pptx_pdf(state, &existing.id, stem, &pdf);
                    }
                    Err(e) => {
                        eprintln!(
                            "[import] LibreOffice presentation conversion failed, keeping original: {e}"
                        );
                    }
                }
            }
        }
        let mut storage = state.storage.lock().unwrap();
        let _ = storage.touch_last_opened(&existing.id);
        return Ok((existing.id, false));
    }
    // Convert-on-import (Library setting + LibreOffice detected):
    // store the converted PDF under the presentation's hash.
    if matches!(sniffed, Sniffed::Zip) && convert_pptx_on_import_enabled(state) {
        let bytes = read_bounded(canonical, MAX_PACKAGE_BYTES, "document package")?;
        if is_pptx_package(&bytes) {
            match pptx_convert_cached(&hash, &bytes, preconverted) {
                Ok(pdf) => {
                    let stem = file_title(canonical).unwrap_or_else(|| "document".to_string());
                    let id = store_converted_pptx_pdf(state, &hash, &stem, &pdf)?;
                    return Ok((id, true));
                }
                Err(e) => {
                    eprintln!(
                        "[import] LibreOffice presentation conversion failed, storing original: {e}"
                    );
                }
            }
        }
    }
    ensure_blob_state(state, canonical)
        .ok_or_else(|| "could not copy the file into the library".to_string())?;
    let original_name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document")
        .to_string();
    // Corpus formats (ZIP packages, CSV, HTML) are parsed (guarded) up
    // front so their text indexes as a page-0 corpus row alongside
    // registration, and so unreadable packages fail before any row lands.
    let path_kind = kind_for_path(canonical);
    // Presentations index per slide (page = slide index) rather than
    // as one page-0 corpus row, so hits jump to the right slide.
    let mut pptx_pages: Option<(Vec<(u32, String)>, f32, f32)> = None;
    if matches!(sniffed, Sniffed::Zip) {
        let bytes = read_bounded(canonical, MAX_PACKAGE_BYTES, "document package")?;
        if is_pptx_package(&bytes) {
            let model = hippo_document::parse_pptx_model(&bytes)?;
            let pages = hippo_document::model_slide_texts(&model);
            pptx_pages = Some((pages, model.width, model.height));
        }
    }
    let corpus: Option<(DocumentKind, String)> = if pptx_pages.is_some() {
        None
    } else if matches!(sniffed, Sniffed::Zip)
        || matches!(path_kind, DocumentKind::Csv | DocumentKind::Html)
    {
        Some(extract_corpus_text(canonical, canonical)?)
    } else {
        None
    };
    let (kind, title, author, page_count, page_sizes, needs_password) = match &sniffed {
        Sniffed::Pdf => {
            let (t, a, pages, enc) = pdf_import_metadata(canonical);
            (
                DocumentKind::Pdf,
                t.or_else(|| file_title(canonical)),
                a,
                pages,
                Vec::new(),
                enc,
            )
        }
        Sniffed::Zip => {
            // Presentations record their slide count as page_count so
            // recents/library lists can show "N slides".
            let page_count = pptx_pages
                .as_ref()
                .map(|(pages, _, _)| pages.len() as u32)
                .filter(|n| *n > 0)
                .unwrap_or(1);
            (
                corpus
                    .as_ref()
                    .map(|(kind, _)| *kind)
                    .unwrap_or(DocumentKind::Word),
                file_title(canonical),
                None,
                page_count,
                Vec::new(),
                false,
            )
        }
        Sniffed::Svg => (
            DocumentKind::Image,
            file_title(canonical),
            None,
            1,
            Vec::new(),
            false,
        ),
        Sniffed::Image { format, .. } => {
            let dims = image_dimensions(format, &head);
            (
                DocumentKind::Image,
                file_title(canonical),
                None,
                1,
                dims.map(|(w, h)| PageSize {
                    width: w as f32,
                    height: h as f32,
                })
                .into_iter()
                .collect(),
                false,
            )
        }
        Sniffed::Text => {
            let k = kind_for_path(canonical);
            let kind = match k {
                DocumentKind::Markdown => DocumentKind::Markdown,
                DocumentKind::Code => DocumentKind::Code,
                DocumentKind::Csv => DocumentKind::Csv,
                DocumentKind::Html => DocumentKind::Html,
                _ => DocumentKind::Text,
            };
            (kind, file_title(canonical), None, 1, Vec::new(), false)
        }
    };
    // Markdown documents also register as linked editable notes.
    let markdown_body: Option<String> = (kind == DocumentKind::Markdown)
        .then(|| {
            let bytes = read_bounded(canonical, MAX_TEXT_BYTES, "text file").ok()?;
            decode_utf8_text(bytes).ok()
        })
        .flatten();
    let info = DocumentInfo {
        id: hash.clone(),
        title,
        author,
        page_count,
        page_sizes,
        needs_password,
        source_path: None,
        kind,
    };
    let mut storage = state.storage.lock().unwrap();
    let id = storage
        .upsert_document(&info, &hash, &original_name, Some(metadata.len() as i64))
        .map_err(err_string)?;
    if let Some((pages, w, h)) = &pptx_pages {
        let qualities: Vec<(u32, f64)> = pages
            .iter()
            .map(|(page, text)| (*page, hippo_storage::extraction_quality_of(text, *w, *h)))
            .collect();
        storage
            .save_page_texts_versioned(&id, pages, &qualities, hippo_storage::PPTX_PARSER_VERSION)
            .map_err(err_string)?;
    } else if let Some((corpus_kind, text)) = &corpus
        && let Some(version) = corpus_parser_version(*corpus_kind)
    {
        storage
            .save_page_texts_versioned(&id, &[(0, text.clone())], &[(0, 1.0)], version)
            .map_err(err_string)?;
    }
    drop(storage);
    if let Some(body) = &markdown_body
        && let Err(e) = register_document_note(state, &id, body)
    {
        eprintln!("[notes] could not register document {id} as a note: {e}");
    }
    Ok((id, true))
}

pub(crate) fn preview_one(state: &Arc<AppState>, raw_path: &str) -> ImportPreviewItem {
    let original_name = Path::new(raw_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document")
        .to_string();
    let base = |status: &str, message: Option<String>| ImportPreviewItem {
        path: raw_path.to_string(),
        original_name: original_name.clone(),
        kind: None,
        size: None,
        status: status.to_string(),
        message,
    };
    let canonical = match Path::new(raw_path).canonicalize() {
        Ok(p) => p,
        Err(e) => return base("error", Some(format!("cannot access file: {e}"))),
    };
    let Ok(metadata) = std::fs::metadata(&canonical) else {
        return base("error", Some("cannot access file".to_string()));
    };
    if !metadata.is_file() {
        return base("error", Some("not a file".to_string()));
    }
    let head = read_head(&canonical, 256 * 1024);
    let kind = match sniff_kind(&head) {
        Sniffed::Zip => {
            // Validate the package by content (guarded parse); unsupported
            // ZIP containers are reported, never imported blind.
            match read_bounded(&canonical, MAX_PACKAGE_BYTES, "document package")
                .and_then(|b| parse_zip_package(&b, &canonical))
            {
                Ok(parsed) => parsed.kind,
                Err(e) => {
                    return ImportPreviewItem {
                        kind: None,
                        size: Some(metadata.len()),
                        status: "unsupported".to_string(),
                        message: Some(e),
                        ..base("unsupported", None)
                    };
                }
            }
        }
        Sniffed::Pdf => DocumentKind::Pdf,
        Sniffed::Svg => DocumentKind::Image,
        Sniffed::Image { .. } => DocumentKind::Image,
        Sniffed::Text => {
            if head[..head.len().min(8192)].contains(&0) {
                return ImportPreviewItem {
                    kind: None,
                    size: Some(metadata.len()),
                    status: "unsupported".to_string(),
                    message: Some("binary data, not a document".to_string()),
                    ..base("unsupported", None)
                };
            }
            match kind_for_path(&canonical) {
                DocumentKind::Markdown => DocumentKind::Markdown,
                DocumentKind::Code => DocumentKind::Code,
                DocumentKind::Csv => DocumentKind::Csv,
                DocumentKind::Html => DocumentKind::Html,
                _ => DocumentKind::Text,
            }
        }
    };
    let Some(hash) = hash_of_file(&canonical) else {
        return base("error", Some("cannot access file".to_string()));
    };
    let exists = {
        let storage = state.storage.lock().unwrap();
        storage
            .get_document_by_hash(&hash)
            .map(|doc| doc.is_some())
            .unwrap_or(false)
    };
    ImportPreviewItem {
        path: canonical.to_string_lossy().into_owned(),
        original_name,
        kind: Some(kind),
        size: Some(metadata.len()),
        status: if exists { "exists" } else { "new" }.to_string(),
        message: None,
    }
}

#[tauri::command]
pub async fn preview_import(
    paths: Vec<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<ImportPreviewItem>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(paths.iter().map(|p| preview_one(&state, p)).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_files(
    paths: Vec<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<ImportFilesReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = ImportFilesReport {
            imported: 0,
            existing: 0,
            failed: 0,
            imported_ids: Vec::new(),
        };
        // One LibreOffice process for the whole batch (no-op when
        // convert-on-import is off or LibreOffice is absent).
        let preconverted = build_pptx_preconvert_cache(&state, &paths);
        for raw in &paths {
            let canonical = match Path::new(raw).canonicalize() {
                Ok(p) => p,
                Err(_) => {
                    report.failed += 1;
                    continue;
                }
            };
            match import_to_library(&state, &canonical, Some(&preconverted)) {
                Ok((id, true)) => {
                    report.imported += 1;
                    report.imported_ids.push(id);
                }
                Ok((_, false)) => report.existing += 1,
                Err(_) => report.failed += 1,
            }
        }
        enqueue_index(&state, report.imported_ids.iter().cloned());
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Extensions the import folder scan collects (mirrors the picker filters
/// in `lib/api.ts`: everything the open/import paths can actually read).
pub(crate) const IMPORT_SCAN_EXTENSIONS: &[&str] = &[
    "pdf", "md", "markdown", "mkd", "txt", "text", "log", "csv", "rs", "js", "mjs", "cjs", "ts",
    "tsx", "jsx", "py", "rb", "java", "c", "h", "cpp", "cc", "cxx", "hpp", "cs", "go", "php", "sh",
    "bash", "zsh", "pl", "lua", "r", "sql", "swift", "kt", "scala", "hs", "css", "scss", "less",
    "html", "htm", "xml", "json", "yaml", "yml", "toml", "ini", "png", "jpg", "jpeg", "gif",
    "webp", "bmp", "svg", "docx", "xlsx", "epub", "tsv",
];
pub(crate) const MAX_IMPORT_FOLDER_FILES: usize = 512;
pub(crate) const MAX_IMPORT_FOLDER_ENTRIES: usize = 10_000;

/// Recursively collect supported documents under a user-picked folder for
/// the import dialog. Only regular files whose canonical path stays inside
/// the canonical root are returned (symlinked dirs/files are skipped, as
/// are unsupported extensions), sorted by path. Returns canonical paths —
/// the dialog then previews/confirms them like any picked files.
pub(crate) fn collect_import_folder(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let root = folder
        .canonicalize()
        .map_err(|e| format!("could not open the selected folder: {e}"))?;
    if !root.is_dir() {
        return Err("select a folder to import".to_string());
    }
    let mut pending = vec![root.clone()];
    let mut files: Vec<PathBuf> = Vec::new();
    let mut visited = 0usize;
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)
            .map_err(|e| format!("could not scan the selected folder: {e}"))?;
        for entry in entries {
            visited += 1;
            if visited > MAX_IMPORT_FOLDER_ENTRIES {
                return Err("the selected folder has too many entries to import safely".to_string());
            }
            let entry = entry.map_err(|e| format!("could not scan the selected folder: {e}"))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("could not inspect a selected file: {e}"))?;
            if kind.is_dir() {
                pending.push(entry.path());
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = entry.path();
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !IMPORT_SCAN_EXTENSIONS.contains(&extension.as_str()) {
                continue;
            }
            let canonical = path
                .canonicalize()
                .map_err(|e| format!("could not inspect a selected file: {e}"))?;
            if !canonical.starts_with(&root) || !canonical.is_file() {
                continue;
            }
            files.push(canonical);
            if files.len() > MAX_IMPORT_FOLDER_FILES {
                return Err(format!(
                    "import a folder with at most {MAX_IMPORT_FOLDER_FILES} supported documents"
                ));
            }
        }
    }
    files.sort();
    Ok(files)
}

#[tauri::command]
pub async fn scan_import_folder(dir: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let paths = collect_import_folder(Path::new(&dir))?;
        Ok(paths
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Copy one managed document's bytes to a user-chosen destination.
#[tauri::command]
pub async fn export_document(
    id: String,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let exists = {
            let storage = state.storage.lock().unwrap();
            storage
                .get_document_by_hash(&id)
                .map(|d| d.is_some())
                .unwrap_or(false)
        };
        if !exists {
            return Err("document not found in the library".to_string());
        }
        let blob = blob_path(&blobs_dir_of(&state), &id);
        if !blob.exists() {
            return Err("the library copy of this document is missing".to_string());
        }
        let dest = PathBuf::from(&dest);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = read_blob_bytes(&state, &id)?;
        std::fs::write(&dest, bytes).map_err(|e| format!("cannot write file: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn rename_document(
    id: String,
    title: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .rename_document(&id, &title)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_jobs(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<hippo_core::IndexJob>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_jobs_for_document(&document_id, 5)
        .map_err(err_string)
}

pub const MAX_AVATAR_BYTES: u64 = 512 * 1024;

/// Load a picker-approved picture file as a bounded data URL for the
/// local profile. PNG/JJPEG/WebP only (by magic bytes), ≤512 KiB.
#[tauri::command]
pub fn load_avatar(path: String) -> Result<String, String> {
    let canonical = Path::new(&path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    let metadata = std::fs::metadata(&canonical).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    if metadata.len() > MAX_AVATAR_BYTES {
        return Err(format!(
            "picture is too large ({} bytes, max {MAX_AVATAR_BYTES})",
            metadata.len()
        ));
    }
    let head = read_head(&canonical, 512);
    let mime = match sniff_kind(&head) {
        Sniffed::Image {
            mime,
            format: "PNG" | "JPEG" | "WEBP",
        } => mime,
        _ => return Err("choose a PNG, JPEG or WebP picture".to_string()),
    };
    let bytes = std::fs::read(&canonical).map_err(|e| format!("cannot read file: {e}"))?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(&bytes)))
}

/// Storage-health report for the active workspace: integrity
/// verification (re-hash every blob against its content hash),
/// missing/corrupt counts with sample ids, orphaned blob files, and
/// on-disk usage (database / blobs / render cache).
#[derive(Serialize)]
pub struct StorageHealth {
    pub documents: usize,
    pub referenced_bytes: u64,
    pub checked: usize,
    pub ok: usize,
    pub missing_count: usize,
    pub corrupt_count: usize,
    pub missing: Vec<String>,
    pub corrupt: Vec<String>,
    pub orphan_blobs: usize,
    pub orphan_bytes: u64,
    pub blobs_bytes: u64,
    pub cache_bytes: u64,
    pub db_bytes: u64,
}

#[tauri::command]
pub async fn verify_library_storage(
    state: State<'_, Arc<AppState>>,
) -> Result<StorageHealth, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if crate::vault::vault_is_locked(&state) {
            return Err("unlock the vault first to verify its storage".to_string());
        }
        let docs = {
            let storage = state.storage.lock().unwrap();
            storage.list_library().map_err(err_string)?
        };
        let blobs_dir = blobs_dir_of(&state);
        let known: std::collections::HashSet<String> = docs.iter().map(|d| d.id.clone()).collect();
        let referenced_bytes: u64 = docs
            .iter()
            .map(|d| d.file_size.unwrap_or(0).max(0) as u64)
            .sum();
        let mut health = StorageHealth {
            documents: docs.len(),
            referenced_bytes,
            checked: 0,
            ok: 0,
            missing_count: 0,
            corrupt_count: 0,
            missing: Vec::new(),
            corrupt: Vec::new(),
            orphan_blobs: 0,
            orphan_bytes: 0,
            blobs_bytes: 0,
            cache_bytes: 0,
            db_bytes: 0,
        };
        for doc in &docs {
            health.checked += 1;
            let path = blob_path(&blobs_dir, &doc.id);
            if !path.exists() {
                health.missing_count += 1;
                if health.missing.len() < 20 {
                    health.missing.push(doc.id.clone());
                }
                continue;
            }
            let expected = {
                let storage = state.storage.lock().unwrap();
                storage.document_content_hash(&doc.id).ok().flatten()
            };
            match read_blob_bytes(&state, &doc.id) {
                Ok(bytes) if expected.as_deref() == Some(sha256_hex(&bytes).as_str()) => {
                    health.ok += 1
                }
                _ => {
                    health.corrupt_count += 1;
                    if health.corrupt.len() < 20 {
                        health.corrupt.push(doc.id.clone());
                    }
                }
            }
        }
        let (orphans, orphan_bytes) = scan_orphan_blobs(&blobs_dir, &known);
        health.orphan_blobs = orphans;
        health.orphan_bytes = orphan_bytes;
        health.blobs_bytes = dir_bytes(&blobs_dir);
        health.cache_bytes = dir_bytes(&state.cache_pages_dir);
        if let Some(root) = blobs_dir.parent() {
            for name in ["hippocodex.db", "hippocodex.db-wal", "hippocodex.db-shm"] {
                if let Ok(meta) = std::fs::metadata(root.join(name)) {
                    health.db_bytes = health.db_bytes.saturating_add(meta.len());
                }
            }
        }
        Ok(health)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Per-workspace disk usage, measured from the filesystem (accurate
/// for locked vaults too — encrypted bytes still occupy disk).
#[derive(Clone, Serialize)]
pub struct WorkspaceStorageUsage {
    pub id: String,
    pub active: bool,
    pub locked_vault: bool,
    /// Whole workspace directory, recursive.
    pub total_bytes: u64,
    /// hippocodex.db (+ -wal/-shm sidecars), which also holds the
    /// disposable FTS search index tables.
    pub database_bytes: u64,
    /// Managed document copies (content-addressed blob store).
    pub blobs_bytes: u64,
    pub attachments_bytes: u64,
    /// Library documents — known only for the active, unlocked
    /// workspace (other workspaces' DBs are not opened just to
    /// count rows; locked vaults cannot be opened at all).
    pub documents: Option<usize>,
}

/// Whole-app storage on this device (Settings → App \u2192 Storage).
#[derive(Clone, Serialize)]
pub struct StorageUsage {
    /// data_dir (all workspaces + app files) + page cache.
    pub total_bytes: u64,
    pub data_bytes: u64,
    /// Regenerable rendered-page cache (app cache dir).
    pub cache_bytes: u64,
    /// data_dir bytes outside any workspace directory.
    pub other_bytes: u64,
    pub active_workspace_id: String,
    pub data_dir: String,
    pub workspaces: Vec<WorkspaceStorageUsage>,
}

fn workspace_storage_at(
    ws_root: &Path,
    id: &str,
    active: bool,
    locked_vault: bool,
    documents: Option<usize>,
) -> WorkspaceStorageUsage {
    let database_bytes = ["hippocodex.db", "hippocodex.db-wal", "hippocodex.db-shm"]
        .iter()
        .map(|name| {
            std::fs::metadata(ws_root.join(name))
                .map(|m| m.len())
                .unwrap_or(0)
        })
        .fold(0u64, u64::saturating_add);
    WorkspaceStorageUsage {
        id: id.to_string(),
        active,
        locked_vault,
        total_bytes: dir_bytes(ws_root),
        database_bytes,
        blobs_bytes: dir_bytes(&ws_root.join("blobs")),
        attachments_bytes: dir_bytes(&ws_root.join("attachments")),
        documents,
    }
}

/// Accurate per-workspace + total disk usage for Settings → App.
#[tauri::command]
pub async fn get_storage_usage(state: State<'_, Arc<AppState>>) -> Result<StorageUsage, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let active_id = state.workspace_id.lock().unwrap().clone();
        let data_dir = state.data_dir.clone();
        let root = data_dir.join("workspaces");
        let mut ids: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_dir && crate::workspaces::valid_workspace_id(&name) {
                    ids.push(name);
                }
            }
        }
        ids.sort();
        if !ids.iter().any(|id| id == &active_id) {
            ids.push(active_id.clone());
        }
        let active_unlocked = !crate::vault::vault_is_locked(&state);
        let active_documents = if active_unlocked {
            state
                .storage
                .lock()
                .unwrap()
                .list_library()
                .map(|docs| docs.len())
                .ok()
        } else {
            None
        };
        let mut workspaces: Vec<WorkspaceStorageUsage> = ids
            .iter()
            .map(|id| {
                let ws_root = root.join(id);
                let active = id == &active_id;
                workspace_storage_at(
                    &ws_root,
                    id,
                    active,
                    crate::vault::vault_json_path(&data_dir, id).exists(),
                    if active { active_documents } else { None },
                )
            })
            .collect();
        workspaces.sort_by(|a, b| {
            b.active
                .cmp(&a.active)
                .then_with(|| b.total_bytes.cmp(&a.total_bytes))
        });
        let data_bytes = dir_bytes(&data_dir);
        let cache_bytes = dir_bytes(&state.cache_pages_dir);
        let workspaces_bytes = workspaces
            .iter()
            .fold(0u64, |acc, w| acc.saturating_add(w.total_bytes));
        Ok(StorageUsage {
            total_bytes: data_bytes.saturating_add(cache_bytes),
            data_bytes,
            cache_bytes,
            other_bytes: data_bytes.saturating_sub(workspaces_bytes),
            active_workspace_id: active_id.clone(),
            data_dir: data_dir.to_string_lossy().into_owned(),
            workspaces,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Rebuild the disposable FTS5 search index from canonical rows
/// (documents/page_texts + notes). Returns rows written.
#[tauri::command]
pub async fn rebuild_search_index(state: State<'_, Arc<AppState>>) -> Result<u64, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut storage = state.storage.lock().unwrap();
        storage.rebuild_search_index(None).map_err(err_string)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn delete_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    // Capture the linked note's body first: the storage delete cascades
    // to it, and its attachments still need reclaiming afterwards.
    let linked_body = {
        let storage = state.storage.lock().unwrap();
        storage
            .get_note_by_document(&id)
            .ok()
            .flatten()
            .map(|n| n.body)
            .or_else(|| {
                id.strip_prefix("note:")
                    .and_then(|nid| storage.get_note(nid).ok().flatten())
                    .map(|n| n.body)
            })
    };
    {
        state
            .storage
            .lock()
            .unwrap()
            .delete_document(&id)
            .map_err(err_string)?;
    }
    remove_blob_files(&blobs_dir_of(&state), &blob_keys_with_thumbs(&[id.clone()]));
    // Only reclaim attachments when the note actually went with the
    // document (Markdown twins); companion notes of other kinds live on.
    if let Some(body) = linked_body {
        let note_gone = {
            let storage = state.storage.lock().unwrap();
            storage.get_note_by_document(&id).ok().flatten().is_none()
        };
        if note_gone {
            crate::notes::gc_note_attachments(&state, &body);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn list_library(state: State<'_, Arc<AppState>>) -> Result<Vec<LibraryDocument>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_library()
        .map_err(err_string)
}

/// Blob key under which a document's cached thumbnail lives
/// (`thumb-<document id>`; the blob store encrypts it inside vaults
/// exactly like document bytes, since a thumbnail previews content).
pub(crate) fn thumb_blob_key(document_id: &str) -> String {
    format!("thumb-{document_id}")
}

/// Blob ids to remove alongside documents: the documents plus their
/// cached thumbnails.
pub(crate) fn blob_keys_with_thumbs(ids: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = ids.to_vec();
    keys.extend(ids.iter().map(|id| thumb_blob_key(id)));
    keys
}

/// Bound on source bytes read for thumbnail generation (larger PDFs
/// simply keep the type-badge icon).
pub(crate) const MAX_THUMB_SOURCE_BYTES: u64 = 512 * 1024 * 1024;

/// Thumbnail data URL for a library document: first page for PDFs,
/// downscaled first frame for images. Generated lazily on first
/// request and cached as a vault-aware blob; other kinds return None
/// (the frontend falls back to the file-type badge). Generation
/// failures (corrupt, password-protected, unsupported format) also
/// return None rather than surfacing an error — a missing thumbnail
/// is cosmetic, never a user-facing failure.
#[tauri::command]
pub async fn document_thumbnail(
    document_id: String,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    use base64::Engine as _;
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let thumb_key = thumb_blob_key(&document_id);
        if let Ok(bytes) = read_blob_bytes(&state, &thumb_key) {
            let mime = if bytes.starts_with(b"\x89PNG") {
                "image/png"
            } else {
                "image/jpeg"
            };
            return Some(format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ));
        }
        let kind = {
            let storage = state.storage.lock().unwrap();
            match storage.get_document_by_hash(&document_id) {
                Ok(Some(doc)) => doc.kind,
                _ => return None,
            }
        };
        let generated: Option<(Vec<u8>, &'static str)> = match kind {
            DocumentKind::Pdf => {
                let lib = resolve_pdfium_path_in(app.path().resource_dir().ok().as_deref());
                read_blob_bytes_capped(&state, &document_id, MAX_THUMB_SOURCE_BYTES)
                    .ok()
                    .and_then(|raw| {
                        hippo_document::pdf::first_page_thumbnail_png(&raw, 320, lib)
                            .map(|png| (png, "image/png"))
                            .map_err(|e| {
                                eprintln!("[thumbnail] pdf {document_id}: {e}");
                                e
                            })
                            .ok()
                    })
            }
            DocumentKind::Image => read_blob_bytes_capped(&state, &document_id, MAX_IMAGE_BYTES)
                .ok()
                .and_then(|raw| {
                    hippo_document::thumbnail::image_thumbnail(&raw, 320)
                        .map(|jpg| (jpg, "image/jpeg"))
                        .map_err(|e| {
                            eprintln!("[thumbnail] image {document_id}: {e}");
                            e
                        })
                        .ok()
                }),
            _ => None,
        };
        let (bytes, mime) = generated?;
        // Best-effort cache write; the data URL is returned either way.
        let _ = write_blob_bytes(&state, &thumb_key, &bytes);
        Some(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ))
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
pub fn trash_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .trash_document(&id)
        .map_err(err_string)
}

#[tauri::command]
pub fn restore_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .restore_document(&id)
        .map_err(err_string)
}

#[tauri::command]
pub fn empty_trash(state: State<'_, Arc<AppState>>) -> Result<u64, String> {
    let ids = {
        state
            .storage
            .lock()
            .unwrap()
            .empty_trash_ids()
            .map_err(err_string)?
    };
    let mut count = ids.len() as u64;
    remove_blob_files(&blobs_dir_of(&state), &blob_keys_with_thumbs(&ids));
    // Trashed notes purge permanently too (attachments GC'd like a
    // permanent note delete).
    let trashed_notes = {
        let storage = state.storage.lock().unwrap();
        storage.list_trashed_notes().map_err(err_string)?
    };
    for note in &trashed_notes {
        let body = {
            let storage = state.storage.lock().unwrap();
            storage
                .get_note(&note.id)
                .map_err(err_string)?
                .map(|n| n.body)
        };
        {
            let mut storage = state.storage.lock().unwrap();
            storage.delete_note(&note.id).map_err(err_string)?;
        }
        if let Some(body) = body {
            crate::notes::gc_note_attachments(&state, &body);
        }
        count += 1;
    }
    Ok(count)
}

#[tauri::command]
pub fn rename_collection(
    id: String,
    name: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .rename_collection(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
pub fn rename_tag(id: String, name: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .rename_tag(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
pub fn search_library(
    query: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<LibrarySearchHit>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .search_library(&query)
        .map_err(err_string)
}

/// Facet counts (kinds/collections/tags) over the documents and notes
/// matching `query`, mirroring `search_library`'s result set.
#[tauri::command]
pub fn search_facets(
    query: String,
    state: State<'_, Arc<AppState>>,
) -> Result<hippo_core::SearchFacets, String> {
    state
        .storage
        .lock()
        .unwrap()
        .search_facets(&query)
        .map_err(err_string)
}

#[tauri::command]
pub async fn export_bundle(
    dest: String,
    passphrase: Option<String>,
    collection: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<bundle::ExportReport, String> {
    let state: Arc<AppState> = (*state).clone();
    let dest = PathBuf::from(dest);
    tauri::async_runtime::spawn_blocking(move || {
        bundle::export_bundle(&state, &dest, passphrase.as_deref(), collection.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After a bundle import, batch-convert any still-native
/// presentation rows through one LibreOffice process when the
/// convert-on-import setting is on (converted rows store as PDFs
/// and drop out of the native-pptx set, so this is idempotent).
/// Runs before the indexer scan so converted PDFs index as PDFs.
/// Failures keep the native original, mirroring file import.
fn convert_imported_presentations(state: &Arc<AppState>) {
    if !convert_pptx_on_import_enabled(state) || crate::tools::libreoffice_path().is_none() {
        return;
    }
    let docs = {
        let storage = state.storage.lock().unwrap();
        match storage.list_library() {
            Ok(docs) => docs,
            Err(_) => return,
        }
    };
    let mut targets: Vec<(String, String, Vec<u8>)> = Vec::new();
    for doc in docs {
        if doc.kind != DocumentKind::Pptx || doc.deleted_at_unix.is_some() {
            continue;
        }
        let Ok(bytes) = read_blob_bytes(state, &doc.id) else {
            continue;
        };
        if !is_pptx_package(&bytes) {
            continue;
        }
        let stem = Path::new(&doc.original_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document")
            .to_string();
        targets.push((doc.id, stem, bytes));
    }
    if targets.is_empty() {
        return;
    }
    let refs: Vec<(&[u8], &str, &str)> = targets
        .iter()
        .map(|(_, _, bytes)| (bytes.as_slice(), "pptx", "PowerPoint presentation"))
        .collect();
    let results = crate::tools::libreoffice_convert_many(&refs);
    for ((id, stem, _), result) in targets.into_iter().zip(results) {
        match result {
            Ok(pdf) => {
                let _ = store_converted_pptx_pdf(state, &id, &stem, &pdf);
            }
            Err(e) => {
                eprintln!(
                    "[import] LibreOffice presentation conversion failed, keeping original: {e}"
                );
            }
        }
    }
}

#[tauri::command]
pub async fn import_bundle(
    path: String,
    passphrase: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<bundle::ImportReport, String> {
    let state: Arc<AppState> = (*state).clone();
    let path = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        let report = bundle::import_bundle(&state, &path, passphrase.as_deref())?;
        convert_imported_presentations(&state);
        scan_unindexed(&state);
        backfill_document_notes(&state);
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn create_collection(
    id: String,
    name: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .create_collection(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_collections(state: State<'_, Arc<AppState>>) -> Result<Vec<(String, String)>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_collections()
        .map_err(err_string)
}

#[tauri::command]
pub fn delete_collection(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_collection(&id)
        .map_err(err_string)
}

#[tauri::command]
pub fn add_document_to_collection(
    document_id: String,
    collection_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .add_document_to_collection(&document_id, &collection_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn remove_document_from_collection(
    document_id: String,
    collection_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .remove_document_from_collection(&document_id, &collection_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_document_collections(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<String>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_document_collections(&document_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn create_tag(id: String, name: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .create_tag(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_tags(state: State<'_, Arc<AppState>>) -> Result<Vec<(String, String)>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_tags()
        .map_err(err_string)
}

#[tauri::command]
pub fn delete_tag(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_tag(&id)
        .map_err(err_string)
}

#[tauri::command]
pub fn add_tag_to_document(
    document_id: String,
    tag_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .add_tag_to_document(&document_id, &tag_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn remove_tag_from_document(
    document_id: String,
    tag_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .remove_tag_from_document(&document_id, &tag_id)
        .map_err(err_string)
}

/// Persisted indexed text for one page of a library document
/// (command-palette preview; unlike the reader worker's line
/// extraction this works for documents that are not open).
#[tauri::command]
pub fn get_document_page_text(
    document_id: String,
    page: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .get_page_text(&document_id, page)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_document_tags(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<String>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_document_tags(&document_id)
        .map_err(err_string)
}

/// Materialize blob files for note entries (`note:<uuid>` documents)
/// that have none yet (e.g. rows backfilled by the v14 migration, or
/// a missed write-through). No-op while a vault is locked.
pub(crate) fn backfill_note_entry_blobs(state: &Arc<AppState>) {
    if crate::vault::vault_is_locked(state) {
        return;
    }
    let blobs_dir = blobs_dir_of(state);
    let missing: Vec<(String, String)> = {
        let storage = state.storage.lock().unwrap();
        let Ok(docs) = storage.list_library() else {
            return;
        };
        let mut out = Vec::new();
        for doc in &docs {
            if !doc.id.starts_with("note:") || blob_path(&blobs_dir, &doc.id).exists() {
                continue;
            }
            let nid = doc.id.strip_prefix("note:").unwrap_or(&doc.id);
            if let Ok(Some(note)) = storage.get_note(nid) {
                out.push((doc.id.clone(), note.body));
            }
        }
        out
    };
    for (id, body) in missing {
        let path = blob_path(&blobs_dir, &id);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&path, body.as_bytes()) {
            eprintln!("[notes] entry blob backfill failed for {id}: {e}");
        }
    }
}

/// Resync note-entry hashes/sizes/blobs against current note bodies
/// (heals rows written before write-through existed). Returns via
/// the same best-effort posture as the blob materialization above.
pub(crate) fn resync_note_entry_hashes(state: &Arc<AppState>) {
    if crate::vault::vault_is_locked(state) {
        return;
    }
    let blobs_dir = blobs_dir_of(state);
    let entries: Vec<(String, String, String)> = {
        let storage = state.storage.lock().unwrap();
        let Ok(docs) = storage.list_library() else {
            return;
        };
        let mut out = Vec::new();
        for doc in &docs {
            if !doc.id.starts_with("note:") {
                continue;
            }
            let nid = doc.id.strip_prefix("note:").unwrap_or(&doc.id);
            if let Ok(Some(note)) = storage.get_note(nid) {
                let hash = sha256_hex(note.body.as_bytes());
                let current = storage.document_content_hash(&doc.id).ok().flatten();
                if current.as_deref() != Some(hash.as_str()) {
                    out.push((doc.id.clone(), hash, note.body));
                }
            }
        }
        out
    };
    if entries.is_empty() {
        return;
    }
    let storage = state.storage.lock().unwrap();
    for (id, hash, body) in &entries {
        let path = blob_path(&blobs_dir, id);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&path, body.as_bytes()) {
            eprintln!("[notes] entry blob resync failed for {id}: {e}");
            continue;
        }
        let _ = storage.set_document_content_hash(id, hash, body.len() as i64);
    }
}

#[cfg(test)]
mod storage_usage_tests {
    use super::*;

    #[test]
    fn workspace_storage_sums_categories_and_total() {
        let unique = format!(
            "hippo-storage-usage-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let root = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("blobs/ab")).unwrap();
        std::fs::create_dir_all(root.join("attachments")).unwrap();
        std::fs::write(root.join("hippocodex.db"), vec![0u8; 100]).unwrap();
        std::fs::write(root.join("hippocodex.db-wal"), vec![0u8; 10]).unwrap();
        std::fs::write(root.join("blobs/ab/blob.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join("attachments/a.png"), vec![0u8; 50]).unwrap();
        std::fs::write(root.join("vault.json"), vec![0u8; 7]).unwrap();

        let usage = workspace_storage_at(&root, "default", true, true, Some(3));
        assert_eq!(usage.database_bytes, 110);
        assert_eq!(usage.blobs_bytes, 1000);
        assert_eq!(usage.attachments_bytes, 50);
        assert_eq!(usage.total_bytes, 1167);
        assert_eq!(usage.documents, Some(3));
        assert!(usage.active && usage.locked_vault);

        let _ = std::fs::remove_dir_all(&root);
    }
}
