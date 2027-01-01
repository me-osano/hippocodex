//! Workspace store: one SQLite DB + blob store per workspace directory.
//! Mutating methods take `&mut self` (single connection; the app layer
//! serializes access, as in Hippocodex v1's one-mutex-one-DB design).

use std::fs;
use std::path::Path;

use hippo_core::{BlobHash, DocumentId, SearchHit};
use rusqlite::{Connection, OptionalExtension, params};

use crate::blob::BlobStore;
use crate::schema;

mod collections;
mod documents;
mod marks;
mod notes;
mod reading;
mod search;
mod settings;
mod text;

pub(crate) use search::upsert_document_search_tx;
pub(crate) use text::insert_page_text_tx;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    BlobHash(#[from] hippo_core::BlobHashError),
    #[error("database schema {found} is newer than this build supports ({supported})")]
    NewerSchema { found: i64, supported: i64 },
    #[error("invalid search query: {0}")]
    InvalidQuery(String),
    #[error("document {0} not found")]
    DocumentNotFound(DocumentId),
    #[error("note {note_id} revision mismatch: expected {expected}, current {current}")]
    RevisionConflict {
        note_id: i64,
        expected: i64,
        current: i64,
    },
    #[error("invalid name: {0}")]
    InvalidName(String),
    #[error("invalid bundle: {0}")]
    BundleInvalid(String),
    #[error("bundle conflict: {0}")]
    BundleConflict(String),
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("workspace not found: {0}")]
    WorkspaceNotFound(String),
    #[error("note body is {bytes} bytes, cap is {cap}")]
    BodyTooLarge { bytes: usize, cap: usize },
    #[error("invalid note body: {0}")]
    InvalidBody(String),
    #[error("note {0} not found")]
    NoteNotFound(i64),
}

/// Max canonical note JSON size, enforced here per NOTESEDITOR.md §9/§10.
pub const MAX_BODY_JSON_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_SEARCH_RESULTS: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct DocumentRecord {
    pub id: DocumentId,
    pub blob: BlobHash,
    pub display_name: String,
    pub title: Option<String>,
    pub mime: Option<String>,
    pub page_count: Option<u32>,
    pub size_bytes: u64,
    pub trashed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ImportMeta {
    pub display_name: String,
    pub title: Option<String>,
    pub mime: Option<String>,
    pub page_count: Option<u32>,
    /// Extracted per-page text (0-based page -> text), indexed transactionally.
    pub page_texts: Vec<(u32, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteRecord {
    pub id: i64,
    pub doc_id: Option<DocumentId>,
    pub title: Option<String>,
    pub body_json: String,
    pub schema_version: i64,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteSummary {
    pub id: i64,
    pub doc_id: Option<DocumentId>,
    pub title: Option<String>,
    pub excerpt: String,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteVersion {
    pub revision: i64,
    pub body_json: String,
    pub saved_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteHit {
    pub note_id: i64,
    pub title: String,
    pub snippet: String,
    pub snippet_range: Option<(u32, u32)>,
    pub score: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkRecord {
    pub id: i64,
    pub doc_id: DocumentId,
    pub page: u32,
    pub quote: String,
    pub occurrence: u32,
    pub kind: String,
    pub color: String,
    pub opacity: f32,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkRecord {
    pub id: i64,
    pub doc_id: DocumentId,
    pub page: u32,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadingState {
    pub page: u32,
    pub zoom: f32,
    pub rotation: i32,
    pub layout: String,
    pub scroll_px: f32,
}

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) blobs: BlobStore,
}

impl Store {
    /// Open (creating if needed) the workspace at `dir`: `hippo.db` + `blobs/`.
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(dir.join("blobs"))?;
        let mut conn = Connection::open(dir.join("hippo.db"))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        schema::migrate(&mut conn)?;
        Ok(Self {
            conn,
            blobs: BlobStore::new(&dir.join("blobs")),
        })
    }

    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    pub fn schema_version(&self) -> Result<i64, StoreError> {
        schema::current_version(&self.conn)
    }
}
