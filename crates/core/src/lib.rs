//! Shared document-engine types and platform-neutral traits.
//!
//! Nothing in this crate depends on Tauri, PDFium, or a specific OS, so the
//! same types can be reused by a future Android/CLI front-end.

mod engine;
mod error;
pub mod search;
mod types;

pub use engine::{DocumentRenderer, DocumentSearch, OcrEngine};
pub use error::{CoreError, CoreResult};
pub use search::{InMemorySearcher, PageText};
pub use types::{
    Annotation, AnnotationKind, Bookmark, ChartModel, ChartSeries, DocumentId, DocumentInfo,
    DocumentKind, EmbeddedAnnotation, FacetCount, Fill, GradientStop, IndexJob, LibraryDocument,
    LibrarySearchHit, LineStyle, NormalizedPoint, NormalizedQuad, NormalizedRect, Note,
    NoteSummary, OcrLine, OcrWord, OutlineItem, PageIndex, PageSize, PresentationModel,
    PresentationSlide, ReadingPosition, SearchFacets, SearchHit, Shadow, SlideElement,
    TILE_SIZE_PX, TableCell, TableData, TableRow, TableSheet, TextBody, TextChar, TextLine,
    TextPara, TextRun, WordBlock, WordBlockKind, kind_for_path,
};
