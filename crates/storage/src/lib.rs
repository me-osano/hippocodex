//! SQLite persistence: library metadata, reading progress, bookmarks and
//! annotations. PDF binaries live on the filesystem; the database only
//! references them. Caches/indexes derived from this data are rebuildable.
//!
//! Module map: `schema` (DDL + migrations), `documents` (rows, listing,
//! trash, blob ownership), `reading` (positions), `annotations`,
//! `bookmarks`, `labels` (collections/tags), `texts` (page texts + search).

mod annotations;
mod bookmarks;
mod chunks;
mod documents;
mod jobs;
mod labels;
mod notes;
mod reading;
mod schema;
mod search_index;
mod search_query;
mod texts;
pub mod vault;

use hippo_core::*;
use rusqlite::Connection;
use std::path::Path;

pub use notes::{MAX_NOTE_BODY_BYTES, derive_note_title};
pub use schema::{
    CSV_PARSER_VERSION, EPUB_PARSER_VERSION, HTML_PARSER_VERSION, OCR_PARSER_VERSION,
    PARSER_VERSION, PPTX_PARSER_VERSION, TRASH_RETENTION_SECS, WORD_PARSER_VERSION,
    XLSX_PARSER_VERSION,
};
pub use texts::{extraction_quality, extraction_quality_of};
pub use vault::VaultKeyEnvelope;

pub struct Storage {
    conn: Connection,
}

/// v3 migration: add `documents.kind` when missing and backfill the
/// confident cases. Rows left with `kind=''` fall back to extension
/// derivation at read time. Poisoned rows (original_name overwritten
/// with `<hash>.bin` by blob-path opens) are recovered when they have
/// multiple pages or stored page texts; the desktop shell additionally
/// repairs remaining PDF rows by sniffing blob headers at startup.
fn migrate_kind_column(conn: &Connection) -> CoreResult<()> {
    let has_kind: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('documents') WHERE name='kind'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .map_err(db_err)?;
    if !has_kind {
        conn.execute_batch("ALTER TABLE documents ADD COLUMN kind TEXT NOT NULL DEFAULT '';")
            .map_err(db_err)?;
    }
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
    Ok(())
}

/// SQLCipher format compatibility pinned for every vault database so
/// a future SQLCipher upgrade cannot silently change the on-disk
/// parameters (KDF iterations/hash) out from under existing vaults.
const SQLCIPHER_COMPATIBILITY: u32 = 4;

fn apply_sqlcipher_key(
    conn: &Connection,
    data_key: &[u8; 32],
    workspace_id: &str,
) -> CoreResult<()> {
    let database_key = vault::derive_database_key(data_key, workspace_id).map_err(CoreError::Io)?;
    let key_hex = hex::encode(*database_key);
    conn.execute_batch(&format!(
        "PRAGMA cipher_compatibility = {SQLCIPHER_COMPATIBILITY};\
         PRAGMA key = \"x'{key_hex}'\";\
         PRAGMA cipher_memory_security = ON;"
    ))
    .map_err(db_err)?;
    let cipher_version: Option<String> = conn
        .query_row("PRAGMA cipher_version", [], |row| row.get(0))
        .ok();
    if cipher_version.as_deref().is_none_or(str::is_empty) {
        return Err(CoreError::Io(
            "The SQLCipher database backend is unavailable.".to_string(),
        ));
    }
    Ok(())
}

/// True when the file at `path` is an encrypted database: it exists,
/// is non-empty, and does not start with the plaintext SQLite header.
/// (A missing/empty database is a fresh plain one about to be created.)
pub fn database_is_encrypted(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    match file.read(&mut head) {
        Ok(n) => n == 16 && &head != b"SQLite format 3\0",
        Err(_) => false,
    }
}

