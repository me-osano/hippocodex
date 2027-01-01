//! Hippocodex v2 PDF engine boundary.
//!
//! Read path: Hayro (via the vendored gpui-pdf low-level layer for parse,
//! text extraction, outline/links, and form normalisation). Write path:
//! lopdf-backed form/annotation writing lives here too, always producing
//! new bytes — callers re-open results through [`PdfDocument::open`] before
//! display (the Hayro re-parse gate, `docs/ARCHITECTURE.md`).
//!
//! This crate intentionally exposes no GPUI types: rendering returns raw
//! BGRA bitmaps and the UI crate owns texture upload/lifecycle.
//!
//! Known owed work (tracked in `docs/SPIKE_GPUI_PDF.md` G8): per-char glyph
//! boxes and char offsets for FTS provenance require extending the fork's
//! text Device; today text is exposed as reconstructed page text plus
//! quote-anchored rects.

mod document;
mod error;
mod forms;
pub mod tools;
mod types;

pub use document::PdfDocument;
pub use error::{MAX_PIXELS, PdfError};
pub use forms::{
    FieldKind, FormFieldInfo, form_fields, normalize_form_appearances, set_form_value,
};
pub use types::{
    LinkTarget, OutlineEntry, PageTextInfo, PdfLinkInfo, RawBitmap, SelectionInfo, TextChar,
    TileRect,
};
