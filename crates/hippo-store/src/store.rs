//! Workspace store: one SQLite DB + blob store per workspace directory.
//! Mutating methods take `&mut self` (single connection; the app layer
//! serializes access, as in Hippocodex v1's one-mutex-one-DB design).

use std::fs;
use std::path::Path;

use hippo_core::{BlobHash, DocumentId, SearchHit};
use rusqlite::{Connection, OptionalExtension, params};

use crate::blob::BlobStore;
use crate::schema;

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
}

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
pub struct ReadingState {
    pub page: u32,
    pub zoom: f32,
    pub rotation: i32,
    pub layout: String,
    pub scroll_px: f32,
}

pub struct Store {
    conn: Connection,
    blobs: BlobStore,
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

    // ---- documents ----

    pub fn import_bytes(
        &mut self,
        bytes: &[u8],
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let (hash, size) = self.blobs.put(bytes)?;
        self.insert_document(hash, size, meta)
    }

    pub fn import_file(
        &mut self,
        path: &Path,
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let (hash, size) = self.blobs.put_file(path)?;
        self.insert_document(hash, size, meta)
    }

    fn insert_document(
        &mut self,
        hash: BlobHash,
        size: u64,
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let hex = hash.to_hex();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO blobs (sha256, size_bytes) VALUES (?1, ?2) \
             ON CONFLICT(sha256) DO NOTHING",
            params![hex, size as i64],
        )?;
        tx.execute(
            "INSERT INTO documents (blob_sha256, title, display_name, mime, page_count, size_bytes) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![hex, meta.title, meta.display_name, meta.mime, meta.page_count.map(|p| p as i64), size as i64],
        )?;
        let id = tx.last_insert_rowid();
        for (page, text) in &meta.page_texts {
            insert_page_text_tx(&tx, id, *page, &meta.display_name, text)?;
        }
        tx.commit()?;
        self.get_document(id as DocumentId)?
            .ok_or(StoreError::DocumentNotFound(id as DocumentId))
    }

    pub fn get_document(&self, id: DocumentId) -> Result<Option<DocumentRecord>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
                 FROM documents WHERE id = ?1",
                params![id as i64],
                row_to_document,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_documents(&self, include_trash: bool) -> Result<Vec<DocumentRecord>, StoreError> {
        let sql = if include_trash {
            "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
             FROM documents ORDER BY imported_at DESC, id DESC"
        } else {
            "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
             FROM documents WHERE trash_at IS NULL ORDER BY imported_at DESC, id DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], row_to_document)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn trash_document(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(
            id,
            "UPDATE documents SET trash_at = datetime('now') WHERE id = ?1",
        )?;
        Ok(())
    }

    pub fn restore_document(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(id, "UPDATE documents SET trash_at = NULL WHERE id = ?1")?;
        Ok(())
    }

    pub fn touch_opened(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(
            id,
            "UPDATE documents SET last_opened_at = datetime('now') WHERE id = ?1",
        )?;
        Ok(())
    }

    fn update_doc(&mut self, id: DocumentId, sql: &str) -> Result<(), StoreError> {
        let n = self.conn.execute(sql, params![id as i64])?;
        if n == 0 {
            return Err(StoreError::DocumentNotFound(id));
        }
        Ok(())
    }

    // ---- page text + FTS ----

    pub fn set_page_text(
        &mut self,
        doc: DocumentId,
        page: u32,
        text: &str,
    ) -> Result<(), StoreError> {
        let title: Option<String> = self
            .conn
            .query_row(
                "SELECT display_name FROM documents WHERE id = ?1",
                params![doc as i64],
                |r| r.get(0),
            )
            .optional()?;
        let Some(title) = title else {
            return Err(StoreError::DocumentNotFound(doc));
        };
        let tx = self.conn.transaction()?;
        insert_page_text_tx(&tx, doc as i64, page, &title, text)?;
        Ok(tx.commit()?)
    }

    pub fn page_text(&self, doc: DocumentId, page: u32) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT text FROM page_texts WHERE doc_id = ?1 AND page = ?2",
                params![doc as i64, page as i64],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Library search over page texts + document titles (FTS5 MATCH syntax
    /// passes through; snippets are sliced from stored text, never generated).
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let fts_query = to_fts_query(query);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_id, page, snippet(pages_fts, 3, '[', ']', '…', 16), bm25(pages_fts) \
                 FROM pages_fts WHERE pages_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![fts_query, limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (doc_id, page, snippet, bm25) =
                row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            let clean: String = snippet
                .chars()
                .filter(|c| *c != '[' && *c != ']' && *c != '…')
                .collect();
            let clean = clean.trim().to_string();
            let char_range = self
                .page_text(doc_id as DocumentId, page as u32)?
                .and_then(|text| {
                    let byte_pos = text.find(clean.trim())?;
                    let start = text[..byte_pos].chars().count() as u32;
                    let end = start + clean.trim().chars().count() as u32;
                    Some((start, end))
                });
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: Some(page as u32),
                snippet: clean,
                char_range,
                score: (-bm25) as f32,
            });
        }
        Ok(out)
    }

    // ---- reading state ----

    pub fn set_reading_state(
        &mut self,
        state: &ReadingState,
        doc: DocumentId,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO reading_state (doc_id, page, zoom, rotation, layout, scroll_px) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(doc_id) DO UPDATE SET page=excluded.page, zoom=excluded.zoom, \
             rotation=excluded.rotation, layout=excluded.layout, scroll_px=excluded.scroll_px",
            params![
                doc as i64,
                state.page as i64,
                state.zoom,
                state.rotation,
                state.layout,
                state.scroll_px
            ],
        )?;
        Ok(())
    }

    pub fn reading_state(&self, doc: DocumentId) -> Result<Option<ReadingState>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT page, zoom, rotation, layout, scroll_px FROM reading_state WHERE doc_id = ?1",
                params![doc as i64],
                |r| {
                    Ok(ReadingState {
                        page: r.get::<_, i64>(0)? as u32,
                        zoom: r.get(1)?,
                        rotation: r.get(2)?,
                        layout: r.get(3)?,
                        scroll_px: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    // ---- collections & tags ----

    pub fn collection_id(&mut self, name: &str) -> Result<i64, StoreError> {
        self.named_id("collections", name)
    }

    pub fn tag_id(&mut self, name: &str) -> Result<i64, StoreError> {
        self.named_id("tags", name)
    }

    fn named_id(&mut self, table: &str, name: &str) -> Result<i64, StoreError> {
        let name = canonical_name(name)?;
        // table is always a crate-internal literal ("collections"/"tags").
        self.conn.execute(
            &format!("INSERT INTO {table} (name) VALUES (?1) ON CONFLICT(name) DO NOTHING"),
            params![name],
        )?;
        let id = self.conn.query_row(
            &format!("SELECT id FROM {table} WHERE name = ?1 COLLATE NOCASE"),
            params![name],
            |r| r.get::<_, i64>(0),
        )?;
        Ok(id)
    }

    pub fn assign_collection(
        &mut self,
        doc: DocumentId,
        collection: i64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO doc_collections (doc_id, collection_id) VALUES (?1, ?2)",
            params![doc as i64, collection],
        )?;
        Ok(())
    }

    pub fn assign_tag(&mut self, doc: DocumentId, tag: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO doc_tags (doc_id, tag_id) VALUES (?1, ?2)",
            params![doc as i64, tag],
        )?;
        Ok(())
    }

    // ---- settings ----

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

/// Translate a user query to a safe FTS5 MATCH expression: bare terms are
/// quoted as phrases (so hyphens/colons can't become column syntax), while
/// Boolean operators and already-quoted phrases pass through unchanged.
fn to_fts_query(query: &str) -> String {
    let mut out = String::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('"') {
            // Quoted phrase: pass through up to the closing quote.
            match stripped.find('"') {
                Some(end) => {
                    out.push_str(&rest[..rest.len() - stripped.len() + end + 1]);
                    rest = rest[rest.len() - stripped.len() + end + 1..].trim_start();
                }
                None => {
                    out.push_str(rest);
                    break;
                }
            }
        } else {
            let term_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let term = &rest[..term_end];
            if matches!(term, "AND" | "OR" | "NOT" | "NEAR") {
                out.push_str(term);
            } else {
                out.push('"');
                out.push_str(&term.replace('"', "\"\""));
                out.push('"');
            }
            rest = rest[term_end..].trim_start();
        }
        if !rest.is_empty() {
            out.push(' ');
        }
    }
    out
}

