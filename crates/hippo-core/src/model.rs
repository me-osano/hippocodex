//! Format-independent document models: identifiers, normalized rects,
//! text locators, search hits, and mark kinds.

use serde::{Deserialize, Serialize};

/// Opaque workspace-local document identifier (SQLite row id).
pub type DocumentId = u64;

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

/// A library search hit. Body-match `char_range` indexes the exact matched
/// text in the stored page; title matches have no page or range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub document: DocumentId,
    pub page: Option<PageIndex>,
    pub snippet: String,
    /// Character range of the match relative to `snippet`.
    pub snippet_range: Option<(u32, u32)>,
    /// Character range of the match relative to the stored page text.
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