fn db_err(e: rusqlite::Error) -> CoreError {
    CoreError::Io(format!("sqlite: {e}"))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Storage {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::Io(e.to_string()))?;
        }
        let conn = Connection::open(path).map_err(db_err)?;
        Self::init(conn)
    }

    pub fn in_memory() -> CoreResult<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    /// Open an encrypted vault database with its data key. The file
    /// must already be SQLCipher-encrypted (see
    /// [`Self::migrate_plain_to_encrypted`]); a wrong key or a plain
    /// file fails the verification read instead of silently working.
    pub fn open_encrypted(
        path: &Path,
        data_key: &[u8; 32],
        workspace_id: &str,
    ) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::Io(e.to_string()))?;
        }
        let conn = Connection::open(path).map_err(db_err)?;
        apply_sqlcipher_key(&conn, data_key, workspace_id)?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|_| CoreError::Io("Could not unlock the encrypted vault database.".to_string()))?;
        Self::init(conn)
    }

    /// Convert a plain workspace database at `path` into an encrypted
    /// one in place: export every table into a fresh SQLCipher file
    /// beside the original, verify it, then swap it over the original.
    /// Idempotent enough for crash recovery — re-running on an already
    /// encrypted file is an error the caller can ignore after checking
    /// [`database_is_encrypted`].
    pub fn migrate_plain_to_encrypted(
        path: &Path,
        data_key: &[u8; 32],
        workspace_id: &str,
    ) -> CoreResult<()> {
        let key_hex = vault::derive_database_key(data_key, workspace_id).map_err(CoreError::Io)?;
        let key_hex = hex::encode(*key_hex);
        let source = Connection::open(path).map_err(db_err)?;
        let user_version: i64 = source
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_err)?;
        let staging = path.with_extension("db.vault-tmp");
        let _ = std::fs::remove_file(&staging);
        let _ = std::fs::remove_file(format!("{}-wal", staging.display()));
        let _ = std::fs::remove_file(format!("{}-shm", staging.display()));
        let staging_literal = staging.to_string_lossy().replace('\'', "''");
        source
            .execute_batch(&format!(
                "ATTACH DATABASE '{staging_literal}' AS encrypted;\
                 PRAGMA encrypted.cipher_compatibility = {SQLCIPHER_COMPATIBILITY};\
                 PRAGMA encrypted.key = \"x'{key_hex}'\";\
                 PRAGMA encrypted.cipher_memory_security = ON;"
            ))
            .map_err(db_err)?;
        source
            .execute_batch("SELECT sqlcipher_export('encrypted');")
            .map_err(db_err)?;
        source
            .execute_batch("DETACH DATABASE encrypted;")
            .map_err(db_err)?;
        drop(source);
        if !staging.exists() || !database_is_encrypted(&staging) {
            let _ = std::fs::remove_file(&staging);
            return Err(CoreError::Io(
                "The encrypted workspace database was written as plaintext.".to_string(),
            ));
        }
        // sqlcipher_export does not copy user_version; restore it so the
        // schema migrator takes the fast path on next open.
        {
            let conn = Connection::open(&staging).map_err(db_err)?;
            apply_sqlcipher_key(&conn, data_key, workspace_id)?;
            conn.execute_batch(&format!("PRAGMA user_version = {user_version};"))
                .map_err(db_err)?;
        }
        // Verify with the full open path before replacing anything.
        {
            let _ = Self::open_encrypted(&staging, data_key, workspace_id)?;
        }
        std::fs::rename(&staging, path).map_err(|e| CoreError::Io(e.to_string()))?;
        for suffix in ["-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        Ok(())
    }

    fn init(conn: Connection) -> CoreResult<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(db_err)?;
        conn.execute_batch(schema::SCHEMA).map_err(db_err)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_err)?;
        if version < 3 {
            migrate_kind_column(&conn)?;
        }
        if version < 5 {
            // Recreate the search virtual tables at the v5 shape
            // (origin + chunk_id columns, trigram companion); the
            // opportunistic rebuild below refills them from canonical rows.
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
        if version < 6 {
            // v6: notes.document_id link column (fresh databases got it
            // from the DDL above; only ALTER when actually missing).
            let has_document_id: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('notes') WHERE name='document_id'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n > 0)
                .map_err(db_err)?;
            if !has_document_id {
                conn.execute_batch("ALTER TABLE notes ADD COLUMN document_id TEXT;")
                    .map_err(db_err)?;
            }
            conn.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_document_id
                 ON notes(document_id) WHERE document_id IS NOT NULL;",
            )
            .map_err(db_err)?;
        }
        if version < 8 {
            let has_group_id: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('annotations') WHERE name='group_id'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n > 0)
                .map_err(db_err)?;
            if !has_group_id {
                conn.execute_batch("ALTER TABLE annotations ADD COLUMN group_id TEXT;")
                    .map_err(db_err)?;
            }
        }
        if version < 7 {
            let has_tags: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('notes') WHERE name='tags'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n > 0)
                .map_err(db_err)?;
            if !has_tags {
                conn.execute_batch("ALTER TABLE notes ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';")
                    .map_err(db_err)?;
            }
        }
        if version < schema::SCHEMA_VERSION {
            conn.execute_batch(&format!(
                "PRAGMA user_version = {};",
                schema::SCHEMA_VERSION
            ))
            .map_err(db_err)?;
        }
        let mut storage = Self { conn };
        // Pre-FTS5 databases have texts but no index rows yet.
        storage.rebuild_search_index_if_empty()?;
        Ok(storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn sample_info() -> DocumentInfo {
        DocumentInfo {
            id: "/tmp/sample.pdf".into(),
            title: Some("Sample".into()),
            author: Some("Ada".into()),
            page_count: 12,
            page_sizes: vec![],
            needs_password: false,
            source_path: Some("/tmp/sample.pdf".into()),
            kind: DocumentKind::Pdf,
        }
    }

    fn upsert_info(
        db: &mut Storage,
        info: &DocumentInfo,
        hash: &str,
        original_name: &str,
    ) -> String {
        db.upsert_document(info, hash, original_name, Some(4))
            .unwrap()
    }

    fn upsert_sample(db: &mut Storage) -> String {
        upsert_info(db, &sample_info(), &"a".repeat(64), "sample.pdf")
    }

    #[test]
    fn reading_position_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.save_reading_position(
            &ReadingPosition {
                page: 4,
                zoom: 1.5,
                scroll_offset: 120.0,
            },
            &id,
        )
        .unwrap();
        let pos = db.get_reading_position(&id).unwrap().unwrap();
        assert_eq!(pos.page, 4);
        assert_eq!(pos.zoom, 1.5);
    }

    #[test]
    fn annotations_round_trip_and_filter() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        let ann = Annotation {
            id: "a1".into(),
            document_id: id.clone(),
            page: 2,
            kind: AnnotationKind::Highlight,
            rect: NormalizedRect {
                x: 0.15,
                y: 0.32,
                width: 0.45,
                height: 0.025,
            },
            color: "#F5D76E".into(),
            text: Some("important".into()),
            group_id: Some("g1".into()),
            created_at: 1,
            updated_at: 1,
        };
        db.create_annotation(&ann).unwrap();
        let listed = db.list_annotations(&id, Some(2)).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].group_id.as_deref(), Some("g1"));
        assert!(db.list_annotations(&id, Some(3)).unwrap().is_empty());
        db.delete_annotation("a1").unwrap();
        assert!(db.list_annotations(&id, None).unwrap().is_empty());
    }

    #[test]
    fn bookmarks_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.add_bookmark("b1", &id, 3, Some("Intro")).unwrap();
        db.add_bookmark("b2", &id, 1, None).unwrap();
        let list = db.list_bookmarks(&id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].page, 1); // ordered by page
        db.delete_bookmark("b1").unwrap();
        assert_eq!(db.list_bookmarks(&id).unwrap().len(), 1);
    }

    #[test]
    fn page_texts_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        assert!(db.get_page_texts(&id).unwrap().is_empty());
        db.save_page_texts(
            &id,
            &[(0, "alpha".into()), (1, "beta".into()), (2, String::new())],
            &[(0, 0.9), (1, 0.5)],
        )
        .unwrap();
        let got = db.get_page_texts(&id).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], (0, "alpha".to_string()));
        assert_eq!(got[2], (2, String::new()));
        let qualities = db.get_page_qualities(&id).unwrap();
        assert_eq!(qualities, vec![(0, 0.9), (1, 0.5), (2, 0.0)]);
        // Library row aggregates mean quality.
        assert_eq!(
            db.list_library().unwrap()[0].extraction_quality,
            Some((0.9 + 0.5 + 0.0) / 3.0)
        );
        // Re-saving replaces rather than appends.
        db.save_page_texts(&id, &[(0, "only".into())], &[]).unwrap();
        assert_eq!(db.get_page_texts(&id).unwrap().len(), 1);
    }

    #[test]
    fn extraction_quality_heuristic() {
        // ~3000 chars on an A4 page (595x842pt) is a full text page.
        assert!(extraction_quality(3000, 595.0, 842.0) > 0.95);
        assert_eq!(extraction_quality(0, 595.0, 842.0), 0.0);
        // Sparse but real text (150 chars: title page / figure caption)
        // now earns partial credit instead of ~0.
        let sparse = extraction_quality(150, 595.0, 842.0);
        assert!(sparse > 0.2 && sparse < 0.45, "sparse={sparse}");
        assert_eq!(extraction_quality(999_999, 595.0, 842.0), 1.0);
        // Private-use gibberish (CID without ToUnicode) discounts to ~0
        // despite full density.
        let pua = "\u{E001}".repeat(3000);
        assert!(extraction_quality_of(&pua, 595.0, 842.0) < 0.05);
        let good = "word ".repeat(600);
        assert!(extraction_quality_of(&good, 595.0, 842.0) > 0.95);
    }

    #[test]
    fn jobs_lifecycle() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.create_job("j1", &id, "index", 10).unwrap();
        db.update_job_progress("j1", 4).unwrap();
        let jobs = db.list_jobs_for_document(&id, 5).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, "running");
        assert_eq!(jobs[0].pages_done, 4);
        db.finish_job("j1", "done", None).unwrap();
        let jobs = db.list_jobs_for_document(&id, 5).unwrap();
        assert_eq!(jobs[0].status, "done");
        assert_eq!(jobs[0].error, None);
    }

    #[test]
    fn recent_documents_ordered_by_open() {
        let mut db = Storage::in_memory().unwrap();
        upsert_sample(&mut db);
        let mut other = sample_info();
        other.id = "/tmp/other.pdf".into();
        other.source_path = Some("/tmp/other.pdf".into());
        other.title = Some("Other".into());
        upsert_info(&mut db, &other, &"b".repeat(64), "other.pdf");
        let recent = db.list_recent(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].title.as_deref(), Some("Other"));
    }

    #[test]
    fn trash_restore_and_empty() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.trash_document(&id).unwrap();
        assert!(db.list_all_documents().unwrap().is_empty());
        assert!(db.list_recent(10).unwrap().is_empty());
        let library = db.list_library().unwrap();
        assert_eq!(library.len(), 1);
        assert!(library[0].deleted_at_unix.is_some());
        db.restore_document(&id).unwrap();
        assert_eq!(db.list_all_documents().unwrap().len(), 1);
        assert!(db.list_library().unwrap()[0].deleted_at_unix.is_none());
        db.trash_document(&id).unwrap();
        assert_eq!(db.empty_trash().unwrap(), 1);
        assert!(db.list_library().unwrap().is_empty());
    }

    #[test]
    fn empty_trash_ids_returns_deleted_hashes_for_blob_gc() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.trash_document(&id).unwrap();
        assert_eq!(db.empty_trash_ids().unwrap(), vec![id.clone()]);
        assert!(db.list_library().unwrap().is_empty());
        // Nothing left to purge the second time.
        assert!(db.empty_trash_ids().unwrap().is_empty());
        assert!(db.purge_expired_trash_ids(0).unwrap().is_empty());
    }

    #[test]
    fn purge_expired_trash_only_removes_old() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.trash_document(&id).unwrap();
        // Fresh trash survives a purge with a 30-day retention.
        assert_eq!(db.purge_expired_trash(TRASH_RETENTION_SECS).unwrap(), 0);
        db.conn
            .execute(
                "UPDATE documents SET deleted_at_unix=?1 WHERE id=?2",
                params![now_secs() - TRASH_RETENTION_SECS - 1, id],
            )
            .unwrap();
        assert_eq!(db.purge_expired_trash(TRASH_RETENTION_SECS).unwrap(), 1);
        assert!(db.list_library().unwrap().is_empty());
    }

    #[test]
    fn list_library_enriches_labels_and_blob() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.create_collection("c1", "Study").unwrap();
        db.create_tag("t1", "exam").unwrap();
        db.add_document_to_collection(&id, "c1").unwrap();
        db.add_tag_to_document(&id, "t1").unwrap();
        let library = db.list_library().unwrap();
        assert_eq!(library.len(), 1);
        assert_eq!(library[0].id, "a".repeat(64));
        assert_eq!(library[0].original_name, "sample.pdf");
        assert_eq!(library[0].collections, vec!["Study".to_string()]);
        assert_eq!(library[0].tags, vec!["exam".to_string()]);
    }

    #[test]
    fn rename_labels_with_duplicate_guard() {
        let mut db = Storage::in_memory().unwrap();
        db.create_collection("c1", "Alpha").unwrap();
        db.create_collection("c2", "Beta").unwrap();
        db.rename_collection("c1", "  Gamma  ").unwrap();
        let names: Vec<String> = db
            .list_collections()
            .unwrap()
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        assert!(names.contains(&"Gamma".to_string()));
        assert!(db.rename_collection("c1", "Beta").is_err());
        assert!(db.rename_collection("c1", "   ").is_err());
        db.create_tag("t1", "one").unwrap();
        db.rename_tag("t1", "two").unwrap();
        assert_eq!(db.list_tags().unwrap()[0].1, "two");
    }

    #[test]
    fn search_library_title_and_text() {
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        db.save_page_texts(
            &id,
            &[
                (0, "Intro. Levels of consciousness vary.".into()),
                (1, "Nothing relevant here.".into()),
            ],
            &[],
        )
        .unwrap();
        let by_title = db.search_library("sample").unwrap();
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].page, None);
        let by_text = db.search_library("CONSCIOUS").unwrap();
        assert_eq!(by_text.len(), 1);
        assert_eq!(by_text[0].page, Some(0));
        assert!(by_text[0].snippet.contains("consciousness"));
        // LIKE wildcards in the query are literals, not patterns.
        assert!(db.search_library("%").unwrap().is_empty());
        assert!(db.search_library("").unwrap().is_empty());
        // Trashed documents never surface.
        db.trash_document(&id).unwrap();
        assert!(db.search_library("sample").unwrap().is_empty());
        assert!(db.search_library("conscious").unwrap().is_empty());
    }

    #[test]
    fn blob_open_upsert_preserves_name_and_kind() {
        // Regression: opening a managed PDF goes through its blob path
        // ("<hash>.bin"); that upsert must not overwrite the stored
        // original_name/kind (which flipped PDFs to "text" in the UI).
        let mut db = Storage::in_memory().unwrap();
        let id = upsert_sample(&mut db);
        let mut blob_info = sample_info();
        blob_info.kind = DocumentKind::Text;
        let blob_name = format!("{}.bin", "a".repeat(64));
        db.upsert_document(&blob_info, &"a".repeat(64), &blob_name, Some(4))
            .unwrap();
        let doc = db.get_document_by_hash(&id).unwrap().unwrap();
        assert_eq!(doc.original_name, "sample.pdf");
        assert_eq!(doc.kind, DocumentKind::Pdf);
        assert_eq!(db.list_library().unwrap()[0].kind, DocumentKind::Pdf);
    }

    #[test]
    fn stored_kind_wins_over_extension() {
        let mut db = Storage::in_memory().unwrap();
        let info = sample_info();
        db.upsert_document(&info, &"b".repeat(64), "scan.bin", Some(4))
            .unwrap();
        let doc = db.get_document_by_hash(&"b".repeat(64)).unwrap().unwrap();
        assert_eq!(doc.kind, DocumentKind::Pdf);
    }

    #[test]
    fn fresh_schema_is_content_hash_based() {
        let db = Storage::in_memory().unwrap();
        let columns = |table: &str| -> Vec<String> {
            let mut stmt = db
                .conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap();
            stmt.query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .map(|c| c.unwrap())
                .collect()
        };
        let doc_cols = columns("documents");
        assert!(doc_cols.contains(&"content_hash".to_string()));
        assert!(!doc_cols.contains(&"path".to_string()));
        assert!(!doc_cols.contains(&"storage_mode".to_string()));
        assert!(columns("page_texts").contains(&"quality".to_string()));
        assert!(columns("jobs").contains(&"status".to_string()));
    }
}

