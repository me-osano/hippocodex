//! Document crate: PDF rendering plus viewer scheduling.
//!
//! Two concerns live here, kept as separate modules so their build
//! properties don't leak into each other:
//!
//! - [`scheduling`] — pure, dependency-light viewer logic (scale bucketing,
//!   visible ranges, render-job epochs, byte-budgeted LRU). No IO and no
//!   native libraries; unit-testable anywhere.
//! - [`pdf`] — the only code that knows how PDFs are rendered, via PDFium
//!   behind the `pdfium` feature. Without the feature the engine is a stub
//!   reporting `EngineUnavailable`, so the workspace still builds and tests
//!   on machines without the native library.
//!
//! The desktop worker (`app/desktop/src-tauri/src/engine.rs`) is the sole
//! consumer of both halves.

pub mod docx;
pub mod pdf;
pub mod scheduling;

pub use docx::{blocks_to_text, parse_docx};
pub use pdf::PdfEngine;
pub use scheduling::{
    LruCache, RenderJob, RenderScheduler, SCALE_LADDER, TILE_SIZE, TileKey, bucket_scale,
    visible_page_range, visible_tiles,
};
