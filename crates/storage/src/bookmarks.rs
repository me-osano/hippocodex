//! Bookmark CRUD.

use super::{Storage, db_err, now_secs};
use hippo_core::*;
use rusqlite::params;

impl Storage {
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
}
