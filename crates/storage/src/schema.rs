//! Database schema and shared extraction constants.

use super::db_err;
use hippo_core::CoreResult;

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
    opacity REAL NOT NULL DEFAULT 1,
    text    TEXT,
    note    TEXT,
    group_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS annotation_quads (
    annotation_id TEXT NOT NULL REFERENCES annotations(id) ON DELETE CASCADE,
    seq           INTEGER NOT NULL,
    x1 REAL NOT NULL, y1 REAL NOT NULL, x2 REAL NOT NULL, y2 REAL NOT NULL,
    x3 REAL NOT NULL, y3 REAL NOT NULL, x4 REAL NOT NULL, y4 REAL NOT NULL,
    PRIMARY KEY (annotation_id, seq)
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
CREATE TABLE IF NOT EXISTS ocr_lines (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    page        INTEGER NOT NULL,
    line_idx    INTEGER NOT NULL,
    x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL, height REAL NOT NULL,
    text        TEXT NOT NULL,
    confidence  REAL NOT NULL DEFAULT 0,
    PRIMARY KEY (document_id, page, line_idx)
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
/// Current `PRAGMA user_version`. The project is pre-release and has
/// never been distributed, so databases are always created fresh at
/// the current schema — there is intentionally no migration path
/// between versions (bump freely before 1.0; wipe dev DBs instead).
/// v9 adds `ocr_lines` for persisted OCR selection boxes; v10 adds
/// annotation `opacity` + `note` (mark popup contents); v11 (current)
/// adds `annotation_quads` (per-line quad geometry for marks).
pub(crate) const SCHEMA_VERSION: i64 = 11;

/// Additive repair for databases created before v10/v11: the fresh-DDL
/// policy means `CREATE TABLE IF NOT EXISTS` never adds columns to an
/// existing `annotations` table, so a pre-v10 database would fail every
/// annotation insert (`table annotations has no column named opacity`).
/// Add any missing columns in place (data-preserving, idempotent).
/// New tables (e.g. `annotation_quads`) need no repair — the schema
/// batch already creates them when absent.
pub(crate) fn ensure_annotation_columns(conn: &rusqlite::Connection) -> CoreResult<()> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(annotations)")
        .map_err(db_err)?;
    let mut cols: Vec<String> = Vec::new();
    let rows = stmt.query_map([], |r| r.get::<_, String>(1));
    for row in rows.map_err(db_err)? {
        cols.push(row.map_err(db_err)?);
    }
    drop(stmt);
    if !cols.iter().any(|c| c == "opacity") {
        conn.execute(
            "ALTER TABLE annotations ADD COLUMN opacity REAL NOT NULL DEFAULT 1",
            [],
        )
        .map_err(db_err)?;
    }
    if !cols.iter().any(|c| c == "note") {
        conn.execute("ALTER TABLE annotations ADD COLUMN note TEXT", [])
            .map_err(db_err)?;
    }
    Ok(())
}
/// Parser/extractor version recorded with every indexed page text
/// (provenance only; reindexing is count-based, not version-gated).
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
