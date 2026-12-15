//! Hippocodex desktop shell (Tauri 2).
//!
//! Thin adapter over the Rust crates. PDFium work runs on a dedicated
//! worker thread (`engine.rs`) fed by a priority queue; rendered pages are
//! served to the webview over the async `pdfpage://` custom protocol from
//! an in-memory LRU + disk cache (no base64 over IPC).

mod bundle;
mod engine;
mod tools;

use engine::{CacheKey, SharedL1, WorkerHandle};
use hippo_core::*;
use hippo_document::PdfEngine;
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
}

#[derive(Clone, Serialize)]
pub struct OpenResult {
    pub info: DocumentInfo,
    pub position: Option<ReadingPosition>,
    /// True when the document lives in the library (managed copy);
    /// false for external previews not yet imported.
    pub in_library: bool,
}

fn blobs_dir_of(state: &AppState) -> PathBuf {
    state.blobs_dir.lock().unwrap().clone()
}

/// SHA-256 hex of a file's bytes (streamed). The library identity of a
/// document is this hash; `None` on any IO error.
pub fn hash_of_file(source: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(source).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hex_lower(&hasher.finalize()))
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

/// Content-addressed blob store: stream-hash `source` (SHA-256) and copy it
/// to `blobs_dir/{hh}/{hash}.pdf` unless that copy already exists. Returns
/// the hex hash. The source file is only ever read, never modified.
/// Best-effort: any IO failure returns None and the document simply stays
/// in linked mode.
pub fn ensure_blob(blobs_dir: &Path, source: &Path) -> Option<String> {
    let source_len = std::fs::metadata(source).ok()?.len();
    let hash = hash_of_file(source)?;
    let dest = blob_path(blobs_dir, &hash);
    let dest_ok = std::fs::metadata(&dest)
        .map(|m| m.len() == source_len)
        .unwrap_or(false);
    if dest_ok {
        return Some(hash);
    }
    let shard = dest.parent()?;
    std::fs::create_dir_all(shard).ok()?;
    let temp = shard.join(format!("{hash}.bin.part"));
    let copied = std::fs::copy(source, &temp).ok()?;
    if copied != source_len {
        let _ = std::fs::remove_file(&temp);
        return None;
    }
    std::fs::rename(&temp, &dest).ok()?;
    Some(hash)
}

/// `blobs_dir/{hash[0..2]}/{hash}.bin` for a 64-char hex hash. The
/// extension is content-agnostic: blobs may hold any document kind, and
/// the kind is recovered by magic-byte sniffing at open time.
pub fn blob_path(blobs_dir: &Path, hash: &str) -> PathBuf {
    let shard = hash.get(..2).unwrap_or("zz");
    blobs_dir.join(shard).join(format!("{hash}.bin"))
}

/// Content hash when `path` is a managed blob file (`<64-hex>.bin`);
/// library opens pass blob paths whose *encrypted* bytes hash to
/// something else entirely in a vault, so the filename is the identity.
fn blob_hash_of_path(path: &Path) -> Option<String> {
    if is_blob_file_name(path) {
        path.file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|s| s.to_string())
    } else {
        None
    }
}

fn vault_is_locked(state: &AppState) -> bool {
    *state.vault_locked.lock().unwrap()
}

fn vault_key_for(state: &AppState, workspace_id: &str) -> Option<[u8; 32]> {
    state
        .vault_keys
        .lock()
        .unwrap()
        .get(workspace_id)
        .map(|k| **k)
}

/// `(workspace_id, data_key)` for the active workspace when it is an
/// unlocked vault; `None` for plain workspaces and locked vaults.
fn active_vault(state: &AppState) -> Option<(String, [u8; 32])> {
    let workspace_id = state.workspace_id.lock().unwrap().clone();
    vault_key_for(state, &workspace_id).map(|key| (workspace_id, key))
}

fn vault_json_path(data_dir: &Path, workspace_id: &str) -> PathBuf {
    data_dir
        .join("workspaces")
        .join(workspace_id)
        .join("vault.json")
}

fn read_vault_envelope(
    data_dir: &Path,
    workspace_id: &str,
) -> Option<hippo_storage::VaultKeyEnvelope> {
    let text = std::fs::read_to_string(vault_json_path(data_dir, workspace_id)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_vault_envelope(
    data_dir: &Path,
    workspace_id: &str,
    envelope: &hippo_storage::VaultKeyEnvelope,
) -> Result<(), String> {
    let path = vault_json_path(data_dir, workspace_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(envelope).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.part");
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| e.to_string())
}

/// Decrypted-blob scratch dir (PDF engine opens by path, so vault
/// blobs are decrypted here for the session and wiped on lock/switch).
fn vault_temp_dir(state: &AppState) -> PathBuf {
    state
        .cache_pages_dir
        .parent()
        .unwrap_or(&state.cache_pages_dir)
        .join("vault-temp")
}

fn clear_vault_temp(state: &AppState) {
    let dir = vault_temp_dir(state);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Cheap HCBL sniff: reads at most one header (29 bytes), never the
/// whole file — used on hot paths that only need the encrypted bit.
fn file_is_encrypted_blob(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 29];
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return false,
        }
    }
    hippo_storage::vault::is_encrypted_blob(&buf[..filled])
}

/// Read a managed blob's plaintext bytes (decrypting when the active
/// workspace is an unlocked vault; HCBL files without a key are an
/// error, never silently served as ciphertext).
pub fn read_blob_bytes(state: &Arc<AppState>, hash: &str) -> Result<Vec<u8>, String> {
    let path = blob_path(&blobs_dir_of(state), hash);
    let bytes = std::fs::read(&path)
        .map_err(|e| format!("the library copy of this document is missing ({e})"))?;
    if hippo_storage::vault::is_encrypted_blob(&bytes) {
        let Some((workspace_id, key)) = active_vault(state) else {
            return Err("the vault is locked".to_string());
        };
        let plain = hippo_storage::vault::decrypt_document_blob(&key, &workspace_id, hash, &bytes)
            .map_err(|e| e.to_string())?;
        Ok(plain.to_vec())
    } else {
        Ok(bytes)
    }
}

