//! SQLite persistence: library metadata, reading progress, bookmarks and
//! annotations. PDF binaries live on the filesystem; the database only
//! references them. Caches/indexes derived from this data are rebuildable.
//!
//! Module map: `schema` (DDL + migrations), `documents` (rows, listing,
//! trash, blob ownership), `reading` (positions), `annotations`,
//! `bookmarks`, `labels` (collections/tags), `texts` (page texts + search),
//! `vault` (canonical encryption primitives), `bundle` + `bundle_crypto`
//! (Hippobundle v1 export/import, formerly the `hippo-operations` crate).

mod annotations;
mod bookmarks;
pub mod bundle;
pub mod bundle_crypto;
pub mod chunks;
mod documents;
mod jobs;
mod labels;
mod notes;
mod reading;
mod schema;
mod search_index;
pub mod search_query;
mod texts;
pub mod vault;

use hippo_core::*;
use rusqlite::Connection;
use std::path::Path;

pub use bundle::{
    BlobHooks, BlobReadFn, BlobWriteFn, ExportReport, ImportReport, export_bundle,
    export_bundle_with_hooks, import_bundle, import_bundle_with_hooks,
};
pub use notes::{MAX_NOTE_BODY_BYTES, derive_note_title};
pub use schema::{
    CSV_PARSER_VERSION, EPUB_PARSER_VERSION, HTML_PARSER_VERSION, IMAGE_OCR_PARSER_VERSION,
    OCR_PARSER_VERSION, PARSER_VERSION, PPTX_PARSER_VERSION, TRASH_RETENTION_SECS,
    WORD_PARSER_VERSION, XLSX_PARSER_VERSION,
};
pub use texts::{extraction_quality, extraction_quality_of};
pub use vault::VaultKeyEnvelope;

