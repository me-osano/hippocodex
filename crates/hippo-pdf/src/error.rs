//! Render/parse failure type and the whole-page pixel cap.

use hippo_core::PageIndex;

/// Hard cap on pixels in a single whole-page raster. Large-format pages at
/// deep zoom must go through tiled rendering (viewport piece), not this.
pub const MAX_PIXELS: u64 = 67_108_864; // 8192 * 8192

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("document is locked (password required or incorrect)")]
    Locked,
    #[error("invalid or unsupported PDF: {0}")]
    Invalid(String),
    #[error("render failed: {0}")]
    Render(String),
    #[error("page {page} at scale {scale} would be {pixels} pixels (cap {MAX_PIXELS})")]
    TooLarge {
        page: PageIndex,
        scale: f32,
        pixels: u64,
    },
}

pub(crate) fn map_load_error(e: gpui_pdf::LoadError) -> PdfError {
    match e {
        gpui_pdf::LoadError::Locked => PdfError::Locked,
        gpui_pdf::LoadError::Other(s) => PdfError::Invalid(s),
    }
}
