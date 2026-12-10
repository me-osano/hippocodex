//! Hippocodex desktop shell (Tauri 2).
//!
//! Thin adapter over the Rust crates. PDFium work runs on a dedicated
//! worker thread (`engine.rs`) fed by a priority queue; rendered pages are
//! served to the webview over the async `pdfpage://` custom protocol from
//! an in-memory LRU + disk cache (no base64 over IPC).

mod engine;

use engine::{CacheKey, SharedL1, WorkerHandle};
use hippo_core::*;
use hippo_pdf_engine::PdfEngine;
use hippo_search::{InMemorySearcher, PageText};
use hippo_storage::Storage;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use tauri::http::{Response, StatusCode, header};
use tauri::{Manager, State};

pub struct AppState {
    worker: WorkerHandle,
    l1: SharedL1,
    storage: Mutex<Storage>,
    searcher: Mutex<InMemorySearcher>,
    cache_pages_dir: PathBuf,
    open_document_id: Mutex<Option<DocumentId>>,
    info: Mutex<Option<DocumentInfo>>,
    epoch: AtomicU64,
}

#[derive(Clone, Serialize)]
pub struct OpenResult {
    pub info: DocumentInfo,
    pub position: Option<ReadingPosition>,
}

#[derive(Serialize)]
pub struct EngineStatus {
    /// True when the `pdfium` feature was compiled in.
    pub compiled_with_pdfium: bool,
    /// Resolved libpdfium path the engine will use, if any.
    pub library_path: Option<String>,
}

fn err_string(e: CoreError) -> String {
    e.to_string()
}

