//! Content-addressed blob identity: SHA-256 hashes and their hex form.

use serde::{Deserialize, Serialize};

/// SHA-256 content hash identifying a blob in the content-addressed store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlobHash(pub [u8; 32]);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BlobHashError {
    #[error("blob hash hex must be 64 characters, got {0}")]
    WrongLength(usize),
    #[error("blob hash contains non-hex character {0:?}")]
    InvalidChar(char),
}

impl BlobHash {
    pub fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn from_hex(s: &str) -> Result<Self, BlobHashError> {
        if s.len() != 64 {
            return Err(BlobHashError::WrongLength(s.len()));
        }
        let mut out = [0u8; 32];
        let bytes = s.as_bytes();
        for i in 0..32 {
            let hi = hex_val(bytes[2 * i] as char)?;
            let lo = hex_val(bytes[2 * i + 1] as char)?;
            out[i] = (hi << 4) | lo;
        }
        Ok(Self(out))
    }
}

fn hex_val(c: char) -> Result<u8, BlobHashError> {
    c.to_digit(16)
        .map(|d| d as u8)
        .ok_or(BlobHashError::InvalidChar(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_hash_hex_roundtrip() {
        let h = BlobHash([0xab; 32]);
        assert_eq!(BlobHash::from_hex(&h.to_hex()).unwrap(), h);
        assert_eq!(h.to_hex().len(), 64);
    }

    #[test]
    fn blob_hash_rejects_bad_length_and_chars() {
        assert_eq!(
            BlobHash::from_hex("abcd"),
            Err(BlobHashError::WrongLength(4))
        );
        assert_eq!(
            BlobHash::from_hex(&"zz".repeat(32)),
            Err(BlobHashError::InvalidChar('z'))
        );
    }
}
