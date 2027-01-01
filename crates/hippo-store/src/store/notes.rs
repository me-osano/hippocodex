//! Notes CRUD with revision-checked updates and note search.

use super::MAX_SEARCH_RESULTS;
use super::search::{matching_text_range, snippet_for_match, to_fts_query};
use super::*;

impl Store {
    // ---- notes (canonical body_json; NOTESEDITOR.md §9) ----

    pub fn create_note(
        &mut self,
        doc: Option<DocumentId>,
        title: Option<&str>,
        body_json: &str,
        fts_text: &str,
    ) -> Result<NoteRecord, StoreError> {
        validate_note_body(body_json)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO notes (doc_id, title, body_json, schema_version, revision) \
             VALUES (?1, ?2, ?3, 1, 1)",
            params![doc.map(|d| d as i64), title, body_json],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO note_versions (note_id, revision, body_json) VALUES (?1, 1, ?2)",
            params![id, body_json],
        )?;
        tx.execute(
            "INSERT INTO notes_fts (note_id, title, body) VALUES (?1, ?2, ?3)",
            params![id, title.unwrap_or(""), fts_text],
        )?;
        tx.commit()?;
        self.get_note(id)?.ok_or(StoreError::NoteNotFound(id))
    }

    /// Revision-checked update: fails with RevisionConflict when
    /// `expected_revision` is stale; appends a version row and refreshes
    /// the FTS projection in the same transaction.
    pub fn update_note(
        &mut self,
        id: i64,
        body_json: &str,
        fts_text: &str,
        expected_revision: i64,
    ) -> Result<NoteRecord, StoreError> {
        self.update_note_inner(id, None, body_json, fts_text, expected_revision)
    }

    /// Revision-checked update that also replaces the note title.
    pub fn update_note_with_title(
        &mut self,
        id: i64,
        title: &str,
        body_json: &str,
        fts_text: &str,
        expected_revision: i64,
    ) -> Result<NoteRecord, StoreError> {
        self.update_note_inner(id, Some(title), body_json, fts_text, expected_revision)
    }

    fn update_note_inner(
        &mut self,
        id: i64,
        title: Option<&str>,
        body_json: &str,
        fts_text: &str,
        expected_revision: i64,
    ) -> Result<NoteRecord, StoreError> {
        validate_note_body(body_json)?;
        let tx = self.conn.transaction()?;
        let current_title: Option<Option<String>> = tx
            .query_row("SELECT title FROM notes WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(current_title) = current_title else {
            return Err(StoreError::NoteNotFound(id));
        };
        let title = title
            .map(str::to_owned)
            .or(current_title)
            .unwrap_or_default();
        let new_rev = expected_revision + 1;
        let n = tx.execute(
            "UPDATE notes SET title = ?1, body_json = ?2, revision = ?3, updated_at = datetime('now') \
             WHERE id = ?4 AND revision = ?5",
            params![title, body_json, new_rev, id, expected_revision],
        )?;
        if n == 0 {
            let current: i64 = tx.query_row(
                "SELECT revision FROM notes WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            return Err(StoreError::RevisionConflict {
                note_id: id,
                expected: expected_revision,
                current,
            });
        }
        tx.execute(
            "INSERT INTO note_versions (note_id, revision, body_json) VALUES (?1, ?2, ?3)",
            params![id, new_rev, body_json],
        )?;
        tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", params![id])?;
        tx.execute(
            "INSERT INTO notes_fts (note_id, title, body) VALUES (?1, ?2, ?3)",
            params![id, title, fts_text],
        )?;
        tx.commit()?;
        self.get_note(id)?.ok_or(StoreError::NoteNotFound(id))
    }

    pub fn get_note(&self, id: i64) -> Result<Option<NoteRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, doc_id, title, body_json, schema_version, revision FROM notes WHERE id = ?1",
                params![id],
                row_to_note,
            )
            .optional()?)
    }

    /// Notes for one document, or standalone notes when `doc` is None.
    pub fn list_notes(&self, doc: Option<DocumentId>) -> Result<Vec<NoteRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, doc_id, title, body_json, schema_version, revision FROM notes \
             WHERE doc_id IS ?1 ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![doc.map(|d| d as i64)], row_to_note)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_all_notes(&self) -> Result<Vec<NoteRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, doc_id, title, body_json, schema_version, revision FROM notes \
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], row_to_note)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_note_summaries(&self) -> Result<Vec<NoteSummary>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.doc_id, n.title, COALESCE(substr(f.body, 1, 160), ''), n.revision \
             FROM notes n LEFT JOIN notes_fts f ON f.note_id = n.id \
             ORDER BY n.updated_at DESC, n.id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(NoteSummary {
                id: row.get(0)?,
                doc_id: row.get::<_, Option<i64>>(1)?.map(|id| id as DocumentId),
                title: row.get(2)?,
                excerpt: row.get(3)?,
                revision: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn note_versions(&self, id: i64) -> Result<Vec<NoteVersion>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT revision, body_json, saved_at FROM note_versions \
             WHERE note_id = ?1 ORDER BY revision ASC",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(NoteVersion {
                revision: r.get(0)?,
                body_json: r.get(1)?,
                saved_at: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn search_notes(&self, query: &str, limit: usize) -> Result<Vec<NoteHit>, StoreError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.min(MAX_SEARCH_RESULTS) as i64;
        let fts_query = to_fts_query(query);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT note_id, title, body, bm25(notes_fts) \
                 FROM notes_fts WHERE notes_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![fts_query, limit], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (note_id, title, body, bm25) =
                row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            let (snippet, snippet_range) =
                snippet_for_match(&body, matching_text_range(&body, query));
            out.push(NoteHit {
                note_id,
                title,
                snippet,
                snippet_range,
                score: (-bm25) as f32,
            });
        }
        Ok(out)
    }
}

pub(crate) fn validate_note_body(body_json: &str) -> Result<(), StoreError> {
    if body_json.len() > MAX_BODY_JSON_BYTES {
        return Err(StoreError::BodyTooLarge {
            bytes: body_json.len(),
            cap: MAX_BODY_JSON_BYTES,
        });
    }
    match serde_json::from_str::<serde_json::Value>(body_json) {
        Ok(serde_json::Value::Object(_)) => Ok(()),
        Ok(_) => Err(StoreError::InvalidBody(
            "body_json must be a JSON object".into(),
        )),
        Err(e) => Err(StoreError::InvalidBody(e.to_string())),
    }
}

pub(crate) fn row_to_note(row: &rusqlite::Row<'_>) -> rusqlite::Result<NoteRecord> {
    Ok(NoteRecord {
        id: row.get(0)?,
        doc_id: row.get::<_, Option<i64>>(1)?.map(|d| d as DocumentId),
        title: row.get(2)?,
        body_json: row.get(3)?,
        schema_version: row.get(4)?,
        revision: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_note_with_title_updates_record_summary_and_search_atomically() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("hippo-note-title-{}-{stamp}", std::process::id()));
        let mut store = Store::open(&root).unwrap();
        let created = store
            .create_note(None, Some("Old title"), "{}", "Old title")
            .unwrap();

        let updated = store
            .update_note_with_title(
                created.id,
                "First line title",
                "{}",
                "First line title body",
                created.revision,
            )
            .unwrap();
        assert_eq!(updated.title.as_deref(), Some("First line title"));
        assert_eq!(
            store.list_note_summaries().unwrap()[0].title.as_deref(),
            Some("First line title")
        );
        assert!(
            store
                .search_notes("First line title", 10)
                .unwrap()
                .iter()
                .any(|hit| hit.note_id == created.id)
        );

        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}
