//! Content-addressed blob store: vault-aware read/write of managed copies
//! and note attachments. Blobs are SHA-256-addressed and immutable.

use super::AppState;
use crate::attachments::*;
use crate::vault::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn blobs_dir_of(state: &AppState) -> PathBuf {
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

/// SHA-256 hex of in-memory bytes (verifier + bundle paths).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex_lower(&Sha256::digest(bytes))
}

/// Total size of regular files under `dir` (recursive, symlinks not
/// followed). Missing/unreadable entries count as zero.
pub(crate) fn dir_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file()
                && let Ok(meta) = entry.metadata()
            {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Blob files (`<64-hex>.bin`) under `blobs_dir` whose hash is not a
/// known document id (orphans left by interrupted deletes).
pub(crate) fn scan_orphan_blobs(
    blobs_dir: &Path,
    known: &std::collections::HashSet<String>,
) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = vec![blobs_dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                let path = entry.path();
                let is_blob = path.extension().is_some_and(|ext| ext == "bin")
                    && path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|stem| {
                            stem.len() == 64
                                && stem.bytes().all(|b| b.is_ascii_hexdigit())
                                && !known.contains(stem)
                        });
                if is_blob {
                    count += 1;
                    if let Ok(meta) = entry.metadata() {
                        bytes = bytes.saturating_add(meta.len());
                    }
                }
            }
        }
    }
    (count, bytes)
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
pub(crate) fn blob_hash_of_path(path: &Path) -> Option<String> {
    if is_blob_file_name(path) {
        path.file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|s| s.to_string())
    } else {
        None
    }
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
pub(crate) fn ensure_blob_state(state: &Arc<AppState>, source: &Path) -> Option<String> {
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
pub(crate) fn resolve_readable_blob_path(
    state: &Arc<AppState>,
    hash: &str,
) -> Result<PathBuf, String> {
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
pub(crate) fn is_blob_file_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| {
            n.len() == 68 && n.ends_with(".bin") && n[..64].chars().all(|c| c.is_ascii_hexdigit())
        })
        .unwrap_or(false)
}

/// Reclaim blob files for permanently deleted documents. Document ids
/// are content hashes with exactly one row per hash, so once the row
/// is gone no library entry can reference the blob. Best-effort: a
/// missing/unremovable file is left for the next sweep, never fatal.
pub(crate) fn remove_blob_files(blobs_dir: &Path, ids: &[String]) {
    for id in ids {
        let path = blob_path(blobs_dir, id);
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("[storage] could not reclaim blob {}: {e}", path.display());
        }
    }
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_bytes_and_orphan_scan() {
        let dir = std::env::temp_dir().join("hippo-blob-scan-test");
        let _ = std::fs::remove_dir_all(&dir);
        let shard = dir.join("ab");
        std::fs::create_dir_all(&shard).unwrap();
        let known_blob = "ab".to_string() + &"1".repeat(62);
        let orphan_blob = "cd".to_string() + &"2".repeat(62);
        std::fs::write(shard.join(format!("{known_blob}.bin")), b"12345").unwrap();
        std::fs::write(dir.join(format!("{orphan_blob}.bin")), b"123").unwrap();
        std::fs::write(dir.join("notes.txt"), b"12").unwrap();
        assert_eq!(dir_bytes(&dir), 10);
        let known: std::collections::HashSet<String> = [known_blob].into_iter().collect();
        let (count, bytes) = scan_orphan_blobs(&dir, &known);
        assert_eq!(count, 1);
        assert_eq!(bytes, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