/// Deterministic FNV-1a 64-bit hash. NOT DefaultHasher: std's SipHasher
/// uses per-thread random keys, so hashes differed between the async
/// thread writing the cache file, the blocking thread building the URL,
/// and the protocol thread serving it — every page request 404'd.
fn doc_hash(document_id: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in document_id.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn resolve_pdfium_path() -> Option<PathBuf> {
    const LIB_NAMES: [&str; 2] = ["libpdfium.so", "libpdfium.dylib"];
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
fn engine_status(_state: State<'_, Arc<AppState>>) -> EngineStatus {
    EngineStatus {
        compiled_with_pdfium: cfg!(feature = "pdfium"),
        library_path: resolve_pdfium_path().map(|p| p.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
async fn open_document(
    path: String,
    password: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<OpenResult, String> {
    // Validate before touching the privileged engine: must be an existing
    // .pdf file. Canonicalise so the id is stable across symlinks.
    let raw = PathBuf::from(&path);
    if raw
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        != Some(true)
    {
        return Err("only .pdf files can be opened".into());
    }
    let canonical = raw
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;

    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        open_document_blocking(&state, &canonical, password.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Blocking open path shared by the `open_document` command and the
/// `HIPPO_OPEN_ON_START` startup hook. Caller handles path validation.
/// Returns as soon as the document is loaded: full-text search data comes
/// from SQLite when previously indexed, otherwise a background indexing
/// session on the worker (priority 4) streams pages into the searcher.
fn open_document_blocking(
    state: &Arc<AppState>,
    canonical: &Path,
    password: Option<&str>,
) -> Result<OpenResult, String> {
    let rx = state
        .worker
        .submit_open(canonical.to_path_buf(), password.map(str::to_string));
    let outcome = rx
        .recv()
        .map_err(|_| "render worker unavailable".to_string())??;
    let page_count = outcome.info.page_count;
    let (id, position, stored_texts) = {
        let mut storage = state.storage.lock().unwrap();
        let id = storage.upsert_document(&outcome.info).map_err(err_string)?;
        let position = storage.get_reading_position(&id).map_err(err_string)?;
        let stored = storage.get_page_texts(&id).unwrap_or_default();
        (id, position, stored)
    };
    *state.info.lock().unwrap() = Some(outcome.info.clone());
    *state.open_document_id.lock().unwrap() = Some(id.clone());
    if stored_texts.len() as u32 == page_count && page_count > 0 {
        if debug_enabled() {
            eprintln!("[timing] using stored texts for {} pp.", page_count);
        }
        *state.searcher.lock().unwrap() = InMemorySearcher::new(
            stored_texts
                .into_iter()
                .map(|(page, text)| PageText { page, text })
                .collect(),
        );
    } else {
        *state.searcher.lock().unwrap() = InMemorySearcher::default();
        spawn_indexer(state.clone(), id, page_count);
    }
    Ok(OpenResult {
        info: outcome.info,
        position,
    })
}

/// Drain a worker indexing session into the searcher (live, per chunk)
/// and persist the full text to SQLite on completion. Aborts quietly if
/// the user opened a different document meanwhile.
fn spawn_indexer(state: Arc<AppState>, doc_id: DocumentId, page_count: u32) {
    if debug_enabled() {
        eprintln!("[timing] indexing {} pages in background", page_count);
    }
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
        let mut acc: Vec<(u32, String)> = Vec::new();
        for msg in rx {
            match msg {
                engine::IndexMsg::Pages { pages } => {
                    if !still_current(&state) {
                        return;
                    }
                    acc.extend(pages.iter().map(|p| (p.page, p.text.clone())));
                    state.searcher.lock().unwrap().add_pages(pages);
                }
                engine::IndexMsg::Done => {
                    if still_current(&state)
                        && let Err(e) =
                            state.storage.lock().unwrap().save_page_texts(&doc_id, &acc)
                    {
                        eprintln!("[index] persisting texts failed: {e}");
                    }
                    return;
                }
            }
        }
    });
}

/// Validate + open a path (used by the startup hook on a plain thread).
fn open_path_blocking(state: &Arc<AppState>, path: &str) -> Result<OpenResult, String> {
    let raw = PathBuf::from(path);
    if raw
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        != Some(true)
    {
        return Err("only .pdf files can be opened".into());
    }
    let canonical = raw
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    open_document_blocking(state, &canonical, None)
}

#[tauri::command]
async fn close_document(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_close();
        let _ = rx.recv();
        *state.searcher.lock().unwrap() = InMemorySearcher::default();
        *state.info.lock().unwrap() = None;
        *state.open_document_id.lock().unwrap() = None;
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_document_info(state: State<'_, Arc<AppState>>) -> Result<DocumentInfo, String> {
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
fn page_url(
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
    let bucket = hippo_viewer::bucket_scale(scale);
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

/// Bump the render epoch: queued renders from earlier epochs are dropped
/// by the worker (fast scroll/zoom responsiveness).
#[tauri::command]
fn set_render_epoch(state: State<'_, Arc<AppState>>) -> u64 {
    let epoch = state.epoch.fetch_add(1, AtomicOrdering::Relaxed) + 1;
    state.worker.set_epoch(epoch);
    epoch
}

#[tauri::command]
async fn get_page_text_lines(
    page: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<TextLine>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let rx = state.worker.submit_text_lines(page);
        rx.recv()
            .map_err(|_| "render worker unavailable".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn search_document(
    query: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<SearchHit>, String> {
    use hippo_core::DocumentSearch;
    Ok(state.searcher.lock().unwrap().search(&query))
}

#[tauri::command]
fn save_reading_position(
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
fn get_reading_position(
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
fn list_recent(limit: usize, state: State<'_, Arc<AppState>>) -> Result<Vec<DocumentInfo>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_recent(limit)
        .map_err(err_string)
}

#[tauri::command]
fn list_annotations(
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
fn create_annotation(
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
fn delete_annotation(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_annotation(&id)
        .map_err(err_string)
}

#[tauri::command]
async fn get_outline(state: State<'_, Arc<AppState>>) -> Result<Vec<OutlineItem>, String> {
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
fn list_bookmarks(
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
fn add_bookmark(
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
fn delete_bookmark(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_bookmark(&id)
        .map_err(err_string)
}

fn debug_enabled() -> bool {
    std::env::var_os("HIPPO_DEBUG_LOG").is_some()
}

fn parse_query(query: &str) -> (u8, u64) {
    let (mut priority, mut epoch) = (1u8, 0u64);
    for part in query.split('&') {
        if let Some(v) = part.strip_prefix("p=") {
            priority = v.parse().unwrap_or(1);
        } else if let Some(v) = part.strip_prefix("e=") {
            epoch = v.parse().unwrap_or(0);
        }
    }
    (priority, epoch)
}

fn page_not_found() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Vec::new())
        .unwrap()
}

fn page_ok(bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .body(bytes)
        .unwrap()
}

/// Serve one page image: L1 memory cache -> disk cache -> worker queue.
fn handle_page_request(state: &AppState, uri_path: &str, query: &str) -> Response<Vec<u8>> {
    // uri_path: "/<dochash>/<page>@<bucket>r<rotation>.png"
    let Some(key) = parse_page_path(uri_path) else {
        return page_not_found();
    };
    let (priority, epoch) = parse_query(query);
    if debug_enabled() {
        eprintln!("[pdfpage] {uri_path} p={priority} e={epoch}");
    }
    if let Some(hit) = state.l1.lock().unwrap().get(&key) {
        return page_ok((**hit).clone());
    }
    let file = engine::disk_file(&state.cache_pages_dir, &key);
    if file.exists()
        && let Ok(bytes) = std::fs::read(&file)
    {
        let shared = Arc::new(bytes);
        state
            .l1
            .lock()
            .unwrap()
            .insert(key, shared.clone(), shared.len());
        return page_ok((*shared).clone());
    }
    let rx = state.worker.submit_render(key, epoch, priority);
    match rx.recv() {
        Ok(Ok(bytes)) => page_ok((*bytes).clone()),
        Ok(Err(e)) => {
            if debug_enabled() {
                eprintln!("[pdfpage] render failed: {e}");
            }
            page_not_found()
        }
        Err(_) => page_not_found(),
    }
}

fn parse_page_path(uri_path: &str) -> Option<CacheKey> {
    let mut parts = uri_path.trim_start_matches('/').split('/');
    let hash = parts.next()?;
    let file = parts.next()?;
    if hash.is_empty() || parts.next().is_some() {
        return None;
    }
    let stem = file.strip_suffix(".png")?;
    let (page_s, rest) = stem.split_once('@')?;
    let (bucket_s, rot_s) = rest.split_once('r')?;
    let page: u32 = page_s.parse().ok()?;
    let bucket = engine::parse_bucket_label(bucket_s)?;
    let rotation: u8 = rot_s.parse().ok()?;
    Some(CacheKey::new(hash, page, bucket, rotation))
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle();
            let data_dir = handle.path().app_data_dir()?;
            let cache_dir = handle.path().app_cache_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let pages_dir = cache_dir.join("pages");
            std::fs::create_dir_all(&pages_dir)?;
            let storage =
                Storage::open(&data_dir.join("hippocodex.db")).map_err(|e| e.to_string())?;
            let mut pdf_engine = PdfEngine::new();
            if let Some(lib) = resolve_pdfium_path() {
                pdf_engine = pdf_engine.with_library(lib);
            }
            let l1: engine::SharedL1 = Arc::new(Mutex::new(hippo_viewer::LruCache::new(
                engine::L1_BUDGET_BYTES,
            )));
            let worker = engine::spawn_worker(pdf_engine, l1.clone(), pages_dir.clone());
            app.manage(Arc::new(AppState {
                worker,
                l1,
                storage: Mutex::new(storage),
                searcher: Mutex::new(InMemorySearcher::default()),
                cache_pages_dir: pages_dir,
                open_document_id: Mutex::new(None),
                info: Mutex::new(None),
                epoch: AtomicU64::new(0),
            }));
            // Diagnostic / file-association hook: HIPPO_OPEN_ON_START=<path>
            // opens a PDF on launch and notifies the frontend.
            if let Ok(path) = std::env::var("HIPPO_OPEN_ON_START") {
                use tauri::Emitter;
                let handle = handle.clone();
                std::thread::spawn(move || {
                    let state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                    match open_path_blocking(&state, &path) {
                        Ok(result) => {
                            // Tauri events are not replayed: the webview may
                            // not have registered its listener yet. Re-emit
                            // a few times; the frontend dedupes by doc id.
                            for _ in 0..12 {
                                let _ =
                                    handle.emit_to("main", "hippo:document-opened", &result);
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            }
                        }
                        Err(e) => eprintln!("[startup] HIPPO_OPEN_ON_START failed: {e}"),
                    }
                });
            }
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("pdfpage", |ctx, request, responder| {
            let state = ctx.app_handle().state::<Arc<AppState>>();
            let shared: Arc<AppState> = (*state).clone();
            let uri_path = request.uri().path().to_string();
            let query = request.uri().query().unwrap_or("").to_string();
            std::thread::spawn(move || {
                let response = handle_page_request(&shared, &uri_path, &query);
                responder.respond(response);
            });
        })
        .invoke_handler(tauri::generate_handler![
            engine_status,
            open_document,
            close_document,
            get_document_info,
            page_url,
            set_render_epoch,
            get_page_text_lines,
            search_document,
            save_reading_position,
            get_reading_position,
            list_recent,
            list_annotations,
            create_annotation,
            delete_annotation,
            get_outline,
            list_bookmarks,
            add_bookmark,
            delete_bookmark,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hippocodex");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_finds_repo_libpdfium_regardless_of_cwd() {
        // The dev machine has third_party/pdfium fetched by
        // scripts/fetch-pdfium.sh; the compile-time manifest anchor must
        // find it even when cwd is src-tauri (the `tauri dev` case).
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_lib = manifest_dir
            .ancestors()
            .nth(3)
            .expect("manifest_dir has repo root ancestor")
            .join("third_party/pdfium/libpdfium.so");
        if repo_lib.exists() {
            let resolved = resolve_pdfium_path().expect("resolver should find libpdfium");
            assert!(
                resolved.ends_with("libpdfium.so"),
                "unexpected: {resolved:?}"
            );
        }
    }
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn parse_page_path_extracts_key() {
        let key = parse_page_path("/abc123/3@1p5r2.png").unwrap();
        assert_eq!(key.doc_hash, "abc123");
        assert_eq!(key.page, 3);
        assert_eq!(key.bucket_scale(), 1.5);
        assert_eq!(key.rotation, 2);
        assert!(parse_page_path("/abc/3.png").is_none());
        let (p, e) = parse_query("p=3&e=7");
        assert_eq!((p, e), (3, 7));
    }

    #[test]
    fn doc_hash_stable_across_threads() {
        let id = "/home/user/some document.pdf";
        let main_hash = doc_hash(id);
        let thread_hash = std::thread::spawn(|| doc_hash(id)).join().unwrap();
        assert_eq!(main_hash, thread_hash);
        assert_eq!(main_hash.len(), 16);
    }
}
