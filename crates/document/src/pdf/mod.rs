//! PDF rendering: the only module that knows how PDFs are rendered.
//!
//! With the `pdfium` feature, pages are rendered by PDFium through
//! `pdfium-render` and text/metadata parsed with `lopdf`. Without it the
//! engine reports [`CoreError::EngineUnavailable`] with setup instructions,
//! so the rest of the workspace (storage, scheduler, UI) builds and tests
//! on machines without the native PDFium library.
//!
//! PDFium objects are not thread-safe for concurrent use, so a single
//! engine instance owns at most one open document and callers must
//! serialise access (the desktop app holds it behind a Mutex).
//!
//! Layout: [`engine`] (PdfEngine + trait impl + page helpers) and
//! [`layout`] (char-box -> reading-order reconstruction).

pub mod any_engine;
pub mod engine;
#[cfg(feature = "hayro")]
pub mod hayro_engine;
pub mod layout;

pub use any_engine::{AnyEngine, selected_engine_name};
pub use engine::{PdfEngine, TileRect, first_page_thumbnail_png};
#[cfg(feature = "hayro")]
pub use hayro_engine::HayroEngine;
pub use layout::ocr_line_chars;
