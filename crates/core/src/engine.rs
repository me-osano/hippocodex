//! Platform-neutral engine, search, and storage boundaries.

use crate::error::CoreResult;
use crate::types::{
    DocumentInfo, EmbeddedAnnotation, OcrLine, OutlineItem, PageIndex, SearchHit, TextLine,
};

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
    /// Render one full page as raw RGB8 pixels (row-major, no
    /// padding) at `scale` — for conversion pipelines that would
    /// otherwise pay a PNG encode + decode round-trip per page.
    /// Default: unsupported (PNG path remains the fallback).
    fn render_page_rgb(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        let _ = (page, scale, rotation);
        Err(crate::error::CoreError::EngineUnavailable(
            "raw raster rendering unsupported".into(),
        ))
    }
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

/// OCR boundary: recognize text in a rendered page raster (raw RGB8,
/// row-major, no padding). Implementations must be usable from a
/// single worker thread; `recognize` may block for seconds per page
/// and must honour an internal timeout rather than hang forever.
/// Returned boxes are normalized to the image (== display page
/// fractions when the raster is a full-page render).
///
/// `min_confidence` is a per-word confidence threshold (0.0 = no filtering);
/// words below this threshold are dropped before line reconstruction.
pub trait OcrEngine: Send {
    fn recognize(
        &mut self,
        width: u32,
        height: u32,
        rgb: &[u8],
        min_confidence: f32,
    ) -> CoreResult<Vec<OcrLine>>;
    /// Engine identifier stamped into provenance logs (e.g. "tesseract").
    fn engine_name(&self) -> &'static str {
        "ocr"
    }
}

/// Search boundary: in-document search now, library search later.
pub trait DocumentSearch: Send + Sync {
    fn search(&self, query: &str) -> Vec<SearchHit>;
}
