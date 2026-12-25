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
pub mod formats;
#[cfg(feature = "lopdf")]
pub mod lopdf_text;
pub mod ocr;
pub mod pdf;
pub mod presentation;
pub mod scheduling;
pub mod thumbnail;
pub mod zipguard;

pub use docx::{blocks_to_text, parse_docx};
pub use formats::{
    parse_csv, parse_csv_auto, parse_epub, parse_html_blocks, parse_xlsx, table_to_text,
};
#[cfg(feature = "hayro")]
pub use pdf::HayroEngine;
pub use pdf::{AnyEngine, PdfEngine, TileRect, selected_engine_name};
pub use presentation::{model_slide_texts, model_word_blocks, parse_pptx_model};
pub use scheduling::{LruCache, bucket_scale, capped_render_scale};
