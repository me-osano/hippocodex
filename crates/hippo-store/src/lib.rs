//! Hippocodex v2 storage: content-addressed blob store + one SQLite DB per
//! workspace (FTS5 maintained transactionally with `page_texts` and documents).
//! Design: `docs/DATA_MODEL.md`, ADR-0003.

pub mod blob;
pub mod bundle;
pub mod schema;
pub mod store;
pub mod workspaces;

pub use blob::BlobStore;
pub use bundle::BundleReport;
pub use schema::{SCHEMA_VERSION, current_version};
pub use store::{
    BookmarkRecord, DocumentRecord, ImportMeta, MAX_BODY_JSON_BYTES, MAX_SEARCH_RESULTS,
    MarkRecord, NoteHit, NoteRecord, NoteSummary, NoteVersion, ReadingState, Store, StoreError,
};
pub use workspaces::{WorkspaceInfo, WorkspaceRegistry, cache_dir, data_root};

/// Schema version this build supports (for diagnostics / bundle manifests).
pub const fn supported_schema_version() -> i64 {
    SCHEMA_VERSION
}
