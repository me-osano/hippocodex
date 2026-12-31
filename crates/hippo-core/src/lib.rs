//! Hippocodex v2 core: format-independent models shared by the GPUI app,
//! the CLI, and storage. No GPUI, PDF-engine, or database dependencies
//! (see `docs/ARCHITECTURE.md` crate rules).
//!
//! Locator discipline (from the data-model design): a text location is
//! (document, page, quote + occurrence), never raw pixel rects — rects are
//! derived at paint time from the extracted text layer so highlights
//! survive zoom, DPI, and rotation changes.

pub mod hash;
pub mod model;

pub use hash::{BlobHash, BlobHashError};
pub use model::{DocumentId, MarkKind, NormRect, PageIndex, SearchHit, TextLocator};
