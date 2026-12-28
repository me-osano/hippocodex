//! Content-addressed blob store: bytes live at `xx/<sha256-hex>` under the
//! workspace blob root, written atomically (tempfile + rename), deduplicated
//! by content. Originals outside the store are only ever read.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use hippo_core::BlobHash;
use sha2::{Digest, Sha256};

use crate::store::StoreError;

pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_for(&self, hash: BlobHash) -> PathBuf {
        let hex = hash.to_hex();
        self.root.join(&hex[..2]).join(&hex)
    }

    pub fn contains(&self, hash: BlobHash) -> bool {
        self.path_for(hash).is_file()
    }

    /// Store `bytes` (deduped). Returns (hash, size).
    pub fn put(&self, bytes: &[u8]) -> Result<(BlobHash, u64), StoreError> {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let hash = BlobHash(hasher.finalize().into());
        let size = bytes.len() as u64;
        let dest = self.path_for(hash);
        if dest.is_file() {
            return Ok((hash, size));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.tmp_path(&dest);
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, &dest)?;
        Ok((hash, size))
    }

    /// Hash + copy a file into the store without loading it whole.
    pub fn put_file(&self, src: &Path) -> Result<(BlobHash, u64), StoreError> {
        let mut file = fs::File::open(src)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut size: u64 = 0;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        let hash = BlobHash(hasher.finalize().into());
        let dest = self.path_for(hash);
        if dest.is_file() {
            return Ok((hash, size));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.tmp_path(&dest);
        fs::copy(src, &tmp)?;
        fs::rename(&tmp, &dest)?;
        Ok((hash, size))
    }

    pub fn read(&self, hash: BlobHash) -> Result<Vec<u8>, StoreError> {
        Ok(fs::read(self.path_for(hash))?)
    }

    fn tmp_path(&self, dest: &Path) -> PathBuf {
        // Same directory as dest so rename stays on one filesystem (atomic).
        let name = dest.file_name().expect("blob path has a filename");
        dest.with_file_name(format!(".{}.tmp", name.to_string_lossy()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hippo-blob-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn put_dedupes_and_roundtrips() {
        let root = temp_root("dedupe");
        let store = BlobStore::new(&root);
        let (h1, s1) = store.put(b"hello").unwrap();
        let (h2, s2) = store.put(b"hello").unwrap();
        assert_eq!(h1, h2);
        assert_eq!((s1, s2), (5, 5));
        assert_eq!(store.read(h1).unwrap(), b"hello");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn put_file_hashes_content() {
        let root = temp_root("file");
        let src = root.join("src.bin");
        fs::write(&src, b"file-content").unwrap();
        let store = BlobStore::new(&root.join("blobs"));
        let (hash, size) = store.put_file(&src).unwrap();
        assert_eq!(size, 12);
        assert_eq!(store.read(hash).unwrap(), b"file-content");
        let _ = fs::remove_dir_all(&root);
    }
}
