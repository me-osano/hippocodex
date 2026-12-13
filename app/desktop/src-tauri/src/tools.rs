//! Document-tools commands: resolve inputs (library ids or picked files),
//! guard destinations, run pure converters from `hippo-tools`, write
//! outputs only where the user chose via native dialogs. Inputs are capped
//! and destinations can never land inside library storage or on a source.

use crate::engine;
use crate::{AppState, blob_path, blobs_dir_of, open_document_blocking};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;
use tauri::State;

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

#[tauri::command]
pub async fn tool_merge(
    sources: Vec<ToolSource>,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = resolve_many(&state, &sources)?;
        let guards: Vec<PathBuf> = resolved.iter().map(|r| r.guard_path.clone()).collect();
        let dest = guard_dest(&state, Path::new(&dest), &guards)?;
        let inputs: Vec<Vec<u8>> = resolved.into_iter().map(|r| r.bytes).collect();
        let count = inputs.len();
        let pdf = hippo_tools::merge_pdfs(&inputs)?;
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

#[tauri::command]
pub async fn tool_compress(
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
        let before = resolved.bytes.len();
        let pdf = hippo_tools::compress_pdf(&resolved.bytes)?;
        let after = pdf.len();
        write_output(&dest, &pdf)?;
        let message = if after < before {
            format!("Compressed {before} → {after} bytes")
        } else {
            format!("Already compressed ({after} bytes)")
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
        let pdf = hippo_tools::docx_to_pdf(&resolved.bytes)?;
        write_output(&dest, &pdf)?;
        Ok(ToolReport {
            outputs: 1,
            message: "Created PDF from Word document".to_string(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tool_images_to_pdf(
    sources: Vec<ToolSource>,
    dest: String,
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = resolve_many(&state, &sources)?;
        let guards: Vec<PathBuf> = resolved.iter().map(|r| r.guard_path.clone()).collect();
        let dest = guard_dest(&state, Path::new(&dest), &guards)?;
        let inputs: Vec<Vec<u8>> = resolved.into_iter().map(|r| r.bytes).collect();
        let count = inputs.len();
        let pdf = hippo_tools::images_to_pdf(&inputs)?;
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
        let resolved = single_input!(&state, &source);
        hippo_tools::pdf_page_count(&resolved.bytes)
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
    state: State<'_, Arc<AppState>>,
) -> Result<ToolReport, String> {
    let state: Arc<AppState> = (*state).clone();
    tauri::async_runtime::spawn_blocking(move || {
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
            let mut written = 0usize;
            for page in 0..page_count {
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
                let rx = state.worker.submit_render(key, epoch, 1);
                let png = match rx.recv() {
                    Ok(Ok(bytes)) => bytes,
                    Ok(Err(e)) => {
                        finish(state);
                        return Err(e);
                    }
                    Err(_) => {
                        finish(state);
                        return Err("render worker unavailable".to_string());
                    }
                };
                let jpeg = hippo_tools::png_to_jpeg(&png, 88)?;
                if jpeg.len() as u64 > hippo_tools::MAX_JPEG_BYTES {
                    finish(state);
                    return Err("a rendered page exceeds the 32 MiB JPEG limit".to_string());
                }
                let dest = dir.join(format!("{stem}-p{}.jpg", page + 1));
                if dest == resolved.guard_path {
                    finish(state);
                    return Err("destination would overwrite the source file".to_string());
                }
                write_output(&dest, &jpeg)?;
                written += 1;
            }
            let _ = std::fs::remove_file(&tmp);
            Ok(written)
        };

        let result = run(&state);
        // Restore whatever was open before the tool ran (best-effort).
        if let Some(prev_id) = &prev_ui_id {
            if prev_id.starts_with("external:") {
                if let Some(path) = &prev_external_path {
                    let _ = open_document_blocking(&state, path, None, false);
                }
            } else {
                let blob = blob_path(&blobs_dir_of(&state), prev_id);
                let _ = open_document_blocking(&state, &blob, None, true);
            }
        }
        let written = result?;
        Ok(ToolReport {
            outputs: written,
            message: format!("Exported {written} JPG page(s)"),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
