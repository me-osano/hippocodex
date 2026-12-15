//! Encrypted vaults: key-envelope helpers, blob encryption glue, and the
//! unlock/lock/passphrase commands.

use super::AppState;
use crate::workspaces::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

pub(crate) fn vault_is_locked(state: &AppState) -> bool {
    *state.vault_locked.lock().unwrap()
}

pub(crate) fn vault_key_for(state: &AppState, workspace_id: &str) -> Option<[u8; 32]> {
    state
        .vault_keys
        .lock()
        .unwrap()
        .get(workspace_id)
        .map(|k| **k)
}

/// `(workspace_id, data_key)` for the active workspace when it is an
/// unlocked vault; `None` for plain workspaces and locked vaults.
pub(crate) fn active_vault(state: &AppState) -> Option<(String, [u8; 32])> {
    let workspace_id = state.workspace_id.lock().unwrap().clone();
    vault_key_for(state, &workspace_id).map(|key| (workspace_id, key))
}

pub(crate) fn vault_json_path(data_dir: &Path, workspace_id: &str) -> PathBuf {
    data_dir
        .join("workspaces")
        .join(workspace_id)
        .join("vault.json")
}

pub(crate) fn read_vault_envelope(
    data_dir: &Path,
    workspace_id: &str,
) -> Option<hippo_storage::VaultKeyEnvelope> {
    let text = std::fs::read_to_string(vault_json_path(data_dir, workspace_id)).ok()?;
    serde_json::from_str(&text).ok()
}

pub(crate) fn write_vault_envelope(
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
pub(crate) fn vault_temp_dir(state: &AppState) -> PathBuf {
    state
        .cache_pages_dir
        .parent()
        .unwrap_or(&state.cache_pages_dir)
        .join("vault-temp")
}

pub(crate) fn clear_vault_temp(state: &AppState) {
    let dir = vault_temp_dir(state);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Cheap HCBL sniff: reads at most one header (29 bytes), never the
/// whole file — used on hot paths that only need the encrypted bit.
pub(crate) fn file_is_encrypted_blob(path: &Path) -> bool {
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

#[derive(Clone, Serialize)]
pub struct VaultStatus {
    pub is_vault: bool,
    pub locked: bool,
    pub workspace_id: String,
}

#[tauri::command]
pub fn vault_status(state: State<'_, Arc<AppState>>) -> VaultStatus {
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
pub async fn unlock_vault(
    passphrase: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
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
pub async fn lock_vault(state: State<'_, Arc<AppState>>) -> Result<(), String> {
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
pub async fn encrypt_current_workspace(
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
pub fn prepare_for_exit(state: State<'_, Arc<AppState>>) {
    clear_vault_temp(&state);
}

/// Re-wrap the active vault's data key under a new passphrase.
#[tauri::command]
pub async fn change_vault_passphrase(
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
