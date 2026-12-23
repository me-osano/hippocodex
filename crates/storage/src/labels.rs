//! Collections and tags: label CRUD, renames, and membership.

use super::{Storage, db_err};
use hippo_core::*;
use rusqlite::params;

impl Storage {
    pub fn create_collection(&mut self, id: &str, name: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO collections (id, name) VALUES (?1, ?2)",
                params![id, name],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn list_collections(&self) -> CoreResult<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM collections ORDER BY name")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
    pub fn delete_collection(&mut self, id: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM collections WHERE id=?1", params![id])
            .map_err(db_err)?;
        Ok(())
    }
    pub fn add_document_to_collection(
        &mut self,
        document_id: &str,
        collection_id: &str,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO document_collections (document_id, collection_id) VALUES (?1, ?2)",
                params![document_id, collection_id],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn remove_document_from_collection(
        &mut self,
        document_id: &str,
        collection_id: &str,
    ) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM document_collections WHERE document_id=?1 AND collection_id=?2",
                params![document_id, collection_id],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn list_document_collections(&self, document_id: &str) -> CoreResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT c.id FROM collections c JOIN document_collections dc ON c.id = dc.collection_id WHERE dc.document_id=?1",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| r.get(0))
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    // Tags
    pub fn rename_collection(&mut self, id: &str, name: &str) -> CoreResult<()> {
        self.rename_label("collections", "collection", id, name)
    }
    pub fn rename_tag(&mut self, id: &str, name: &str) -> CoreResult<()> {
        self.rename_label("tags", "tag", id, name)?;
        // Keep synced note tags in step with the renamed library tag.
        let docs: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT document_id FROM document_tags WHERE tag_id=?1")
                .map_err(db_err)?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0));
            let mut out = Vec::new();
            for row in rows.map_err(db_err)? {
                out.push(row.map_err(db_err)?);
            }
            out
        };
        for doc_id in docs {
            self.sync_note_tags_from_document(&doc_id)?;
        }
        Ok(())
    }
    fn rename_label(&mut self, table: &str, label: &str, id: &str, name: &str) -> CoreResult<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Io(format!("{label} name must not be empty")));
        }
        match self.conn.execute(
            &format!("UPDATE {table} SET name=?1 WHERE id=?2"),
            params![trimmed, id],
        ) {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ffi::ErrorCode::ConstraintViolation =>
            {
                Err(CoreError::Io(format!(
                    "a {label} named '{trimmed}' already exists"
                )))
            }
            Err(e) => Err(db_err(e)),
        }
    }
    pub fn create_tag(&mut self, id: &str, name: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                params![id, name],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn list_tags(&self) -> CoreResult<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM tags ORDER BY name")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
    pub fn delete_tag(&mut self, id: &str) -> CoreResult<()> {
        let docs: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT document_id FROM document_tags WHERE tag_id=?1")
                .map_err(db_err)?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0));
            let mut out = Vec::new();
            for row in rows.map_err(db_err)? {
                out.push(row.map_err(db_err)?);
            }
            out
        };
        self.conn
            .execute("DELETE FROM tags WHERE id=?1", params![id])
            .map_err(db_err)?;
        for doc_id in docs {
            self.sync_note_tags_from_document(&doc_id)?;
        }
        Ok(())
    }
    pub fn add_tag_to_document(&mut self, document_id: &str, tag_id: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO document_tags (document_id, tag_id) VALUES (?1, ?2)",
                params![document_id, tag_id],
            )
            .map_err(db_err)?;
        self.sync_note_tags_from_document(document_id)
    }
    pub fn remove_tag_from_document(&mut self, document_id: &str, tag_id: &str) -> CoreResult<()> {
        self.conn
            .execute(
                "DELETE FROM document_tags WHERE document_id=?1 AND tag_id=?2",
                params![document_id, tag_id],
            )
            .map_err(db_err)?;
        self.sync_note_tags_from_document(document_id)
    }
    pub fn list_document_tags(&self, document_id: &str) -> CoreResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT t.id FROM tags t JOIN document_tags dt ON t.id = dt.tag_id WHERE dt.document_id=?1",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| r.get(0))
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
}
