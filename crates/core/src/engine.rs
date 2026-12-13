//! Platform-neutral engine, search, and storage boundaries.

use crate::error::CoreResult;
use crate::types::{DocumentInfo, EmbeddedAnnotation, OutlineItem, PageIndex, SearchHit, TextLine};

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
    /// Annotations embedded in the file (other tools' markup), in
    /// document order. Read-back only; editing embedded annotations
    /// would fork the content-addressed blob, so they stay read-only.
    fn embedded_annotations(&self) -> CoreResult<Vec<EmbeddedAnnotation>> {
        let _ = self.info()?;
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