pub struct Storage {
    conn: Connection,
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
        // sqlcipher_export does not copy user_version; stamp the
        // current schema version on the converted copy.
        {
            let conn = Connection::open(&staging).map_err(db_err)?;
            apply_sqlcipher_key(&conn, data_key, workspace_id)?;
            conn.execute_batch(&format!(
                "PRAGMA user_version = {};",
                schema::SCHEMA_VERSION
            ))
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
        // WAL + NORMAL synchronous: the background indexer and UI reads
        // no longer serialize on a rollback journal (startup + steady
        // state). WAL is a no-op for in-memory databases.
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )
        .map_err(db_err)?;
        // Fast path on warm opens: the full DDL batch (dozens of
        // CREATE/INDEX statements + FTS shadow checks) only runs when
        // the stamped schema version is stale or the schema is absent.
        // The additive column repair below still runs every open.
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        if version > schema::SCHEMA_VERSION {
            // Downgrade protection: never silently re-stamp a newer
            // database (created by a newer build) as current.
            return Err(CoreError::Io(format!(
                "This database uses schema v{version}, newer than the v{} supported \
                 by this build. Upgrade Hippocodex instead of opening it here.",
                schema::SCHEMA_VERSION
            )));
        }
        let has_documents: bool = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'documents'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .unwrap_or(false);
        if has_documents && version < schema::SCHEMA_VERSION {
            // ALTERs for pre-existing tables first (CREATE IF NOT
            // EXISTS cannot add columns, and its indexes may reference
            // not-yet-added columns); steps are idempotent and the new
            // version is stamped only after they all succeed.
            schema::migrate(&conn, version)?;
        }
        if version != schema::SCHEMA_VERSION || !has_documents {
            // Creates any missing tables at the current shape (fresh
            // databases, and new tables added by later versions).
            conn.execute_batch(schema::SCHEMA).map_err(db_err)?;
        }
        // Additive repair for pre-v10 databases (missing columns on
        // existing tables are not covered by CREATE IF NOT EXISTS).
        schema::ensure_annotation_columns(&conn)?;
        conn.execute_batch(&format!(
            "PRAGMA user_version = {};",
            schema::SCHEMA_VERSION
        ))
        .map_err(db_err)?;
        let mut storage = Self { conn };
        if has_documents && version < 5 {
            // The v<5 FTS recreate starts from empty virtual tables;
            // refill the disposable index from canonical rows.
            storage.rebuild_search_index(None)?;
        }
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
            opacity: 0.4,
            text: Some("important".into()),
            note: Some("check this".into()),
            group_id: Some("g1".into()),
            quads: vec![NormalizedQuad::from_rect(&NormalizedRect {
                x: 0.15,
                y: 0.32,
                width: 0.45,
                height: 0.025,
            })],
            strokes: vec![
                NormalizedPoint { x: 0.2, y: 0.33 },
                NormalizedPoint { x: 0.5, y: 0.35 },
            ],
            created_at: 1,
            updated_at: 1,
        };
        db.create_annotation(&ann).unwrap();
        let listed = db.list_annotations(&id, Some(2)).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].group_id.as_deref(), Some("g1"));
        assert_eq!(listed[0].opacity, 0.4);
        assert_eq!(listed[0].note.as_deref(), Some("check this"));
        assert_eq!(listed[0].quads.len(), 1);
        assert_eq!(listed[0].quads[0].x2, 0.6);
        assert_eq!(listed[0].strokes.len(), 2);
        assert_eq!(listed[0].strokes[1].x, 0.5);
        assert!(db.list_annotations(&id, Some(3)).unwrap().is_empty());
        // Restyle: colour/opacity/note update, geometry untouched.
        db.update_annotation(&Annotation {
            color: "#FF8A80".into(),
            opacity: 0.75,
            note: Some("revised".into()),
            updated_at: 2,
            ..ann.clone()
        })
        .unwrap();
        let listed = db.list_annotations(&id, Some(2)).unwrap();
        assert_eq!(listed[0].color, "#FF8A80");
        assert_eq!(listed[0].opacity, 0.75);
        assert_eq!(listed[0].note.as_deref(), Some("revised"));
        assert_eq!(listed[0].updated_at, 2);
        assert_eq!(listed[0].rect.x, ann.rect.x);
        db.delete_annotation("a1").unwrap();
        assert!(db.list_annotations(&id, None).unwrap().is_empty());
    }

    #[test]
    fn pre_v10_database_gains_annotation_columns() {
        // Simulate a database created before v10 (annotations without
        // opacity/note): opening it must repair columns in place so
        // annotation inserts stop failing with "no column named opacity".
        let dir = std::env::temp_dir().join("hippo-pre-v10-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE annotations (
                    id TEXT PRIMARY KEY,
                    document_id TEXT NOT NULL,
                    page INTEGER NOT NULL,
                    kind TEXT NOT NULL,
                    x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL, height REAL NOT NULL,
                    color TEXT NOT NULL,
                    text TEXT,
                    group_id TEXT,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );",
            )
            .unwrap();
        }
        let mut db = Storage::open(&path).unwrap();
        let id = upsert_sample(&mut db);
        let ann = Annotation {
            id: "a-old".into(),
            document_id: id.clone(),
            page: 0,
            kind: AnnotationKind::Highlight,
            rect: NormalizedRect {
                x: 0.1,
                y: 0.1,
                width: 0.4,
                height: 0.02,
            },
            color: "#7FD3FF".into(),
            opacity: 0.4,
            text: Some("quote".into()),
            note: None,
            group_id: None,
            quads: Vec::new(),
            strokes: Vec::new(),
            created_at: 1,
            updated_at: 1,
        };
        db.create_annotation(&ann).unwrap();
        let listed = db.list_annotations(&id, None).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].opacity, 0.4);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_fixture_db(dir_name: &str, ddl: &str, version: i64) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(dir_name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(ddl).unwrap();
            conn.execute_batch(&format!("PRAGMA user_version = {version};"))
                .unwrap();
        }
        path
    }

    fn stamped_version(path: &std::path::Path) -> i64 {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn v9_database_migrates_to_current_preserving_rows() {
        // Released v0.1.0-0.1.2 shape: annotations without opacity/note,
        // no annotation_quads table.
        let hash = "a".repeat(64);
        let ddl = format!(
            "CREATE TABLE documents (
                id TEXT PRIMARY KEY, content_hash TEXT NOT NULL UNIQUE,
                title TEXT, author TEXT, original_name TEXT NOT NULL DEFAULT '',
                page_count INTEGER NOT NULL, file_size INTEGER,
                needs_password INTEGER NOT NULL DEFAULT 0,
                kind TEXT NOT NULL DEFAULT '', deleted_at_unix INTEGER,
                created_at INTEGER NOT NULL, last_opened_at INTEGER NOT NULL);
             CREATE TABLE annotations (
                id TEXT PRIMARY KEY, document_id TEXT NOT NULL, page INTEGER NOT NULL,
                kind TEXT NOT NULL, x REAL NOT NULL, y REAL NOT NULL,
                width REAL NOT NULL, height REAL NOT NULL, color TEXT NOT NULL,
                text TEXT, group_id TEXT,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE notes (
                id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '',
                body TEXT NOT NULL DEFAULT '', revision INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
                document_id TEXT, tags TEXT NOT NULL DEFAULT '[]');
             INSERT INTO documents VALUES ('{hash}', '{hash}', 'Paper', NULL, 'paper.pdf', 3, 10, 0, 'pdf', NULL, 1, 1);
             INSERT INTO annotations VALUES ('ann1', '{hash}', 0, 'highlight', 0.1, 0.2, 0.3, 0.02, '#7FD3FF', 'quote', NULL, 1, 1);
             INSERT INTO notes VALUES ('note1', 'N', 'body', 1, 1, 1, NULL, '[]');"
        );
        let path = write_fixture_db("hippo-migrate-v9-test", &ddl, 9);
        let db = Storage::open(&path).unwrap();
        assert_eq!(stamped_version(&path), schema::SCHEMA_VERSION);
        let (opacity, note): (f64, Option<String>) = db
            .conn
            .query_row(
                "SELECT opacity, note FROM annotations WHERE id = 'ann1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(opacity, 1.0);
        assert_eq!(note, None);
        let quads: i64 = db
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'annotation_quads'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(quads, 1);
        // v12: notes gain the soft-delete stamp; existing notes stay live.
        assert!(schema::has_column(&db.conn, "notes", "deleted_at_unix").unwrap());
        let notes = db.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, "note1");
        drop(db);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v2_database_migrates_full_chain_and_rebuilds_fts() {
        // Pre-kind/pre-notes-tags shape with the old 4-column FTS table.
        let hash = "b".repeat(64);
        let ddl = format!(
            "CREATE TABLE documents (
                id TEXT PRIMARY KEY, content_hash TEXT NOT NULL UNIQUE,
                title TEXT, author TEXT, original_name TEXT NOT NULL DEFAULT '',
                page_count INTEGER NOT NULL, file_size INTEGER,
                needs_password INTEGER NOT NULL DEFAULT 0,
                deleted_at_unix INTEGER,
                created_at INTEGER NOT NULL, last_opened_at INTEGER NOT NULL);
             CREATE TABLE page_texts (
                document_id TEXT NOT NULL, page INTEGER NOT NULL, text TEXT NOT NULL,
                char_count INTEGER NOT NULL DEFAULT 0, quality REAL NOT NULL DEFAULT 0,
                parser_version TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (document_id, page));
             CREATE TABLE notes (
                id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '',
                body TEXT NOT NULL DEFAULT '', revision INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE annotations (
                id TEXT PRIMARY KEY, document_id TEXT NOT NULL, page INTEGER NOT NULL,
                kind TEXT NOT NULL, x REAL NOT NULL, y REAL NOT NULL,
                width REAL NOT NULL, height REAL NOT NULL, color TEXT NOT NULL,
                text TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE VIRTUAL TABLE search_fts USING fts5(
                document_id UNINDEXED, title, author, body,
                tokenize='porter unicode61');
             INSERT INTO documents VALUES ('{hash}', '{hash}', 'Paper', NULL, 'paper.pdf', 1, 10, 0, NULL, 1, 1);
             INSERT INTO page_texts VALUES ('{hash}', 0, 'a quixotic passage', 18, 1.0, 'test-v1');
             INSERT INTO notes VALUES ('note1', 'N', 'body', 1, 1, 1);
             INSERT INTO search_fts VALUES ('{hash}', 'Paper', NULL, 'a quixotic passage');"
        );
        let path = write_fixture_db("hippo-migrate-v2-test", &ddl, 2);
        let db = Storage::open(&path).unwrap();
        assert_eq!(stamped_version(&path), schema::SCHEMA_VERSION);
        let kind: String = db
            .conn
            .query_row(
                "SELECT kind FROM documents WHERE id = ?1",
                params![hash],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kind, "pdf");
        assert!(schema::has_column(&db.conn, "notes", "document_id").unwrap());
        assert!(schema::has_column(&db.conn, "notes", "tags").unwrap());
        assert!(schema::has_column(&db.conn, "annotations", "group_id").unwrap());
        assert!(schema::has_column(&db.conn, "annotations", "opacity").unwrap());
        let hits = db.search_library("quixotic").unwrap();
        assert!(
            hits.iter().any(|h| h.document_id == hash),
            "expected rebuilt FTS hit for migrated doc, got {hits:?}"
        );
        drop(db);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn newer_schema_version_is_refused() {
        let dir = std::env::temp_dir().join("hippo-migrate-newer-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        drop(Storage::open(&path).unwrap());
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        }
        let err = match Storage::open(&path) {
            Ok(_) => panic!("opening a newer-schema database must fail"),
            Err(e) => e,
        };
        assert!(
            err.to_string().contains("newer"),
            "expected downgrade refusal, got: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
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
        // Replacement-char decoder garbage discounts to ~0 (weighted 3x).
        let fffd = "\u{FFFD}".repeat(3000);
        assert!(extraction_quality_of(&fffd, 595.0, 842.0) < 0.05);
        // CJK prose (no inter-word spaces) is fully readable text and
        // must not be penalized like symbol soup.
        let cjk = "这是一个用于测试的中文段落。".repeat(220);
        assert!(
            extraction_quality_of(&cjk, 595.0, 842.0) > 0.9,
            "cjk={}",
            extraction_quality_of(&cjk, 595.0, 842.0)
        );
        // Symbol soup at full density scores well below real text via
        // the readable-ratio factor, but stays above zero.
        let symbols = "§±×÷".repeat(750);
        let sym = extraction_quality_of(&symbols, 595.0, 842.0);
        assert!(sym < 0.75 && sym > 0.4, "symbols={sym}");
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
        // Metadata titles are not stored at import; the filename is
        // the display name until the user renames.
        assert_eq!(recent[0].title, None);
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
    fn markdown_content_title_from_text_then_linked_note() {
        let mut db = Storage::in_memory().unwrap();
        let mut info = sample_info();
        info.kind = DocumentKind::Markdown;
        info.title = None;
        let id = upsert_info(&mut db, &info, &"b".repeat(64), "my-notes.md");
        db.save_page_texts(&id, &[(0, "# Deep Work\n\nBody text.".into())], &[])
            .unwrap();
        let library = db.list_library().unwrap();
        assert_eq!(library[0].content_title.as_deref(), Some("Deep Work"));
        assert!(!library[0].has_linked_note);
        // The linked (editable) note wins once registered — its title
        // tracks edits to the note heading.
        db.ensure_document_note(&id, "# Edited Heading\n\nOther body.")
            .unwrap();
        let library = db.list_library().unwrap();
        assert!(library[0].has_linked_note);
        assert_eq!(library[0].content_title.as_deref(), Some("Edited Heading"));
        // An explicit rename supersedes the derived title entirely.
        db.rename_document(&id, "Custom Name").unwrap();
        let library = db.list_library().unwrap();
        assert_eq!(library[0].title.as_deref(), Some("Custom Name"));
        assert_eq!(library[0].content_title, None);
    }

    #[test]
    fn origin_distinguishes_created_notes_from_imported_files() {
        let mut db = Storage::in_memory().unwrap();
        // Imported Markdown (even once note-backed) stays "imported".
        let mut info = sample_info();
        info.kind = DocumentKind::Markdown;
        info.title = None;
        let imported_id = upsert_info(&mut db, &info, &"c".repeat(64), "paper.md");
        db.ensure_document_note(&imported_id, "# Paper\n\nBody.")
            .unwrap();
        // A note authored in Hippocodex gets a surrogate entry.
        db.create_note("n-origin", "# Mine\n\nBody.").unwrap();
        let library = db.list_library().unwrap();
        let origin_of = |id: &str| {
            library
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.origin.as_str())
                .unwrap_or("missing")
        };
        assert_eq!(origin_of(&imported_id), "imported");
        assert_eq!(origin_of("note:n-origin"), "created");
        // Single-document lookup derives the same bucket.
        assert_eq!(
            db.get_document_by_hash("note:n-origin")
                .unwrap()
                .unwrap()
                .origin,
            "created"
        );
    }

    #[test]
    fn note_and_document_tags_stay_in_sync() {
        let mut db = Storage::in_memory().unwrap();
        db.create_note("n-tags", "# Tagged\n\nBody.").unwrap();
        // Notes-side edit mirrors onto the library document.
        db.set_note_tags("n-tags", &["Research".to_string()])
            .unwrap();
        let library = db.list_library().unwrap();
        let entry = library.iter().find(|d| d.id == "note:n-tags").unwrap();
        assert_eq!(entry.tags, vec!["Research".to_string()]);
        assert!(db.list_tags().unwrap().iter().any(|(_, n)| n == "Research"));
        // Library-side edits mirror back onto the note.
        let tag_id = db
            .list_tags()
            .unwrap()
            .into_iter()
            .find(|(_, n)| n == "Research")
            .unwrap()
            .0;
        db.create_tag("t-extra", "Extra").unwrap();
        db.add_tag_to_document("note:n-tags", "t-extra").unwrap();
        let note = db.get_note("n-tags").unwrap().unwrap();
        assert!(note.tags.iter().any(|x| x == "Extra"));
        db.remove_tag_from_document("note:n-tags", &tag_id).unwrap();
        let note = db.get_note("n-tags").unwrap().unwrap();
        assert!(!note.tags.iter().any(|x| x == "Research"));
        assert!(note.tags.iter().any(|x| x == "Extra"));
        // Renaming the library tag renames the note tag too.
        db.rename_tag("t-extra", "Renamed").unwrap();
        let note = db.get_note("n-tags").unwrap().unwrap();
        assert_eq!(note.tags, vec!["Renamed".to_string()]);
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
    fn search_facets_count_distinct_matches() {
        let mut db = Storage::in_memory().unwrap();
        let id1 = upsert_sample(&mut db);
        db.save_page_texts(&id1, &[(0, "Levels of consciousness vary.".into())], &[])
            .unwrap();
        let mut info2 = sample_info();
        info2.kind = DocumentKind::Word;
        info2.title = Some("Notes on consciousness".into());
        let id2 = db
            .upsert_document(&info2, &"b".repeat(64), "notes.docx", Some(9))
            .unwrap();
        db.save_page_texts_versioned(
            &id2,
            &[(0, "conscious levels in prose".into())],
            &[(0, 1.0)],
            WORD_PARSER_VERSION,
        )
        .unwrap();
        db.create_collection("c1", "Study").unwrap();
        db.add_document_to_collection(&id1, "c1").unwrap();
        db.add_document_to_collection(&id2, "c1").unwrap();
        db.create_tag("t1", "exam").unwrap();
        db.add_tag_to_document(&id1, "t1").unwrap();

        let facets = db.search_facets("conscious").unwrap();
        assert_eq!(facets.documents, 2);
        assert_eq!(facets.notes, 0);
        assert_eq!(facets.kinds.len(), 2);
        assert!(facets.kinds.iter().any(|k| k.name == "pdf" && k.count == 1));
        assert!(
            facets
                .kinds
                .iter()
                .any(|k| k.name == "word" && k.count == 1)
        );
        assert_eq!(facets.collections.len(), 1);
        assert_eq!(facets.collections[0].name, "Study");
        assert_eq!(facets.collections[0].count, 2);
        assert_eq!(facets.tags.len(), 1);
        assert_eq!(facets.tags[0].name, "exam");
        assert_eq!(facets.tags[0].count, 1);

        let empty = db.search_facets("zzzznomatch").unwrap();
        assert_eq!(empty.documents, 0);
        assert!(empty.kinds.is_empty());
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
        assert_eq!(docs[0].title, None); // metadata title not persisted
        assert_eq!(docs[0].original_name, "sample.pdf");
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
