//! Hippocodex desktop shell (Tauri 2).
//!
//! Thin adapter over the Rust crates. PDFium work runs on a dedicated
//! worker thread (`engine.rs`) fed by a priority queue; rendered pages are
//! served to the webview over the async `pdfpage://` custom protocol from
//! an in-memory LRU + disk cache (no base64 over IPC).
//!
//! Module map: `blobs` (content-addressed store), `vault` (encrypted
//! workspaces), `indexer` (background text extraction), `formats`
//! (non-PDF sniffing/corpus extraction), `library`/`reader`/`notes`/`workspaces` (Tauri IPC surface),
//! `attachments`, `startup` (tray/single-instance), `pdf_export`
//! (annotated-copy export), `protocols` (pdfpage handler). This file
//! keeps `AppState`, the builder in `run()`, and root re-exports so
//! sibling modules (`bundle`, `engine`, `tools`) keep `crate::` paths.

mod attachments;
mod blobs;
mod bundle;
mod engine;
mod formats;
mod indexer;
mod library;
mod notes;
mod pdf_export;
mod protocols;
mod reader;
mod startup;
mod tools;
mod vault;
mod workspaces;

pub(crate) use attachments::*;
pub(crate) use blobs::*;
pub(crate) use formats::*;
pub(crate) use indexer::*;
pub(crate) use library::{backfill_note_entry_blobs, resync_note_entry_hashes};
pub(crate) use protocols::*;
pub(crate) use startup::*;
pub(crate) use vault::*;
// Targeted re-exports for `run()` and sibling modules
// (`bundle`/`tools`/`engine` historically used `crate::` paths).
pub(crate) use library::blob_keys_with_thumbs;
#[cfg(feature = "ocr")]
pub(crate) use reader::resolve_tessdata_dir_in;
pub(crate) use reader::{
    OpenAnyOutcome, doc_hash, open_any_path_blocking, open_document_blocking,
    resolve_pdfium_path_in,
};
pub(crate) use workspaces::workspace_paths;

use engine::{SharedL1, SharedTileL1, WorkerHandle};
use hippo_core::*;
use hippo_document::PdfEngine;
use hippo_storage::Storage;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri::http::{Response, StatusCode, header};

pub struct AppState {
    worker: WorkerHandle,
    l1: SharedL1,
    tile_l1: SharedTileL1,
    storage: Mutex<Storage>,
    searcher: Mutex<InMemorySearcher>,
    cache_pages_dir: PathBuf,
    data_dir: PathBuf,
    blobs_dir: Mutex<PathBuf>,
    /// Resolved tessdata directory for OCR (None when unavailable or
    /// the `ocr` feature is off).
    tessdata_dir: Option<PathBuf>,
    workspace_id: Mutex<String>,
    /// The one non-PDF file the `hippodoc://` protocol may serve: set only
    /// by `open_any` after validation (canonical path + sniffed MIME).
    /// The protocol handler ignores the requested URL path entirely.
    current_file: Mutex<Option<(PathBuf, String)>>,
    /// Pending background-indexing document ids (library-scale indexing).
    index_queue: Mutex<std::collections::VecDeque<String>>,
    /// Encrypted-vault session state. `vault_locked` is true while the
    /// active workspace is a vault whose data key has not been supplied
    /// this session; `storage` then holds an empty in-memory placeholder
    /// (never the vault DB) and `vault_keys` holds no key for it.
    vault_locked: Mutex<bool>,
    /// Unlocked vault data keys by workspace id (memory only; cleared
    /// on lock). A key here never touches disk.
    vault_keys: Mutex<std::collections::HashMap<String, zeroize::Zeroizing<[u8; 32]>>>,
    open_document_id: Mutex<Option<DocumentId>>,
    info: Mutex<Option<DocumentInfo>>,
    epoch: AtomicU64,
    /// Launched via the autostart entry (`--autostart` arg): start
    /// hidden in the tray instead of showing the window.
    started_silent: bool,
    /// Close-to-tray setting mirrored from the frontend: when set, the
    /// Rust window-event handler prevent_closes + hides synchronously
    /// (the JS handler flushes drafts afterwards), so a close press
    /// can never be swallowed by an async JS flush/IPC race.
    close_to_tray_enabled: AtomicBool,
    /// Library setting (Settings → Library): store imported
    /// presentations as LibreOffice-converted PDFs when available.
    convert_pptx_on_import: AtomicBool,
    /// Tools-view availability toggles (Settings → Tools mirrors):
    /// whether the LibreOffice-backed tools are offered at all.
    pptx_tool_enabled: AtomicBool,
    xlsx_tool_enabled: AtomicBool,
    word_libreoffice_preferred: AtomicBool,
}

#[derive(Clone, Serialize)]
pub struct OpenResult {
    pub info: DocumentInfo,
    pub position: Option<ReadingPosition>,
    /// True when the document lives in the library (managed copy);
    /// false for external previews not yet imported.
    pub in_library: bool,
}

fn err_string(e: CoreError) -> String {
    e.to_string()
}

pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch (dock icon, file association)
        // forwards its argv here and exits, instead of spawning a
        // competing process against the same database.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            show_main_window(app);
            let state: Arc<AppState> = (*app.state::<Arc<AppState>>()).clone();
            let handle = app.clone();
            std::thread::spawn(move || {
                let paths: Vec<String> = argv
                    .iter()
                    .skip(1)
                    .filter(|a| !a.starts_with('-'))
                    .map(|a| {
                        let p = std::path::PathBuf::from(a);
                        if p.is_absolute() {
                            a.clone()
                        } else {
                            std::path::PathBuf::from(&cwd)
                                .join(p)
                                .to_string_lossy()
                                .into_owned()
                        }
                    })
                    .collect();
                if !paths.is_empty() {
                    emit_open_paths(&handle, &state, paths, 3, 150);
                }
            });
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let handle = app.handle();
            let data_dir = handle.path().app_data_dir()?;
            let cache_dir = handle.path().app_cache_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let pages_dir = cache_dir.join("pages");
            std::fs::create_dir_all(&pages_dir)?;
            // Per-workspace storage: workspaces/<id>/{hippocodex.db,blobs}.
            // A vault workspace (vault.json present) starts locked: the
            // placeholder storage is never the vault DB, and maintenance
            // waits for unlock (see post_open_maintenance).
            let (db_path, blobs_dir) = workspace_paths(&data_dir, "default");
            std::fs::create_dir_all(&blobs_dir)?;
            let locked = vault_json_path(&data_dir, "default").exists();
            let storage = if locked {
                Storage::in_memory().map_err(|e| e.to_string())?
            } else {
                Storage::open(&db_path).map_err(|e| e.to_string())?
            };
            let started_silent = std::env::args().any(|a| a == "--autostart");
            startup_log("storage open");
            // Trash purge runs on a spawned thread after manage() below
            // (see the purge block there) so first paint never waits on it.
            let mut pdf_engine = PdfEngine::new();
            let resource_dir = handle.path().resource_dir().ok();
            if let Some(lib) = resolve_pdfium_path_in(resource_dir.as_deref()) {
                pdf_engine = pdf_engine.with_library(lib);
            }
            #[cfg(feature = "ocr")]
            let tessdata_dir = resolve_tessdata_dir_in(resource_dir.as_deref());
            #[cfg(feature = "ocr")]
            if let Some(dir) = &tessdata_dir {
                pdf_engine = pdf_engine.with_tessdata(dir.clone());
            }
            let l1: engine::SharedL1 = Arc::new(Mutex::new(hippo_document::LruCache::new(
                engine::L1_BUDGET_BYTES,
            )));
            let tile_l1: engine::SharedTileL1 = Arc::new(Mutex::new(
                hippo_document::LruCache::new(engine::TILE_L1_BUDGET_BYTES),
            ));
            let worker = engine::spawn_worker(pdf_engine, l1.clone(), pages_dir.clone());
            app.manage(Arc::new(AppState {
                worker,
                l1,
                tile_l1,
                storage: Mutex::new(storage),
                searcher: Mutex::new(InMemorySearcher::default()),
                cache_pages_dir: pages_dir,
                data_dir: data_dir.clone(),
                blobs_dir: Mutex::new(blobs_dir),
                tessdata_dir: {
                    #[cfg(feature = "ocr")]
                    {
                        tessdata_dir
                    }
                    #[cfg(not(feature = "ocr"))]
                    {
                        None
                    }
                },
                workspace_id: Mutex::new("default".to_string()),
                current_file: Mutex::new(None),
                index_queue: Mutex::new(std::collections::VecDeque::new()),
                vault_locked: Mutex::new(locked),
                vault_keys: Mutex::new(std::collections::HashMap::new()),
                open_document_id: Mutex::new(None),
                info: Mutex::new(None),
                epoch: AtomicU64::new(0),
                started_silent,
                close_to_tray_enabled: AtomicBool::new(false),
                convert_pptx_on_import: AtomicBool::new(true),
                pptx_tool_enabled: AtomicBool::new(true),
                xlsx_tool_enabled: AtomicBool::new(true),
                word_libreoffice_preferred: AtomicBool::new(true),
            }));
            startup_log("state managed; pdf worker spawned");
            if started_silent && let Err(e) = ensure_tray(handle) {
                eprintln!("[startup] tray setup failed: {e}");
            }
            // Files passed at launch by the OS (file associations):
            let launch_paths: Vec<String> = std::env::args()
                .skip(1)
                .filter(|a| !a.starts_with('-'))
                .collect();
            if !launch_paths.is_empty() {
                let open_state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                let open_handle = handle.clone();
                std::thread::spawn(move || {
                    emit_open_paths(&open_handle, &open_state, launch_paths, 12, 400);
                });
            }
            // Background library indexer: drains index_queue, starting
            // with a scan for PDFs imported but never opened/indexed.
            {
                let indexer_state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                std::thread::spawn(move || indexer_loop(indexer_state));
            }
            // Register any library Markdown documents that predate
            // linked notes (no-op while a vault is locked; activation
            // re-runs this after unlock). Delayed briefly so first
            // paint wins the storage lock.
            {
                let notes_state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(750));
                    backfill_document_notes(&notes_state);
                    backfill_note_entry_blobs(&notes_state);
                    resync_note_entry_hashes(&notes_state);
                    startup_log("document-note backfill done");
                });
            }
            // Attachment GC off the critical path: it scans every note
            // body under the storage lock, which used to stall the
            // first library reads on launch.
            {
                let gc_state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                std::thread::spawn(move || {
                    gc_attachments(&gc_state);
                    startup_log("attachment gc done");
                });
            }
            // Expired-trash purge likewise runs in the background.
            {
                let purge_state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                std::thread::spawn(move || {
                    if vault_is_locked(&purge_state) {
                        return;
                    }
                    let blobs_dir = purge_state.blobs_dir.lock().unwrap().clone();
                    let ids = {
                        let mut storage = purge_state.storage.lock().unwrap();
                        storage.purge_expired_trash_ids(hippo_storage::TRASH_RETENTION_SECS)
                    };
                    match ids {
                        Ok(ids) => {
                            if !ids.is_empty() {
                                eprintln!(
                                    "[startup] purged {} expired trashed documents",
                                    ids.len()
                                );
                                remove_blob_files(&blobs_dir, &blob_keys_with_thumbs(&ids));
                            }
                        }
                        Err(e) => eprintln!("[startup] trash purge failed: {e}"),
                    }
                    // Same retention policy for trashed notes; reclaim
                    // their attachment files (bodies captured pre-purge).
                    let note_bodies: Vec<(String, String)> = {
                        let storage = purge_state.storage.lock().unwrap();
                        match storage.list_trashed_notes() {
                            Ok(notes) => notes
                                .iter()
                                .filter_map(|n| {
                                    storage
                                        .get_note(&n.id)
                                        .ok()
                                        .flatten()
                                        .map(|note| (note.id, note.body))
                                })
                                .collect(),
                            Err(_) => Vec::new(),
                        }
                    };
                    let purged_notes = {
                        let mut storage = purge_state.storage.lock().unwrap();
                        storage.purge_expired_trashed_notes(hippo_storage::TRASH_RETENTION_SECS)
                    };
                    match purged_notes {
                        Ok(ids) if !ids.is_empty() => {
                            eprintln!("[startup] purged {} expired trashed notes", ids.len());
                            for (id, body) in &note_bodies {
                                if ids.contains(id) {
                                    crate::notes::gc_note_attachments(&purge_state, body);
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(e) => eprintln!("[startup] note trash purge failed: {e}"),
                    }
                    startup_log("trash purge done");
                });
            }
            // Diagnostic / file-association hook: HIPPO_OPEN_ON_START=<path>
            // opens a document on launch and notifies the frontend.
            if let Ok(path) = std::env::var("HIPPO_OPEN_ON_START") {
                use tauri::Emitter;
                let handle = handle.clone();
                std::thread::spawn(move || {
                    let state: Arc<AppState> = (*handle.state::<Arc<AppState>>()).clone();
                    match open_any_path_blocking(&state, &path) {
                        Ok(OpenAnyOutcome::Pdf(result)) => {
                            // Tauri events are not replayed: the webview may
                            // not have registered its listener yet. Re-emit
                            // a few times; the frontend dedupes by doc id.
                            for _ in 0..12 {
                                let _ = handle.emit_to("main", "hippo:document-opened", &result);
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            }
                        }
                        Ok(OpenAnyOutcome::File(result)) => {
                            for _ in 0..12 {
                                let _ = handle.emit_to("main", "hippo:file-opened", &result);
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            }
                        }
                        Err(e) => eprintln!("[startup] HIPPO_OPEN_ON_START failed: {e}"),
                    }
                });
            }
            // The window is created hidden so the borderless shell never paints
            // an unstyled frame — and so it never paints at the config size
            // before the frontend applies the saved geometry/maximized
            // state. The frontend shows the window after restoring state;
            // this timer is only a fallback if the frontend never loads.
            let fallback_handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(4));
                if fallback_handle.state::<Arc<AppState>>().started_silent {
                    return;
                }
                if let Some(window) = fallback_handle.get_webview_window("main")
                    && !window.is_visible().unwrap_or(false)
                {
                    let _ = window.show();
                }
            });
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
        .register_asynchronous_uri_scheme_protocol("hippodoc", |ctx, _request, responder| {
            // Security: the requested URL path is ignored entirely — this
            // protocol only ever serves the single file `open_any` approved
            // and recorded in `current_file`, with its sniffed MIME type.
            let state = ctx.app_handle().state::<Arc<AppState>>();
            let shared: Arc<AppState> = (*state).clone();
            std::thread::spawn(move || {
                let current = shared.current_file.lock().unwrap().clone();
                let response = match current {
                    Some((path, mime)) => {
                        let too_big = std::fs::metadata(&path)
                            .map(|m| m.len() > MAX_IMAGE_BYTES)
                            .unwrap_or(true);
                        if too_big {
                            Response::builder()
                                .status(StatusCode::PAYLOAD_TOO_LARGE)
                                .body(Vec::new())
                                .unwrap()
                        } else {
                            match std::fs::read(&path) {
                                Ok(bytes) => Response::builder()
                                    .status(StatusCode::OK)
                                    .header(header::CONTENT_TYPE, mime)
                                    .header(header::CACHE_CONTROL, "no-store")
                                    .body(bytes)
                                    .unwrap(),
                                Err(_) => page_not_found(),
                            }
                        }
                    }
                    None => page_not_found(),
                };
                responder.respond(response);
            });
        })
        .register_asynchronous_uri_scheme_protocol("hippo-attach", |ctx, request, responder| {
            // Serves note attachments by validated filename from the
            // active workspace's attachments dir (never arbitrary paths).
            let state = ctx.app_handle().state::<Arc<AppState>>();
            let shared: Arc<AppState> = (*state).clone();
            let uri_path = request.uri().path().to_string();
            std::thread::spawn(move || {
                let filename = uri_path.rsplit('/').next().unwrap_or("").to_string();
                let response = if !valid_attachment_filename(&filename) {
                    page_not_found()
                } else {
                    let path = attachments_dir_of(&shared).join(&filename);
                    let mime = match filename.rsplit('.').next().unwrap_or("") {
                        "png" => "image/png",
                        "jpg" | "jpeg" => "image/jpeg",
                        "gif" => "image/gif",
                        "webp" => "image/webp",
                        _ => "application/octet-stream",
                    };
                    let too_big = std::fs::metadata(&path)
                        .map(|m| m.len() as usize > MAX_ATTACHMENT_BYTES + 4096)
                        .unwrap_or(true);
                    if too_big {
                        Response::builder()
                            .status(StatusCode::PAYLOAD_TOO_LARGE)
                            .body(Vec::new())
                            .unwrap()
                    } else {
                        match read_attachment_bytes(&shared, &filename) {
                            Ok(bytes) if bytes.len() <= MAX_ATTACHMENT_BYTES => Response::builder()
                                .status(StatusCode::OK)
                                .header(header::CONTENT_TYPE, mime)
                                .header(header::CACHE_CONTROL, "no-store")
                                .body(bytes)
                                .unwrap(),
                            Ok(_) => Response::builder()
                                .status(StatusCode::PAYLOAD_TOO_LARGE)
                                .body(Vec::new())
                                .unwrap(),
                            Err(_) => page_not_found(),
                        }
                    }
                };
                responder.respond(response);
            });
        })
        .on_window_event(|window, event| {
            // Close-to-tray, synchronously in Rust: hide immediately so
            // a close press can never be lost to the JS handler's async
            // flush. The frontend handler still runs (draft flush,
            // geometry persist) against the now-hidden window.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                let state = window.app_handle().state::<Arc<AppState>>();
                if state.close_to_tray_enabled.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            startup::get_started_silent,
            startup::set_tray_enabled,
            startup::reset_webview_zoom,
            startup::quit_app,
            reader::engine_status,
            reader::open_document,
            tools::set_tool_availability,
            tools::libreoffice_info,
            library::open_any_document,
            library::import_document,
            library::open_library_document,
            library::rename_document,
            library::list_jobs,
            library::preview_import,
            library::import_files,
            library::scan_import_folder,
            library::export_document,
            tools::tool_merge,
            tools::tool_split,
            tools::tool_organize,
            tools::tool_rotate,
            tools::tool_compress,
            tools::tool_cancel,
            tools::tool_temp_output_path,
            tools::import_tool_outputs,
            tools::tool_watermark,
            tools::tool_page_numbers,
            tools::tool_pdf_thumbnails,
            tools::tool_pdf_to_text,
            tools::tool_pdf_to_markdown,
            tools::tool_markdown_to_pdf,
            tools::tool_word_to_pdf,
            tools::tool_pptx_to_pdf,
            tools::tool_xlsx_to_pdf,
            tools::libreoffice_available,
            tools::tool_images_to_pdf,
            tools::tool_pdf_to_jpg,
            tools::tool_pdf_page_count,
            workspaces::ensure_workspace,
            workspaces::switch_workspace,
            workspaces::delete_workspace,
            vault::vault_status,
            vault::unlock_vault,
            vault::lock_vault,
            vault::encrypt_current_workspace,
            vault::change_vault_passphrase,
            vault::prepare_for_exit,
            reader::close_document,
            reader::get_document_info,
            reader::page_url,
            reader::tile_url,
            reader::set_render_epoch,
            reader::get_page_text_lines,
            reader::search_document,
            reader::save_reading_position,
            reader::get_reading_position,
            reader::list_recent,
            reader::list_annotations,
            reader::create_annotation,
            reader::update_annotation,
            reader::delete_annotation,
            reader::get_outline,
            reader::list_embedded_annotations,
            reader::ocr_status,
            reader::set_ocr_language,
            reader::list_bookmarks,
            reader::add_bookmark,
            reader::delete_bookmark,
            notes::create_note,
            notes::get_note,
            notes::list_notes,
            notes::ensure_document_note_id,
            notes::list_note_versions,
            notes::get_note_version,
            notes::save_note,
            notes::set_note_tags,
            notes::delete_note,
            notes::trash_note,
            notes::restore_note,
            notes::list_trashed_notes,
            attachments::save_attachment,
            attachments::import_attachment_file,
            notes::export_note,
            reader::list_all_documents,
            library::delete_document,
            library::list_library,
            library::document_thumbnail,
            pdf_export::export_annotated_pdf,
            library::trash_document,
            library::restore_document,
            library::empty_trash,
            library::rename_collection,
            library::rename_tag,
            library::search_library,
            library::search_facets,
            library::load_avatar,
            library::rebuild_search_index,
            library::verify_library_storage,
            library::export_bundle,
            library::import_bundle,
            library::create_collection,
            library::list_collections,
            library::delete_collection,
            library::add_document_to_collection,
            library::remove_document_from_collection,
            library::list_document_collections,
            library::create_tag,
            library::list_tags,
            library::delete_tag,
            library::add_tag_to_document,
            library::remove_tag_from_document,
            library::list_document_tags,
            library::get_document_page_text,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hippocodex");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::*;
    use std::path::Path;

    #[test]
    fn blob_gc_reclaims_files_and_tolerates_missing() {
        let dir = std::env::temp_dir().join("hippo-blob-gc-test");
        let _ = std::fs::remove_dir_all(&dir);
        let hash = "ab".repeat(32);
        let blob = blob_path(&dir, &hash);
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, b"bytes").unwrap();
        remove_blob_files(&dir, std::slice::from_ref(&hash));
        assert!(!blob.exists());
        // Missing blob: silent no-op, not an error.
        remove_blob_files(&dir, &[hash]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_avatar_validates_magic_and_size() {
        let dir = std::env::temp_dir().join("hippo-avatar-test");
        std::fs::create_dir_all(&dir).unwrap();
        // Minimal PNG signature + padding.
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&[0u8; 64]);
        let png_path = dir.join("a.png");
        std::fs::write(&png_path, &png).unwrap();
        let url = load_avatar(png_path.to_string_lossy().into_owned()).unwrap();
        assert!(url.starts_with("data:image/png;base64,"), "{url}");
        // GIF is not an accepted avatar format.
        let gif_path = dir.join("a.gif");
        std::fs::write(&gif_path, b"GIF89a........").unwrap();
        assert!(load_avatar(gif_path.to_string_lossy().into_owned()).is_err());
        // Oversized files are refused before reading.
        let big_path = dir.join("big.png");
        let mut big = png.clone();
        big.resize(MAX_AVATAR_BYTES as usize + 1, 0);
        std::fs::write(&big_path, &big).unwrap();
        assert!(load_avatar(big_path.to_string_lossy().into_owned()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn needs_indexing_logic() {
        use DocumentKind::*;
        assert!(needs_indexing(Pdf, false, 10, 0, true));
        assert!(needs_indexing(Pdf, false, 10, 4, true));
        assert!(!needs_indexing(Pdf, false, 10, 10, true));
        assert!(!needs_indexing(Pdf, true, 10, 0, true)); // password-protected
        assert!(!needs_indexing(Pdf, false, 0, 0, true)); // unknown page count
        assert!(!needs_indexing(Text, false, 1, 0, true));
        assert!(needs_indexing(Word, false, 1, 0, true)); // corpus backfill when import stored none
        assert!(!needs_indexing(Word, false, 1, 1, true));
        assert!(needs_indexing(Csv, false, 1, 0, true));
        assert!(needs_indexing(Xlsx, false, 1, 0, true));
        assert!(needs_indexing(Pptx, false, 10, 0, true)); // per-slide rows, like PDF pages
        assert!(!needs_indexing(Pptx, false, 10, 10, true));
        assert!(needs_indexing(Image, false, 1, 0, true)); // OCR indexing when available
        assert!(!needs_indexing(Image, false, 1, 0, false)); // no OCR build/tessdata: never queued
        assert!(!needs_indexing(Image, false, 1, 1, true));
        assert!(needs_indexing(Epub, false, 1, 0, true));
        assert!(needs_indexing(Html, false, 1, 0, true));
    }

    #[test]
    fn extract_pdf_texts_reads_synthetic_pdf() {
        // Minimal 2-page PDF (same builder shape as hippo-tools tests).
        let mut objects: Vec<String> = Vec::new();
        objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
        objects.push("<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_string());
        objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());
        for (i, word) in ["Alpha", "Beta"].iter().enumerate() {
            let content = format!("BT /F1 24 Tf 100 700 Td ({word} text) Tj ET");
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + i * 2
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                content
            ));
        }
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, obj));
        }
        let xref_pos = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
        pdf.push_str("0000000000 65535 f \n");
        for offset in &offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objects.len() + 1
        ));
        let path = std::env::temp_dir().join("hippo-indexer-test.pdf");
        std::fs::write(&path, pdf.as_bytes()).unwrap();
        let (pages, qualities) = extract_pdf_texts(&path, &|_| {}).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(pages.len(), 2);
        assert!(pages[0].1.contains("Alpha"), "{}", pages[0].1);
        assert!(pages[1].1.contains("Beta"), "{}", pages[1].1);
        assert_eq!(qualities.len(), 2);
        assert!(qualities.iter().all(|(_, q)| *q > 0.0));
    }

    #[test]
    fn resolver_finds_bundled_resource_dir_lib_first() {
        // Installed-bundle layout: the lib sits directly in the
        // Tauri resource dir and must win over dev fallbacks.
        if std::env::var_os("PDFIUM_LIB_PATH").is_some() {
            return; // env override intentionally outranks resources
        }
        let dir = std::env::temp_dir().join("hippo-pdfium-resource-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let candidate = dir.join("libpdfium.so");
        std::fs::write(&candidate, b"").unwrap();
        assert_eq!(resolve_pdfium_path_in(Some(&dir)), Some(candidate));
        let _ = std::fs::remove_dir_all(&dir);
    }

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
            let resolved = resolve_pdfium_path_in(None).expect("resolver should find libpdfium");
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
        let (key, is_tile) = parse_page_path("/abc123/3@1p5r2.png").unwrap();
        assert!(!is_tile);
        assert_eq!(key.doc_hash, "abc123");
        assert_eq!(key.page, 3);
        assert_eq!(key.bucket_scale(), 1.5);
        assert_eq!(key.rotation, 2);
        assert!(parse_page_path("/abc/3.png").is_none());
        let (p, e, tq) = parse_query("p=3&e=7");
        assert_eq!((p, e), (3, 7));
        assert!(tq.is_none());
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

#[cfg(test)]
mod file_tests {
    use super::*;
    use crate::library::*;
    use crate::workspaces::*;
    use std::path::Path;

    #[test]
    fn pptx_package_detection_and_model() {
        use std::io::Write as _;
        let zip_bytes = |entries: &[(&str, &[u8])]| {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap().into_inner()
        };
        let pres = br#"<?xml version="1.0"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="9144000" cy="5143500"/><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#;
        let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
        let slide = br#"<?xml version="1.0"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="457200" y="228600"/><a:ext cx="8229600" cy="1143000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="3200" b="1"/><a:t>Hello slides</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
        let bytes = zip_bytes(&[
            ("ppt/presentation.xml", pres),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", slide),
        ]);
        assert!(is_pptx_package(&bytes));
        let parsed = parse_zip_package(&bytes, Path::new("deck.pptx")).unwrap();
        assert_eq!(parsed.kind, DocumentKind::Pptx);
        assert!(parsed.corpus.contains("Hello slides"), "{}", parsed.corpus);
        let model = hippo_document::parse_pptx_model(&bytes).unwrap();
        assert_eq!(model.slides.len(), 1);
        assert_eq!(model.slides[0].title, "Hello slides");
        assert!((model.width - 720.0).abs() < 1.0, "{}", model.width);
    }

    #[test]
    fn open_any_pptx_populates_presentation_model() {
        let root =
            std::env::temp_dir().join(format!("hippo-pptx-open-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = test_state(&root);
        // Reuse the minimal deck from the detection test by rebuilding it.
        use std::io::Write as _;
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let pres = br#"<?xml version="1.0"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="9144000" cy="5143500"/><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#;
        let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
        let slide = br#"<?xml version="1.0"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="457200" y="228600"/><a:ext cx="8229600" cy="1143000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="3200" b="1"/><a:t>Hello slides</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
        for (name, data) in [
            ("ppt/presentation.xml", pres.as_slice()),
            ("ppt/_rels/presentation.xml.rels", rels.as_slice()),
            ("ppt/slides/slide1.xml", slide.as_slice()),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        let path = root.join("deck.pptx");
        std::fs::write(&path, &bytes).unwrap();
        let canonical = path.canonicalize().unwrap();
        let result = open_any_blocking(&state, &canonical).unwrap();
        assert_eq!(result.kind, DocumentKind::Pptx);
        let model = result
            .presentation
            .expect("presentation model must be populated");
        assert_eq!(model.slides.len(), 1);
        assert_eq!(model.slides[0].title, "Hello slides");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sniff_magic_wins_over_extension() {
        assert!(matches!(sniff_kind(b"%PDF-1.7 rest"), Sniffed::Pdf));
        assert!(matches!(sniff_kind(b"PK\x03\x04rest"), Sniffed::Zip));
        assert_eq!(kind_for_path(Path::new("report.docx")), DocumentKind::Word);
        assert!(matches!(
            sniff_kind(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
            Sniffed::Image { format: "PNG", .. }
        ));
        assert!(matches!(
            sniff_kind(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Sniffed::Image { format: "JPEG", .. }
        ));
        assert!(matches!(
            sniff_kind(b"GIF89a...."),
            Sniffed::Image { format: "GIF", .. }
        ));
        assert!(matches!(
            sniff_kind(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Sniffed::Image { format: "WebP", .. }
        ));
        assert!(matches!(
            sniff_kind(b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>"),
            Sniffed::Svg
        ));
        assert!(matches!(
            sniff_kind(b"  <svg viewBox=\"0 0 1 1\"/>"),
            Sniffed::Svg
        ));
        assert!(matches!(sniff_kind(b"plain text here"), Sniffed::Text));
        // A text file merely starting with the letters BM is not a BMP:
        // the DIB header size field must be plausible.
        assert!(matches!(
            sniff_kind(b"BM this is just text, honest"),
            Sniffed::Text
        ));
    }

    #[test]
    fn png_gif_bmp_dimensions() {
        let mut png = vec![0u8; 24];
        png[0..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&800u32.to_be_bytes());
        png[20..24].copy_from_slice(&600u32.to_be_bytes());
        assert_eq!(png_dimensions(&png), Some((800, 600)));

        let mut gif = vec![0u8; 10];
        gif[0..6].copy_from_slice(b"GIF89a");
        gif[6..8].copy_from_slice(&320u16.to_le_bytes());
        gif[8..10].copy_from_slice(&200u16.to_le_bytes());
        assert_eq!(gif_dimensions(&gif), Some((320, 200)));

        let mut bmp = vec![0u8; 54];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&1024i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-768i32).to_le_bytes());
        assert_eq!(bmp_dimensions(&bmp), Some((1024, 768)));
    }

    #[test]
    fn webp_dimensions_variants() {
        // VP8X: 24-bit LE (value-1) canvas size at offset 24.
        let mut x = vec![0u8; 30];
        x[0..4].copy_from_slice(b"RIFF");
        x[8..12].copy_from_slice(b"WEBP");
        x[12..16].copy_from_slice(b"VP8X");
        x[24] = 99; // width-1 = 99 -> 100
        x[27] = 49; // height-1 = 49 -> 50
        assert_eq!(webp_dimensions(&x), Some((100, 50)));

        // VP8L: 0x2F signature then 14-bit fields.
        let mut l = vec![0u8; 25];
        l[12..16].copy_from_slice(b"VP8L");
        l[20] = 0x2F;
        let v: u32 = 63 | (41 << 14);
        l[21..25].copy_from_slice(&v.to_le_bytes());
        assert_eq!(webp_dimensions(&l), Some((64, 42)));

        // VP8 (lossy): start code then 14-bit dimensions.
        let mut y = vec![0u8; 30];
        y[12..16].copy_from_slice(b"VP8 ");
        y[23..26].copy_from_slice(&[0x9D, 0x01, 0x2A]);
        y[26..28].copy_from_slice(&640u16.to_le_bytes());
        y[28..30].copy_from_slice(&480u16.to_le_bytes());
        assert_eq!(webp_dimensions(&y), Some((640, 480)));
    }

    #[test]
    fn jpeg_dimensions_skip_segments() {
        // SOI, APP0 segment, then SOF0 (640x480).
        let mut jpg = vec![0xFF, 0xD8];
        jpg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]); // APP0, len 16
        jpg.extend_from_slice(&[0u8; 14]);
        jpg.extend_from_slice(&[0xFF, 0xC0]); // SOF0
        jpg.extend_from_slice(&[0x00, 0x11, 0x08]); // len, precision
        jpg.extend_from_slice(&480u16.to_be_bytes());
        jpg.extend_from_slice(&640u16.to_be_bytes());
        assert_eq!(jpeg_dimensions(&jpg), Some((640, 480)));
        assert_eq!(jpeg_dimensions(&[0xFF, 0xD8, 0xFF, 0xD9]), None);
    }

    #[test]
    fn language_mapping() {
        assert_eq!(language_for_path(Path::new("main.rs")), Some("rust"));
        assert_eq!(language_for_path(Path::new("app.tsx")), Some("typescript"));
        assert_eq!(language_for_path(Path::new("notes.md")), None);
        assert_eq!(language_for_path(Path::new("Makefile")), Some("makefile"));
    }

    #[test]
    fn collect_import_folder_recurses_and_filters() {
        let root =
            std::env::temp_dir().join(format!("hippo-folder-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let nested = root.join("sub").join("deep");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("a.pdf"), b"%PDF-").unwrap();
        std::fs::write(root.join("b.exe"), b"MZ").unwrap();
        std::fs::write(root.join("sub").join("c.md"), b"# hi").unwrap();
        std::fs::write(nested.join("d.PNG"), b"png").unwrap();
        std::fs::write(nested.join("e.txt"), b"text").unwrap();

        let found = collect_import_folder(&root).unwrap();
        let names: Vec<String> = found
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect();
        assert_eq!(names, vec!["a.pdf", "c.md", "d.PNG", "e.txt"]);
        assert!(collect_import_folder(&root.join("a.pdf")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn test_state(root: &Path) -> Arc<AppState> {
        let blobs = root.join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let cache = root.join("pages");
        std::fs::create_dir_all(&cache).unwrap();
        let l1: engine::SharedL1 = Arc::new(Mutex::new(hippo_document::LruCache::new(
            engine::L1_BUDGET_BYTES,
        )));
        let tile_l1: engine::SharedTileL1 = Arc::new(Mutex::new(hippo_document::LruCache::new(
            engine::TILE_L1_BUDGET_BYTES,
        )));
        let worker =
            engine::spawn_worker(hippo_document::PdfEngine::new(), l1.clone(), cache.clone());
        Arc::new(AppState {
            worker,
            l1,
            tile_l1,
            storage: Mutex::new(hippo_storage::Storage::in_memory().unwrap()),
            searcher: Mutex::new(InMemorySearcher::default()),
            cache_pages_dir: cache,
            data_dir: root.to_path_buf(),
            blobs_dir: Mutex::new(blobs),
            tessdata_dir: None,
            workspace_id: Mutex::new("default".to_string()),
            current_file: Mutex::new(None),
            index_queue: Mutex::new(std::collections::VecDeque::new()),
            vault_locked: Mutex::new(false),
            vault_keys: Mutex::new(std::collections::HashMap::new()),
            open_document_id: Mutex::new(None),
            info: Mutex::new(None),
            epoch: AtomicU64::new(0),
            started_silent: false,
            close_to_tray_enabled: AtomicBool::new(false),
            convert_pptx_on_import: AtomicBool::new(true),
            pptx_tool_enabled: AtomicBool::new(true),
            xlsx_tool_enabled: AtomicBool::new(true),
            word_libreoffice_preferred: AtomicBool::new(true),
        })
    }

    #[test]
    fn image_preview_and_import_dedupes_by_hash() {
        let root = std::env::temp_dir().join(format!("hippo-import-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // Minimal PNG: signature + IHDR (2x2) header bytes are all the
        // sniffer/dimension parser need.
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        let path = root.join("tiny.png");
        std::fs::write(&path, &png).unwrap();

        let state = test_state(&root);
        let preview = preview_one(&state, path.to_str().unwrap());
        assert_eq!(preview.status, "new");
        assert_eq!(preview.kind, Some(DocumentKind::Image));

        let (id, inserted) = import_to_library(&state, &path, None).unwrap();
        assert!(inserted);
        let row = state
            .storage
            .lock()
            .unwrap()
            .get_document_by_hash(&id)
            .unwrap()
            .expect("row exists after import");
        assert_eq!(row.original_name, "tiny.png");
        assert!(blob_path(&blobs_dir_of(&state), &id).exists());

        let preview2 = preview_one(&state, path.to_str().unwrap());
        assert_eq!(preview2.status, "exists");
        let (id2, inserted2) = import_to_library(&state, &path, None).unwrap();
        assert_eq!(id2, id);
        assert!(!inserted2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn markdown_import_registers_linked_note_and_delete_cascades() {
        let root = std::env::temp_dir().join(format!("hippo-mdnote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = test_state(&root);
        let path = root.join("hello.md");
        std::fs::write(&path, "# Hello\n\nbody text\n").unwrap();

        let (id, inserted) = import_to_library(&state, &path, None).unwrap();
        assert!(inserted);
        let note_id = {
            let storage = state.storage.lock().unwrap();
            let note = storage
                .get_note_by_document(&id)
                .unwrap()
                .expect("markdown import registers a linked note");
            assert_eq!(note.title, "Hello");
            assert!(note.body.contains("body text"));
            note.id
        };

        // Standardized lifecycle: deleting the linked note deletes the
        // pair (note and library document together), so there is no
        // document left for backfill to heal from.
        {
            let mut storage = state.storage.lock().unwrap();
            storage.delete_note(&note_id).unwrap();
            assert!(storage.get_note_by_document(&id).unwrap().is_none());
            assert!(storage.get_document_by_hash(&id).unwrap().is_none());
        }
        backfill_document_notes(&state);
        let storage = state.storage.lock().unwrap();
        assert!(storage.get_note_by_document(&id).unwrap().is_none());
        assert!(storage.get_document_by_hash(&id).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn vault_encrypt_lock_unlock_round_trip() {
        let root = std::env::temp_dir().join(format!("hippo-vault-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = test_state(&root);
        // Point the state at the real workspace layout activate uses.
        let (db_path, ws_blobs) = workspace_paths(&root, "default");
        std::fs::create_dir_all(&ws_blobs).unwrap();
        *state.blobs_dir.lock().unwrap() = ws_blobs.clone();

        let path = root.join("notes.txt");
        std::fs::write(&path, b"hello vault").unwrap();
        let (id, inserted) = import_to_library(&state, &path, None).unwrap();
        assert!(inserted);
        let blob = blob_path(&ws_blobs, &id);
        assert_eq!(std::fs::read(&blob).unwrap(), b"hello vault");

        // Encrypt the workspace in place (envelope first, then activate).
        let (envelope, key) =
            hippo_storage::vault::VaultKeyEnvelope::create("correct horse battery staple").unwrap();
        write_vault_envelope(&root, "default", &envelope).unwrap();
        state
            .vault_keys
            .lock()
            .unwrap()
            .insert("default".to_string(), key);
        activate_workspace(&state, "default").unwrap();

        assert!(!vault_is_locked(&state));
        assert!(hippo_storage::database_is_encrypted(&db_path));
        let raw = std::fs::read(&blob).unwrap();
        assert!(hippo_storage::vault::is_encrypted_blob(&raw));
        assert_eq!(read_blob_bytes(&state, &id).unwrap(), b"hello vault");

        // Lock: keys wiped, placeholder storage, blob unreadable.
        state.vault_keys.lock().unwrap().clear();
        swap_placeholder_storage(&state);
        *state.vault_locked.lock().unwrap() = true;
        assert!(read_blob_bytes(&state, &id).is_err());

        // Wrong passphrase cannot unlock; the right one resumes.
        let envelope = read_vault_envelope(&root, "default").unwrap();
        assert!(envelope.unlock("wrong passphrase......").is_err());
        let key = envelope.unlock("correct horse battery staple").unwrap();
        state
            .vault_keys
            .lock()
            .unwrap()
            .insert("default".to_string(), key);
        activate_workspace(&state, "default").unwrap();
        assert!(!vault_is_locked(&state));
        assert_eq!(read_blob_bytes(&state, &id).unwrap(), b"hello vault");

        let _ = std::fs::remove_dir_all(&root);
    }
}
