//! Workspace commands: activation/switching helpers shared with the vault
//! module, plus create/delete workspace IPC.

use super::{AppState, err_string};
use crate::attachments::*;
use crate::blobs::*;
use crate::formats::*;
use crate::indexer::*;
use crate::vault::*;
use hippo_core::InMemorySearcher;
use hippo_storage::Storage;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

pub(crate) fn valid_workspace_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn workspace_paths(data_dir: &Path, id: &str) -> (PathBuf, PathBuf) {
    let root = data_dir.join("workspaces").join(id);
    (root.join("hippocodex.db"), root.join("blobs"))
}

pub(crate) fn close_open_document(state: &Arc<AppState>) {
    let rx = state.worker.submit_close();
    let _ = rx.recv();
}

/// Drop the live database handle for an empty in-memory placeholder
/// and reset per-document session state. Used before file-level vault
/// surgery (releasing SQLite locks) and whenever a vault locks.
pub(crate) fn swap_placeholder_storage(state: &Arc<AppState>) {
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
pub(crate) fn encrypt_workspace_files(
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

pub(crate) fn post_open_maintenance(storage: &mut Storage, blobs: &Path) {
    match storage.purge_expired_trash_ids(hippo_storage::TRASH_RETENTION_SECS) {
        Ok(ids) => remove_blob_files(blobs, &ids),
        Err(e) => eprintln!("[workspace] trash purge failed: {e}"),
    }
    match storage.purge_expired_trashed_notes(hippo_storage::TRASH_RETENTION_SECS) {
        Ok(ids) if !ids.is_empty() => {
            eprintln!("[workspace] purged {} expired trashed notes", ids.len());
        }
        Ok(_) => {}
        Err(e) => eprintln!("[workspace] note trash purge failed: {e}"),
    }
    // Materialize blobs for note entries backfilled by the v14
    // migration (attachment GC below still runs post-install).
    if let Ok(docs) = storage.list_library() {
        for doc in &docs {
            if !doc.id.starts_with("note:") {
                continue;
            }
            let path = blob_path(blobs, &doc.id);
            if path.exists() {
                continue;
            }
            let nid = doc.id.strip_prefix("note:").unwrap_or(&doc.id);
            if let Ok(Some(note)) = storage.get_note(nid) {
                let hash = crate::sha256_hex(note.body.as_bytes());
                let stale = storage
                    .document_content_hash(&doc.id)
                    .ok()
                    .flatten()
                    .as_deref()
                    != Some(hash.as_str());
                if stale || !path.exists() {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if std::fs::write(&path, note.body.as_bytes()).is_ok() && stale {
                        let _ = storage.set_document_content_hash(
                            &doc.id,
                            &hash,
                            note.body.len() as i64,
                        );
                    }
                }
            }
        }
    }
    // Attachment GC + indexer scan run after the caller installs the
    // storage and clears the locked flag (both guard on it).
}

/// Make `id` the active workspace: swap storage/blobs roots, finishing
/// any interrupted vault conversion when a data key is available, or
/// entering locked state (placeholder storage) when the workspace is a
/// vault without a cached key. Caller closes the open document first.
pub(crate) fn activate_workspace(state: &Arc<AppState>, id: &str) -> Result<(), String> {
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
pub async fn ensure_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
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
pub async fn switch_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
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

/// Delete a workspace's database and blob copies. Refuses the active
/// workspace (switch away first) — the caller owns that ordering.
#[tauri::command]
pub async fn delete_workspace(id: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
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
