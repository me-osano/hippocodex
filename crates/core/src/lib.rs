//! Shared document-engine types and platform-neutral traits.
//!
//! Nothing in this crate depends on Tauri, PDFium, or a specific OS, so the
//! same types can be reused by a future Android/CLI front-end.

mod engine;
mod error;
mod types;

pub use engine::{DocumentRenderer, DocumentSearch, DocumentStorage, OcrEngine};
pub use error::{CoreError, CoreResult};
pub use types::{
    Annotation, AnnotationKind, Bookmark, DocumentId, DocumentInfo, DocumentKind,
    EmbeddedAnnotation, IndexJob, LibraryDocument, LibrarySearchHit, NormalizedQuad,
    NormalizedRect, Note, NoteSummary, OcrLine, OcrWord, OutlineItem, PageIndex, PageSize,
    ReadingPosition, SearchHit, TILE_SIZE_PX, TableData, TableSheet, TextChar, TextLine, WordBlock,
    WordBlockKind, kind_for_path,
};
