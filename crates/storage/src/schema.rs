//! Database schema and shared extraction constants.

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS documents (
    id            TEXT PRIMARY KEY,
    content_hash  TEXT NOT NULL UNIQUE,
    title         TEXT,
    author        TEXT,
    original_name TEXT NOT NULL DEFAULT '',
    page_count    INTEGER NOT NULL,
    file_size     INTEGER,
    needs_password INTEGER NOT NULL DEFAULT 0,
    kind          TEXT NOT NULL DEFAULT '',
    deleted_at_unix INTEGER,
    created_at    INTEGER NOT NULL,
    last_opened_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS reading_progress (
    document_id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    zoom        REAL NOT NULL,
    scroll_offset REAL NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS bookmarks (
    id          TEXT PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    label       TEXT,
    created_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS annotations (
    id          TEXT PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL, height REAL NOT NULL,
    color TEXT NOT NULL,
    text    TEXT,
    group_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS collections (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS document_collections (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    PRIMARY KEY (document_id, collection_id)
);
CREATE TABLE IF NOT EXISTS tags (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS document_tags (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (document_id, tag_id)
);
CREATE TABLE IF NOT EXISTS page_texts (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    text        TEXT NOT NULL,
    char_count  INTEGER NOT NULL DEFAULT 0,
    quality     REAL NOT NULL DEFAULT 0,
    parser_version TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (document_id, page)
);
CREATE TABLE IF NOT EXISTS jobs (
    id          TEXT PRIMARY KEY,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    status      TEXT NOT NULL,
    pages_done  INTEGER NOT NULL DEFAULT 0,
    pages_total INTEGER NOT NULL DEFAULT 0,
    error       TEXT,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS notes (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL DEFAULT '',
    revision    INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    document_id TEXT,
    tags        TEXT NOT NULL DEFAULT '[]'
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_document_id
    ON notes(document_id) WHERE document_id IS NOT NULL;
CREATE TABLE IF NOT EXISTS note_versions (
    note_id    TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    revision   INTEGER NOT NULL,
    body       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (note_id, revision)
);
CREATE TABLE IF NOT EXISTS chunks (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    chunk_id    TEXT NOT NULL,
    page        INTEGER NOT NULL,
    char_start  INTEGER NOT NULL,
    char_end    INTEGER NOT NULL,
    heading     TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (document_id, chunk_id)
);
CREATE INDEX IF NOT EXISTS idx_chunks_doc_page ON chunks(document_id, page);
CREATE INDEX IF NOT EXISTS idx_chunks_chunk_id ON chunks(chunk_id);
CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(
    document_id UNINDEXED,
    page UNINDEXED,
    origin UNINDEXED,
    chunk_id UNINDEXED,
    title,
    author,
    body,
    tokenize='porter unicode61'
);
CREATE VIRTUAL TABLE IF NOT EXISTS search_tri USING fts5(
    document_id UNINDEXED,
    page UNINDEXED,
    origin UNINDEXED,
    chunk_id UNINDEXED,
    body,
    tokenize='trigram'
);
CREATE INDEX IF NOT EXISTS idx_documents_last_opened ON documents(last_opened_at DESC);
CREATE INDEX IF NOT EXISTS idx_annotations_doc_page ON annotations(document_id, page);
CREATE INDEX IF NOT EXISTS idx_jobs_document ON jobs(document_id, created_at DESC);
";
/// Current `PRAGMA user_version`. Version 1 adds the FTS5
/// `search_fts` index (disposable; rebuilt from `page_texts`).
/// Version 2 adds `notes` + `note_versions`.
/// Version 3 adds the explicit `documents.kind` column (kind used to be
/// derived from the original filename's extension at read time, which
/// misclassified blobs whose stored name was overwritten — see
/// `upsert_document`).
/// Version 4 adds the `origin` column to `search_fts` (`document`/`note`)
/// so created notes join library search; migration drops + recreates
/// the virtual table and rebuilds it.
/// Version 5 (Stage 3): FTS rows become per-chunk (`chunk_id` column),
/// a trigram table (`search_tri`) backs typo tolerance, and the
/// `chunks` table records char provenance per chunk. Migration drops +
/// recreates both virtual tables and rebuilds index + chunks.
/// Version 6: `notes.document_id` links a note registered from a
/// library Markdown document (partial unique index).
/// Version 7: `notes.tags` (JSON array) for the footer tag editor.
/// Version 8: `annotations.group_id` ties the per-line boxes of one
/// selection-driven mark together (null for single-rectangle marks).
pub(crate) const SCHEMA_VERSION: i64 = 8;
/// Parser/extractor version recorded with every indexed page text.
/// v2: PDFium-layout-first extraction (column-major order) and the
/// saturating extraction-quality curve; stored texts with older
/// versions are reindexed in the background (version-gated).
pub const PARSER_VERSION: &str = "pdfium-layout-v2";
/// Stamped on documents whose stored texts came (partly) from OCR of
/// scanned pages. Distinct from `PARSER_VERSION` so OCR-derived text
/// is never confused with the embedded text layer.
pub const OCR_PARSER_VERSION: &str = "pdfium-ocr-v1";
/// Parser version recorded for extracted Word (.docx) text (stored as
/// a single page-0 text for FTS; Word has no pages).
pub const WORD_PARSER_VERSION: &str = "docx-v1";
/// Parser versions recorded for the bounded text formats (stored as a
/// single page-0 text for FTS; these kinds have no pages).
pub const CSV_PARSER_VERSION: &str = "csv-v1";
pub const XLSX_PARSER_VERSION: &str = "xlsx-v1";
pub const PPTX_PARSER_VERSION: &str = "pptx-v1";
pub const EPUB_PARSER_VERSION: &str = "epub-v1";
pub const HTML_PARSER_VERSION: &str = "html-v1";
/// Default trash retention: soft-deleted documents older than this are
/// purged permanently at startup.
pub const TRASH_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;
