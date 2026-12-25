//! Reader commands: engine status/open/close, page URLs, text lines,
//! OCR, in-document search, reading position, annotations, bookmarks.

use super::{AppState, OpenResult, err_string};
use crate::blobs::*;
use crate::engine;
use crate::formats::*;
use crate::protocols::*;
use hippo_core::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;
use tauri::{Manager, State};

#[derive(Serialize)]
pub struct EngineStatus {
    /// True when the `pdfium` feature was compiled in.
    pub compiled_with_pdfium: bool,
    /// Resolved libpdfium path the engine will use, if any.
    pub library_path: Option<String>,
    /// Preferred PDF backend ("pdfium" default, "hayro" when
    /// HIPPO_PDF_ENGINE=hayro; individual documents may route to
    /// PDFium for appearance-less form widgets).
    pub engine_name: String,
}
pub(crate) enum OpenAnyOutcome {
    Pdf(OpenResult),
    // Boxed: OpenFileResult grew past clippy's large-variant threshold
    // with the presentation model fields.
    File(Box<OpenFileResult>),
}

/// Startup-hook open path: PDFs keep the engine flow (and its
/// `hippo:document-opened` event); everything else goes through
/// `open_any_blocking` (`hippo:file-opened`).
pub(crate) fn open_any_path_blocking(
    state: &Arc<AppState>,
    path: &str,
) -> Result<OpenAnyOutcome, String> {
    use std::io::Read;
    let canonical = PathBuf::from(path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(&canonical) {
        let _ = file.take(512).read_to_end(&mut head);
    }
    if matches!(sniff_kind(&head), Sniffed::Pdf) {
        Ok(OpenAnyOutcome::Pdf(open_document_blocking(
            state, &canonical, None, false,
        )?))
    } else {
        Ok(OpenAnyOutcome::File(Box::new(open_any_blocking(
            state, &canonical,
        )?)))
    }
}

/// Deterministic FNV-1a 64-bit hash. NOT DefaultHasher: std's SipHasher
/// uses per-thread random keys, so hashes differed between the async
/// thread writing the cache file, the blocking thread building the URL,
/// and the protocol thread serving it — every page request 404'd.
pub(crate) fn doc_hash(document_id: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in document_id.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Tessdata directory (containing `eng.traineddata`) for the OCR
/// engine, if one is available: `HIPPO_TESSDATA_DIR` override, the
/// bundle resource dir, then dev-tree fallbacks (mirrors the libpdfium
/// resolution). Only compiled with the `ocr` feature.
#[cfg(feature = "ocr")]
pub(crate) fn resolve_tessdata_dir_in(resource_dir: Option<&Path>) -> Option<PathBuf> {
    let usable = |dir: &Path| dir.join("eng.traineddata").exists();
    if let Ok(p) = std::env::var("HIPPO_TESSDATA_DIR") {
        let p = PathBuf::from(p);
        if usable(&p) {
            return Some(p);
        }
    }
    if let Some(resource_dir) = resource_dir {
        let bundled = resource_dir.join("tessdata");
        if usable(&bundled) {
            return Some(bundled);
        }
    }
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(root) = manifest_dir.ancestors().nth(3) {
        let dev = root.join("third_party/tessdata");
        if usable(&dev) {
            return Some(dev);
        }
    }
    None
}

pub(crate) fn resolve_pdfium_path_in(resource_dir: Option<&Path>) -> Option<PathBuf> {
    const LIB_NAMES: [&str; 3] = ["libpdfium.so", "libpdfium.dylib", "pdfium.dll"];
    let probe = |base: &Path| -> Option<PathBuf> {
        for name in LIB_NAMES {
            let candidate = base.join("third_party/pdfium").join(name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
        None
    };

    if let Ok(p) = std::env::var("PDFIUM_LIB_PATH") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }

    // 0) Installed bundle: Tauri `bundle.resources` places the
    //    platform libpdfium directly in the resource dir (see the
    //    tauri.<platform>.conf.json overlays).
    if let Some(resource_dir) = resource_dir {
        for name in LIB_NAMES {
            let candidate = resource_dir.join(name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
        if let Some(found) = probe(resource_dir) {
            return Some(found);
        }
    }

    // 1) Compile-time anchor: <repo>/app/desktop/src-tauri -> <repo>/third_party.
    //    Works in `tauri dev` regardless of the app's cwd (which varies:
    //    repo root under `cargo run`, src-tauri under `tauri dev`).
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(root) = manifest_dir.ancestors().nth(3)
        && let Some(found) = probe(root)
    {
        return Some(found);
    }

    // 2) Executable ancestors: target/debug/<bin> under the repo root finds
    //    <root>/third_party; an installed exe finds a sibling third_party/.
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors() {
            if let Some(found) = probe(ancestor) {
                return Some(found);
            }
            for name in LIB_NAMES {
                let candidate = ancestor.join(name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
    }

    // 3) cwd-relative fallbacks (manual launches from various dirs).
    for rel in ["", "../", "../../", "../../../"] {
        if let Some(found) = probe(Path::new(rel)) {
            return Some(found);
        }
    }

    None
}

#[tauri::command]
pub fn engine_status(app: tauri::AppHandle, _state: State<'_, Arc<AppState>>) -> EngineStatus {
    let resource_dir = app.path().resource_dir().ok();
    EngineStatus {
        compiled_with_pdfium: cfg!(feature = "pdfium"),
        library_path: resolve_pdfium_path_in(resource_dir.as_deref())
            .map(|p| p.to_string_lossy().into_owned()),
        engine_name: hippo_document::selected_engine_name().to_string(),
    }
}

#[tauri::command]
pub async fn open_document(
    path: String,
    password: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<OpenResult, String> {
    // Validate before touching the privileged engine: canonicalise so the
    // id is stable across symlinks, then require PDF magic bytes (content
    // wins over extension, so managed blobs named *.bin reopen fine).
    let canonical = PathBuf::from(&path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    {
        use std::io::Read;
        let mut head = [0u8; 5];
        let is_pdf = std::fs::File::open(&canonical)
            .and_then(|mut f| f.read_exact(&mut head))
            .map(|()| &head == b"%PDF-")
            .unwrap_or(false);
        if !is_pdf {
            return Err("only PDF documents can be opened with this command".into());
        }
    }

    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        open_document_blocking(&state, &canonical, password.as_deref(), false)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Blocking open path shared by the `open_document` command and the
/// `HIPPO_OPEN_ON_START` startup hook. Caller handles path validation.
/// Returns as soon as the document is loaded: full-text search data comes
/// from SQLite when previously indexed, otherwise a background indexing
/// session on the worker (priority 4) streams pages into the searcher.
pub(crate) fn open_document_blocking(
    state: &Arc<AppState>,
    canonical: &Path,
    password: Option<&str>,
    import: bool,
) -> Result<OpenResult, String> {
    // Library identity is the content hash. If the file is already in the
    // library (or `import` asks us to put it there), the managed blob copy
    // is the working copy; otherwise this is an external preview read
    // from the original and nothing is registered.
    let blobs = blobs_dir_of(state);
    let hash = match blob_hash_of_path(canonical).filter(|_| canonical.starts_with(&blobs)) {
        Some(h) => h,
        None => hash_of_file(canonical).ok_or_else(|| "cannot access file".to_string())?,
    };
    let in_library = {
        let storage = state.storage.lock().unwrap();
        storage
            .get_document_by_hash(&hash)
            .map(|doc| doc.is_some())
            .unwrap_or(false)
    };
    let managed = in_library || import;
    let blob_hash = if managed {
        ensure_blob_state(state, canonical)
    } else {
        None
    };
    let try_open = |path: &Path| -> Result<engine::OpenOutcome, String> {
        let rx = state
            .worker
            .submit_open(path.to_path_buf(), password.map(str::to_string));
        match rx.recv() {
            Ok(result) => result,
            Err(_) => Err("render worker unavailable".to_string()),
        }
    };
    let mut outcome = match &blob_hash {
        Some(h) => {
            let primary =
                resolve_readable_blob_path(state, h).unwrap_or_else(|_| blob_path(&blobs, h));
            match try_open(&primary) {
                Ok(outcome) => outcome,
                Err(first_err) => {
                    // Fall back to the original path — unless it is the
                    // same managed blob (its readable form just failed).
                    let fallback = if canonical.starts_with(&blobs) {
                        primary.clone()
                    } else {
                        canonical.to_path_buf()
                    };
                    if fallback == primary {
                        return Err(first_err);
                    }
                    try_open(&fallback).map_err(|_| first_err)?
                }
            }
        }
        None => try_open(canonical)?,
    };
    // The worker keys renders by the engine's own path id; keep that as the
    // internal open id so page_url hashes match, while the UI-facing
    // DocumentInfo carries the library/external identity.
    let engine_id = outcome.info.id.clone();
    outcome.info.id = if managed {
        hash.clone()
    } else {
        format!("external:{hash}")
    };
    outcome.info.source_path = if managed {
        None
    } else {
        Some(canonical.to_path_buf())
    };
    outcome.info.kind = DocumentKind::Pdf;
    let page_count = outcome.info.page_count;
    let (id, position, stored_texts) = if managed {
        let original_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document")
            .to_string();
        let byte_size = std::fs::metadata(canonical).map(|m| m.len() as i64).ok();
        let mut storage = state.storage.lock().unwrap();
        let id = storage
            .upsert_document(&outcome.info, &hash, &original_name, byte_size)
            .map_err(err_string)?;
        let position = storage.get_reading_position(&id).map_err(err_string)?;
        let stored = storage.get_page_texts(&id).unwrap_or_default();
        (id, position, stored)
    } else {
        (outcome.info.id.clone(), None, Vec::new())
    };
    *state.info.lock().unwrap() = Some(outcome.info.clone());
    *state.open_document_id.lock().unwrap() = Some(engine_id.clone());
    if stored_texts.len() as u32 == page_count && page_count > 0 {
        if debug_enabled() {
            eprintln!("[timing] using stored texts for {} pp.", page_count);
        }
        *state.searcher.lock().unwrap() = InMemorySearcher::new(
            stored_texts
                .into_iter()
                .map(|(page, text)| PageText {
                    page,
                    text,
                    ocr_lines: vec![],
                })
                .collect(),
        );
    } else {
        *state.searcher.lock().unwrap() = InMemorySearcher::default();
        spawn_indexer(
            state.clone(),
            engine_id,
            if managed { Some(id.clone()) } else { None },
            page_count,
            outcome.info.page_sizes.clone(),
        );
    }
    Ok(OpenResult {
        info: outcome.info,
        position,
        in_library: managed,
    })
}

pub(crate) fn spawn_indexer(
    state: Arc<AppState>,
    doc_id: DocumentId,
    storage_id: Option<DocumentId>,
    page_count: u32,
    page_sizes: Vec<PageSize>,
) {
    if debug_enabled() {
        eprintln!("[timing] indexing {} pages in background", page_count);
    }
    let job_id = {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let short: String = doc_id.chars().take(8).collect();
        let candidate = format!("index-{short}-{millis}");
        let mut storage = state.storage.lock().unwrap();
        match storage_id
            .as_ref()
            .map(|sid| storage.create_job(&candidate, sid, "index", page_count))
        {
            Some(Ok(())) => Some(candidate),
            _ => None, // external previews have no library row to track
        }
    };
    let rx = state.worker.submit_index(page_count);
    std::thread::spawn(move || {
        let still_current = |state: &Arc<AppState>| {
            state
                .open_document_id
                .lock()
                .unwrap()
                .as_deref()
                .is_some_and(|cur| cur == doc_id.as_str())
        };
        let finish = |state: &Arc<AppState>, status: &str, error: Option<&str>| {
            if let Some(job) = &job_id {
                let _ = state.storage.lock().unwrap().finish_job(job, status, error);
            }
        };
        let mut acc: Vec<(u32, String)> = Vec::new();
        for msg in rx {
            match msg {
                engine::IndexMsg::Pages { pages } => {
                    if !still_current(&state) {
                        finish(&state, "error", Some("superseded"));
                        return;
                    }
                    let done_count = acc.len() + pages.len();
                    acc.extend(pages.iter().map(|p| (p.page, p.text.clone())));
                    // Persist OCR boxes for scanned pages (selection
                    // layer after restart, without re-recognizing).
                    if let Some(sid) = &storage_id {
                        let with_boxes: Vec<&PageText> =
                            pages.iter().filter(|p| !p.ocr_lines.is_empty()).collect();
                        if !with_boxes.is_empty() {
                            let mut storage = state.storage.lock().unwrap();
                            for p in with_boxes {
                                if let Err(e) = storage.save_ocr_lines(sid, p.page, &p.ocr_lines) {
                                    eprintln!("[index] saving OCR lines failed: {e}");
                                }
                            }
                        }
                    }
                    state.searcher.lock().unwrap().add_pages(pages);
                    if let Some(job) = &job_id {
                        let _ = state
                            .storage
                            .lock()
                            .unwrap()
                            .update_job_progress(job, done_count as u32);
                    }
                }
                engine::IndexMsg::Done { ocrd_any } => {
                    if still_current(&state) {
                        let qualities: Vec<(u32, f64)> = acc
                            .iter()
                            .map(|(page, text)| {
                                let size = page_sizes.get(*page as usize);
                                (
                                    *page,
                                    hippo_storage::extraction_quality_of(
                                        text,
                                        size.map(|s| s.width).unwrap_or(612.0),
                                        size.map(|s| s.height).unwrap_or(792.0),
                                    ),
                                )
                            })
                            .collect();
                        let persist = match &storage_id {
                            // Documents OCR'd during indexing carry the
                            // OCR parser stamp so embedded-vs-OCR text
                            // stays distinguishable (and reindexing
                            // treats either stamp as current).
                            Some(sid) if ocrd_any => {
                                state.storage.lock().unwrap().save_page_texts_versioned(
                                    sid,
                                    &acc,
                                    &qualities,
                                    hippo_storage::OCR_PARSER_VERSION,
                                )
                            }
                            Some(sid) => state
                                .storage
                                .lock()
                                .unwrap()
                                .save_page_texts(sid, &acc, &qualities),
                            None => Ok(()),
                        };
                        match persist {
                            Ok(()) => finish(&state, "done", None),
                            Err(e) => {
                                eprintln!("[index] persisting texts failed: {e}");
                                finish(&state, "error", Some("persist failed"));
                            }
                        }
                    } else {
                        finish(&state, "error", Some("superseded"));
                    }
                    return;
                }
            }
        }
        // Channel closed without Done (worker stopping): mark interrupted.
        finish(&state, "error", Some("interrupted"));
    });
}

/// Validate + open a path (used by the startup hook on a plain thread).

#[tauri::command]
pub async fn close_document(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_close();
        let _ = rx.recv();
        *state.searcher.lock().unwrap() = InMemorySearcher::default();
        *state.info.lock().unwrap() = None;
        *state.open_document_id.lock().unwrap() = None;
        *state.current_file.lock().unwrap() = None;
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn get_document_info(state: State<'_, Arc<AppState>>) -> Result<DocumentInfo, String> {
    state
        .info
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "no document open".to_string())
}

/// Build the `pdfpage://` URL for a page render. Pure string work (no
/// rendering): the protocol handler renders on demand (LRU -> disk ->
/// worker queue), so setting this as an `<img src>` starts the pipeline.
#[tauri::command]
pub fn page_url(
    page: u32,
    scale: f32,
    rotation: u8,
    priority: u8,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let document_id = state
        .open_document_id
        .lock()
        .unwrap()
        .clone()
        .ok_or("no document open")?;
    let bucket = hippo_document::bucket_scale(scale);
    let epoch = state.epoch.load(AtomicOrdering::Relaxed);
    let file = format!(
        "{page}@{}r{}.png",
        engine::bucket_label(bucket),
        rotation % 4
    );
    // Custom-protocol URL formats differ by platform (tauri app.rs docs):
    // <scheme>://localhost/<path> on macOS/iOS/Linux,
    // http://<scheme>.localhost/<path> on Windows/Android.
    if cfg!(target_os = "windows") {
        Ok(format!(
            "http://pdfpage.localhost/{}/{file}?p={priority}&e={epoch}",
            doc_hash(&document_id)
        ))
    } else {
        Ok(format!(
            "pdfpage://localhost/{}/{file}?p={priority}&e={epoch}",
            doc_hash(&document_id)
        ))
    }
}

/// Build the `pdfpage://` URL for one tile render at an exact `scale`
/// (device px per point, not quarter-bucketed): the tile rect is in
/// display points at `rotation`, `(ix, iy)` its grid indices. The
/// protocol handler renders on demand (tile L1 -> disk -> worker).
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri commands take flat params.
pub fn tile_url(
    page: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    rotation: u8,
    priority: u8,
    ix: u32,
    iy: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || !scale.is_finite()
        || width <= 0.0
        || height <= 0.0
        || scale <= 0.0
    {
        return Err("invalid tile request".into());
    }
    let document_id = state
        .open_document_id
        .lock()
        .unwrap()
        .clone()
        .ok_or("no document open")?;
    let epoch = state.epoch.load(AtomicOrdering::Relaxed);
    let file = format!(
        "{page}@{}r{}t.png",
        engine::bucket_label(scale),
        rotation % 4
    );
    let query = format!("x={x}&y={y}&w={width}&h={height}&t={ix},{iy}&p={priority}&e={epoch}");
    if cfg!(target_os = "windows") {
        Ok(format!(
            "http://pdfpage.localhost/{}/{file}?{query}",
            doc_hash(&document_id)
        ))
    } else {
        Ok(format!(
            "pdfpage://localhost/{}/{file}?{query}",
            doc_hash(&document_id)
        ))
    }
}

/// Bump the render epoch: queued renders from earlier epochs are dropped
/// by the worker (fast scroll/zoom responsiveness).
#[tauri::command]
pub fn set_render_epoch(state: State<'_, Arc<AppState>>) -> u64 {
    let epoch = state.epoch.fetch_add(1, AtomicOrdering::Relaxed) + 1;
    state.worker.set_epoch(epoch);
    epoch
}

#[tauri::command]
pub async fn get_page_text_lines(
    document_id: String,
    page: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<TextLine>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Persisted OCR boxes (scanned pages indexed earlier) avoid
        // re-recognizing on every open.
        {
            let storage = state.storage.lock().unwrap();
            if let Ok(lines) = storage.get_ocr_lines(&document_id, page)
                && !lines.is_empty()
            {
                return Ok(lines
                    .into_iter()
                    .map(|l| {
                        let chars = hippo_document::pdf::ocr_line_chars(&l);
                        TextLine {
                            rect: l.rect,
                            text: l.text,
                            chars,
                        }
                    })
                    .collect::<Vec<TextLine>>());
            }
        }
        let rx = state.worker.submit_text_lines(page);
        rx.recv()
            .map_err(|_| "render worker unavailable".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct OcrStatus {
    /// True when built with the `ocr` feature and tessdata resolved.
    pub enabled: bool,
    /// Language codes with data present (e.g. ["eng"]).
    pub languages: Vec<String>,
}

#[tauri::command]
pub fn ocr_status(state: State<'_, Arc<AppState>>) -> OcrStatus {
    let languages = state
        .tessdata_dir
        .as_ref()
        .map(|dir| {
            let mut langs: Vec<String> = std::fs::read_dir(dir)
                .map(|rd| {
                    rd.filter_map(|e| e.ok())
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().into_owned();
                            name.strip_suffix(".traineddata").map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            langs.sort();
            langs
        })
        .unwrap_or_default();
    OcrStatus {
        enabled: cfg!(feature = "ocr") && state.tessdata_dir.is_some(),
        languages,
    }
}

#[tauri::command]
pub async fn set_ocr_language(
    language: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let valid = !language.is_empty()
        && language.len() <= 20
        && language
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
        && language.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    if !valid {
        return Err(format!("invalid OCR language: {language:?}"));
    }
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_set_ocr_language(language);
        let _ = rx.recv();
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn search_document(
    query: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<SearchHit>, String> {
    use hippo_core::DocumentSearch;
    Ok(state.searcher.lock().unwrap().search(&query))
}

#[tauri::command]
pub fn save_reading_position(
    document_id: String,
    page: u32,
    zoom: f32,
    scroll_offset: f32,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let mut storage = state.storage.lock().unwrap();
    storage
        .save_reading_position(
            &ReadingPosition {
                page,
                zoom,
                scroll_offset,
            },
            &document_id,
        )
        .map_err(err_string)
}

#[tauri::command]
pub fn get_reading_position(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<ReadingPosition>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .get_reading_position(&document_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_recent(
    limit: usize,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<DocumentInfo>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_recent(limit)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_annotations(
    document_id: String,
    page: Option<u32>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Annotation>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_annotations(&document_id, page)
        .map_err(err_string)
}

#[tauri::command]
pub fn create_annotation(
    annotation: Annotation,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .create_annotation(&annotation)
        .map_err(err_string)
}

#[tauri::command]
pub fn update_annotation(
    annotation: Annotation,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .update_annotation(&annotation)
        .map_err(err_string)
}

#[tauri::command]
pub fn delete_annotation(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_annotation(&id)
        .map_err(err_string)
}

#[tauri::command]
pub async fn get_outline(state: State<'_, Arc<AppState>>) -> Result<Vec<OutlineItem>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_outline();
        rx.recv()
            .map_err(|_| "render worker unavailable".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_embedded_annotations(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<EmbeddedAnnotation>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_embedded_annotations();
        rx.recv()
            .map_err(|_| "render worker unavailable".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn list_bookmarks(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Bookmark>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_bookmarks(&document_id)
        .map_err(err_string)
}

#[tauri::command]
pub fn add_bookmark(
    id: String,
    document_id: String,
    page: u32,
    label: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .add_bookmark(&id, &document_id, page, label.as_deref())
        .map_err(err_string)
}

#[tauri::command]
pub fn delete_bookmark(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_bookmark(&id)
        .map_err(err_string)
}

#[tauri::command]
pub fn list_all_documents(state: State<'_, Arc<AppState>>) -> Result<Vec<DocumentInfo>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_all_documents()
        .map_err(err_string)
}
