//! Note attachments: app-private per-workspace files referenced from note
//! Markdown as `hippo-attach://localhost/<file>` URLs.

use super::AppState;
use crate::formats::*;
use crate::vault::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

/// Attachments live app-privately per workspace, outside the DB:
/// `workspaces/<id>/attachments/<uuid>.<ext>`, referenced from note
/// Markdown as `hippo-attach://localhost/<file>` image URLs.
pub(crate) fn attachments_dir_of(state: &Arc<AppState>) -> PathBuf {
    let workspace_id = state.workspace_id.lock().unwrap().clone();
    state
        .data_dir
        .join("workspaces")
        .join(&workspace_id)
        .join("attachments")
}

pub const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn attachment_ext_and_mime(head: &[u8]) -> Option<(&'static str, &'static str)> {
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

pub(crate) fn valid_attachment_filename(name: &str) -> bool {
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

pub(crate) fn write_attachment(
    state: &Arc<AppState>,
    id: &str,
    bytes: &[u8],
) -> Result<String, String> {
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

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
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
pub fn save_attachment(
    id: String,
    data_base64: String,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    let bytes = base64_decode(&data_base64)?;
    write_attachment(&state, &id, &bytes)
}

/// Copy a picker-approved image file into the attachment store.
#[tauri::command]
pub fn import_attachment_file(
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
pub(crate) fn attachment_refs_in_body(body: &str) -> Vec<String> {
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

pub(crate) fn referenced_attachments(state: &Arc<AppState>) -> std::collections::HashSet<String> {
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

/// Delete attachment files no note references (startup sweep).
/// Never runs while locked: the placeholder storage has no notes, so
/// the sweep would mistake every attachment for garbage.
pub(crate) fn gc_attachments(state: &Arc<AppState>) {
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