fn canonical_name(name: &str) -> Result<String, StoreError> {
    let cleaned = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Err(StoreError::InvalidName(name.to_string()));
    }
    Ok(cleaned)
}

fn row_to_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRecord> {
    let hex: String = row.get(1)?;
    Ok(DocumentRecord {
        id: row.get::<_, i64>(0)? as DocumentId,
        blob: BlobHash::from_hex(&hex).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
        })?,
        display_name: row.get(2)?,
        title: row.get(3)?,
        mime: row.get(4)?,
        page_count: row.get::<_, Option<i64>>(5)?.map(|p| p as u32),
        size_bytes: row.get::<_, i64>(6)? as u64,
        trashed: row.get::<_, Option<String>>(7)?.is_some(),
    })
}

fn insert_page_text_tx(
    tx: &rusqlite::Transaction<'_>,
    doc: i64,
    page: u32,
    title: &str,
    text: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO page_texts (doc_id, page, text) VALUES (?1, ?2, ?3) \
         ON CONFLICT(doc_id, page) DO UPDATE SET text = excluded.text",
        params![doc, page as i64, text],
    )?;
    tx.execute(
        "DELETE FROM pages_fts WHERE doc_id = ?1 AND page = ?2",
        params![doc, page as i64],
    )?;
    tx.execute(
        "INSERT INTO pages_fts (doc_id, page, title, body) VALUES (?1, ?2, ?3, ?4)",
        params![doc, page as i64, title, text],
    )?;
    Ok(())
}
