//! Document-tools commands: resolve inputs (library ids or picked files),
//! guard destinations, run pure converters from `hippo-tools`, write
//! outputs where the user chose via native dialogs — or, when every
//! input is a library document, into a temp workspace for import back
//! into the library as new documents. Inputs are capped and direct
//! destinations can never land inside library storage or on a source.

use crate::engine;
use crate::{AppState, blob_path, blobs_dir_of, open_document_blocking};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering as AtomicOrdering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, State};

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolSource {
    Library { id: String },
    File { path: String },
}

#[derive(Clone, Serialize)]
pub struct ToolReport {
    pub outputs: usize,
    pub message: String,
}

struct Resolved {
    bytes: Vec<u8>,
    original_name: String,
    guard_path: PathBuf,
}

fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("cannot access file: {e}"))?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    if metadata.len() > cap {
        return Err(format!(
            "file is too large ({} bytes, max {cap})",
            metadata.len()
        ));
    }
    std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))
}

fn resolve_source(state: &Arc<AppState>, source: &ToolSource) -> Result<Resolved, String> {
    match source {
        ToolSource::Library { id } => {
            let row = {
                let storage = state.storage.lock().unwrap();
                storage
                    .get_document_by_hash(id)
                    .map_err(crate::err_string)?
                    .ok_or_else(|| "document not found in the library".to_string())?
            };
            let blob = blob_path(&blobs_dir_of(state), &row.id);
            if !blob.exists() {
                return Err("the library copy of this document is missing".to_string());
            }
            let bytes =
                crate::read_blob_bytes_capped(state, &row.id, hippo_tools::MAX_INPUT_BYTES)?;
            Ok(Resolved {
                bytes,
                original_name: row.original_name,
                guard_path: blob,
            })
        }
        ToolSource::File { path } => {
            let canonical = PathBuf::from(path)
                .canonicalize()
                .map_err(|e| format!("cannot access file: {e}"))?;
            let bytes = read_capped(&canonical, hippo_tools::MAX_INPUT_BYTES)?;
            let original_name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("document")
                .to_string();
            Ok(Resolved {
                bytes,
                original_name,
                guard_path: canonical,
            })
        }
    }
}

fn resolve_many(state: &Arc<AppState>, sources: &[ToolSource]) -> Result<Vec<Resolved>, String> {
    if sources.is_empty() {
        return Err("choose at least one document".to_string());
    }
    if sources.len() > hippo_tools::MAX_FILES {
        return Err(format!("too many files (max {})", hippo_tools::MAX_FILES));
    }
    let mut out = Vec::with_capacity(sources.len());
    let mut total: u64 = 0;
    for source in sources {
        let resolved = resolve_source(state, source)?;
        total = total.saturating_add(resolved.bytes.len() as u64);
        if total > hippo_tools::MAX_TOTAL_INPUT_BYTES {
            return Err("combined input is too large (max 200 MiB)".to_string());
        }
        out.push(resolved);
    }
    Ok(out)
}

/// Reject destinations inside library storage or on top of a source file.
fn guard_dest(state: &Arc<AppState>, dest: &Path, sources: &[PathBuf]) -> Result<PathBuf, String> {
    let file_name = dest
        .file_name()
        .ok_or_else(|| "destination needs a file name".to_string())?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let canon_parent = parent
        .canonicalize()
        .map_err(|e| format!("destination folder is not accessible: {e}"))?;
    let dest_abs = canon_parent.join(file_name);
    let workspaces_root = state.data_dir.join("workspaces");
    if dest_abs.starts_with(&workspaces_root) {
        return Err(
            "destination is inside the library storage — choose a folder outside the library"
                .to_string(),
        );
    }
    if sources.iter().any(|s| s == &dest_abs) {
        return Err("destination would overwrite the source file".to_string());
    }
    Ok(dest_abs)
}

fn guard_dir(state: &Arc<AppState>, dir: &Path) -> Result<PathBuf, String> {
    let canon = dir
        .canonicalize()
        .map_err(|e| format!("destination folder is not accessible: {e}"))?;
    let workspaces_root = state.data_dir.join("workspaces");
    if canon.starts_with(&workspaces_root) {
        return Err(
            "destination is inside the library storage — choose a folder outside the library"
                .to_string(),
        );
    }
    Ok(canon)
}

fn write_output(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(dest, bytes).map_err(|e| format!("could not write output: {e}"))
}

fn stem_of(original_name: &str) -> String {
    Path::new(original_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document")
        .to_string()
}

fn parse_ranges(spec: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut ranges = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (start, end) = if let Some((a, b)) = part.split_once('-') {
            (
                a.trim()
                    .parse::<u32>()
                    .map_err(|_| format!("invalid range: {part}"))?,
                b.trim()
                    .parse::<u32>()
                    .map_err(|_| format!("invalid range: {part}"))?,
            )
        } else {
            let single = part
                .parse::<u32>()
                .map_err(|_| format!("invalid range: {part}"))?;
            (single, single)
        };
        if start == 0 || end < start {
            return Err(format!("invalid range: {part}"));
        }
        ranges.push((start, end));
    }
    if ranges.is_empty() {
        return Err("enter at least one page range, like 1-3, 5".to_string());
    }
    if ranges.len() > hippo_tools::MAX_OUTPUTS {
        return Err(format!(
            "too many output ranges (max {})",
            hippo_tools::MAX_OUTPUTS
        ));
    }
    Ok(ranges)
}

