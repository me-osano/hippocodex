//! SQLite persistence: library metadata, reading progress, bookmarks and
//! annotations. PDF binaries live on the filesystem; the database only
//! references them. Caches/indexes derived from this data are rebuildable.

use hippo_core::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS documents (
    id            TEXT PRIMARY KEY,
    path          TEXT NOT NULL UNIQUE,
    title         TEXT,
    author        TEXT,
    page_count    INTEGER NOT NULL,
    file_size     INTEGER,
    needs_password INTEGER NOT NULL DEFAULT 0,
    storage_mode  TEXT NOT NULL DEFAULT 'linked',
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
    PRIMARY KEY (document_id, page)
);
CREATE INDEX IF NOT EXISTS idx_documents_last_opened ON documents(last_opened_at DESC);
CREATE INDEX IF NOT EXISTS idx_annotations_doc_page ON annotations(document_id, page);
";

pub struct Storage {
    conn: Connection,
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

    fn init(conn: Connection) -> CoreResult<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(db_err)?;
        conn.execute_batch(SCHEMA).map_err(db_err)?;
        Ok(Self { conn })
    }

    /// Insert or refresh a document row; returns its id (the file path,
    /// which is unique and stable for linked storage).
    pub fn upsert_document(&mut self, info: &DocumentInfo) -> CoreResult<DocumentId> {
        let id = info.id.clone();
        let path = info
            .source_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| id.clone());
        let file_size = std::fs::metadata(&path).map(|m| m.len() as i64).ok();
        let now = now_secs();
        self.conn
            .execute(
                "INSERT INTO documents (id, path, title, author, page_count, file_size, needs_password, created_at, last_opened_at)
                 VALUES (?1,?1,?2,?3,?4,?5,?6,?7,?7)
                 ON CONFLICT(path) DO UPDATE SET title=excluded.title, author=excluded.author,
                   page_count=excluded.page_count, file_size=excluded.file_size,
                   needs_password=excluded.needs_password, last_opened_at=excluded.last_opened_at",
                params![id, info.title, info.author, info.page_count as i64, file_size, info.needs_password as i64, now],
            )
            .map_err(db_err)?;
        Ok(id)
    }

    pub fn touch_last_opened(&mut self, document_id: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE documents SET last_opened_at=?1 WHERE id=?2",
                params![now_secs(), document_id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn save_reading_position(
        &mut self,
        pos: &ReadingPosition,
        document_id: &str,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO reading_progress (document_id, page, zoom, scroll_offset) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(document_id) DO UPDATE SET page=excluded.page, zoom=excluded.zoom, scroll_offset=excluded.scroll_offset",
                params![document_id, pos.page as i64, pos.zoom, pos.scroll_offset],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn get_reading_position(&self, document_id: &str) -> CoreResult<Option<ReadingPosition>> {
        self.conn
            .query_row(
                "SELECT page, zoom, scroll_offset FROM reading_progress WHERE document_id=?1",
                params![document_id],
                |r| {
                    Ok(ReadingPosition {
                        page: r.get::<_, i64>(0)? as u32,
                        zoom: r.get(1)?,
                        scroll_offset: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    pub fn create_annotation(&mut self, ann: &Annotation) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO annotations (id, document_id, page, kind, x, y, width, height, color, text, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    ann.id, ann.document_id, ann.page as i64, kind_str(ann.kind),
                    ann.rect.x, ann.rect.y, ann.rect.width, ann.rect.height,
                    ann.color, ann.text, ann.created_at, ann.updated_at
                ],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn list_annotations(
        &self,
        document_id: &str,
        page: Option<PageIndex>,
    ) -> CoreResult<Vec<Annotation>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, document_id, page, kind, x, y, width, height, color, text, created_at, updated_at
                 FROM annotations WHERE document_id=?1 AND (?2 IS NULL OR page=?2) ORDER BY page, created_at",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id, page.map(|p| p as i64)], |r| {
                Ok(Annotation {
                    id: r.get(0)?,
                    document_id: r.get(1)?,
                    page: r.get::<_, i64>(2)? as u32,
                    kind: kind_from_str(&r.get::<_, String>(3)?),
                    rect: NormalizedRect {
                        x: r.get(4)?,
                        y: r.get(5)?,
                        width: r.get(6)?,
                        height: r.get(7)?,
                    },
                    color: r.get(8)?,
                    text: r.get(9)?,
                    created_at: r.get(10)?,
                    updated_at: r.get(11)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn delete_annotation(&mut self, id: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM annotations WHERE id=?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn add_bookmark(
        &mut self,
        id: &str,
        document_id: &str,
        page: PageIndex,
        label: Option<&str>,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO bookmarks (id, document_id, page, label, created_at) VALUES (?1,?2,?3,?4,?5)",
                params![id, document_id, page as i64, label, now_secs()],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn list_bookmarks(&self, document_id: &str) -> CoreResult<Vec<Bookmark>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, document_id, page, label, created_at FROM bookmarks
                 WHERE document_id=?1 ORDER BY page, created_at",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| {
                Ok(Bookmark {
                    id: r.get(0)?,
                    document_id: r.get(1)?,
                    page: r.get::<_, i64>(2)? as u32,
                    label: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn delete_bookmark(&mut self, id: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM bookmarks WHERE id=?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }

    /// Persist extracted per-page text (the search index). Replaces any
    /// previously stored rows for the document in one transaction.
    pub fn save_page_texts(
        &mut self,
        document_id: &str,
        pages: &[(u32, String)],
    ) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "DELETE FROM page_texts WHERE document_id=?1",
            params![document_id],
        )
        .map_err(db_err)?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO page_texts (document_id, page, text) VALUES (?1, ?2, ?3)",
                )
                .map_err(db_err)?;
            for (page, text) in pages {
                stmt.execute(params![document_id, *page as i64, text])
                    .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Load persisted per-page text ordered by page. Empty when the
    /// document was never indexed (or the stored index is incomplete —
    /// callers compare against the page count).
    pub fn get_page_texts(&self, document_id: &str) -> CoreResult<Vec<(u32, String)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT page, text FROM page_texts WHERE document_id=?1 ORDER BY page",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| {
                Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn list_recent(&self, limit: usize) -> CoreResult<Vec<DocumentInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, path, title, author, page_count, needs_password FROM documents ORDER BY last_opened_at DESC, rowid DESC LIMIT ?1",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(DocumentInfo {
                    id: r.get(0)?,
                    source_path: Some(std::path::PathBuf::from(r.get::<_, String>(1)?)),
                    title: r.get(2)?,
                    author: r.get(3)?,
                    page_count: r.get::<_, i64>(4)? as u32,
                    page_sizes: Vec::new(),
                    needs_password: r.get::<_, i64>(5)? != 0,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
}

fn kind_str(k: AnnotationKind) -> &'static str {
    match k {
        AnnotationKind::Highlight => "highlight",
        AnnotationKind::Underline => "underline",
        AnnotationKind::Strikethrough => "strikethrough",
        AnnotationKind::Note => "note",
        AnnotationKind::StickyNote => "sticky_note",
        AnnotationKind::Drawing => "drawing",
    }
}

fn kind_from_str(s: &str) -> AnnotationKind {
    match s {
        "underline" => AnnotationKind::Underline,
        "strikethrough" => AnnotationKind::Strikethrough,
        "note" => AnnotationKind::Note,
        "sticky_note" => AnnotationKind::StickyNote,
        "drawing" => AnnotationKind::Drawing,
        _ => AnnotationKind::Highlight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_info() -> DocumentInfo {
        DocumentInfo {
            id: "/tmp/sample.pdf".into(),
            title: Some("Sample".into()),
            author: Some("Ada".into()),
            page_count: 12,
            page_sizes: vec![],
            needs_password: false,
            source_path: Some("/tmp/sample.pdf".into()),
        }
    }

    #[test]
    fn reading_position_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        let id = db.upsert_document(&sample_info()).unwrap();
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
        let id = db.upsert_document(&sample_info()).unwrap();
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
            created_at: 1,
            updated_at: 1,
        };
        db.create_annotation(&ann).unwrap();
        assert_eq!(db.list_annotations(&id, Some(2)).unwrap().len(), 1);
        assert!(db.list_annotations(&id, Some(3)).unwrap().is_empty());
        db.delete_annotation("a1").unwrap();
        assert!(db.list_annotations(&id, None).unwrap().is_empty());
    }

    #[test]
    fn bookmarks_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        let id = db.upsert_document(&sample_info()).unwrap();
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
        let id = db.upsert_document(&sample_info()).unwrap();
        assert!(db.get_page_texts(&id).unwrap().is_empty());
        db.save_page_texts(
            &id,
            &[(0, "alpha".into()), (1, "beta".into()), (2, String::new())],
        )
        .unwrap();
        let got = db.get_page_texts(&id).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], (0, "alpha".to_string()));
        assert_eq!(got[2], (2, String::new()));
        // Re-saving replaces rather than appends.
        db.save_page_texts(&id, &[(0, "only".into())]).unwrap();
        assert_eq!(db.get_page_texts(&id).unwrap().len(), 1);
    }

    #[test]
    fn recent_documents_ordered_by_open() {
        let mut db = Storage::in_memory().unwrap();
        db.upsert_document(&sample_info()).unwrap();
        let mut other = sample_info();
        other.id = "/tmp/other.pdf".into();
        other.source_path = Some("/tmp/other.pdf".into());
        other.title = Some("Other".into());
        db.upsert_document(&other).unwrap();
        let recent = db.list_recent(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].title.as_deref(), Some("Other"));
    }
}