pub fn read_blob_bytes_capped(
    state: &Arc<AppState>,
    hash: &str,
    cap: u64,
) -> Result<Vec<u8>, String> {
    let bytes = read_blob_bytes(state, hash)?;
    if bytes.len() as u64 > cap {
        return Err(format!(
            "file is too large ({} bytes, max {cap})",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Store plaintext bytes as a managed blob (encrypting when the
/// active workspace is an unlocked vault). Atomic temp+rename.
pub fn write_blob_bytes(state: &Arc<AppState>, hash: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = blob_path(&blobs_dir_of(state), hash);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let payload: Vec<u8> = match active_vault(state) {
        Some((workspace_id, key)) => {
            hippo_storage::vault::encrypt_document_blob(&key, &workspace_id, hash, bytes)
                .map_err(|e| e.to_string())?
        }
        None => bytes.to_vec(),
    };
    if let Ok(existing) = std::fs::read(&dest)
        && existing == payload
    {
        return Ok(());
    }
    let temp = dest.with_extension("bin.part");
    std::fs::write(&temp, &payload).map_err(|e| format!("cannot write library copy: {e}"))?;
    std::fs::rename(&temp, &dest).map_err(|e| format!("cannot write library copy: {e}"))?;
    Ok(())
}

/// Copy `source` into the managed blob store under its content hash,
/// encrypting when the active workspace is an unlocked vault. A
/// source that already *is* a managed blob (library opens) resolves
/// to its filename hash without touching bytes.
fn ensure_blob_state(state: &Arc<AppState>, source: &Path) -> Option<String> {
    let blobs = blobs_dir_of(state);
    if source.starts_with(&blobs)
        && source.exists()
        && let Some(hash) = blob_hash_of_path(source)
    {
        return Some(hash);
    }
    let hash = hash_of_file(source)?;
    let dest = blob_path(&blobs, &hash);
    if dest.exists() {
        let source_len = std::fs::metadata(source).ok()?.len();
        let dest_len = std::fs::metadata(&dest).ok()?.len();
        if dest_len == source_len {
            return Some(hash);
        }
        if file_is_encrypted_blob(&dest) && active_vault(state).is_some() {
            return Some(hash);
        }
    }
    if active_vault(state).is_some() {
        let bytes = std::fs::read(source).ok()?;
        write_blob_bytes(state, &hash, &bytes).ok()?;
        Some(hash)
    } else {
        ensure_blob(&blobs, source)
    }
}

/// A path the PDF engine (and lopdf indexer) can open for a managed
/// blob: the blob itself for plain workspaces, a session-scoped
/// decrypted temp copy for vaults.
fn resolve_readable_blob_path(state: &Arc<AppState>, hash: &str) -> Result<PathBuf, String> {
    let blob = blob_path(&blobs_dir_of(state), hash);
    let Some((workspace_id, key)) = active_vault(state) else {
        return Ok(blob);
    };
    if !file_is_encrypted_blob(&blob) {
        return Ok(blob);
    }
    let dir = vault_temp_dir(state);
    let temp = dir.join(format!("{hash}.bin"));
    if temp.exists() {
        return Ok(temp);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let raw = std::fs::read(&blob)
        .map_err(|e| format!("the library copy of this document is missing ({e})"))?;
    if !temp.exists() {
        let plain = hippo_storage::vault::decrypt_document_blob(&key, &workspace_id, hash, &raw)
            .map_err(|e| e.to_string())?;
        std::fs::write(&temp, &*plain).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(temp)
}

/// Read an attachment's plaintext bytes (decrypting in vaults;
/// context is the stored filename).
pub fn read_attachment_bytes(state: &Arc<AppState>, name: &str) -> Result<Vec<u8>, String> {
    let path = attachments_dir_of(state).join(name);
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    if hippo_storage::vault::is_encrypted_blob(&bytes) {
        let Some((workspace_id, key)) = active_vault(state) else {
            return Err("the vault is locked".to_string());
        };
        let plain =
            hippo_storage::vault::decrypt_blob(&key, &workspace_id, name.as_bytes(), &bytes)
                .map_err(|e| e.to_string())?;
        Ok(plain.to_vec())
    } else {
        Ok(bytes)
    }
}

/// Store attachment plaintext bytes (encrypting in vaults).
pub fn write_attachment_bytes(
    state: &Arc<AppState>,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let dir = attachments_dir_of(state);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let payload: Vec<u8> = match active_vault(state) {
        Some((workspace_id, key)) => {
            hippo_storage::vault::encrypt_blob(&key, &workspace_id, name.as_bytes(), bytes)
                .map_err(|e| e.to_string())?
        }
        None => bytes.to_vec(),
    };
    let temp = dir.join(format!("{name}.part"));
    std::fs::write(&temp, &payload).map_err(|e| format!("cannot write attachment: {e}"))?;
    std::fs::rename(&temp, dir.join(name)).map_err(|e| format!("cannot write attachment: {e}"))?;
    Ok(())
}

/// True for content-addressed blob file names (`<64-hex>.bin`).
fn is_blob_file_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| {
            n.len() == 68 && n.ends_with(".bin") && n[..64].chars().all(|c| c.is_ascii_hexdigit())
        })
        .unwrap_or(false)
}

/// Whether a document still needs background text indexing: a PDF with
/// a known page count, not password-protected, whose stored page texts
/// do not yet cover every page — or a corpus-format document (Word,
/// CSV, Excel, PowerPoint, EPUB, HTML) with no stored corpus row yet.
/// Corpus formats index at import; this backfills rows that arrived
/// without one (bundles) instead of assuming.
fn needs_indexing(
    kind: DocumentKind,
    needs_password: bool,
    page_count: u32,
    stored_texts: usize,
) -> bool {
    if needs_password {
        return false;
    }
    match kind {
        DocumentKind::Pdf => page_count > 0 && stored_texts != page_count as usize,
        DocumentKind::Word
        | DocumentKind::Csv
        | DocumentKind::Xlsx
        | DocumentKind::Pptx
        | DocumentKind::Epub
        | DocumentKind::Html => stored_texts == 0,
        _ => false,
    }
}

/// Queue documents for background indexing (deduplicated).
fn enqueue_index(state: &Arc<AppState>, ids: impl IntoIterator<Item = String>) {
    let mut queue = state.index_queue.lock().unwrap();
    for id in ids {
        if !queue.contains(&id) {
            queue.push_back(id);
        }
    }
}

/// Queue every library document whose stored texts are incomplete.
fn scan_unindexed(state: &Arc<AppState>) {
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
                d.deleted_at_unix.is_none()
                    && needs_indexing(
                        d.kind,
                        d.needs_password,
                        d.page_count,
                        storage.count_page_texts(&d.id).unwrap_or(0),
                    )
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
type ExtractedTexts = (Vec<(u32, String)>, Vec<(u32, f64)>);

fn extract_pdf_texts(path: &Path, on_progress: &dyn Fn(usize)) -> Result<ExtractedTexts, String> {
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
fn index_document_blocking(state: &Arc<AppState>, id: &str) {
    if vault_is_locked(state) {
        return;
    }
    let (page_count, blob, kind, original_name) = {
        let storage = state.storage.lock().unwrap();
        let Some(doc) = storage.get_document_by_hash(id).ok().flatten() else {
            return;
        };
        if !needs_indexing(
            doc.kind,
            doc.needs_password,
            doc.page_count,
            storage.get_page_texts(id).map(|t| t.len()).unwrap_or(0),
        ) {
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
fn indexer_loop(state: Arc<AppState>) {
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

/// Reclaim blob files for permanently deleted documents. Document ids
/// are content hashes with exactly one row per hash, so once the row
/// is gone no library entry can reference the blob. Best-effort: a
/// missing/unremovable file is left for the next sweep, never fatal.
fn remove_blob_files(blobs_dir: &Path, ids: &[String]) {
    for id in ids {
        let path = blob_path(blobs_dir, id);
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("[storage] could not reclaim blob {}: {e}", path.display());
        }
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

// ---------------------------------------------------------------------------
// Non-PDF documents (Phase 1.3): magic-byte sniffing wins over extensions.
// Reads are bounded, paths must canonicalise to a regular file, and the
// `hippodoc://` protocol only ever serves the one file `open_any` approved.
// ---------------------------------------------------------------------------

pub const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// Office/EPUB packages are ZIPs; the guarded parser additionally caps
/// declared/inflated sizes before anything is inflated.
pub const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize)]
pub struct ExifInfo {
    pub date_time: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct OpenFileResult {
    pub kind: DocumentKind,
    /// Canonical source path for external previews; the opaque library
    /// document id (content hash) for managed documents.
    pub path: String,
    pub document_id: String,
    pub in_library: bool,
    pub title: Option<String>,
    pub language: Option<String>,
    pub text: Option<String>,
    pub format: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub file_size: u64,
    pub exif: Option<ExifInfo>,
    /// Word (.docx)/PowerPoint/EPUB/HTML text blocks; empty for other kinds.
    #[serde(default)]
    pub word_blocks: Vec<WordBlock>,
    /// Spreadsheet/CSV table cells; `None` for every other kind.
    #[serde(default)]
    pub table: Option<TableData>,
}

enum Sniffed {
    Pdf,
    Image {
        mime: &'static str,
        format: &'static str,
    },
    Svg,
    Text,
    /// PK ZIP container (Word/Excel/PowerPoint/EPUB packages; routed by
    /// content in `parse_zip_package`, rejected if none parse).
    Zip,
}

fn sniff_kind(head: &[u8]) -> Sniffed {
    if head.starts_with(b"%PDF-") {
        return Sniffed::Pdf;
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Sniffed::Zip;
    }
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Sniffed::Image {
            mime: "image/png",
            format: "PNG",
        };
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Sniffed::Image {
            mime: "image/jpeg",
            format: "JPEG",
        };
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Sniffed::Image {
            mime: "image/gif",
            format: "GIF",
        };
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Sniffed::Image {
            mime: "image/webp",
            format: "WebP",
        };
    }
    if head.len() >= 18
        && head.starts_with(b"BM")
        && matches!(u32_le(head, 14), Some(12 | 40 | 56 | 108 | 124))
    {
        return Sniffed::Image {
            mime: "image/bmp",
            format: "BMP",
        };
    }
    // SVG is textual XML; only a leading prolog/root counts as an image.
    let start = if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let rest = &head[start..];
    let trimmed: &[u8] = {
        let mut s = 0;
        while s < rest.len() && matches!(rest[s], b' ' | b'\t' | b'\r' | b'\n') {
            s += 1;
        }
        &rest[s..]
    };
    let window_end = trimmed.len().min(512);
    let window = String::from_utf8_lossy(&trimmed[..window_end]).to_ascii_lowercase();
    if window.starts_with("<svg") || (window.starts_with("<?xml") && window.contains("<svg")) {
        return Sniffed::Svg;
    }
    Sniffed::Text
}

/// A parsed ZIP/text document package: viewer payload plus the plain
/// corpus text stored for library search as one page-0 row.
struct ParsedDocument {
    kind: DocumentKind,
    blocks: Vec<WordBlock>,
    table: Option<TableData>,
    corpus: String,
}

fn corpus_parser_version(kind: DocumentKind) -> Option<&'static str> {
    match kind {
        DocumentKind::Word => Some(hippo_storage::WORD_PARSER_VERSION),
        DocumentKind::Csv => Some(hippo_storage::CSV_PARSER_VERSION),
        DocumentKind::Xlsx => Some(hippo_storage::XLSX_PARSER_VERSION),
        DocumentKind::Pptx => Some(hippo_storage::PPTX_PARSER_VERSION),
        DocumentKind::Epub => Some(hippo_storage::EPUB_PARSER_VERSION),
        DocumentKind::Html => Some(hippo_storage::HTML_PARSER_VERSION),
        _ => None,
    }
}

fn is_corpus_kind(kind: DocumentKind) -> bool {
    corpus_parser_version(kind).is_some()
}

fn read_bounded(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > max_bytes {
        return Err(format!("{label} is too large (max {max_bytes} bytes)"));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open file: {e}"))?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read file: {e}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("{label} is too large (max {max_bytes} bytes)"));
    }
    Ok(bytes)
}

fn decode_utf8_text(bytes: Vec<u8>) -> Result<String, String> {
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return Err(
            "this file contains binary data, not text — it cannot be opened as a document"
                .to_string(),
        );
    }
    let stripped = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes[3..].to_vec()
    } else {
        bytes
    };
    String::from_utf8(stripped).map_err(|_| "this file is not valid UTF-8 text".to_string())
}

fn table_has_text(table: &TableData) -> bool {
    table
        .sheets
        .iter()
        .flat_map(|s| s.rows.iter())
        .flat_map(|r| r.iter())
        .any(|c| !c.trim().is_empty())
}

fn try_parse_package_kind(bytes: &[u8], kind: DocumentKind) -> Result<ParsedDocument, String> {
    match kind {
        DocumentKind::Word => {
            let blocks = hippo_document::parse_docx(bytes)?;
            if blocks.is_empty() {
                return Err("this Word document contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        DocumentKind::Xlsx => {
            let table = hippo_document::parse_xlsx(bytes)?;
            if !table_has_text(&table) {
                return Err("this Excel document contains no readable cells".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::table_to_text(&table),
                blocks: Vec::new(),
                table: Some(table),
            })
        }
        DocumentKind::Pptx => {
            let blocks = hippo_document::parse_pptx(bytes)?;
            if blocks.is_empty() {
                return Err("this PowerPoint document contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        DocumentKind::Epub => {
            let blocks = hippo_document::parse_epub(bytes)?;
            if blocks.is_empty() {
                return Err("this EPUB contains no readable text".to_string());
            }
            Ok(ParsedDocument {
                kind,
                corpus: hippo_document::blocks_to_text(&blocks),
                blocks,
                table: None,
            })
        }
        _ => Err("unsupported document package".to_string()),
    }
}

/// Parse a ZIP package by content. The hint path's extension only
/// chooses the *first* parser tried; every other supported package
/// parser is attempted before the file is rejected, so misnamed files
/// still open as what they actually are.
fn parse_zip_package(bytes: &[u8], hint: &Path) -> Result<ParsedDocument, String> {
    let extension = hint
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let primary = match extension.as_str() {
        "xlsx" => DocumentKind::Xlsx,
        "pptx" => DocumentKind::Pptx,
        "epub" => DocumentKind::Epub,
        _ => DocumentKind::Word,
    };
    let mut attempts = vec![primary];
    for kind in [
        DocumentKind::Word,
        DocumentKind::Xlsx,
        DocumentKind::Pptx,
        DocumentKind::Epub,
    ] {
        if !attempts.contains(&kind) {
            attempts.push(kind);
        }
    }
    let mut first_error: Option<String> = None;
    for kind in attempts {
        match try_parse_package_kind(bytes, kind) {
            Ok(parsed) => return Ok(parsed),
            Err(e) => {
                if first_error.is_none() {
                    first_error = Some(e);
                }
            }
        }
    }
    Err(first_error.unwrap_or_else(|| {
        "this file is not a readable Word, Excel, PowerPoint, or EPUB document".to_string()
    }))
}

fn parse_csv_document(text: &str, hint: &Path) -> ParsedDocument {
    let is_tsv = hint
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
    let table = if is_tsv {
        hippo_document::parse_csv(text, '\t')
    } else {
        hippo_document::parse_csv_auto(text)
    };
    ParsedDocument {
        kind: DocumentKind::Csv,
        corpus: hippo_document::table_to_text(&table),
        blocks: Vec::new(),
        table: Some(table),
    }
}

/// Extract the search corpus from document bytes. `hint` supplies
/// the original filename (CSV delimiters and HTML routing need it).
fn extract_corpus_from_bytes(bytes: &[u8], hint: &Path) -> Result<(DocumentKind, String), String> {
    let head = &bytes[..bytes.len().min(512)];
    match sniff_kind(head) {
        Sniffed::Zip => {
            if bytes.len() as u64 > MAX_PACKAGE_BYTES {
                return Err(format!(
                    "document package is too large (max {MAX_PACKAGE_BYTES} bytes)"
                ));
            }
            let parsed = parse_zip_package(bytes, hint)?;
            Ok((parsed.kind, parsed.corpus))
        }
        Sniffed::Text => {
            let hint_kind = kind_for_path(hint);
            if !matches!(hint_kind, DocumentKind::Csv | DocumentKind::Html) {
                return Err("document kind has no text corpus".to_string());
            }
            if bytes.len() as u64 > MAX_TEXT_BYTES {
                return Err(format!(
                    "text file is too large (max {MAX_TEXT_BYTES} bytes)"
                ));
            }
            let text = decode_utf8_text(bytes.to_vec())?;
            let parsed = if hint_kind == DocumentKind::Csv {
                parse_csv_document(&text, hint)
            } else {
                let blocks = hippo_document::parse_html_blocks(&text);
                ParsedDocument {
                    kind: DocumentKind::Html,
                    corpus: hippo_document::blocks_to_text(&blocks),
                    blocks,
                    table: None,
                }
            };
            if parsed.corpus.trim().is_empty() {
                return Err("this document contains no readable text".to_string());
            }
            Ok((parsed.kind, parsed.corpus))
        }
        _ => Err("document kind has no text corpus".to_string()),
    }
}

/// [`extract_corpus_from_bytes`] for a plain file on disk (batch
/// import of picked files). Background backfill reads blob bytes
/// through the vault-aware [`read_blob_bytes`] instead.
fn extract_corpus_text(path: &Path, hint: &Path) -> Result<(DocumentKind, String), String> {
    let bytes = read_bounded(path, MAX_PACKAGE_BYTES, "document package")?;
    extract_corpus_from_bytes(&bytes, hint)
}

/// Search corpus carried by an open result: table text for spreadsheets,
/// block text for Word/PowerPoint/EPUB/HTML, raw text otherwise.
/// Register (idempotently) a library Markdown document as a linked
/// editable note. The library blob stays the immutable original; the
/// note is the versioned working copy shown in the Notes workspace.
/// Oversized documents (>2 MiB note bound) are skipped, not errors.
fn register_document_note(
    state: &Arc<AppState>,
    document_id: &str,
    body: &str,
) -> Result<(), String> {
    if body.len() > hippo_storage::MAX_NOTE_BODY_BYTES {
        return Ok(());
    }
    let mut storage = state.storage.lock().unwrap();
    let note = storage
        .ensure_document_note(document_id, body)
        .map_err(err_string)?;
    // Seed footer tags from the source document's tags (first registration).
    if note.tags.is_empty()
        && let Ok(Some(doc)) = storage.get_document_by_hash(document_id)
        && !doc.tags.is_empty()
    {
        let _ = storage.set_note_tags(&note.id, &doc.tags);
    }
    Ok(())
}

fn register_document_note_from_blob(
    state: &Arc<AppState>,
    document_id: &str,
) -> Result<(), String> {
    let bytes = read_blob_bytes(state, document_id)?;
    if bytes.len() > hippo_storage::MAX_NOTE_BODY_BYTES {
        return Ok(());
    }
    let text = decode_utf8_text(bytes)?;
    register_document_note(state, document_id, &text)
}

/// Register every library Markdown document that has no linked note
/// yet (legacy libraries, bundle imports). Best-effort per document:
/// one unreadable/oversized file never blocks the rest. Runs on
/// workspace activation, after bundle import, and at startup; a
/// linked note the user deleted is re-registered from the document
/// (the document itself is never touched).
fn backfill_document_notes(state: &Arc<AppState>) {
    if vault_is_locked(state) {
        return;
    }
    let missing: Vec<String> = {
        let storage = state.storage.lock().unwrap();
        let Ok(docs) = storage.list_library() else {
            return;
        };
        docs.into_iter()
            .filter(|d| d.kind == DocumentKind::Markdown && d.deleted_at_unix.is_none())
            .filter(|d| {
                storage
                    .get_note_by_document(&d.id)
                    .map(|n| n.is_none())
                    .unwrap_or(false)
            })
            .map(|d| d.id)
            .collect()
    };
    for document_id in missing {
        if let Err(e) = register_document_note_from_blob(state, &document_id) {
            eprintln!("[notes] could not register document {document_id} as a note: {e}");
        }
    }
}

fn corpus_text_for_result(result: &OpenFileResult) -> Option<String> {
    if let Some(table) = &result.table {
        return Some(hippo_document::table_to_text(table));
    }
    if !result.word_blocks.is_empty() {
        return Some(hippo_document::blocks_to_text(&result.word_blocks));
    }
    result.text.clone()
}

fn u16_be(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
fn u16_le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
fn u32_be(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
fn u32_le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
fn i32_le(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}

fn png_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = (u32_be(head, 16)?, u32_be(head, 20)?);
    (w > 0 && h > 0).then_some((w, h))
}

fn gif_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = (u16_le(head, 6)? as u32, u16_le(head, 8)? as u32);
    (w > 0 && h > 0).then_some((w, h))
}

fn bmp_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    let dib = u32_le(head, 14)?;
    if dib == 12 {
        let (w, h) = (u16_le(head, 18)? as u32, u16_le(head, 20)? as u32);
        (w > 0 && h > 0).then_some((w, h))
    } else if dib >= 40 {
        let w = i32_le(head, 18)?.unsigned_abs();
        let h = i32_le(head, 22)?.unsigned_abs();
        (w > 0 && h > 0).then_some((w, h))
    } else {
        None
    }
}

fn webp_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    match head.get(12..16)? {
        b"VP8X" => {
            let w = (*head.get(24)? as u32)
                | ((*head.get(25)? as u32) << 8)
                | ((*head.get(26)? as u32) << 16);
            let h = (*head.get(27)? as u32)
                | ((*head.get(28)? as u32) << 8)
                | ((*head.get(29)? as u32) << 16);
            Some((w + 1, h + 1))
        }
        b"VP8L" => {
            if *head.get(20)? != 0x2F {
                return None;
            }
            let v = u32_le(head, 21)?;
            Some(((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " => {
            if head.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            let w = (u16_le(head, 26)? & 0x3FFF) as u32;
            let h = (u16_le(head, 28)? & 0x3FFF) as u32;
            (w > 0 && h > 0).then_some((w, h))
        }
        _ => None,
    }
}

fn jpeg_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    // Walk markers to the first start-of-frame segment.
    let mut pos = 2usize; // skip SOI (FF D8)
    while pos + 1 < head.len() {
        if head[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = head[pos + 1];
        if marker == 0xFF {
            pos += 1; // padding byte
            continue;
        }
        if marker == 0xD9 {
            return None; // EOI before any frame
        }
        let standalone = marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker);
        if standalone {
            pos += 2;
            continue;
        }
        let len = u16_be(head, pos + 2)? as usize;
        if len < 2 {
            return None;
        }
        let is_sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            let h = u16_be(head, pos + 5)? as u32;
            let w = u16_be(head, pos + 7)? as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        pos += 2 + len;
    }
    None
}

fn image_dimensions(format: &str, head: &[u8]) -> Option<(u32, u32)> {
    match format {
        "PNG" => png_dimensions(head),
        "GIF" => gif_dimensions(head),
        "BMP" => bmp_dimensions(head),
        "WebP" => webp_dimensions(head),
        "JPEG" => jpeg_dimensions(head),
        _ => None,
    }
}

fn language_for_path(path: &Path) -> Option<&'static str> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        match name.to_ascii_lowercase().as_str() {
            "makefile" => return Some("makefile"),
            "dockerfile" => return Some("dockerfile"),
            _ => {}
        }
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "rb" => "ruby",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "cs" => "csharp",
        "go" => "go",
        "php" => "php",
        "sh" | "bash" | "zsh" => "bash",
        "pl" | "pm" => "perl",
        "lua" => "lua",
        "r" => "r",
        "sql" => "sql",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "hs" | "lhs" => "haskell",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "clj" => "clojure",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "html" | "htm" | "xml" | "xsl" | "vue" | "svelte" => "xml",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" => "ini",
        "dart" => "dart",
        "groovy" | "gradle" => "groovy",
        "vim" => "vim",
        "el" | "lisp" => "lisp",
        "ml" => "ocaml",
        "fs" => "fsharp",
        "fish" => "fish",
        _ => return None,
    })
}

fn read_exif(path: &Path) -> Option<ExifInfo> {
    use exif::{In, Tag, Value};
    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let parsed = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let field = |tag: Tag| -> Option<String> {
        let f = parsed.get_field(tag, In::PRIMARY)?;
        match &f.value {
            Value::Ascii(parts) => {
                let joined = parts
                    .iter()
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ");
                let cleaned = joined.trim().trim_matches('\0').trim().to_string();
                (!cleaned.is_empty()).then_some(cleaned)
            }
            _ => None,
        }
    };
    Some(ExifInfo {
        date_time: field(Tag::DateTime),
        make: field(Tag::Make),
        model: field(Tag::Model),
        software: field(Tag::Software),
        description: field(Tag::ImageDescription),
    })
}

fn file_title(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
}

/// Open any supported non-PDF document (or report `kind: Pdf` so the
/// caller routes through the PDF engine). `canonical` must already be
/// canonicalised by the caller.
fn open_any_blocking(state: &Arc<AppState>, canonical: &Path) -> Result<OpenFileResult, String> {
    use std::io::Read;
    let metadata = std::fs::metadata(canonical).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    let file_size = metadata.len();
    let path_string = canonical.to_string_lossy().into_owned();
    let title = file_title(canonical);

    // Library identity is the content hash: found => read the managed copy;
    // not found => external preview from the original, unregistered. A
    // managed blob path carries its hash in the filename (vault blobs
    // are ciphertext whose bytes hash to something else).
    let blobs_early = blobs_dir_of(state);
    let hash = match blob_hash_of_path(canonical).filter(|_| canonical.starts_with(&blobs_early)) {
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
    let document_id = if in_library {
        hash.clone()
    } else {
        format!("external:{hash}")
    };
    let result_path = if in_library {
        document_id.clone()
    } else {
        path_string.clone()
    };
    let blob_hash = if in_library {
        ensure_blob_state(state, canonical)
    } else {
        None
    };
    let working = match &blob_hash {
        Some(h) => resolve_readable_blob_path(state, h)?,
        None => canonical.to_path_buf(),
    };
    // Sniff the *working* copy: for a vault blob `canonical` is
    // ciphertext, while `working` is the decrypted temp (or the plain
    // blob / external original).
    let mut head = Vec::new();
    {
        let file = std::fs::File::open(&working).map_err(|e| format!("cannot open file: {e}"))?;
        let _ = file.take(256 * 1024).read_to_end(&mut head);
    }
    if in_library && let Ok(mut storage) = state.storage.lock() {
        let _ = storage.touch_last_opened(&hash);
    }
    // Blob-path opens (canonical == "<hash>.bin") carry no user filename:
    // take title and extension-derived kind from the stored row instead.
    let stored_row = if in_library {
        let storage = state.storage.lock().unwrap();
        storage.get_document_by_hash(&hash).ok().flatten()
    } else {
        None
    };
    let (title, kind_path) = match (&stored_row, is_blob_file_name(canonical)) {
        (Some(row), true) => {
            let stem = Path::new(&row.original_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            (
                row.title.clone().or(stem),
                PathBuf::from(&row.original_name),
            )
        }
        _ => (title, canonical.to_path_buf()),
    };
    let base = |kind: DocumentKind| OpenFileResult {
        kind,
        path: result_path.clone(),
        document_id: document_id.clone(),
        in_library,
        title: title.clone(),
        language: None,
        text: None,
        format: None,
        width: None,
        height: None,
        file_size,
        exif: None,
        word_blocks: Vec::new(),
        table: None,
    };

    match sniff_kind(&head) {
        Sniffed::Pdf => Ok(base(DocumentKind::Pdf)),
        Sniffed::Svg => {
            if file_size > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image is too large ({file_size} bytes, max {MAX_IMAGE_BYTES})"
                ));
            }
            *state.current_file.lock().unwrap() = Some((working, "image/svg+xml".to_string()));
            let mut result = base(DocumentKind::Image);
            result.format = Some("SVG".to_string());
            Ok(result)
        }
        Sniffed::Image { mime, format } => {
            if file_size > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image is too large ({file_size} bytes, max {MAX_IMAGE_BYTES})"
                ));
            }
            let dims = image_dimensions(format, &head);
            let exif = if format == "JPEG" {
                read_exif(&working)
            } else {
                None
            };
            *state.current_file.lock().unwrap() = Some((working, mime.to_string()));
            let mut result = base(DocumentKind::Image);
            result.format = Some(format.to_string());
            result.width = dims.map(|d| d.0);
            result.height = dims.map(|d| d.1);
            result.exif = exif;
            Ok(result)
        }
        Sniffed::Zip => {
            let bytes = read_bounded(&working, MAX_PACKAGE_BYTES, "document package")?;
            let parsed = parse_zip_package(&bytes, &kind_path)?;
            let mut result = base(parsed.kind);
            result.text = Some(parsed.corpus);
            result.word_blocks = parsed.blocks;
            result.table = parsed.table;
            Ok(result)
        }
        Sniffed::Text => {
            let bytes = read_bounded(&working, MAX_TEXT_BYTES, "text file")?;
            let text = decode_utf8_text(bytes)?;
            let path_kind = kind_for_path(&kind_path);
            *state.current_file.lock().unwrap() = None;
            match path_kind {
                DocumentKind::Csv => {
                    let parsed = parse_csv_document(&text, &kind_path);
                    let mut result = base(DocumentKind::Csv);
                    result.table = parsed.table;
                    // Corpus text stays server-side for indexing; the
                    // table itself is the viewer payload.
                    result.text = None;
                    Ok(result)
                }
                DocumentKind::Html => {
                    let blocks = hippo_document::parse_html_blocks(&text);
                    if blocks.is_empty() {
                        return Err("this HTML document contains no readable text".to_string());
                    }
                    let mut result = base(DocumentKind::Html);
                    result.word_blocks = blocks;
                    result.text = None;
                    Ok(result)
                }
                DocumentKind::Markdown | DocumentKind::Code => {
                    let kind = path_kind;
                    let language = (kind == DocumentKind::Code)
                        .then(|| language_for_path(&kind_path).map(str::to_string))
                        .flatten();
                    let mut result = base(kind);
                    result.language = language;
                    result.text = Some(text);
                    Ok(result)
                }
                _ => {
                    let mut result = base(DocumentKind::Text);
                    result.text = Some(text);
                    Ok(result)
                }
            }
        }
    }
}

#[tauri::command]
async fn open_any_document(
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
#[tauri::command]
async fn import_document(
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
async fn open_library_document(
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
fn pdf_import_metadata(path: &Path) -> (Option<String>, Option<String>, u32, bool) {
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

fn read_head(path: &Path, limit: u64) -> Vec<u8> {
    use std::io::Read;
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(limit).read_to_end(&mut head);
    }
    head
}

/// Copy a file into the library (managed blob + row) without opening it.
/// Returns (document id, inserted_new).
fn import_to_library(state: &Arc<AppState>, canonical: &Path) -> Result<(String, bool), String> {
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
    {
        let mut storage = state.storage.lock().unwrap();
        if let Some(existing) = storage.get_document_by_hash(&hash).map_err(err_string)? {
            let _ = storage.touch_last_opened(&existing.id);
            return Ok((existing.id, false));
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
    let corpus: Option<(DocumentKind, String)> = if matches!(sniffed, Sniffed::Zip)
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
        Sniffed::Zip => (
            corpus
                .as_ref()
                .map(|(kind, _)| *kind)
                .unwrap_or(DocumentKind::Word),
            file_title(canonical),
            None,
            1,
            Vec::new(),
            false,
        ),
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
    if let Some((corpus_kind, text)) = &corpus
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

fn preview_one(state: &Arc<AppState>, raw_path: &str) -> ImportPreviewItem {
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
async fn preview_import(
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
async fn import_files(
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
        for raw in &paths {
            let canonical = match Path::new(raw).canonicalize() {
                Ok(p) => p,
                Err(_) => {
                    report.failed += 1;
                    continue;
                }
            };
            match import_to_library(&state, &canonical) {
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
const IMPORT_SCAN_EXTENSIONS: &[&str] = &[
    "pdf", "md", "markdown", "mkd", "txt", "text", "log", "csv", "rs", "js", "mjs", "cjs", "ts",
    "tsx", "jsx", "py", "rb", "java", "c", "h", "cpp", "cc", "cxx", "hpp", "cs", "go", "php", "sh",
    "bash", "zsh", "pl", "lua", "r", "sql", "swift", "kt", "scala", "hs", "css", "scss", "less",
    "html", "htm", "xml", "json", "yaml", "yml", "toml", "ini", "png", "jpg", "jpeg", "gif",
    "webp", "bmp", "svg", "docx", "xlsx", "pptx", "epub", "tsv",
];
const MAX_IMPORT_FOLDER_FILES: usize = 512;
const MAX_IMPORT_FOLDER_ENTRIES: usize = 10_000;

/// Recursively collect supported documents under a user-picked folder for
/// the import dialog. Only regular files whose canonical path stays inside
/// the canonical root are returned (symlinked dirs/files are skipped, as
/// are unsupported extensions), sorted by path. Returns canonical paths —
/// the dialog then previews/confirms them like any picked files.
fn collect_import_folder(folder: &Path) -> Result<Vec<PathBuf>, String> {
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
async fn scan_import_folder(dir: String) -> Result<Vec<String>, String> {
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
async fn export_document(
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
fn rename_document(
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
fn list_jobs(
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

fn valid_workspace_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn workspace_paths(data_dir: &Path, id: &str) -> (PathBuf, PathBuf) {
    let root = data_dir.join("workspaces").join(id);
    (root.join("hippocodex.db"), root.join("blobs"))
}

fn close_open_document(state: &Arc<AppState>) {
    let rx = state.worker.submit_close();
    let _ = rx.recv();
}

/// Drop the live database handle for an empty in-memory placeholder
/// and reset per-document session state. Used before file-level vault
/// surgery (releasing SQLite locks) and whenever a vault locks.
fn swap_placeholder_storage(state: &Arc<AppState>) {
    *state.storage.lock().unwrap() = Storage::in_memory().expect("in-memory storage");
    *state.searcher.lock().unwrap() = InMemorySearcher::default();
    *state.info.lock().unwrap() = None;
    *state.open_document_id.lock().unwrap() = None;
    *state.current_file.lock().unwrap() = None;
    clear_vault_temp(state);
}

/// Encrypt any still-plaintext blob/attachment files of a workspace
/// (idempotent: HCBL files are skipped). Runs before the database
/// migration so an interrupted conversion is resumable: `vault.json`
/// exists, some files are encrypted, the DB may still be plain.
fn encrypt_workspace_files(
    state: &Arc<AppState>,
    workspace_id: &str,
    key: &[u8; 32],
) -> Result<(), String> {
    let (_db_path, blobs) = workspace_paths(&state.data_dir, workspace_id);
    let encrypt_file = |path: &Path, context: &[u8]| -> Result<(), String> {
        if file_is_encrypted_blob(path) {
            return Ok(());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let encoded = hippo_storage::vault::encrypt_blob(key, workspace_id, context, &bytes)?;
        let temp = PathBuf::from(format!("{}.part", path.display()));
        std::fs::write(&temp, &encoded).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, path).map_err(|e| e.to_string())
    };
    if let Ok(shards) = std::fs::read_dir(&blobs) {
        for shard in shards.flatten() {
            if !shard.path().is_dir() {
                continue;
            }
            if let Ok(files) = std::fs::read_dir(shard.path()) {
                for file in files.flatten() {
                    let path = file.path();
                    let Some(hash) = blob_hash_of_path(&path) else {
                        continue;
                    };
                    let digest = hippo_storage::vault::content_digest(&hash)
                        .map_err(|_| "invalid content hash in blob store".to_string())?;
                    encrypt_file(&path, &digest)?;
                }
            }
        }
    }
    let attachments = state
        .data_dir
        .join("workspaces")
        .join(workspace_id)
        .join("attachments");
    if let Ok(entries) = std::fs::read_dir(&attachments) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !valid_attachment_filename(&name) {
                continue;
            }
            encrypt_file(&entry.path(), name.as_bytes())?;
        }
    }
    Ok(())
}

fn post_open_maintenance(storage: &mut Storage, blobs: &Path) {
    match storage.purge_expired_trash_ids(hippo_storage::TRASH_RETENTION_SECS) {
        Ok(ids) => remove_blob_files(blobs, &ids),
        Err(e) => eprintln!("[workspace] trash purge failed: {e}"),
    }
    // Attachment GC + indexer scan run after the caller installs the
    // storage and clears the locked flag (both guard on it).
}

/// Make `id` the active workspace: swap storage/blobs roots, finishing
/// any interrupted vault conversion when a data key is available, or
/// entering locked state (placeholder storage) when the workspace is a
/// vault without a cached key. Caller closes the open document first.
fn activate_workspace(state: &Arc<AppState>, id: &str) -> Result<(), String> {
    let (db_path, blobs) = workspace_paths(&state.data_dir, id);
    std::fs::create_dir_all(&blobs).map_err(|e| e.to_string())?;
    let is_vault = vault_json_path(&state.data_dir, id).exists();
    let key = vault_key_for(state, id);
    // Release the previous workspace's DB handle before any file-level
    // work (vault conversion needs exclusive access for the swap).
    swap_placeholder_storage(state);
    *state.workspace_id.lock().unwrap() = id.to_string();
    *state.blobs_dir.lock().unwrap() = blobs.clone();
    if is_vault && key.is_none() {
        *state.vault_locked.lock().unwrap() = true;
        return Ok(());
    }
    // Locked until a real handle is installed below (conversion of a
    // large library can take a moment; the UI shows the unlock screen).
    *state.vault_locked.lock().unwrap() = true;
    let mut storage = if is_vault {
        let key = key.expect("checked above");
        encrypt_workspace_files(state, id, &key)?;
        if !hippo_storage::database_is_encrypted(&db_path) {
            Storage::migrate_plain_to_encrypted(&db_path, &key, id).map_err(err_string)?;
        }
        Storage::open_encrypted(&db_path, &key, id).map_err(err_string)?
    } else {
        Storage::open(&db_path).map_err(err_string)?
    };
    post_open_maintenance(&mut storage, &blobs);
    *state.storage.lock().unwrap() = storage;
    *state.vault_locked.lock().unwrap() = false;
    gc_attachments(state);
    scan_unindexed(state);
    backfill_document_notes(state);
    Ok(())
}

/// Create a workspace's database + blob store (idempotent). Vault
/// workspaces already exist encrypted — opening them plain here would
/// fail, so existence of `vault.json` is enough.
#[tauri::command]
async fn ensure_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if !valid_workspace_id(&id) {
        return Err("invalid workspace id".to_string());
    }
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (db_path, blobs) = workspace_paths(&state.data_dir, &id);
        std::fs::create_dir_all(&blobs).map_err(|e| e.to_string())?;
        if !vault_json_path(&state.data_dir, &id).exists() {
            let _ = Storage::open(&db_path).map_err(err_string)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Switch the active workspace: close the open document, then activate
/// the target (plain, unlocked vault, or locked vault awaiting a
/// passphrase — the frontend shows the unlock screen).
#[tauri::command]
async fn switch_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if !valid_workspace_id(&id) {
        return Err("invalid workspace id".to_string());
    }
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        close_open_document(&state);
        activate_workspace(&state, &id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Serialize)]
pub struct VaultStatus {
    pub is_vault: bool,
    pub locked: bool,
    pub workspace_id: String,
}

#[tauri::command]
fn vault_status(state: State<'_, Arc<AppState>>) -> VaultStatus {
    let workspace_id = state.workspace_id.lock().unwrap().clone();
    VaultStatus {
        is_vault: vault_json_path(&state.data_dir, &workspace_id).exists(),
        locked: vault_is_locked(&state),
        workspace_id,
    }
}

/// Unlock the active vault workspace with its passphrase. A wrong
/// passphrase leaves the (placeholder) locked state untouched.
#[tauri::command]
async fn unlock_vault(passphrase: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace_id = state.workspace_id.lock().unwrap().clone();
        let envelope = read_vault_envelope(&state.data_dir, &workspace_id)
            .ok_or_else(|| "this workspace is not an encrypted vault".to_string())?;
        let key = envelope.unlock(&passphrase)?;
        state
            .vault_keys
            .lock()
            .unwrap()
            .insert(workspace_id.clone(), key);
        close_open_document(&state);
        activate_workspace(&state, &workspace_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Lock the active vault: wipe decrypted temps and in-memory keys,
/// swap in the placeholder. Plain workspaces are unaffected.
#[tauri::command]
async fn lock_vault(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace_id = state.workspace_id.lock().unwrap().clone();
        if !vault_json_path(&state.data_dir, &workspace_id).exists() {
            return Ok(());
        }
        close_open_document(&state);
        state.vault_keys.lock().unwrap().clear();
        swap_placeholder_storage(&state);
        *state.vault_locked.lock().unwrap() = true;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Encrypt the active (plain) workspace in place: write the key
/// envelope first, then encrypt blob/attachment files and migrate
/// the database — an interruption at any point resumes via unlock.
#[tauri::command]
async fn encrypt_current_workspace(
    passphrase: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace_id = state.workspace_id.lock().unwrap().clone();
        if vault_json_path(&state.data_dir, &workspace_id).exists() {
            return Err("this workspace is already an encrypted vault".to_string());
        }
        let (envelope, key) = hippo_storage::vault::VaultKeyEnvelope::create(&passphrase)?;
        write_vault_envelope(&state.data_dir, &workspace_id, &envelope)?;
        state
            .vault_keys
            .lock()
            .unwrap()
            .insert(workspace_id.clone(), key);
        close_open_document(&state);
        activate_workspace(&state, &workspace_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Wipe session-decrypted blob copies before the window closes, so
/// plaintext never outlives the unlocked session on disk.
#[tauri::command]
fn prepare_for_exit(state: State<'_, Arc<AppState>>) {
    clear_vault_temp(&state);
}

/// Re-wrap the active vault's data key under a new passphrase.
#[tauri::command]
async fn change_vault_passphrase(
    old_passphrase: String,
    new_passphrase: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace_id = state.workspace_id.lock().unwrap().clone();
        let envelope = read_vault_envelope(&state.data_dir, &workspace_id)
            .ok_or_else(|| "this workspace is not an encrypted vault".to_string())?;
        if vault_key_for(&state, &workspace_id).is_none() {
            return Err("unlock the vault first".to_string());
        }
        let new_envelope = envelope.change_passphrase(&old_passphrase, &new_passphrase)?;
        write_vault_envelope(&state.data_dir, &workspace_id, &new_envelope)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Delete a workspace's database and blob copies. Refuses the active
/// workspace (switch away first) — the caller owns that ordering.
#[tauri::command]
async fn delete_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if !valid_workspace_id(&id) {
        return Err("invalid workspace id".to_string());
    }
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if state.workspace_id.lock().unwrap().as_str() == id {
            return Err("switch to another workspace before deleting this one".to_string());
        }
        let root = state.data_dir.join("workspaces").join(&id);
        if root.exists() {
            std::fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
        }
        state.vault_keys.lock().unwrap().remove(&id);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

enum OpenAnyOutcome {
    Pdf(OpenResult),
    File(OpenFileResult),
}

/// Startup-hook open path: PDFs keep the engine flow (and its
/// `hippo:document-opened` event); everything else goes through
/// `open_any_blocking` (`hippo:file-opened`).
fn open_any_path_blocking(state: &Arc<AppState>, path: &str) -> Result<OpenAnyOutcome, String> {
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
        Ok(OpenAnyOutcome::File(open_any_blocking(state, &canonical)?))
    }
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

/// Tessdata directory (containing `eng.traineddata`) for the OCR
/// engine, if one is available: `HIPPO_TESSDATA_DIR` override, the
/// bundle resource dir, then dev-tree fallbacks (mirrors the libpdfium
/// resolution). Only compiled with the `ocr` feature.
#[cfg(feature = "ocr")]
fn resolve_tessdata_dir_in(resource_dir: Option<&Path>) -> Option<PathBuf> {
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

fn resolve_pdfium_path_in(resource_dir: Option<&Path>) -> Option<PathBuf> {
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
fn engine_status(app: tauri::AppHandle, _state: State<'_, Arc<AppState>>) -> EngineStatus {
    let resource_dir = app.path().resource_dir().ok();
    EngineStatus {
        compiled_with_pdfium: cfg!(feature = "pdfium"),
        library_path: resolve_pdfium_path_in(resource_dir.as_deref())
            .map(|p| p.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
async fn open_document(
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
fn open_document_blocking(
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

fn spawn_indexer(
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
async fn close_document(state: State<'_, Arc<AppState>>) -> Result<(), String> {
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
fn ocr_status(state: State<'_, Arc<AppState>>) -> OcrStatus {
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
async fn set_ocr_language(language: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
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
fn update_annotation(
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
async fn list_embedded_annotations(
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

#[tauri::command]
fn list_all_documents(state: State<'_, Arc<AppState>>) -> Result<Vec<DocumentInfo>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_all_documents()
        .map_err(err_string)
}

#[tauri::command]
fn create_note(id: String, body: String, state: State<'_, Arc<AppState>>) -> Result<Note, String> {
    state
        .storage
        .lock()
        .unwrap()
        .create_note(&id, &body)
        .map_err(err_string)
}

#[tauri::command]
fn get_note(id: String, state: State<'_, Arc<AppState>>) -> Result<Option<Note>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .get_note(&id)
        .map_err(err_string)
}

/// One row of a note's version history (newest first in the UI).
#[derive(Clone, Serialize)]
pub struct NoteVersionEntry {
    pub revision: u32,
    pub created_at: i64,
    /// First-nonempty-line preview for the versions menu.
    pub preview: String,
}

#[tauri::command]
fn list_note_versions(
    id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<NoteVersionEntry>, String> {
    let storage = state.storage.lock().unwrap();
    let versions = storage.list_note_versions(&id).map_err(err_string)?;
    Ok(versions
        .into_iter()
        .map(|(revision, body, created_at)| NoteVersionEntry {
            revision,
            created_at,
            preview: hippo_storage::derive_note_title(&body),
        })
        .collect())
}

#[tauri::command]
fn get_note_version(
    id: String,
    revision: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    let storage = state.storage.lock().unwrap();
    let versions = storage.list_note_versions(&id).map_err(err_string)?;
    Ok(versions
        .into_iter()
        .find(|(rev, _, _)| *rev == revision)
        .map(|(_, body, _)| body))
}

/// Resolve (registering on first use) the editable note linked to a
/// library Markdown document — the "Open in notes" action from the
/// document toolbar. Returns None for oversized documents that cannot
/// be held as notes (>2 MiB).
#[tauri::command]
fn ensure_document_note_id(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    register_document_note_from_blob(state.inner(), &document_id)?;
    let storage = state.storage.lock().unwrap();
    let note = storage
        .get_note_by_document(&document_id)
        .map_err(err_string)?;
    Ok(note.map(|n| n.id))
}

#[tauri::command]
fn list_notes(state: State<'_, Arc<AppState>>) -> Result<Vec<NoteSummary>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_notes()
        .map_err(err_string)
}

#[tauri::command]
fn set_note_tags(
    id: String,
    tags: Vec<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<String>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .set_note_tags(&id, &tags)
        .map_err(err_string)
}

#[tauri::command]
fn save_note(
    id: String,
    body: String,
    revision: u32,
    max_versions: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Note, String> {
    state
        .storage
        .lock()
        .unwrap()
        .save_note(&id, &body, revision, max_versions)
        .map_err(err_string)
}

/// Attachments live app-privately per workspace, outside the DB:
/// `workspaces/<id>/attachments/<uuid>.<ext>`, referenced from note
/// Markdown as `hippo-attach://localhost/<file>` image URLs.
fn attachments_dir_of(state: &Arc<AppState>) -> PathBuf {
    let workspace_id = state.workspace_id.lock().unwrap().clone();
    state
        .data_dir
        .join("workspaces")
        .join(&workspace_id)
        .join("attachments")
}

pub const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;

fn attachment_ext_and_mime(head: &[u8]) -> Option<(&'static str, &'static str)> {
    match sniff_kind(head) {
        Sniffed::Image {
            mime,
            format: "PNG",
        } => Some(("png", mime)),
        Sniffed::Image {
            mime,
            format: "JPEG",
        } => Some(("jpg", mime)),
        Sniffed::Image {
            mime,
            format: "GIF",
        } => Some(("gif", mime)),
        Sniffed::Image {
            mime,
            format: "WEBP",
        } => Some(("webp", mime)),
        _ => None,
    }
}

fn valid_attachment_filename(name: &str) -> bool {
    let Some((id, ext)) = name.split_once('.') else {
        return false;
    };
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp")
}

fn write_attachment(state: &Arc<AppState>, id: &str, bytes: &[u8]) -> Result<String, String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid attachment id".to_string());
    }
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "image is too large ({} bytes, max {MAX_ATTACHMENT_BYTES})",
            bytes.len()
        ));
    }
    let head = &bytes[..bytes.len().min(512)];
    let Some((ext, _mime)) = attachment_ext_and_mime(head) else {
        return Err("only PNG, JPEG, GIF or WebP images can be attached".to_string());
    };
    let dir = attachments_dir_of(state);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let filename = format!("{id}.{ext}");
    let dest = dir.join(&filename);
    let temp = dir.join(format!("{filename}.part"));
    let payload: Vec<u8> = match active_vault(state) {
        Some((workspace_id, key)) => {
            hippo_storage::vault::encrypt_blob(&key, &workspace_id, filename.as_bytes(), bytes)
                .map_err(|e| e.to_string())?
        }
        None => bytes.to_vec(),
    };
    std::fs::write(&temp, &payload).map_err(|e| format!("cannot write attachment: {e}"))?;
    std::fs::rename(&temp, &dest).map_err(|e| format!("cannot write attachment: {e}"))?;
    Ok(filename)
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn sextet(c: u8) -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("invalid base64 in attachment data".to_string()),
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 in attachment data".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let mut vals = [0u8; 4];
        for (i, &c) in chunk.iter().enumerate() {
            vals[i] = if c == b'=' { 0 } else { sextet(c)? };
        }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if pad < 2 {
            out.push(((vals[1] & 0xf) << 4) | (vals[2] >> 2));
        }
        if pad < 1 {
            out.push(((vals[2] & 0x3) << 6) | vals[3]);
        }
    }
    Ok(out)
}

/// Save a pasted/dropped image (base64 from the webview) as an attachment.
#[tauri::command]
fn save_attachment(
    id: String,
    data_base64: String,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let bytes = base64_decode(&data_base64)?;
    write_attachment(&state, &id, &bytes)
}

/// Copy a picker-approved image file into the attachment store.
#[tauri::command]
fn import_attachment_file(
    id: String,
    path: String,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let canonical = Path::new(&path)
        .canonicalize()
        .map_err(|e| format!("cannot access file: {e}"))?;
    let metadata = std::fs::metadata(&canonical).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    if metadata.len() as usize > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "image is too large ({} bytes, max {MAX_ATTACHMENT_BYTES})",
            metadata.len()
        ));
    }
    let bytes = std::fs::read(&canonical).map_err(|e| format!("cannot read file: {e}"))?;
    write_attachment(&state, &id, &bytes)
}

/// Attachment filenames referenced from a note body.
fn attachment_refs_in_body(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(idx) = rest.find("hippo-attach://localhost/") {
        let after = &rest[idx + "hippo-attach://localhost/".len()..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        if valid_attachment_filename(&name) {
            out.push(name);
        }
        rest = &rest[idx + 1..];
    }
    out
}

fn referenced_attachments(state: &Arc<AppState>) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let storage = state.storage.lock().unwrap();
    if let Ok(bodies) = storage.all_note_bodies() {
        for body in &bodies {
            for name in attachment_refs_in_body(body) {
                set.insert(name);
            }
        }
    }
    set
}

/// Startup phase marks (debug builds / HIPPO_DEBUG_LOG only, mirroring
/// the render-timing logs in the engine) so startup regressions are
/// attributable instead of anecdotal. See docs/PERFORMANCE.md.
fn startup_log(label: &str) {
    if std::env::var_os("HIPPO_DEBUG_LOG").is_some() {
        eprintln!("[startup] {label}");
    }
}

fn show_main_window(handle: &tauri::AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Open paths handed to us at launch (OS file associations, second
/// launches forwarded by single-instance, HIPPO_OPEN_ON_START) and
/// push results to the already-running frontend. Repeats tolerate
/// the listener not being registered yet on a cold start.
fn emit_open_paths(
    handle: &tauri::AppHandle,
    state: &Arc<AppState>,
    paths: Vec<String>,
    repeats: usize,
    delay_ms: u64,
) {
    use tauri::Emitter;
    for path in paths {
        match open_any_path_blocking(state, &path) {
            Ok(OpenAnyOutcome::Pdf(result)) => {
                for _ in 0..repeats {
                    let _ = handle.emit_to("main", "hippo:document-opened", &result);
                    if delay_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    }
                }
            }
            Ok(OpenAnyOutcome::File(result)) => {
                for _ in 0..repeats {
                    let _ = handle.emit_to("main", "hippo:file-opened", &result);
                    if delay_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    }
                }
            }
            Err(e) => eprintln!("[startup] open failed for {path}: {e}"),
        }
    }
}

const MAIN_TRAY_ID: &str = "main-tray";

fn ensure_tray(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    if app.tray_by_id(MAIN_TRAY_ID).is_some() {
        return Ok(());
    }
    let show = MenuItem::with_id(app, "show", "Show Hippocodex", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(app, "quit", "Quit Hippocodex", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(app, &[&show, &quit]).map_err(|e| e.to_string())?;
    let mut builder = TrayIconBuilder::with_id(MAIN_TRAY_ID)
        .menu(&menu)
        .tooltip("Hippocodex")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main_window(app),
            "quit" => {
                use tauri::Emitter;
                let _ = app.emit_to("main", "hippo:quit-requested", ());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_started_silent(state: State<'_, Arc<AppState>>) -> bool {
    state.started_silent
}

#[tauri::command]
fn set_tray_enabled(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        ensure_tray(&app)
    } else {
        let _ = app.remove_tray_by_id(MAIN_TRAY_ID);
        Ok(())
    }
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

/// Delete attachment files no note references (startup sweep).
/// Never runs while locked: the placeholder storage has no notes, so
/// the sweep would mistake every attachment for garbage.
fn gc_attachments(state: &Arc<AppState>) {
    if vault_is_locked(state) {
        return;
    }
    let dir = attachments_dir_of(state);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let referenced = referenced_attachments(state);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if valid_attachment_filename(&name) && !referenced.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[tauri::command]
fn delete_note(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let body = {
        let storage = state.storage.lock().unwrap();
        storage.get_note(&id).map_err(err_string)?.map(|n| n.body)
    };
    {
        let mut storage = state.storage.lock().unwrap();
        storage.delete_note(&id).map_err(err_string)?;
    }
    if let Some(body) = body {
        let referenced = referenced_attachments(&state);
        let dir = attachments_dir_of(&state);
        for name in attachment_refs_in_body(&body) {
            if !referenced.contains(&name) {
                let _ = std::fs::remove_file(dir.join(&name));
            }
        }
    }
    Ok(())
}

/// Write a note's current Markdown body to a user-chosen destination
/// (the destination comes from the native save dialog in the frontend;
/// the note itself is addressed by ID only).
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(ALPHABET[(b[0] >> 2) as usize] as char);
        out.push(ALPHABET[(((b[0] & 0x3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(((b[1] & 0xf) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(b[2] & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Max profile-picture bytes (mirrors the identity model's frontend cap).
pub const MAX_AVATAR_BYTES: u64 = 512 * 1024;

/// Load a picker-approved picture file as a bounded data URL for the
/// local profile. PNG/JJPEG/WebP only (by magic bytes), ≤512 KiB.
#[tauri::command]
fn load_avatar(path: String) -> Result<String, String> {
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
    Ok(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

/// Rebuild the disposable FTS5 search index from canonical rows
/// (documents/page_texts + notes). Returns rows written.
#[tauri::command]
async fn rebuild_search_index(state: State<'_, Arc<AppState>>) -> Result<u64, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut storage = state.storage.lock().unwrap();
        storage.rebuild_search_index(None).map_err(err_string)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_note(
    id: String,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let note = {
            let storage = state.storage.lock().unwrap();
            storage.get_note(&id).map_err(err_string)?
        };
        let Some(note) = note else {
            return Err("note not found".to_string());
        };
        let dest = PathBuf::from(&dest);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, &note.body).map_err(|e| format!("cannot write file: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn delete_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    {
        state
            .storage
            .lock()
            .unwrap()
            .delete_document(&id)
            .map_err(err_string)?;
    }
    remove_blob_files(&blobs_dir_of(&state), &blob_keys_with_thumbs(&[id]));
    Ok(())
}

#[tauri::command]
fn list_library(state: State<'_, Arc<AppState>>) -> Result<Vec<LibraryDocument>, String> {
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
fn thumb_blob_key(document_id: &str) -> String {
    format!("thumb-{document_id}")
}

/// Blob ids to remove alongside documents: the documents plus their
/// cached thumbnails.
fn blob_keys_with_thumbs(ids: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = ids.to_vec();
    keys.extend(ids.iter().map(|id| thumb_blob_key(id)));
    keys
}

/// Bound on source bytes read for thumbnail generation (larger PDFs
/// simply keep the type-badge icon).
const MAX_THUMB_SOURCE_BYTES: u64 = 512 * 1024 * 1024;

/// Thumbnail data URL for a library document: first page for PDFs,
/// downscaled first frame for images. Generated lazily on first
/// request and cached as a vault-aware blob; other kinds return None
/// (the frontend falls back to the file-type badge). Generation
/// failures (corrupt, password-protected, unsupported format) also
/// return None rather than surfacing an error — a missing thumbnail
/// is cosmetic, never a user-facing failure.
#[tauri::command]
async fn document_thumbnail(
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

/// --- Annotated/flattened PDF export ---------------------------------
/// Writes sidecar marks into a *copy* of the PDF (original blob stays
/// immutable): live mode adds standard markup annotations
/// (/Highlight etc. with QuadPoints); flatten mode paints the marks
/// into page content streams with ExtGState alpha and adds no
/// annotations. Returns the number of marks written.

fn parse_hex_color(s: &str) -> (f64, f64, f64) {
    let h = s.trim_start_matches('#');
    if h.len() == 6
        && let Ok(v) = u32::from_str_radix(h, 16)
    {
        return (
            ((v >> 16) & 0xff) as f64 / 255.0,
            ((v >> 8) & 0xff) as f64 / 255.0,
            (v & 0xff) as f64 / 255.0,
        );
    }
    (0.5, 0.5, 0.5)
}

fn pdf_string(s: &str) -> lopdf::Object {
    if s.is_ascii() {
        lopdf::Object::String(s.as_bytes().to_vec(), lopdf::StringFormat::Literal)
    } else {
        // UTF-16BE with BOM, hex-encoded (PDFDocEncoding can't hold it).
        let mut bytes = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            bytes.extend(u.to_be_bytes());
        }
        lopdf::Object::String(bytes, lopdf::StringFormat::Hexadecimal)
    }
}

/// PDF date string `D:YYYYMMDDHHmmSSZ` from unix seconds (UTC).
fn pdf_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil-from-days (Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("D:{y:04}{m:02}{d:02}{hh:02}{mm:02}{ss:02}Z")
}

fn dict_box(dict: &lopdf::Dictionary, key: &[u8]) -> Option<(f64, f64, f64, f64)> {
    let arr = dict.get(key).ok()?.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    let num = |o: &lopdf::Object| -> Option<f64> {
        match o {
            lopdf::Object::Real(r) => Some(*r as f64),
            lopdf::Object::Integer(i) => Some(*i as f64),
            _ => None,
        }
    };
    let (x0, y0, x1, y1) = (num(&arr[0])?, num(&arr[1])?, num(&arr[2])?, num(&arr[3])?);
    Some((x0, y0, (x1 - x0).abs(), (y1 - y0).abs()))
}

/// Effective page box (CropBox preferred, else MediaBox), walking the
/// Parent chain for inherited entries. Returns (x0, y0, w, h) points.
fn export_page_box(doc: &lopdf::Document, page_id: lopdf::ObjectId) -> (f64, f64, f64, f64) {
    let mut cur = Some(page_id);
    let (mut media, mut crop) = (None, None);
    for _ in 0..12 {
        let Some(id) = cur else { break };
        let Ok(obj) = doc.get_object(id) else { break };
        let Ok(dict) = obj.as_dict() else { break };
        if crop.is_none() {
            crop = dict_box(dict, b"CropBox");
        }
        if media.is_none() {
            media = dict_box(dict, b"MediaBox");
        }
        if crop.is_some() && media.is_some() {
            break;
        }
        cur = match dict.get(b"Parent") {
            Ok(lopdf::Object::Reference(r)) => Some(*r),
            _ => None,
        };
    }
    crop.or(media).unwrap_or((0.0, 0.0, 612.0, 792.0))
}

type PdfBox = (f64, f64, f64, f64);

fn norm_to_pdf(x: f64, y: f64, b: PdfBox) -> (f64, f64) {
    (b.0 + x * b.2, b.1 + (1.0 - y) * b.3)
}

fn quad_pdf_points(q: &NormalizedQuad, b: PdfBox) -> [(f64, f64); 4] {
    [
        norm_to_pdf(q.x1 as f64, q.y1 as f64, b),
        norm_to_pdf(q.x2 as f64, q.y2 as f64, b),
        norm_to_pdf(q.x3 as f64, q.y3 as f64, b),
        norm_to_pdf(q.x4 as f64, q.y4 as f64, b),
    ]
}

fn annotation_quads(ann: &Annotation) -> Vec<NormalizedQuad> {
    if ann.quads.is_empty() {
        vec![NormalizedQuad::from_rect(&ann.rect)]
    } else {
        ann.quads.clone()
    }
}

fn pdf_num(v: f64) -> lopdf::Object {
    lopdf::Object::Real(v as f32)
}

fn append_annot_ref(
    doc: &mut lopdf::Document,
    page_id: lopdf::ObjectId,
    annot_id: lopdf::ObjectId,
) -> Result<(), String> {
    let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
    let dict = page_obj
        .as_dict_mut()
        .map_err(|_| "page is not a dictionary".to_string())?;
    match dict.get(b"Annots").cloned() {
        Ok(lopdf::Object::Array(mut arr)) => {
            arr.push(lopdf::Object::Reference(annot_id));
            dict.set("Annots", lopdf::Object::Array(arr));
        }
        Ok(lopdf::Object::Reference(_)) => {
            // Single-ref Annots: wrap into an array via a fresh object
            // is overkill — replace with a two-element array using the
            // existing reference value.
            let existing = dict.get(b"Annots").cloned().unwrap_or(lopdf::Object::Null);
            dict.set(
                "Annots",
                lopdf::Object::Array(vec![existing, lopdf::Object::Reference(annot_id)]),
            );
        }
        _ => {
            dict.set(
                "Annots",
                lopdf::Object::Array(vec![lopdf::Object::Reference(annot_id)]),
            );
        }
    }
    Ok(())
}

fn write_live_annotations(
    doc: &mut lopdf::Document,
    pages: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    anns: &[Annotation],
) -> Result<u64, String> {
    use std::collections::BTreeMap;
    // Group by (page, group key): one PDF annotation per mark.
    let mut groups: BTreeMap<(u32, String), Vec<&Annotation>> = BTreeMap::new();
    for ann in anns {
        let key = ann.group_id.clone().unwrap_or_else(|| ann.id.clone());
        groups.entry((ann.page, key)).or_default().push(ann);
    }
    let mut written = 0u64;
    for ((page, key), rows) in &groups {
        let Some(&page_id) = pages.get(&(page + 1)) else {
            continue;
        };
        let first = rows[0];
        let b = export_page_box(doc, page_id);
        let kind = first.kind;
        if kind == AnnotationKind::Drawing {
            continue;
        }
        let mut dict = lopdf::Dictionary::new();
        dict.set("Type", lopdf::Object::Name(b"Annot".to_vec()));
        let subtype: &[u8] = match kind {
            AnnotationKind::Highlight => b"Highlight",
            AnnotationKind::Underline => b"Underline",
            AnnotationKind::Strikethrough => b"StrikeOut",
            AnnotationKind::Squiggly => b"Squiggly",
            _ => b"Text",
        };
        dict.set("Subtype", lopdf::Object::Name(subtype.to_vec()));
        // Envelope rect in PDF coords.
        let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in rows {
            let (x0, y1) = norm_to_pdf(r.rect.x as f64, r.rect.y as f64, b);
            let (x1, y0) = norm_to_pdf(
                (r.rect.x + r.rect.width) as f64,
                (r.rect.y + r.rect.height) as f64,
                b,
            );
            minx = minx.min(x0.min(x1));
            maxx = maxx.max(x0.max(x1));
            miny = miny.min(y0.min(y1));
            maxy = maxy.max(y0.max(y1));
        }
        dict.set(
            "Rect",
            lopdf::Object::Array(vec![
                pdf_num(minx),
                pdf_num(miny),
                pdf_num(maxx),
                pdf_num(maxy),
            ]),
        );
        if matches!(
            kind,
            AnnotationKind::Highlight
                | AnnotationKind::Underline
                | AnnotationKind::Strikethrough
                | AnnotationKind::Squiggly
        ) {
            let mut points = Vec::new();
            for r in rows {
                for q in annotation_quads(r) {
                    for (x, y) in quad_pdf_points(&q, b) {
                        points.push(pdf_num(x));
                        points.push(pdf_num(y));
                    }
                }
            }
            dict.set("QuadPoints", lopdf::Object::Array(points));
        }
        let (cr, cg, cb) = parse_hex_color(&first.color);
        dict.set(
            "C",
            lopdf::Object::Array(vec![pdf_num(cr), pdf_num(cg), pdf_num(cb)]),
        );
        dict.set("CA", pdf_num(first.opacity.clamp(0.0, 1.0)));
        let contents = first
            .note
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| first.text.clone())
            .unwrap_or_default();
        if !contents.is_empty() {
            dict.set("Contents", pdf_string(&contents));
        }
        dict.set("NM", pdf_string(key));
        dict.set("T", pdf_string("Hippocodex"));
        dict.set("M", pdf_string(&pdf_date(first.updated_at)));
        dict.set("F", lopdf::Object::Integer(4));
        if kind == AnnotationKind::StickyNote || kind == AnnotationKind::Note {
            dict.set("Name", lopdf::Object::Name(b"Comment".to_vec()));
            dict.set("Open", lopdf::Object::Boolean(false));
        }
        let annot_id = doc.add_object(lopdf::Object::Dictionary(dict));
        append_annot_ref(doc, page_id, annot_id)?;
        written += 1;
    }
    Ok(written)
}

fn fmt_pt(v: f64) -> String {
    format!("{v:.2}")
}

fn flatten_ops_for(ann: &Annotation, b: PdfBox, gs_name: &str) -> String {
    let (r, g, bl) = parse_hex_color(&ann.color);
    let mut ops = format!("q /{gs_name} gs {r:.3} {g:.3} {bl:.3} ");
    let quads = annotation_quads(ann);
    match ann.kind {
        AnnotationKind::Highlight => {
            ops.push_str("rg ");
            for q in &quads {
                let [ul, ur, lr, ll] = quad_pdf_points(q, b);
                ops.push_str(&format!(
                    "{} {} m {} {} l {} {} l {} {} l h f ",
                    fmt_pt(ul.0),
                    fmt_pt(ul.1),
                    fmt_pt(ur.0),
                    fmt_pt(ur.1),
                    fmt_pt(lr.0),
                    fmt_pt(lr.1),
                    fmt_pt(ll.0),
                    fmt_pt(ll.1),
                ));
            }
        }
        AnnotationKind::Underline | AnnotationKind::Strikethrough | AnnotationKind::Squiggly => {
            ops.push_str("RG ");
            for q in &quads {
                let [ul, ur, lr, ll] = quad_pdf_points(q, b);
                let h = ((ul.1 - ll.1).abs() + (ur.1 - lr.1).abs()) / 2.0;
                let lw = (h * 0.07).clamp(0.6, 3.0);
                let (sx, sy, ex, ey) = match ann.kind {
                    AnnotationKind::Underline => (ll.0, ll.1 + h * 0.12, lr.0, lr.1 + h * 0.12),
                    _ => (
                        (ul.0 + ll.0) / 2.0,
                        (ul.1 + ll.1) / 2.0,
                        (ur.0 + lr.0) / 2.0,
                        (ur.1 + lr.1) / 2.0,
                    ),
                };
                if ann.kind == AnnotationKind::Squiggly {
                    let dx = ex - sx;
                    let dy = ey - sy;
                    let len = (dx * dx + dy * dy).sqrt().max(0.001);
                    let (nx, ny) = (-dy / len, dx / len);
                    let amp = (h * 0.08).clamp(0.5, 1.6);
                    let steps = ((len / 5.0).ceil() as usize).clamp(2, 200);
                    ops.push_str(&format!(
                        "{} w {} {} m ",
                        fmt_pt(lw),
                        fmt_pt(sx),
                        fmt_pt(sy)
                    ));
                    for i in 1..=steps {
                        let t = i as f64 / steps as f64;
                        let off = ((t * len / 6.0) * std::f64::consts::TAU).sin() * amp;
                        ops.push_str(&format!(
                            "{} {} l ",
                            fmt_pt(sx + dx * t + nx * off),
                            fmt_pt(sy + dy * t + ny * off)
                        ));
                    }
                    ops.push_str("S ");
                } else {
                    ops.push_str(&format!(
                        "{} w {} {} m {} {} l S ",
                        fmt_pt(lw),
                        fmt_pt(sx),
                        fmt_pt(sy),
                        fmt_pt(ex),
                        fmt_pt(ey)
                    ));
                }
            }
        }
        AnnotationKind::StickyNote | AnnotationKind::Note => {
            let (x0, y1) = norm_to_pdf(ann.rect.x as f64, ann.rect.y as f64, b);
            let (x1, y0) = norm_to_pdf(
                (ann.rect.x + ann.rect.width) as f64,
                (ann.rect.y + ann.rect.height) as f64,
                b,
            );
            ops.push_str(&format!(
                "rg RG {} {} {} {} re B ",
                fmt_pt(x0.min(x1)),
                fmt_pt(y0.min(y1)),
                fmt_pt((x1 - x0).abs()),
                fmt_pt((y1 - y0).abs())
            ));
        }
        AnnotationKind::Drawing => {}
    }
    ops.push_str("Q\n");
    ops
}

fn flatten_annotations(
    doc: &mut lopdf::Document,
    pages: &std::collections::BTreeMap<u32, lopdf::ObjectId>,
    anns: &[Annotation],
) -> Result<u64, String> {
    use std::collections::BTreeMap;
    let mut by_page: BTreeMap<u32, Vec<&Annotation>> = BTreeMap::new();
    for ann in anns {
        if ann.kind == AnnotationKind::Drawing {
            continue;
        }
        by_page.entry(ann.page).or_default().push(ann);
    }
    let mut written = 0u64;
    for (page, rows) in &by_page {
        let Some(&page_id) = pages.get(&(page + 1)) else {
            continue;
        };
        let b = export_page_box(doc, page_id);
        // Distinct opacities → ExtGState resources on this page.
        let mut alphas: Vec<f64> = Vec::new();
        for r in rows {
            let a = (r.opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if !alphas.contains(&a) {
                alphas.push(a);
            }
        }
        let gs_name = |opacity: f64| -> String {
            let a = (opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
            let idx = alphas.iter().position(|x| *x == a).unwrap_or(0);
            format!("GS{idx}")
        };
        if !alphas.is_empty() {
            let inherited = doc
                .get_page_resources(page_id)
                .ok()
                .and_then(|(d, _)| d.cloned())
                .unwrap_or_default();
            let mut res = inherited;
            let mut gs_dict = lopdf::Dictionary::new();
            for (i, alpha) in alphas.iter().enumerate() {
                let mut gsd = lopdf::Dictionary::new();
                gsd.set("Type", lopdf::Object::Name(b"ExtGState".to_vec()));
                gsd.set("ca", pdf_num(*alpha));
                gsd.set("CA", pdf_num(*alpha));
                let gid = doc.add_object(lopdf::Object::Dictionary(gsd));
                gs_dict.set(format!("GS{i}"), lopdf::Object::Reference(gid));
            }
            res.set("ExtGState", lopdf::Object::Dictionary(gs_dict));
            let res_id = doc.add_object(lopdf::Object::Dictionary(res));
            let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
            page_obj
                .as_dict_mut()
                .map_err(|_| "page is not a dictionary".to_string())?
                .set("Resources", lopdf::Object::Reference(res_id));
        }
        let mut ops = Vec::new();
        for r in rows {
            ops.extend_from_slice(flatten_ops_for(r, b, &gs_name(r.opacity)).as_bytes());
            written += 1;
        }
        let mut stream_dict = lopdf::Dictionary::new();
        stream_dict.set("Length", lopdf::Object::Integer(ops.len() as i64));
        let stream_id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(stream_dict, ops)));
        let page_obj = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
        let dict = page_obj
            .as_dict_mut()
            .map_err(|_| "page is not a dictionary".to_string())?;
        match dict.get(b"Contents").cloned() {
            Ok(lopdf::Object::Reference(old)) => {
                dict.set(
                    "Contents",
                    lopdf::Object::Array(vec![
                        lopdf::Object::Reference(old),
                        lopdf::Object::Reference(stream_id),
                    ]),
                );
            }
            Ok(lopdf::Object::Array(mut arr)) => {
                arr.push(lopdf::Object::Reference(stream_id));
                dict.set("Contents", lopdf::Object::Array(arr));
            }
            Ok(lopdf::Object::Stream(old)) => {
                // Inline content streams are rare; recreate from decompressed bytes.
                let old_content = old
                    .decompressed_content()
                    .unwrap_or_else(|_| old.content.clone());
                let mut od = lopdf::Dictionary::new();
                od.set("Length", lopdf::Object::Integer(old_content.len() as i64));
                let old_ref =
                    doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(od, old_content)));
                let page_obj2 = doc.get_object_mut(page_id).map_err(|e| e.to_string())?;
                page_obj2
                    .as_dict_mut()
                    .map_err(|_| "page is not a dictionary".to_string())?
                    .set(
                        "Contents",
                        lopdf::Object::Array(vec![
                            lopdf::Object::Reference(old_ref),
                            lopdf::Object::Reference(stream_id),
                        ]),
                    );
            }
            _ => {
                dict.set("Contents", lopdf::Object::Reference(stream_id));
            }
        }
    }
    Ok(written)
}

#[tauri::command]
async fn export_annotated_pdf(
    document_id: String,
    dest: String,
    flattened: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<u64, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let anns = {
            let storage = state.storage.lock().unwrap();
            storage
                .list_annotations(&document_id, None)
                .map_err(err_string)?
        };
        let visible: Vec<Annotation> = anns
            .into_iter()
            .filter(|a| a.kind != AnnotationKind::Drawing)
            .collect();
        if visible.is_empty() {
            return Err("No marks to export yet.".to_string());
        }
        let bytes = read_blob_bytes_capped(&state, &document_id, MAX_THUMB_SOURCE_BYTES)?;
        let mut doc = lopdf::Document::load_mem(&bytes)
            .map_err(|e| format!("could not open the PDF copy: {e}"))?;
        let pages = doc.get_pages();
        let written = if flattened {
            flatten_annotations(&mut doc, &pages, &visible)?
        } else {
            write_live_annotations(&mut doc, &pages, &visible)?
        };
        if written == 0 {
            return Err("No marks could be written into the PDF.".to_string());
        }
        let mut file =
            std::fs::File::create(&dest).map_err(|e| format!("cannot write export: {e}"))?;
        doc.save_to(&mut file)
            .map_err(|e| format!("cannot write export: {e}"))?;
        Ok(written)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn trash_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .trash_document(&id)
        .map_err(err_string)
}

#[tauri::command]
fn restore_document(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .restore_document(&id)
        .map_err(err_string)
}

#[tauri::command]
fn empty_trash(state: State<'_, Arc<AppState>>) -> Result<u64, String> {
    let ids = {
        state
            .storage
            .lock()
            .unwrap()
            .empty_trash_ids()
            .map_err(err_string)?
    };
    let count = ids.len() as u64;
    remove_blob_files(&blobs_dir_of(&state), &blob_keys_with_thumbs(&ids));
    Ok(count)
}

#[tauri::command]
fn rename_collection(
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
fn rename_tag(id: String, name: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .rename_tag(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
fn search_library(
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

#[tauri::command]
async fn export_bundle(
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

#[tauri::command]
async fn import_bundle(
    path: String,
    passphrase: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<bundle::ImportReport, String> {
    let state: Arc<AppState> = (*state).clone();
    let path = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        let report = bundle::import_bundle(&state, &path, passphrase.as_deref())?;
        scan_unindexed(&state);
        backfill_document_notes(&state);
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn create_collection(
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
fn list_collections(state: State<'_, Arc<AppState>>) -> Result<Vec<(String, String)>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_collections()
        .map_err(err_string)
}

#[tauri::command]
fn delete_collection(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_collection(&id)
        .map_err(err_string)
}

#[tauri::command]
fn add_document_to_collection(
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
fn remove_document_from_collection(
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
fn list_document_collections(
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
fn create_tag(id: String, name: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .create_tag(&id, &name)
        .map_err(err_string)
}

#[tauri::command]
fn list_tags(state: State<'_, Arc<AppState>>) -> Result<Vec<(String, String)>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_tags()
        .map_err(err_string)
}

#[tauri::command]
fn delete_tag(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .delete_tag(&id)
        .map_err(err_string)
}

#[tauri::command]
fn add_tag_to_document(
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
fn remove_tag_from_document(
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

#[tauri::command]
fn list_document_tags(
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
            let worker = engine::spawn_worker(pdf_engine, l1.clone(), pages_dir.clone());
            app.manage(Arc::new(AppState {
                worker,
                l1,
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
            }));
            startup_log("state managed; pdf worker spawned");
            if started_silent {
                if let Err(e) = ensure_tray(handle) {
                    eprintln!("[startup] tray setup failed: {e}");
                }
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
        .invoke_handler(tauri::generate_handler![
            get_started_silent,
            set_tray_enabled,
            quit_app,
            engine_status,
            open_document,
            open_any_document,
            import_document,
            open_library_document,
            rename_document,
            list_jobs,
            preview_import,
            import_files,
            scan_import_folder,
            export_document,
            tools::tool_merge,
            tools::tool_split,
            tools::tool_organize,
            tools::tool_rotate,
            tools::tool_compress,
            tools::tool_pdf_to_text,
            tools::tool_pdf_to_markdown,
            tools::tool_markdown_to_pdf,
            tools::tool_word_to_pdf,
            tools::tool_images_to_pdf,
            tools::tool_pdf_to_jpg,
            tools::tool_pdf_page_count,
            ensure_workspace,
            switch_workspace,
            delete_workspace,
            vault_status,
            unlock_vault,
            lock_vault,
            encrypt_current_workspace,
            change_vault_passphrase,
            prepare_for_exit,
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
            update_annotation,
            delete_annotation,
            get_outline,
            list_embedded_annotations,
            ocr_status,
            set_ocr_language,
            list_bookmarks,
            add_bookmark,
            delete_bookmark,
            create_note,
            get_note,
            list_notes,
            ensure_document_note_id,
            list_note_versions,
            get_note_version,
            save_note,
            set_note_tags,
            delete_note,
            save_attachment,
            import_attachment_file,
            export_note,
            list_all_documents,
            delete_document,
            list_library,
            document_thumbnail,
            export_annotated_pdf,
            trash_document,
            restore_document,
            empty_trash,
            rename_collection,
            rename_tag,
            search_library,
            load_avatar,
            rebuild_search_index,
            export_bundle,
            import_bundle,
            create_collection,
            list_collections,
            delete_collection,
            add_document_to_collection,
            remove_document_from_collection,
            list_document_collections,
            create_tag,
            list_tags,
            delete_tag,
            add_tag_to_document,
            remove_tag_from_document,
            list_document_tags,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hippocodex");
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn export_test_doc() -> lopdf::Document {
        let mut doc = lopdf::Document::new();
        let pages_id = doc.new_object_id();
        let catalog_id = doc.new_object_id();
        let content_id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            b"BT ET".to_vec(),
        )));
        let mut page = lopdf::Dictionary::new();
        page.set("Type", lopdf::Object::Name(b"Page".to_vec()));
        page.set("Parent", lopdf::Object::Reference(pages_id));
        page.set(
            "MediaBox",
            lopdf::Object::Array(vec![
                lopdf::Object::Integer(0),
                lopdf::Object::Integer(0),
                lopdf::Object::Integer(612),
                lopdf::Object::Integer(792),
            ]),
        );
        page.set("Contents", lopdf::Object::Reference(content_id));
        page.set(
            "Resources",
            lopdf::Object::Dictionary(lopdf::Dictionary::new()),
        );
        let page_id = doc.add_object(lopdf::Object::Dictionary(page));
        let mut pages_dict = lopdf::Dictionary::new();
        pages_dict.set("Type", lopdf::Object::Name(b"Pages".to_vec()));
        pages_dict.set(
            "Kids",
            lopdf::Object::Array(vec![lopdf::Object::Reference(page_id)]),
        );
        pages_dict.set("Count", lopdf::Object::Integer(1));
        doc.set_object(pages_id, lopdf::Object::Dictionary(pages_dict));
        let mut catalog = lopdf::Dictionary::new();
        catalog.set("Type", lopdf::Object::Name(b"Catalog".to_vec()));
        catalog.set("Pages", lopdf::Object::Reference(pages_id));
        doc.set_object(catalog_id, lopdf::Object::Dictionary(catalog));
        doc.trailer
            .set("Root", lopdf::Object::Reference(catalog_id));
        doc
    }

    fn export_test_ann() -> Annotation {
        let rect = NormalizedRect {
            x: 0.1,
            y: 0.1,
            width: 0.5,
            height: 0.03,
        };
        Annotation {
            id: "ann-1".into(),
            document_id: "doc".into(),
            page: 0,
            kind: AnnotationKind::Highlight,
            rect,
            color: "#FF8A80".into(),
            opacity: 0.6,
            text: Some("Hello".into()),
            note: Some("check".into()),
            group_id: Some("g1".into()),
            quads: vec![NormalizedQuad::from_rect(&rect)],
            created_at: 1_700_000_000,
            updated_at: 1_700_000_100,
        }
    }

    #[test]
    fn export_live_annotations_round_trip() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = write_live_annotations(&mut doc, &pages, &[export_test_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let annots = reloaded.get_page_annotations(page_id).unwrap();
        assert_eq!(annots.len(), 1);
        let subtype = annots[0].get(b"Subtype").unwrap();
        assert_eq!(subtype.as_name().unwrap(), b"Highlight");
        let quads = annots[0].get(b"QuadPoints").unwrap().as_array().unwrap();
        assert_eq!(quads.len(), 8);
        // QuadPoints are PDF coords: UL (61.2, 712.8) for rect(0.1,0.1).
        match &quads[0] {
            lopdf::Object::Real(v) => assert!((v - 61.2).abs() < 0.01),
            other => panic!("unexpected quad value {other:?}"),
        }
        assert!(annots[0].get(b"Contents").is_ok());
    }

    #[test]
    fn export_flattened_paints_content() {
        let mut doc = export_test_doc();
        let pages = doc.get_pages();
        let written = flatten_annotations(&mut doc, &pages, &[export_test_ann()]).unwrap();
        assert_eq!(written, 1);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        let reloaded = lopdf::Document::load_mem(&buf).unwrap();
        let page_id = *reloaded.get_pages().get(&1).unwrap();
        let content = reloaded.get_page_content(page_id).unwrap();
        let text = String::from_utf8_lossy(&content).into_owned();
        assert!(text.contains("/GS0 gs"), "missing ExtGState use: {text}");
        assert!(
            text.contains(" re ") || text.contains(" m "),
            "missing paint ops: {text}"
        );
        // Flattened marks are content, not annotations.
        assert!(reloaded.get_page_annotations(page_id).unwrap().is_empty());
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
        assert!(base64_encode(b"hello").len() == 8);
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
        assert!(needs_indexing(Pdf, false, 10, 0));
        assert!(needs_indexing(Pdf, false, 10, 4));
        assert!(!needs_indexing(Pdf, false, 10, 10));
        assert!(!needs_indexing(Pdf, true, 10, 0)); // password-protected
        assert!(!needs_indexing(Pdf, false, 0, 0)); // unknown page count
        assert!(!needs_indexing(Text, false, 1, 0));
        assert!(needs_indexing(Word, false, 1, 0)); // corpus backfill when import stored none
        assert!(!needs_indexing(Word, false, 1, 1));
        assert!(needs_indexing(Csv, false, 1, 0));
        assert!(needs_indexing(Xlsx, false, 1, 0));
        assert!(needs_indexing(Pptx, false, 1, 0));
        assert!(needs_indexing(Epub, false, 1, 0));
        assert!(needs_indexing(Html, false, 1, 0));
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

#[cfg(test)]
mod file_tests {
    use super::*;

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
        let worker =
            engine::spawn_worker(hippo_document::PdfEngine::new(), l1.clone(), cache.clone());
        Arc::new(AppState {
            worker,
            l1,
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

        let (id, inserted) = import_to_library(&state, &path).unwrap();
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
        let (id2, inserted2) = import_to_library(&state, &path).unwrap();
        assert_eq!(id2, id);
        assert!(!inserted2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn markdown_import_registers_linked_note_and_backfills() {
        let root = std::env::temp_dir().join(format!("hippo-mdnote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = test_state(&root);
        let path = root.join("hello.md");
        std::fs::write(&path, "# Hello\n\nbody text\n").unwrap();

        let (id, inserted) = import_to_library(&state, &path).unwrap();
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

        // Deleting the linked note is healed by backfill from the document.
        {
            let mut storage = state.storage.lock().unwrap();
            storage.delete_note(&note_id).unwrap();
            assert!(storage.get_note_by_document(&id).unwrap().is_none());
        }
        backfill_document_notes(&state);
        let storage = state.storage.lock().unwrap();
        assert!(storage.get_note_by_document(&id).unwrap().is_some());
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
        let (id, inserted) = import_to_library(&state, &path).unwrap();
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