macro_rules! single_input {
    ($state:expr, $source:expr) => {{
        let resolved = resolve_many($state, std::slice::from_ref($source))?;
        resolved.into_iter().next().expect("one input")
    }};
}

/// Destination-guard path for a source without reading its bytes
/// (library: blob path from the row; file: canonicalized path).
fn guard_path_for(state: &Arc<AppState>, source: &ToolSource) -> Result<PathBuf, String> {
    match source {
        ToolSource::Library { id } => {
            let storage = state.storage.lock().unwrap();
            let row = storage
                .get_document_by_hash(id)
                .map_err(crate::err_string)?
                .ok_or_else(|| "document not found in the library".to_string())?;
            Ok(blob_path(&blobs_dir_of(state), &row.id))
        }
        ToolSource::File { path } => PathBuf::from(path)
            .canonicalize()
            .map_err(|e| format!("cannot access file: {e}")),
    }
}

/// Lazily resolves tool inputs one at a time (bytes read only when
/// the converter pulls the next item), enforcing the combined-size
/// cap incrementally. Used by merge so peak memory stays bounded
/// instead of materializing every input up front.
struct LazyToolInputs {
    state: Arc<AppState>,
    sources: std::vec::IntoIter<ToolSource>,
    total_bytes: u64,
}

impl Iterator for LazyToolInputs {
    type Item = Result<Vec<u8>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        let source = self.sources.next()?;
        match resolve_source(&self.state, &source) {
            Ok(resolved) => {
                self.total_bytes = self.total_bytes.saturating_add(resolved.bytes.len() as u64);
                if self.total_bytes > hippo_tools::MAX_TOTAL_INPUT_BYTES {
                    return Some(Err("combined input is too large (max 200 MiB)".to_string()));
                }
                Some(Ok(resolved.bytes))
            }
            Err(e) => Some(Err(e)),
        }
    }
}

