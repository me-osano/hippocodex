//! Shared document-engine types and platform-neutral traits.
//!
//! Nothing in this crate depends on Tauri, PDFium, or a specific OS, so the
//! same types can be reused by a future Android/CLI front-end.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// Stable identifier for a document in the library.
pub type DocumentId = String;

/// Rendered tile edge length in pixels (high-zoom tiling).
pub const TILE_SIZE_PX: u32 = 512;

/// 0-based page index.
pub type PageIndex = u32;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSize {
    /// Page width in PDF points (1/72 inch), as stored in the PDF.
    pub width: f32,
    /// Page height in PDF points.
    pub height: f32,
}

impl PageSize {
    pub fn aspect(&self) -> f32 {
        if self.height > 0.0 {
            self.width / self.height
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub id: DocumentId,
    pub title: Option<String>,
    pub author: Option<String>,
    pub page_count: u32,
    pub page_sizes: Vec<PageSize>,
    pub needs_password: bool,
    pub source_path: Option<PathBuf>,
}

/// A rectangle in normalized page coordinates (0.0..=1.0 on each axis).
/// Annotations are stored this way so they stay correctly positioned at
/// every zoom level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub document_id: DocumentId,
    pub page: PageIndex,
    pub kind: AnnotationKind,
    pub rect: NormalizedRect,
    /// CSS hex colour, e.g. "#F5D76E".
    pub color: String,
    pub text: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Highlight,
    Underline,
    Strikethrough,
    Note,
    StickyNote,
    Drawing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingPosition {
    pub page: PageIndex,
    /// Render scale (1.0 = 100%).
    pub zoom: f32,
    /// Vertical scroll offset within the page content, in pixels.
    pub scroll_offset: f32,
}

/// One row of a PDF outline (table of contents), flattened depth-first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlineItem {
    pub title: String,
    /// Target page when the entry has a destination we can resolve.
    pub page: Option<PageIndex>,
    /// Nesting depth (0 = top level).
    pub level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub document_id: DocumentId,
    pub page: PageIndex,
    pub label: Option<String>,
    pub created_at: i64,
}

/// One visual line of extracted text with its normalized bounding rect
/// (relative to the unrotated page). Drives the selectable text layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextLine {
    pub rect: NormalizedRect,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub page: PageIndex,
    /// Character offset of the match within the page text.
    pub offset: usize,
    /// Surrounding context shown in results.
    pub snippet: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("document not found: {0}")]
    NotFound(String),
    #[error("invalid page index {0}")]
    InvalidPage(PageIndex),
    #[error("document is password protected")]
    PasswordProtected,
    #[error("PDF engine unavailable: {0}")]
    EngineUnavailable(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("parse error: {0}")]
    Parse(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

/// Rendering boundary. Implementations (PDFium on desktop, something else
/// on other platforms) must honour `scale` and return a PNG-encoded page.
/// `Send` but not `Sync`: PDFium document handles must be accessed from a
/// single owner at a time, so callers serialise access with a Mutex.
pub trait DocumentRenderer: Send {
    /// Open a document; `password` is used when the PDF is encrypted.
    fn open(&mut self, path: &std::path::Path, password: Option<&str>) -> CoreResult<DocumentInfo>;
    fn close(&mut self);
    fn is_open(&self) -> bool;
    fn info(&self) -> CoreResult<DocumentInfo>;
    /// Render one full page as PNG bytes at `scale` (1.0 = 100% at 72dpi
    /// points; callers bucket scales to maximise cache hits).
    /// `rotation` is clockwise quarter-turns (0..=3).
    fn render_page_png(&self, page: PageIndex, scale: f32, rotation: u8) -> CoreResult<Vec<u8>>;
    /// Table of contents from the PDF outline (empty when none exists).
    fn outline(&self) -> CoreResult<Vec<OutlineItem>> {
        let _ = self.info()?;
        Ok(Vec::new())
    }
    /// Plain text of one page (empty string for scanned pages without OCR).
    fn page_text(&self, page: PageIndex) -> CoreResult<String>;
    /// Visual text lines with bounding boxes (for the selection layer).
    fn page_text_lines(&self, page: PageIndex) -> CoreResult<Vec<TextLine>> {
        let _ = page;
        Ok(Vec::new())
    }
}

/// Search boundary: in-document search now, library search later.
pub trait DocumentSearch: Send + Sync {
    fn search(&self, query: &str) -> Vec<SearchHit>;
}

/// Storage boundary so the engine never touches the filesystem layout.
pub trait DocumentStorage: Send + Sync {
    fn read_document(&self, id: &str) -> CoreResult<Vec<u8>>;
}

impl fmt::Display for PageSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}pt", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_handles_degenerate_page() {
        assert_eq!(
            PageSize {
                width: 612.0,
                height: 0.0
            }
            .aspect(),
            1.0
        );
        assert!(
            (PageSize {
                width: 612.0,
                height: 792.0
            }
            .aspect()
                - 0.7727)
                .abs()
                < 0.001
        );
    }
}
