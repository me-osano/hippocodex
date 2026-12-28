//! Hippocodex v2 storage: content-addressed blob store + one SQLite DB per
//! workspace (FTS5 maintained transactionally with `page_texts`).
//! Design: `docs/DATA_MODEL.md`, ADR-0003.

pub mod blob;
pub mod schema;
pub mod store;

pub use blob::BlobStore;
pub use schema::{SCHEMA_VERSION, current_version};
pub use store::{DocumentRecord, ImportMeta, ReadingState, Store, StoreError};

/// Schema version this build supports (for diagnostics / bundle manifests).
pub const fn supported_schema_version() -> i64 {
    SCHEMA_VERSION
}
