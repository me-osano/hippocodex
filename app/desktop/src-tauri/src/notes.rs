//! Notes commands: CRUD, versions, tags, and Markdown export. Bodies are
//! addressed by note ID; storage is revision-checked in `hippo-storage`.

use super::{AppState, blob_keys_with_thumbs, blobs_dir_of, err_string, remove_blob_files};
use crate::attachments::*;
use crate::formats::*;
use hippo_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

/// Write a note's body to its library entry's blob (standalone
/// entries are `note:<uuid>`; Markdown twins keep the document blob
/// in sync with the editable note). Best-effort: storage already
/// updated the entry's content hash, and the startup sweep repairs
/// any missed blob.
fn sync_note_entry_blob(state: &Arc<AppState>, note: &Note) {
    let entry_id = note
        .document_id
        .clone()
        .or_else(|| Some(format!("note:{}", note.id)));
    let Some(entry_id) = entry_id else { return };
    let is_markdown = {
        let storage = state.storage.lock().unwrap();
        storage
            .get_document_by_hash(&entry_id)
            .ok()
            .flatten()
            .map(|d| d.kind == DocumentKind::Markdown)
            .unwrap_or(false)
    };
    if !is_markdown {
        return;
    }
    let path = crate::blob_path(&blobs_dir_of(state), &entry_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(&path, note.body.as_bytes()) {
        eprintln!("[notes] failed to sync library blob for {entry_id}: {e}");
    }
}

#[tauri::command]
pub fn create_note(
    id: String,
    body: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Note, String> {
    let note = {
        let mut storage = state.storage.lock().unwrap();
        storage.create_note(&id, &body).map_err(err_string)?
    };
    sync_note_entry_blob(&state, &note);
    Ok(note)
}

#[tauri::command]
pub fn get_note(id: String, state: State<'_, Arc<AppState>>) -> Result<Option<Note>, String> {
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
pub fn list_note_versions(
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
pub fn get_note_version(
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
pub fn ensure_document_note_id(
    document_id: String,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>, String> {
    // Fast path: the linked note already exists (the common case when
    // opening from the library) — skip re-reading the whole blob.
    {
        let storage = state.storage.lock().unwrap();
        if let Ok(Some(note)) = storage.get_note_by_document(&document_id) {
            return Ok(Some(note.id));
        }
        // Convention-linked entry (`note:<uuid>`): adopt without a
        // blob read (storage links the existing note; body unused).
        if let Some(nid) = document_id.strip_prefix("note:") {
            if let Ok(Some(_)) = storage.get_note(nid) {
                drop(storage);
                let mut storage = state.storage.lock().unwrap();
                let note = storage
                    .ensure_document_note(&document_id, "")
                    .map_err(err_string)?;
                return Ok(Some(note.id));
            }
        }
    }
    register_document_note_from_blob(state.inner(), &document_id)?;
    let storage = state.storage.lock().unwrap();
    let note = storage
        .get_note_by_document(&document_id)
        .map_err(err_string)?;
    Ok(note.map(|n| n.id))
}

#[tauri::command]
pub fn list_notes(state: State<'_, Arc<AppState>>) -> Result<Vec<NoteSummary>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_notes()
        .map_err(err_string)
}

#[tauri::command]
pub fn set_note_tags(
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
pub fn save_note(
    id: String,
    body: String,
    revision: u32,
    max_versions: u32,
    state: State<'_, Arc<AppState>>,
) -> Result<Note, String> {
    let note = {
        let mut storage = state.storage.lock().unwrap();
        storage
            .save_note(&id, &body, revision, max_versions)
            .map_err(err_string)?
    };
    sync_note_entry_blob(&state, &note);
    Ok(note)
}

#[tauri::command]
/// Remove attachment files referenced only by a permanently deleted
/// note body (shared by delete_note and empty-trash purging).
pub(crate) fn gc_note_attachments(state: &Arc<AppState>, body: &str) {
    let referenced = referenced_attachments(state);
    let dir = attachments_dir_of(state);
    for name in attachment_refs_in_body(body) {
        if !referenced.contains(&name) {
            let _ = std::fs::remove_file(dir.join(&name));
        }
    }
}

#[tauri::command]
pub fn delete_note(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let (body, document_id) = {
        let storage = state.storage.lock().unwrap();
        match storage.get_note(&id).map_err(err_string)? {
            Some(note) => (Some(note.body), note.document_id),
            None => (None, None),
        }
    };
    {
        let mut storage = state.storage.lock().unwrap();
        // Storage cascades to the linked library document.
        storage.delete_note(&id).map_err(err_string)?;
    }
    if let Some(body) = body {
        gc_note_attachments(&state, &body);
    }
    let entry_id = document_id.or_else(|| Some(format!("note:{id}")));
    if let Some(doc_id) = entry_id {
        // Only reclaim the blob when the document actually went with
        // the note (Markdown twins); companion docs of other kinds stay.
        let doc_gone = {
            let storage = state.storage.lock().unwrap();
            storage
                .get_document_by_hash(&doc_id)
                .ok()
                .flatten()
                .is_none()
        };
        if doc_gone {
            remove_blob_files(&blobs_dir_of(&state), &blob_keys_with_thumbs(&[doc_id]));
        }
    }
    Ok(())
}

/// Move a note to Trash (soft delete: restorable, attachments kept).
#[tauri::command]
pub fn trash_note(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .trash_note(&id)
        .map_err(err_string)
}

/// Restore a trashed note.
#[tauri::command]
pub fn restore_note(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state
        .storage
        .lock()
        .unwrap()
        .restore_trashed_note(&id)
        .map_err(err_string)
}

/// Trashed notes for the Trash view, most recently trashed first.
#[tauri::command]
pub fn list_trashed_notes(state: State<'_, Arc<AppState>>) -> Result<Vec<NoteSummary>, String> {
    state
        .storage
        .lock()
        .unwrap()
        .list_trashed_notes()
        .map_err(err_string)
}
/// Write a note's current Markdown body to a user-chosen destination
/// (the destination comes from the native save dialog in the frontend;
/// the note itself is addressed by ID only).
#[tauri::command]
pub async fn export_note(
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
