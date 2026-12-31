//! Text marks and bookmarks.
use super::*;

impl Store {
    // ---- marks & bookmarks ----

    pub fn add_mark(
        &mut self,
        loc: &hippo_core::TextLocator,
        kind: hippo_core::MarkKind,
        color: &str,
        opacity: f32,
        note: Option<&str>,
    ) -> Result<MarkRecord, StoreError> {
        self.conn.execute(
            "INSERT INTO marks (doc_id, page, quote, occurrence, kind, color, opacity, note_text) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                loc.document as i64,
                loc.page as i64,
                loc.quote,
                loc.occurrence as i64,
                mark_kind_str(kind),
                color,
                opacity,
                note
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.list_marks(loc.document)?
            .into_iter()
            .find(|m| m.id == id)
            .ok_or(StoreError::InvalidBody("mark vanished after insert".into()))
    }

    pub fn list_marks(&self, doc: DocumentId) -> Result<Vec<MarkRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, doc_id, page, quote, occurrence, kind, color, opacity, note_text \
             FROM marks WHERE doc_id = ?1 ORDER BY page, occurrence, id",
        )?;
        let rows = stmt.query_map(params![doc as i64], |r| {
            Ok(MarkRecord {
                id: r.get(0)?,
                doc_id: r.get::<_, i64>(1)? as DocumentId,
                page: r.get::<_, i64>(2)? as u32,
                quote: r.get(3)?,
                occurrence: r.get::<_, i64>(4)? as u32,
                kind: r.get(5)?,
                color: r.get(6)?,
                opacity: r.get(7)?,
                note: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_mark(&mut self, id: i64) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM marks WHERE id = ?1", params![id])?
            > 0)
    }

    pub fn add_bookmark(
        &mut self,
        doc: DocumentId,
        page: u32,
        label: Option<&str>,
    ) -> Result<BookmarkRecord, StoreError> {
        self.conn.execute(
            "INSERT INTO bookmarks (doc_id, page, label) VALUES (?1, ?2, ?3)",
            params![doc as i64, page as i64, label],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(BookmarkRecord {
            id,
            doc_id: doc,
            page,
            label: label.map(str::to_string),
        })
    }

    pub fn list_bookmarks(&self, doc: DocumentId) -> Result<Vec<BookmarkRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, doc_id, page, label FROM bookmarks WHERE doc_id = ?1 ORDER BY page, id",
        )?;
        let rows = stmt.query_map(params![doc as i64], |r| {
            Ok(BookmarkRecord {
                id: r.get(0)?,
                doc_id: r.get::<_, i64>(1)? as DocumentId,
                page: r.get::<_, i64>(2)? as u32,
                label: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_bookmark(&mut self, id: i64) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .execute("DELETE FROM bookmarks WHERE id = ?1", params![id])?
            > 0)
    }
}

pub(crate) fn mark_kind_str(kind: hippo_core::MarkKind) -> &'static str {
    match kind {
        hippo_core::MarkKind::Highlight => "highlight",
        hippo_core::MarkKind::Underline => "underline",
        hippo_core::MarkKind::Strikethrough => "strikethrough",
        hippo_core::MarkKind::Squiggle => "squiggle",
    }
}