#[tauri::command]
pub async fn tool_merge(
    sources: Vec<ToolSource>,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if sources.is_empty() {
            return Err("choose at least one document".to_string());
        }
        if sources.len() > hippo_tools::MAX_FILES {
            return Err(format!("too many files (max {})", hippo_tools::MAX_FILES));
        }
        let guards: Vec<PathBuf> = sources
            .iter()
            .map(|s| guard_path_for(&state, s))
            .collect::<Result<Vec<_>, _>>()?;
        let dest = guard_dest(&state, Path::new(&dest), &guards)?;
        let count = sources.len();
        let lazy = LazyToolInputs {
            state: state.clone(),
            sources: sources.into_iter(),
            total_bytes: 0,
        };
        let pdf = hippo_tools::merge_pdfs_streaming(lazy)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: format!("Merged {count} PDFs"),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_split(
    source: ToolSource,
    spec: String,
    dest_dir: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dir = guard_dir(&state, Path::new(&dest_dir))?;
        let ranges = parse_ranges(&spec)?;
        let stem = stem_of(&resolved.original_name);
        let parts = hippo_tools::split_pdf(&resolved.bytes, &ranges)?;
        for (index, part) in parts.iter().enumerate() {
            let dest = dir.join(format!("{stem}-part-{}.pdf", index + 1));
            if dest == resolved.guard_path {
                return Err("destination would overwrite the source file".to_string());
            }
            write_output(&dest, part)?;
        }
        Ok(ToolReport {
            outputs: parts.len(),
            message: format!("Split into {} PDF(s)", parts.len()),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_organize(
    source: ToolSource,
    order: Vec<u32>,
    rotations: Vec<(u32, u8)>,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = hippo_tools::organize_pdf(&resolved.bytes, &order, &rotations)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: format!("Saved organized PDF ({} pages)", order.len()),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_rotate(
    source: ToolSource,
    quarter_turns: u8,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let total = hippo_tools::pdf_page_count(&resolved.bytes)?;
        let order: Vec<u32> = (1..=total).collect();
        let rotations: Vec<(u32, u8)> = order.iter().map(|&p| (p, quarter_turns)).collect();
        let pdf = hippo_tools::organize_pdf(&resolved.bytes, &order, &rotations)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: format!("Rotated {total} pages by {}°", (quarter_turns % 4) * 90),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Cancellation flags for long-running tools (currently compression),
/// keyed by the frontend-generated run id. Progress is emitted as
/// `tool-progress` events carrying the same id.
static CANCEL_FLAGS: Mutex<
    Option<std::collections::HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
> = Mutex::new(None);

fn cancel_flag(run_id: &str) -> Arc<std::sync::atomic::AtomicBool> {
    let mut guard = CANCEL_FLAGS.lock().unwrap();
    guard
        .get_or_insert_with(std::collections::HashMap::new)
        .entry(run_id.to_string())
        .or_insert_with(|| Arc::new(std::sync::atomic::AtomicBool::new(false)))
        .clone()
}

fn unregister_cancel_flag(run_id: &str) {
    if let Some(map) = CANCEL_FLAGS.lock().unwrap().as_mut() {
        map.remove(run_id);
    }
}

#[tauri::command]
pub fn tool_cancel(run_id: String) {
    cancel_flag(&run_id).store(true, AtomicOrdering::Relaxed);
}

#[derive(Clone, Serialize)]
pub struct ToolProgress {
    pub run_id: String,
    pub done: u32,
    pub total: u32,
}

#[tauri::command]
pub async fn tool_compress(
    source: ToolSource,
    dest: String,
    level: Option<String>,
    grayscale: Option<bool>,
    run_id: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let level = hippo_tools::CompressLevel::from_name(level.as_deref().unwrap_or("lossless"))?;
        let options = hippo_tools::CompressOptions {
            level,
            grayscale: grayscale.unwrap_or(false),
        };
        let flag = run_id.as_deref().map(cancel_flag);
        let progress_run_id = run_id.clone().unwrap_or_default();
        let progress = move |done: u32, total: u32| -> bool {
            if flag
                .as_ref()
                .is_some_and(|f| f.load(AtomicOrdering::Relaxed))
            {
                return false;
            }
            if !progress_run_id.is_empty() {
                let _ = app.emit(
                    "tool-progress",
                    ToolProgress {
                        run_id: progress_run_id.clone(),
                        done,
                        total,
                    },
                );
            }
            true
        };
        let before = resolved.bytes.len();
        let result = hippo_tools::compress_pdf_options(&resolved.bytes, &options, &progress);
        if let Some(id) = &run_id {
            unregister_cancel_flag(id);
        }
        let pdf = match result {
            Ok(pdf) => pdf,
            Err(e) if e == "cancelled" => {
                return Err("Compression cancelled — no file was written".to_string());
            }
            Err(e) => return Err(e),
        };
        let after = pdf.len();
        write_output(&dest, &pdf)?;
        let level_label = match level {
            hippo_tools::CompressLevel::Lossless => "lossless",
            hippo_tools::CompressLevel::Quality => "high quality",
            hippo_tools::CompressLevel::Balanced => "balanced",
            hippo_tools::CompressLevel::Smallest => "smallest",
        };
        let message = if after < before {
            if options.grayscale {
                format!("Compressed {before} → {after} bytes ({level_label}, grayscale)")
            } else {
                format!("Compressed {before} → {after} bytes ({level_label})")
            }
        } else if level == hippo_tools::CompressLevel::Lossless {
            format!("Already compressed ({after} bytes)")
        } else {
            format!("No smaller result at {level_label} — original kept ({after} bytes)")
        };
        Ok(ToolReport {
            outputs: 1,
            message,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_watermark(
    source: ToolSource,
    dest: String,
    text: String,
    opacity: f32,
    diagonal: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = hippo_tools::watermark_pdf(&resolved.bytes, &text, opacity, diagonal)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Watermarked PDF saved".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_page_numbers(
    source: ToolSource,
    dest: String,
    align: String,
    at_top: bool,
    show_total: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = hippo_tools::add_page_numbers_pdf(&resolved.bytes, &align, at_top, show_total)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Page numbers stamped".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_pdf_to_text(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let text = hippo_tools::pdf_to_text(&resolved.bytes)?;
        write_output(&dest, text.as_bytes())?;
        Ok(ToolReport {
            outputs: 1,
            message: "Extracted text".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_pdf_to_markdown(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let text = hippo_tools::pdf_to_markdown(&resolved.bytes)?;
        write_output(&dest, text.as_bytes())?;
        Ok(ToolReport {
            outputs: 1,
            message: "Converted to Markdown".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_markdown_to_pdf(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = hippo_tools::markdown_to_pdf(&resolved.bytes)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Created PDF from Markdown".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// LibreOffice feature-detected conversion (host layer only: process
// spawning, temp files and profile isolation live here, never in the
// pure `hippo-tools` crate). Used for PPTX/XLSX (no native converter)
// and preferred for DOCX when a system LibreOffice is detected;
// otherwise DOCX falls back to the built-in text-reflow writer.
// ---------------------------------------------------------------------------

static LO_LOCK: Mutex<()> = Mutex::new(());
static LO_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn libreoffice_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in ["soffice", "libreoffice", "soffice.exe", "libreoffice.exe"] {
                candidates.push(dir.join(name));
            }
        }
    }
    for known in [
        "/usr/bin/soffice",
        "/usr/local/bin/soffice",
        "/opt/libreoffice/program/soffice",
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
    ] {
        candidates.push(PathBuf::from(known));
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates
            .push(Path::new(&home).join("Applications/LibreOffice.app/Contents/MacOS/soffice"));
    }
    #[cfg(windows)]
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(var) {
            candidates.push(Path::new(&base).join("LibreOffice/program/soffice.exe"));
        }
    }
    candidates.into_iter().find(|c| c.is_file())
}

#[tauri::command]
pub fn libreoffice_available() -> bool {
    libreoffice_path().is_some()
}

#[derive(Serialize)]
pub struct LibreOfficeInfo {
    pub path: String,
    pub version: String,
}

/// Detect LibreOffice and ask it for its version (`soffice --version`
/// prints e.g. "LibreOffice 26.8.3.1 <hash>" and exits immediately).
#[tauri::command]
pub fn libreoffice_info() -> Option<LibreOfficeInfo> {
    let path = libreoffice_path()?;
    let version = Command::new(&path)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|out| {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let first = text.lines().next().unwrap_or("").trim();
            let version_token = first.split_whitespace().find(|tok| {
                let mut parts = tok.split('.');
                parts
                    .next()
                    .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
                    && parts.next().is_some()
            });
            match version_token {
                Some(v) => Some(format!("LibreOffice {v}")),
                None if !first.is_empty() => Some(first.chars().take(80).collect()),
                None => None,
            }
        })
        .unwrap_or_default();
    Some(LibreOfficeInfo {
        path: path.display().to_string(),
        version,
    })
}

/// Tool-availability toggles (Settings → Tools / Tools view), mirrored
/// from the frontend settings so the commands enforce them too.
#[tauri::command]
pub fn set_tool_availability(
    state: State<'_, Arc<AppState>>,
    convert_pptx_on_import: bool,
    pptx_tool: bool,
    xlsx_tool: bool,
    word_libreoffice: bool,
) {
    state
        .convert_pptx_on_import
        .store(convert_pptx_on_import, AtomicOrdering::Relaxed);
    state
        .pptx_tool_enabled
        .store(pptx_tool, AtomicOrdering::Relaxed);
    state
        .xlsx_tool_enabled
        .store(xlsx_tool, AtomicOrdering::Relaxed);
    state
        .word_libreoffice_preferred
        .store(word_libreoffice, AtomicOrdering::Relaxed);
}

fn guard_lo_input(bytes: &[u8], label: &str) -> Result<(), String> {
    if bytes.len() as u64 > hippo_tools::MAX_INPUT_BYTES {
        return Err(format!(
            "this {label} is too large (max {} bytes)",
            hippo_tools::MAX_INPUT_BYTES
        ));
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| format!("this does not look like a readable {label}"))?;
    if archive.len() > 4096 {
        return Err(format!(
            "this {label} holds more than 4096 entries and cannot be opened safely"
        ));
    }
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|_| format!("this {label} has a damaged directory"))?;
        if file.encrypted() {
            return Err(format!(
                "this {label} is password-protected and cannot be converted"
            ));
        }
        if file.size() > 512 * 1024 * 1024 {
            return Err("an entry in this document claims too much memory".to_string());
        }
        total = total.saturating_add(file.size());
        if total > 1024 * 1024 * 1024 {
            return Err("this document declares more data than is safe to open".to_string());
        }
    }
    Ok(())
}

fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        // Negative pid: kill the child's process group (soffice.bin too).
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

pub(crate) fn libreoffice_convert(bytes: &[u8], ext: &str, label: &str) -> Result<Vec<u8>, String> {
    libreoffice_convert_many(&[(bytes, ext, label)])
        .into_iter()
        .next()
        .expect("one result per item")
}

/// Convert many documents in a single headless LibreOffice process
/// (one profile/startup for the whole batch instead of per file —
/// batch import of presentations previously paid the multi-second
/// soffice startup per deck). Results align with `items` order;
/// per-item guard/validation failures do not abort the batch.
pub(crate) fn libreoffice_convert_many(
    items: &[(&[u8], &str, &str)],
) -> Vec<Result<Vec<u8>, String>> {
    let mut results: Vec<Option<Result<Vec<u8>, String>>> = vec![None; items.len()];
    let Some(soffice) = libreoffice_path() else {
        return items
            .iter()
            .map(|(_, _, label)| {
                Err(format!(
                    "LibreOffice wasn't found on this system. Install LibreOffice to convert {label} files, or export to PDF from the original app."
                ))
            })
            .collect();
    };
    let mut pending: Vec<usize> = Vec::new();
    for (index, (bytes, _, label)) in items.iter().enumerate() {
        match guard_lo_input(bytes, label) {
            Ok(()) => pending.push(index),
            Err(e) => results[index] = Some(Err(e)),
        }
    }
    if !pending.is_empty() {
        // Serialize conversions: LO is heavyweight and its profile/cache
        // machinery is not concurrency-friendly even with unique profiles.
        let _lock = LO_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let seq = LO_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let root = std::env::temp_dir().join(format!("hippo-lo-{}-{seq}", std::process::id()));
        let batch = libreoffice_convert_batch_inner(&soffice, items, &pending, &root);
        let _ = std::fs::remove_dir_all(&root);
        for (index, result) in batch {
            results[index] = Some(result);
        }
    }
    results
        .into_iter()
        .map(|r| r.unwrap_or_else(|| Err("LibreOffice conversion produced no result".into())))
        .collect()
}

fn libreoffice_convert_batch_inner(
    soffice: &Path,
    items: &[(&[u8], &str, &str)],
    pending: &[usize],
    root: &Path,
) -> Vec<(usize, Result<Vec<u8>, String>)> {
    use std::io::Read as _;
    let fail_all = |pending: &[usize], message: String| -> Vec<(usize, Result<Vec<u8>, String>)> {
        pending.iter().map(|&i| (i, Err(message.clone()))).collect()
    };
    let in_dir = root.join("input");
    let out_dir = root.join("output");
    let profile = root.join("profile");
    let home = root.join("home");
    for dir in [&in_dir, &out_dir, &profile, &home] {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return fail_all(pending, format!("cannot create temp folder: {e}"));
        }
    }
    let mut input_paths: Vec<PathBuf> = Vec::with_capacity(pending.len());
    let mut total_bytes: u64 = 0;
    for &index in pending {
        let (bytes, ext, _) = items[index];
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        let input = in_dir.join(format!("in{index}.{ext}"));
        if let Err(e) = std::fs::write(&input, bytes) {
            return fail_all(pending, format!("cannot write temp file: {e}"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&input, std::fs::Permissions::from_mode(0o600));
        }
        input_paths.push(input);
    }

    let mut cmd = Command::new(soffice);
    cmd.arg("--headless")
        .arg("--norestore")
        .arg("--convert-to")
        .arg("pdf")
        .arg("--outdir")
        .arg(&out_dir)
        .arg(format!(
            "-env:UserInstallation=file://{}",
            profile.display()
        ))
        .args(&input_paths)
        .env("HOME", &home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return fail_all(pending, format!("could not start LibreOffice: {e}"));
        }
    };
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut v);
        }
        v
    });
    let err_thread = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut v);
        }
        v
    });

    // One soffice process converts the inputs sequentially inside;
    // scale the deadline with both total bytes and file count.
    let timeout = Duration::from_secs(
        60 + (total_bytes / (5 * 1024 * 1024)).min(240) + (20 * pending.len() as u64).min(600),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() > deadline {
                    kill_tree(child.id());
                    let _ = child.wait();
                    return pending
                        .iter()
                        .map(|&i| {
                            (
                                i,
                                Err(format!(
                                    "LibreOffice conversion of this {} timed out after {}s",
                                    items[i].2,
                                    timeout.as_secs()
                                )),
                            )
                        })
                        .collect();
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                return fail_all(pending, format!("LibreOffice conversion failed: {e}"));
            }
        }
    };
    let _ = out_thread.join();
    let stderr = err_thread.join().unwrap_or_default();
    let tail = |v: &[u8]| -> String {
        let text = String::from_utf8_lossy(v).into_owned();
        let chars: Vec<char> = text.chars().collect();
        let start = chars.len().saturating_sub(500);
        chars[start..].iter().collect::<String>().trim().to_string()
    };
    if !status.success() {
        return pending
            .iter()
            .map(|&i| {
                (
                    i,
                    Err(format!(
                        "LibreOffice could not convert this {}: {}",
                        items[i].2,
                        tail(&stderr)
                    )),
                )
            })
            .collect();
    }
    let mut results: Vec<(usize, Result<Vec<u8>, String>)> = Vec::with_capacity(pending.len());
    for &index in pending {
        let label = items[index].2;
        let pdf_path = out_dir.join(format!("in{index}.pdf"));
        let result = match std::fs::read(&pdf_path) {
            Ok(pdf) if pdf.len() > 256 * 1024 * 1024 => Err(format!(
                "LibreOffice conversion of this {label} produced an oversized PDF"
            )),
            Ok(pdf) if !pdf.starts_with(b"%PDF-") => Err(format!(
                "LibreOffice conversion of this {label} produced an invalid PDF"
            )),
            Ok(pdf) => match hippo_tools::pdf_page_count(&pdf) {
                Ok(n) if n > 0 => Ok(pdf),
                _ => Err(format!(
                    "LibreOffice conversion of this {label} produced an unreadable PDF"
                )),
            },
            Err(_) => Err(format!(
                "LibreOffice could not convert this {label}: no PDF was produced {}",
                tail(&stderr)
            )),
        };
        results.push((index, result));
    }
    results
}

