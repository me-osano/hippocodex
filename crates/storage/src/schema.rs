//! Database schema and shared extraction constants.

use super::db_err;
use hippo_core::CoreResult;
use sha2::{Digest, Sha256};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS documents (
    id            TEXT PRIMARY KEY,
    content_hash  TEXT NOT NULL,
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
    strokes TEXT NOT NULL DEFAULT '[]',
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
    tags        TEXT NOT NULL DEFAULT '[]',
    deleted_at_unix INTEGER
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
CREATE INDEX IF NOT EXISTS idx_documents_content_hash ON documents(content_hash);
CREATE INDEX IF NOT EXISTS idx_annotations_doc_page ON annotations(document_id, page);
CREATE INDEX IF NOT EXISTS idx_jobs_document ON jobs(document_id, created_at DESC);
";
/// Current `PRAGMA user_version`. Older databases are migrated in
/// place by [`migrate`] (see its docs for the chain); a database
/// stamped newer than this is refused at open (downgrade protection)
/// rather than silently re-stamped.
/// v9 adds `ocr_lines` for persisted OCR selection boxes; v10 adds
/// annotation `opacity` + `note` (mark popup contents); v11 adds
/// `annotation_quads` (per-line quad geometry for marks); v12 adds
/// `notes.deleted_at_unix` (soft-delete stamp for note Trash); v13
/// adds `annotations.strokes` (freehand Drawing marks); v14 (current)
/// makes documents the single library registry.
pub(crate) const SCHEMA_VERSION: i64 = 14;

pub(crate) fn has_column(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
) -> CoreResult<bool> {
    // `table` is always an internal literal, never user input.
    let sql = format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1");
    conn.query_row(&sql, rusqlite::params![column], |r| r.get::<_, i64>(0))
        .map(|n| n > 0)
        .map_err(db_err)
}

/// Additive repair for databases created before v10/v11: `CREATE TABLE
/// IF NOT EXISTS` never adds columns to an existing `annotations`
/// table, so a pre-v10 database would fail every annotation insert
/// (`table annotations has no column named opacity`). Add any missing
/// columns in place (data-preserving, idempotent). Also run on every
/// open as a belt-and-braces repair for databases stamped current by
/// older builds. New tables (e.g. `annotation_quads`) need no repair —
/// the schema batch already creates them when absent.
pub(crate) fn ensure_annotation_columns(conn: &rusqlite::Connection) -> CoreResult<()> {
    if !has_column(conn, "annotations", "opacity")? {
        conn.execute(
            "ALTER TABLE annotations ADD COLUMN opacity REAL NOT NULL DEFAULT 1",
            [],
        )
        .map_err(db_err)?;
    }
    if !has_column(conn, "annotations", "note")? {
        conn.execute("ALTER TABLE annotations ADD COLUMN note TEXT", [])
            .map_err(db_err)?;
    }
    if !has_column(conn, "annotations", "strokes")? {
        conn.execute(
            "ALTER TABLE annotations ADD COLUMN strokes TEXT NOT NULL DEFAULT '[]'",
            [],
        )
        .map_err(db_err)?;
    }
    Ok(())
}

fn add_column_if_missing(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
    ddl: &str,
) -> CoreResult<()> {
    if !has_column(conn, table, column)? {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {ddl}"), [])
            .map_err(db_err)?;
    }
    Ok(())
}

/// In-place migration chain from any older stamped version to
/// [`SCHEMA_VERSION`]. Steps are version-gated (`from < N` applies
/// step N) and idempotent — the caller stamps the new version only
/// after every step succeeds, so a failed migration is retried on
/// next open. New *tables* (chunks v5, ocr_lines v9, annotation_quads
/// v11) come from the `SCHEMA` batch the caller runs after this
/// chain; this
/// chain owns ALTERs to pre-existing tables and the v<5 FTS recreate
/// (the caller rebuilds FTS rows afterward for <5 databases, since
/// the recreated virtual tables start empty). The caller runs this
/// chain *before* the `SCHEMA` batch: batch indexes may reference
/// columns only a migration adds (e.g. `idx_notes_document_id`).
///
/// - →v3: `documents.kind` + confident-case backfill (extension/page
///   count/page-text heuristics; leftovers derive at read time).
/// - →v5: recreate `search_fts`/`search_tri` at the current shape
///   (origin + chunk_id columns, trigram companion).
/// - →v6: `notes.document_id` + partial unique index.
/// - →v7: `notes.tags`.
/// - →v8: `annotations.group_id`.
/// - →v10: annotation `opacity` + `note` (via
///   [`ensure_annotation_columns`]).
/// - →v12: `notes.deleted_at_unix` (NULL = live; notes Trash).
/// - →v13: `annotations.strokes` (freehand Drawing points, JSON).
/// - →v14: documents become the single library registry (entry ids;
///   `content_hash` no longer unique; standalone notes backfilled).
pub(crate) fn migrate(conn: &rusqlite::Connection, from_version: i64) -> CoreResult<()> {
    if from_version < 3 {
        add_column_if_missing(conn, "documents", "kind", "kind TEXT NOT NULL DEFAULT ''")?;
        conn.execute_batch(
            "UPDATE documents SET kind='pdf' WHERE kind='' AND (
                lower(original_name) LIKE '%.pdf' OR page_count > 1
                OR EXISTS (SELECT 1 FROM page_texts pt WHERE pt.document_id = documents.id));
             UPDATE documents SET kind='markdown' WHERE kind='' AND (
                lower(original_name) LIKE '%.md' OR lower(original_name) LIKE '%.markdown'
                OR lower(original_name) LIKE '%.mkd');
             UPDATE documents SET kind='image' WHERE kind='' AND (
                lower(original_name) LIKE '%.png' OR lower(original_name) LIKE '%.jpg'
                OR lower(original_name) LIKE '%.jpeg' OR lower(original_name) LIKE '%.gif'
                OR lower(original_name) LIKE '%.webp' OR lower(original_name) LIKE '%.bmp'
                OR lower(original_name) LIKE '%.svg');",
        )
        .map_err(db_err)?;
    }
    if from_version < 5 {
        conn.execute_batch(
            "DROP TABLE IF EXISTS search_fts;
             DROP TABLE IF EXISTS search_tri;
             CREATE VIRTUAL TABLE search_fts USING fts5(
                document_id UNINDEXED, page UNINDEXED, origin UNINDEXED,
                chunk_id UNINDEXED, title, author, body,
                tokenize='porter unicode61');
             CREATE VIRTUAL TABLE search_tri USING fts5(
                document_id UNINDEXED, page UNINDEXED, origin UNINDEXED,
                chunk_id UNINDEXED, body, tokenize='trigram');",
        )
        .map_err(db_err)?;
    }
    if from_version < 6 {
        add_column_if_missing(conn, "notes", "document_id", "document_id TEXT")?;
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_document_id
             ON notes(document_id) WHERE document_id IS NOT NULL;",
        )
        .map_err(db_err)?;
    }
    if from_version < 7 {
        add_column_if_missing(conn, "notes", "tags", "tags TEXT NOT NULL DEFAULT '[]'")?;
    }
    if from_version < 8 {
        add_column_if_missing(conn, "annotations", "group_id", "group_id TEXT")?;
    }
    if from_version < 10 {
        ensure_annotation_columns(conn)?;
    }
    if from_version < 12 {
        // Soft-delete timestamp for notes (Trash): NULL = live.
        add_column_if_missing(conn, "notes", "deleted_at_unix", "deleted_at_unix INTEGER")?;
    }
    if from_version < 13 {
        add_column_if_missing(
            conn,
            "annotations",
            "strokes",
            "strokes TEXT NOT NULL DEFAULT '[]'",
        )?;
    }
    if from_version < 14 {
        // Documents become the single library registry: entries get
        // surrogate ids (imported files keep id == content_hash; note
        // entries are `note:<uuid>`), so content_hash drops its
        // UNIQUE constraint. Rebuild the table (FKs off during the swap).
        conn.execute_batch(
            "PRAGMA foreign_keys=OFF;
             DROP TABLE IF EXISTS documents_new;
             CREATE TABLE documents_new (
                 id            TEXT PRIMARY KEY,
                 content_hash  TEXT NOT NULL,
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
             INSERT INTO documents_new (id, content_hash, title, author, original_name, page_count, file_size, needs_password, kind, deleted_at_unix, created_at, last_opened_at)
               SELECT id, content_hash, title, author, original_name, page_count, file_size, needs_password, kind, deleted_at_unix, created_at, last_opened_at FROM documents;
             DROP TABLE documents;
             ALTER TABLE documents_new RENAME TO documents;
             PRAGMA foreign_keys=ON;",
        )
        .map_err(db_err)?;
        // Backfill entry rows for standalone notes (their blob files
        // are materialized by the desktop layer at startup).
        let rows: Vec<(String, String, String, i64, i64, Option<i64>)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, title, body, created_at, updated_at, deleted_at_unix FROM notes WHERE document_id IS NULL",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                    ))
                })
                .map_err(db_err)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
            out
        };
        for (nid, title, body, created, updated, deleted) in rows {
            let hash: String = Sha256::digest(body.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            conn.execute(
                "INSERT INTO documents (id, content_hash, title, author, original_name, page_count, file_size, needs_password, kind, deleted_at_unix, created_at, last_opened_at)
                 VALUES (?1, ?2, NULL, NULL, ?3, 1, ?4, 0, 'markdown', ?5, ?6, ?7)",
                rusqlite::params![
                    format!("note:{nid}"),
                    hash,
                    format!("{}.md", title.replace('/', "-")),
                    body.len() as i64,
                    deleted,
                    created,
                    updated,
                ],
            )
            .map_err(db_err)?;
        }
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
pub const PPTX_PARSER_VERSION: &str = "pptx-v2";
pub const EPUB_PARSER_VERSION: &str = "epub-v1";
pub const HTML_PARSER_VERSION: &str = "html-v1";
/// Parser version for OCR text extracted from standalone image
/// documents (stored as a single page-0 text for FTS).
pub const IMAGE_OCR_PARSER_VERSION: &str = "image-ocr-v1";
/// Default trash retention: soft-deleted documents older than this are
/// purged permanently at startup.
pub const TRASH_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;
