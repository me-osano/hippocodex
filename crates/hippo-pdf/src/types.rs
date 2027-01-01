//! Public data types returned by the read path (geometry, bitmaps,
//! selections, links, outline).

use hippo_core::{NormRect, PageIndex};

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    pub title: String,
    pub level: usize,
    pub page: Option<PageIndex>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    Page(PageIndex),
    Uri(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PdfLinkInfo {
    pub rect: NormRect,
    pub target: LinkTarget,
}

/// Rectangle in rendered-page points (top-left origin, rotation applied).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Raw BGRA bitmap, row-major, fully opaque (composited onto white).
#[derive(Clone, Debug, PartialEq)]
pub struct RawBitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectionInfo {
    /// Single-line joined quote (storage/matching form).
    pub quote: String,
    /// Selected text with line breaks kept (clipboard form).
    pub text: String,
    pub occurrence: u32,
    pub rects: Vec<NormRect>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageTextInfo {
    pub text: String,
    pub is_empty: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextChar {
    pub text: char,
    pub rect: NormRect,
    pub line: usize,
}
