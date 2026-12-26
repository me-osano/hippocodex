//! Hippocodex v2 core: format-independent models shared by the GPUI app,
//! the CLI, and storage. No GPUI, PDF-engine, or database dependencies
//! (see `docs/ARCHITECTURE.md` crate rules).
//!
//! Locator discipline (from the data-model design): a text location is
//! (document, page, quote + occurrence), never raw pixel rects — rects are
//! derived at paint time from the extracted text layer so highlights
//! survive zoom, DPI, and rotation changes.

use serde::{Deserialize, Serialize};

/// Opaque workspace-local document identifier (SQLite row id).
pub type DocumentId = u64;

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

/// A page number, 0-based.
pub type PageIndex = u32;

/// Rectangle in normalized page coordinates: each component is a fraction
/// (0..1) of page width/height, origin at the top-left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A located piece of text: the storage form for marks and search hits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLocator {
    pub document: DocumentId,
    pub page: PageIndex,
    /// The exact text (single-line joined quote).
    pub quote: String,
    /// Which occurrence of `quote` on the page (0-based) — disambiguates
    /// repeated quotes so a mark re-locates to the right match.
    pub occurrence: u32,
    /// Optional char range in the stored page text, for FTS provenance.
    pub char_range: Option<(u32, u32)>,
}

/// A library search hit with snippet provenance: `char_range` indexes into
/// the stored page text so the snippet is sliced, never generated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub document: DocumentId,
    pub page: Option<PageIndex>,
    pub snippet: String,
    pub char_range: Option<(u32, u32)>,
    /// BM25 score from FTS5 (higher is better); ordering is the caller's.
    pub score: f32,
}

/// Kind of text mark a user can apply to a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkKind {
    Highlight,
    Underline,
    Strikethrough,
    Squiggle,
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

    #[test]
    fn locator_keeps_quote_identity() {
        let loc = TextLocator {
            document: 7,
            page: 3,
            quote: "needle-spike-42".into(),
            occurrence: 1,
            char_range: Some((10, 26)),
        };
        assert_eq!(loc.quote, "needle-spike-42");
        assert_eq!(loc.char_range, Some((10, 26)));
    }
}