#[tauri::command]
pub async fn tool_word_to_pdf(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let (pdf, message) = match if state
            .word_libreoffice_preferred
            .load(AtomicOrdering::Relaxed)
        {
            libreoffice_convert(&resolved.bytes, "docx", "Word document")
        } else {
            Err("LibreOffice preference is off".to_string())
        } {
            Ok(pdf) => (
                pdf,
                "Created PDF from Word document (via LibreOffice)".to_string(),
            ),
            Err(_) => (
                hippo_tools::docx_to_pdf(&resolved.bytes)?,
                "Created PDF from Word document (simple layout)".to_string(),
            ),
        };
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_pptx_to_pdf(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if !state.pptx_tool_enabled.load(AtomicOrdering::Relaxed) {
            return Err(
                "PowerPoint → PDF is disabled — enable it in the Tools view or Settings → Tools."
                    .to_string(),
            );
        }
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = libreoffice_convert(&resolved.bytes, "pptx", "PowerPoint presentation")?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Created PDF from PowerPoint presentation (via LibreOffice)".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_xlsx_to_pdf(
    source: ToolSource,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if !state.xlsx_tool_enabled.load(AtomicOrdering::Relaxed) {
            return Err(
                "Excel → PDF is disabled — enable it in the Tools view or Settings → Tools."
                    .to_string(),
            );
        }
        let resolved = single_input!(&state, &source);
        let dest = guard_dest(
            &state,
            Path::new(&dest),
            std::slice::from_ref(&resolved.guard_path),
        )?;
        let pdf = libreoffice_convert(&resolved.bytes, "xlsx", "Excel spreadsheet")?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Created PDF from Excel spreadsheet (via LibreOffice)".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_images_to_pdf(
    sources: Vec<ToolSource>,
    dest: String,
    run_id: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        if sources.is_empty() {
            return Err("choose at least one document".to_string());
        }
        if sources.len() > hippo_tools::MAX_FILES {
            return Err(format!("too many files (max {})", hippo_tools::MAX_FILES));
        }
        let guards: Vec<PathBuf> = sources
            .iter()
            .map(|s| guard_path_for(&state, s))
            .collect::<Result<Vec<_>, _>>()?;
        let dest = guard_dest(&state, Path::new(&dest), &guards)?;
        let count = sources.len();
        let flag = run_id.as_deref().map(cancel_flag);
        let progress_id = run_id.clone().unwrap_or_default();
        let app_progress = app.clone();
        let progress = move |done: u32, total: u32| -> bool {
            if flag
                .as_ref()
                .is_some_and(|f| f.load(AtomicOrdering::Relaxed))
            {
                return false;
            }
            if !progress_id.is_empty() {
                let _ = app_progress.emit(
                    "tool-progress",
                    ToolProgress {
                        run_id: progress_id.clone(),
                        done,
                        total,
                    },
                );
            }
            true
        };
        let lazy = LazyToolInputs {
            state: state.clone(),
            sources: sources.into_iter(),
            total_bytes: 0,
        };
        let result = hippo_tools::images_to_pdf_streaming(lazy, count as u32, &progress);
        if let Some(id) = &run_id {
            unregister_cancel_flag(id);
        }
        let pdf = match result {
            Ok(pdf) => pdf,
            Err(e) if e == "cancelled" => {
                return Err("Image conversion cancelled — no file was written".to_string());
            }
            Err(e) => return Err(e),
        };
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: format!("Created PDF from {count} image(s)"),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_pdf_page_count(
    source: ToolSource,
    state: State<'_, Arc<AppState>>,
) -> Result<u32, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Library rows already carry the page count — avoid reading
        // and parsing the whole PDF just to count its pages.
        if let ToolSource::Library { id } = &source {
            let storage = state.storage.lock().unwrap();
            if let Ok(Some(row)) = storage.get_document_by_hash(id)
                && row.page_count > 0
            {
                return Ok(row.page_count);
            }
        }
        let resolved = single_input!(&state, &source);
        hippo_tools::pdf_page_count(&resolved.bytes)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Best-effort restore of the document that was open before a tool
/// borrowed the single PDFium worker (PDF→JPG export, thumbnails).
fn restore_prev_document(
    state: &Arc<AppState>,
    prev_ui_id: &Option<String>,
    prev_external_path: &Option<PathBuf>,
) {
    if let Some(prev_id) = prev_ui_id {
        if prev_id.starts_with("external:") {
            if let Some(path) = prev_external_path {
                let _ = open_document_blocking(state, path, None, false);
            }
        } else {
            let blob = blob_path(&blobs_dir_of(state), prev_id);
            let _ = open_document_blocking(state, &blob, None, true);
        }
    }
}

/// Render small page thumbnails (data URLs, null per failed page) for
/// the organize editor, through the single PDFium worker. Renders at
/// most `max_pages` pages from the start; the previously open document
/// is reopened afterwards, like PDF→JPG.
#[tauri::command]
pub async fn tool_pdf_thumbnails(
    source: ToolSource,
    max_pages: Option<u32>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<Option<String>>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = single_input!(&state, &source);
        let cap = max_pages.unwrap_or(120).clamp(1, 200) as usize;
        let prev_info = state.info.lock().unwrap().clone();
        let prev_ui_id = prev_info.as_ref().map(|info| info.id.clone());
        let prev_external_path = prev_info.as_ref().and_then(|info| info.source_path.clone());

        let run =
            |state: &Arc<AppState>| -> Result<Vec<Option<String>>, String> {
                let millis = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let tmp_dir = state.cache_pages_dir.join("tool-input");
                std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
                let tmp = tmp_dir.join(format!("thumbs-{millis}.pdf"));
                std::fs::write(&tmp, &resolved.bytes).map_err(|e| e.to_string())?;
                let finish = |state: &Arc<AppState>| {
                    let rx = state.worker.submit_close();
                    let _ = rx.recv();
                    let _ = std::fs::remove_file(&tmp);
                };
                let rx = state.worker.submit_open(tmp.clone(), None);
                let outcome = match rx.recv() {
                    Ok(Ok(outcome)) => outcome,
                    Ok(Err(e)) => {
                        let _ = std::fs::remove_file(&tmp);
                        return Err(e);
                    }
                    Err(_) => {
                        let _ = std::fs::remove_file(&tmp);
                        return Err("render worker unavailable".to_string());
                    }
                };
                let page_count = outcome.info.page_count as usize;
                let count = page_count.min(cap);
                let epoch = state.epoch.load(AtomicOrdering::Relaxed);
                let doc_hash = engine::doc_hash_of(&outcome.info.id);
                let mut thumbs: Vec<Option<String>> = Vec::with_capacity(count);
                for page in 0..count {
                    let size = outcome.info.page_sizes.get(page).copied().unwrap_or(
                        hippo_core::PageSize {
                            width: 612.0,
                            height: 792.0,
                        },
                    );
                    let max_dim = size.width.max(size.height).max(1.0);
                    let scale = (200.0 / max_dim).clamp(0.05, 1.0);
                    let key = engine::CacheKey::new(
                        &doc_hash,
                        page as u32,
                        hippo_document::bucket_scale(scale),
                        0,
                    );
                    let rx = state.worker.submit_render(key, epoch, 2);
                    match rx.recv() {
                        Ok(Ok(bytes)) => {
                            use base64::Engine as _;
                            thumbs.push(Some(format!(
                                "data:image/png;base64,{}",
                                base64::engine::general_purpose::STANDARD.encode(&*bytes)
                            )));
                        }
                        _ => thumbs.push(None),
                    }
                }
                finish(state);
                Ok(thumbs)
            };

        let result = run(&state);
        restore_prev_document(&state, &prev_ui_id, &prev_external_path);
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

/// PDF → JPEG renders through the single PDFium worker (the only safe
/// owner of a document handle). The previously open document is reopened
/// afterwards so the reader is undisturbed.
#[tauri::command]
pub async fn tool_pdf_to_jpg(
    source: ToolSource,
    dest_dir: String,
    scale: f32,
    run_id: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let flag = run_id.as_deref().map(cancel_flag);
        let progress_id = run_id.clone().unwrap_or_default();
        let app_progress = app.clone();
        let resolved = single_input!(&state, &source);
        let dir = guard_dir(&state, Path::new(&dest_dir))?;

        // Snapshot the currently open document for restoration afterwards.
        // `info.id` carries the UI-facing identity (library hash or
        // `external:<hash>`); `open_document_id` is the worker's own id.
        let prev_info = state.info.lock().unwrap().clone();
        let prev_ui_id = prev_info.as_ref().map(|info| info.id.clone());
        let prev_external_path = prev_info.as_ref().and_then(|info| info.source_path.clone());

        let run = |state: &Arc<AppState>| -> Result<usize, String> {
            let millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let tmp_dir = state.cache_pages_dir.join("tool-input");
            std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
            let tmp = tmp_dir.join(format!("input-{millis}.pdf"));
            std::fs::write(&tmp, &resolved.bytes).map_err(|e| e.to_string())?;

            let finish = |state: &Arc<AppState>| {
                let rx = state.worker.submit_close();
                let _ = rx.recv();
                let _ = std::fs::remove_file(&tmp);
            };

            let rx = state.worker.submit_open(tmp.clone(), None);
            let outcome = match rx.recv() {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(e)) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err("render worker unavailable".to_string());
                }
            };
            let page_count = outcome.info.page_count;
            if page_count == 0 || page_count as usize > hippo_tools::MAX_OUTPUTS {
                finish(state);
                return Err(format!(
                    "too many pages to export as JPG (max {})",
                    hippo_tools::MAX_OUTPUTS
                ));
            }
            let epoch = state.epoch.load(AtomicOrdering::Relaxed);
            let doc_hash = engine::doc_hash_of(&outcome.info.id);
            let stem = stem_of(&resolved.original_name);
            let requested = if scale.is_finite() && scale > 0.0 {
                scale.min(4.0)
            } else {
                1.5
            };
            // Raw-RGB pipeline, one page ahead: submit the next
            // render before JPEG-encoding the current page, and skip
            // the PNG encode/decode round-trip the worker used to do.
            let submit_page = |page: u32| {
                let size = outcome
                    .info
                    .page_sizes
                    .get(page as usize)
                    .copied()
                    .unwrap_or(hippo_core::PageSize {
                        width: 612.0,
                        height: 792.0,
                    });
                let max_dim = size.width.max(size.height).max(1.0);
                let eff_scale = requested.min(8192.0 / max_dim);
                let key = engine::CacheKey::new(
                    &doc_hash,
                    page,
                    hippo_document::bucket_scale(eff_scale),
                    0,
                );
                state.worker.submit_render_rgb(key, epoch)
            };
            if !progress_id.is_empty() {
                let _ = app_progress.emit(
                    "tool-progress",
                    ToolProgress {
                        run_id: progress_id.clone(),
                        done: 0,
                        total: page_count,
                    },
                );
            }
            let mut written = 0usize;
            let mut pending = submit_page(0);
            for page in 0..page_count {
                let (rgb_w, rgb_h, rgb) = match pending.recv() {
                    Ok(Ok(raster)) => raster,
                    Ok(Err(e)) => {
                        finish(state);
                        return Err(e);
                    }
                    Err(_) => {
                        finish(state);
                        return Err("render worker unavailable".to_string());
                    }
                };
                if flag
                    .as_ref()
                    .is_some_and(|f| f.load(AtomicOrdering::Relaxed))
                {
                    finish(state);
                    return Err(
                        "PDF → JPG cancelled — pages already written remain in the chosen folder"
                            .to_string(),
                    );
                }
                if page + 1 < page_count {
                    pending = submit_page(page + 1);
                }
                let jpeg = match hippo_tools::rgb_to_jpeg(&rgb, rgb_w, rgb_h, 88) {
                    Ok(jpeg) => jpeg,
                    Err(e) => {
                        finish(state);
                        return Err(e);
                    }
                };
                if jpeg.len() as u64 > hippo_tools::MAX_JPEG_BYTES {
                    finish(state);
                    return Err("a rendered page exceeds the 32 MiB JPEG limit".to_string());
                }
                let dest = dir.join(format!("{stem}-p{}.jpg", page + 1));
                if dest == resolved.guard_path {
                    finish(state);
                    return Err("destination would overwrite the source file".to_string());
                }
                if let Err(e) = write_output(&dest, &jpeg) {
                    finish(state);
                    return Err(e);
                }
                written += 1;
                if !progress_id.is_empty() {
                    let _ = app_progress.emit(
                        "tool-progress",
                        ToolProgress {
                            run_id: progress_id.clone(),
                            done: page + 1,
                            total: page_count,
                        },
                    );
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Ok(written)
        };

        let result = run(&state);
        if let Some(id) = &run_id {
            unregister_cancel_flag(id);
        }
        // Restore whatever was open before the tool ran (best-effort).
        restore_prev_document(&state, &prev_ui_id, &prev_external_path);
        let written = result?;
        Ok(ToolReport {
            outputs: written,
            message: format!("Exported {written} JPG page(s)"),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Root for tool outputs destined for the library: tools write to a
/// unique temp dir (direct destinations inside library storage are
/// barred by `guard_dest`), then `import_tool_outputs` stores them as
/// library documents and cleans up.
fn tool_temp_root() -> PathBuf {
    std::env::temp_dir().join("hippocodex-tools")
}

#[tauri::command]
pub fn tool_temp_output_path(name: String) -> Result<String, String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let dir = tool_temp_root().join(format!("{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create temp output dir: {e}"))?;
    if name.trim().is_empty() {
        return Ok(dir.to_string_lossy().into_owned());
    }
    let file_name = Path::new(&name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    Ok(dir.join(file_name).to_string_lossy().into_owned())
}

#[derive(Clone, Serialize)]
pub struct ToolImportResult {
    pub id: String,
    pub name: String,
    pub is_new: bool,
}

/// Store tool output file(s) written under the temp root as library
/// documents (deduplicated by content hash like any import), enqueue
/// indexing, and remove the temp outputs.
#[tauri::command]
pub async fn import_tool_outputs(
    path: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<ToolImportResult>, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let canonical = PathBuf::from(&path)
            .canonicalize()
            .map_err(|e| format!("cannot access tool output: {e}"))?;
        let root = tool_temp_root()
            .canonicalize()
            .map_err(|e| format!("cannot access tool temp dir: {e}"))?;
        if !canonical.starts_with(&root) {
            return Err("tool output is outside the temp workspace".to_string());
        }
        let mut files: Vec<PathBuf> = Vec::new();
        if canonical.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(&canonical)
                .map_err(|e| format!("cannot read tool output dir: {e}"))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file())
                .collect();
            entries.sort();
            files.extend(entries);
        } else {
            files.push(canonical.clone());
        }
        let mut results = Vec::new();
        for f in &files {
            let (id, is_new) = crate::library::import_to_library(&state, f, None)?;
            crate::indexer::enqueue_index(&state, [id.clone()]);
            let name = f
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("document")
                .to_string();
            results.push(ToolImportResult { id, name, is_new });
        }
        for f in &files {
            let _ = std::fs::remove_file(f);
        }
        if canonical.is_dir() {
            let _ = std::fs::remove_dir(&canonical);
        } else if let Some(parent) = canonical.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        Ok(results)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn minimal_pptx() -> Vec<u8> {
        // Structurally complete minimal deck (content types, layout,
        // master, theme) — LibreOffice rejects bare-minimum packages
        // that Hippocodex's own parser tolerates.
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in [
            ("[Content_Types].xml", br##"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"## as &[u8]),
            ("_rels/.rels", br##"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"## as &[u8]),
            ("ppt/presentation.xml", br##"<?xml version="1.0"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="9144000" cy="5143500"/><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"## as &[u8]),
            ("ppt/_rels/presentation.xml.rels", br##"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="slideMasters/slideMaster1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/></Relationships>"## as &[u8]),
            ("ppt/slides/slide1.xml", br##"<?xml version="1.0"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="457200" y="228600"/><a:ext cx="8229600" cy="1143000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="3200" b="1"/><a:t>Hello slides</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"## as &[u8]),
            ("ppt/slides/_rels/slide1.xml.rels", br##"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/></Relationships>"## as &[u8]),
            ("ppt/slideLayouts/slideLayout1.xml", br##"<?xml version="1.0"?><p:sldLayout xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" type="blank"><p:cSld name="Blank"><p:spTree/></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"## as &[u8]),
            ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", br##"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"## as &[u8]),
            ("ppt/slideMasters/slideMaster1.xml", br##"<?xml version="1.0"?><p:sldMaster xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree/></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"## as &[u8]),
            ("ppt/slideMasters/_rels/slideMaster1.xml.rels", br##"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/></Relationships>"## as &[u8]),
            ("ppt/theme/theme1.xml", br##"<?xml version="1.0"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectLst/></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"## as &[u8]),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn libreoffice_converts_pptx_when_available() {
        if libreoffice_path().is_none() {
            eprintln!("skipping: LibreOffice not detected on this system");
            return;
        }
        let pdf = libreoffice_convert(&minimal_pptx(), "pptx", "PowerPoint presentation")
            .expect("LibreOffice conversion must succeed");
        assert!(pdf.starts_with(b"%PDF-"));
        assert_eq!(hippo_tools::pdf_page_count(&pdf).unwrap_or(0), 1);
    }

    #[test]
    fn libreoffice_batch_converts_many_when_available() {
        if libreoffice_path().is_none() {
            eprintln!("skipping: LibreOffice not detected on this system");
            return;
        }
        let pptx = minimal_pptx();
        let results = libreoffice_convert_many(&[
            (pptx.as_slice(), "pptx", "PowerPoint presentation"),
            (b"not a zip", "pptx", "PowerPoint presentation"),
            (pptx.as_slice(), "pptx", "PowerPoint presentation"),
        ]);
        assert_eq!(results.len(), 3);
        // Guard failures are per-item and don't abort the batch.
        assert!(results[1].is_err());
        for result in [&results[0], &results[2]] {
            let pdf = result.as_ref().expect("batch conversion must succeed");
            assert!(pdf.starts_with(b"%PDF-"));
            assert_eq!(hippo_tools::pdf_page_count(pdf).unwrap_or(0), 1);
        }
    }

    #[test]
    fn libreoffice_guard_rejects_non_zip() {
        let err = guard_lo_input(b"not a zip", "PowerPoint presentation").unwrap_err();
        assert!(err.contains("readable"), "{err}");
    }
}