#[cfg(test)]
mod vault_tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_db(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hippo-vault-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("hippocodex.db")
    }

    #[test]
    fn migrate_plain_to_encrypted_preserves_rows_and_requires_key() {
        let path = temp_db("migrate");
        let (_, data_key) =
            vault::VaultKeyEnvelope::create("correct horse battery staple").unwrap();
        // Seed a plain database.
        {
            let mut db = Storage::open(&path).unwrap();
            let info = DocumentInfo {
                id: "a".repeat(64),
                title: Some("Plain Sample".into()),
                author: None,
                page_count: 3,
                page_sizes: vec![],
                needs_password: false,
                source_path: None,
                kind: DocumentKind::Pdf,
            };
            db.upsert_document(&info, &"a".repeat(64), "sample.pdf", Some(4))
                .unwrap();
        }
        assert!(!database_is_encrypted(&path));

        Storage::migrate_plain_to_encrypted(&path, &data_key, "default").unwrap();
        assert!(database_is_encrypted(&path));

        // Encrypted open with the right key reads the migrated rows.
        let db = Storage::open_encrypted(&path, &data_key, "default").unwrap();
        let docs = db.list_library().unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].title.as_deref(), Some("Plain Sample"));
        drop(db);

        // Plain open (no key) must not be able to read the vault.
        let plain_attempt = Storage::open(&path);
        assert!(plain_attempt.is_err(), "plain open of a vault DB must fail");

        // Wrong key must fail too.
        let (_, wrong_key) =
            vault::VaultKeyEnvelope::create("correct horse battery staple").unwrap();
        assert!(Storage::open_encrypted(&path, &wrong_key, "default").is_err());

        let dir = path.parent().unwrap().to_path_buf();
        let _ = std::fs::remove_dir_all(dir);
    }
}
