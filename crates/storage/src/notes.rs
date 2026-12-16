//! Created Markdown notes: first-class library text records with
//! versioned saves (thin Phase 4 slice — see TODO.md §4.5 note).
//!
//! Notes are deliberately *not* document rows: a document's id is its
//! content hash, while a note's identity must survive edits. Each
//! body-changing save appends a `note_versions` row; `notes.revision`
//! is the optimistic token the next save must present.

use super::{Storage, db_err, now_secs};
use hippo_core::*;
use rusqlite::{OptionalExtension, params};

/// Native bound on a note body (bytes). Mirrors the bounded-text rule
/// for library records; the editor refuses anything larger.
pub const MAX_NOTE_BODY_BYTES: usize = 2 * 1024 * 1024;

fn check_id(id: &str) -> CoreResult<()> {
    if id.is_empty() || id.len() > 64 {
        return Err(CoreError::Io("invalid note id".to_string()));
    }
    Ok(())
}

fn check_body(body: &str) -> CoreResult<()> {
    if body.len() > MAX_NOTE_BODY_BYTES {
        return Err(CoreError::Io(format!(
            "note is too large (max {} bytes)",
            MAX_NOTE_BODY_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

/// Display title derived from the body: first non-empty line with
/// leading `#` markers stripped, capped at 120 chars.
pub fn derive_note_title(body: &str) -> String {
    for line in body.lines() {
        let cleaned = line.trim().trim_start_matches('#').trim();
        if !cleaned.is_empty() {
            return cleaned.chars().take(120).collect();
        }
    }
    "Untitled".to_string()
}

fn parse_tags(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

/// Normalize footer tags: trim, strip one leading `#`, drop empties,
/// dedupe case-insensitively (first casing wins). Bounds mirror the
/// old editor: ≤80 chars per tag, ≤20 tags.
pub fn normalize_note_tags(tags: &[String]) -> CoreResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for raw in tags {
        let cleaned = raw.trim().trim_start_matches('#').trim();
        if cleaned.is_empty() {
            continue;
        }
        if cleaned.chars().count() > 80 {
            return Err(CoreError::Io(
                "a tag is too long (max 80 characters)".into(),
            ));
        }
        if out.iter().any(|t| t.eq_ignore_ascii_case(cleaned)) {
            continue;
        }
        out.push(cleaned.to_string());
        if out.len() > 20 {
            return Err(CoreError::Io("a note can have at most 20 tags".into()));
        }
    }
    Ok(out)
}

fn row_to_note(r: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: r.get(0)?,
        title: r.get(1)?,
        body: r.get(2)?,
        revision: r.get::<_, i64>(3)? as u32,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
        document_id: r.get(6)?,
        tags: parse_tags(&r.get::<_, String>(7)?),
    })
}

const NOTE_COLUMNS: &str = "id, title, body, revision, created_at, updated_at, document_id, tags";

impl Storage {
    /// Create a note at revision 1. Errors when the id exists.
    pub fn create_note(&mut self, id: &str, body: &str) -> CoreResult<Note> {
        self.create_note_inner(id, body, None)
    }

    fn create_note_inner(
        &mut self,
        id: &str,
        body: &str,
        document_id: Option<&str>,
    ) -> CoreResult<Note> {
        check_id(id)?;
        check_body(body)?;
        let now = now_secs();
        let title = derive_note_title(body);
        let tx = self.conn.transaction().map_err(db_err)?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM notes WHERE id=?1)",
                params![id],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n != 0)
            .map_err(db_err)?;
        if exists {
            return Err(CoreError::Io(
                "a note with this id already exists".to_string(),
            ));
        }
        tx.execute(
            "INSERT INTO notes (id, title, body, revision, created_at, updated_at, document_id, tags)
             VALUES (?1, ?2, ?3, 1, ?4, ?4, ?5, '[]')",
            params![id, title, body, now, document_id],
        )
        .map_err(db_err)?;
        tx.execute(
            "INSERT INTO note_versions (note_id, revision, body, created_at) VALUES (?1, 1, ?2, ?3)",
            params![id, body, now],
        )
        .map_err(db_err)?;
        super::search_index::replace_note_row(&tx, id, &title, body)?;
        tx.commit().map_err(db_err)?;
        Ok(Note {
            id: id.to_string(),
            title,
            body: body.to_string(),
            revision: 1,
            created_at: now,
            updated_at: now,
            document_id: document_id.map(str::to_string),
            tags: Vec::new(),
        })
    }

    pub fn get_note(&self, id: &str) -> CoreResult<Option<Note>> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id=?1"))
            .map_err(db_err)?;
        stmt.query_row(params![id], row_to_note)
            .optional()
            .map_err(db_err)
    }

    /// Every note body in one query (attachment GC sweep: avoids an
    /// N+1 of list + per-note loads under the storage lock).
    pub fn all_note_bodies(&self) -> CoreResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT body FROM notes")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// The note registered from a library document, if any.
    pub fn get_note_by_document(&self, document_id: &str) -> CoreResult<Option<Note>> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {NOTE_COLUMNS} FROM notes WHERE document_id=?1"
            ))
            .map_err(db_err)?;
        stmt.query_row(params![document_id], row_to_note)
            .optional()
            .map_err(db_err)
    }

    /// Register a library Markdown document as a linked editable note:
    /// returns the existing linked note, or creates one seeded with
    /// `body` (the document's text). The note id is derived from the
    /// document hash so backfills converge on the same record; the
    /// library blob itself stays immutable — edits live in the note's
    /// version history.
    pub fn ensure_document_note(&mut self, document_id: &str, body: &str) -> CoreResult<Note> {
        if let Some(note) = self.get_note_by_document(document_id)? {
            return Ok(note);
        }
        check_body(body)?;
        // "doc-" + 56 hex chars = 60 ≤ 64 (note id bound). The partial
        // unique index on document_id is the real uniqueness guard; the
        // suffix loop only resolves astronomically unlikely id clashes.
        let prefix: String = document_id.chars().take(56).collect();
        let mut candidate = format!("doc-{prefix}");
        let mut attempt = 0u32;
        loop {
            match self.get_note(&candidate)? {
                None => {
                    return self.create_note_inner(&candidate, body, Some(document_id));
                }
                Some(existing) if existing.document_id.as_deref() == Some(document_id) => {
                    return Ok(existing);
                }
                Some(_) => {
                    attempt += 1;
                    candidate = format!("doc-{prefix}-{attempt}");
                    if candidate.len() > 64 {
                        return Err(CoreError::Io(
                            "could not derive a note id for the document".to_string(),
                        ));
                    }
                }
            }
        }
    }

    /// All notes, most recently updated first (no bodies).
    pub fn list_notes(&self) -> CoreResult<Vec<NoteSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, revision, updated_at, document_id, tags FROM notes WHERE deleted_at_unix IS NULL ORDER BY updated_at DESC, id",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NoteSummary {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    revision: r.get::<_, i64>(2)? as u32,
                    updated_at: r.get(3)?,
                    document_id: r.get(4)?,
                    tags: parse_tags(&r.get::<_, String>(5)?),
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// Save a new revision. `expected_revision` must match the stored
    /// revision (stale editors are rejected, never overwritten). An
    /// unchanged body is a no-op that returns the current note.
    /// `max_versions > 0` prunes older version rows to the newest N
    /// (the current text is always kept); 0 means unlimited.
    pub fn save_note(
        &mut self,
        id: &str,
        body: &str,
        expected_revision: u32,
        max_versions: u32,
    ) -> CoreResult<Note> {
        check_id(id)?;
        check_body(body)?;
        let now = now_secs();
        let tx = self.conn.transaction().map_err(db_err)?;
        let current = {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT {NOTE_COLUMNS} FROM notes WHERE id=?1 AND deleted_at_unix IS NULL"
                ))
                .map_err(db_err)?;
            stmt.query_row(params![id], row_to_note)
                .optional()
                .map_err(db_err)?
        };
        let Some(current) = current else {
            return Err(CoreError::Io("note not found".to_string()));
        };
        if current.revision != expected_revision {
            return Err(CoreError::Io(format!(
                "stale revision: note is at revision {} (reload before saving)",
                current.revision
            )));
        }
        if current.body == body {
            return Ok(current);
        }
        let revision = current.revision + 1;
        let title = derive_note_title(body);
        tx.execute(
            "UPDATE notes SET title=?1, body=?2, revision=?3, updated_at=?4 WHERE id=?5",
            params![title, body, revision as i64, now, id],
        )
        .map_err(db_err)?;
        tx.execute(
            "INSERT INTO note_versions (note_id, revision, body, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, revision as i64, body, now],
        )
        .map_err(db_err)?;
        if max_versions > 0 {
            let prune_through = revision.saturating_sub(max_versions);
            tx.execute(
                "DELETE FROM note_versions WHERE note_id=?1 AND revision<=?2",
                params![id, prune_through as i64],
            )
            .map_err(db_err)?;
        }
        super::search_index::replace_note_row(&tx, id, &title, body)?;
        tx.commit().map_err(db_err)?;
        Ok(Note {
            id: id.to_string(),
            title,
            body: body.to_string(),
            revision,
            created_at: current.created_at,
            updated_at: now,
            document_id: current.document_id.clone(),
            tags: current.tags.clone(),
        })
    }

    /// Version history (revision, body, created_at), oldest first.
    pub fn list_note_versions(&self, id: &str) -> CoreResult<Vec<(u32, String, i64)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT revision, body, created_at FROM note_versions WHERE note_id=?1 ORDER BY revision",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![id], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u32,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// Restore a note (with its full version history) from a bundle.
    /// Replaces any existing note with the same id. Validates that the
    /// versions are strictly increasing and end at the note's current
    /// revision/body; each body respects the native size bound.
    pub fn restore_note(&mut self, note: &Note, versions: &[(u32, String, i64)]) -> CoreResult<()> {
        check_id(&note.id)?;
        check_body(&note.body)?;
        if versions.is_empty()
            || versions
                .last()
                .is_some_and(|(rev, body, _)| *rev != note.revision || *body != note.body)
        {
            return Err(CoreError::Io(
                "note version history does not end at the current revision".to_string(),
            ));
        }
        if versions.len() > 10_000 {
            return Err(CoreError::Io(
                "note version history is too large".to_string(),
            ));
        }
        let mut previous: Option<u32> = None;
        for (rev, body, _) in versions {
            check_body(body)?;
            if previous.is_some_and(|p| *rev <= p) {
                return Err(CoreError::Io(
                    "note version history is not strictly increasing".to_string(),
                ));
            }
            previous = Some(*rev);
        }
        let title = if note.title.trim().is_empty() {
            derive_note_title(&note.body)
        } else {
            note.title.clone()
        };
        let tags = normalize_note_tags(&note.tags)?;
        let tags_json = serde_json::to_string(&tags)
            .map_err(|e| CoreError::Io(format!("could not encode note tags: {e}")))?;
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute("DELETE FROM notes WHERE id=?1", params![note.id])
            .map_err(db_err)?;
        super::search_index::delete_note_rows(&tx, &note.id)?;
        tx.execute(
            "INSERT INTO notes (id, title, body, revision, created_at, updated_at, document_id, tags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                note.id,
                title,
                note.body,
                note.revision as i64,
                note.created_at,
                note.updated_at,
                note.document_id,
                tags_json,
            ],
        )
        .map_err(db_err)?;
        for (rev, body, created_at) in versions {
            tx.execute(
                "INSERT INTO note_versions (note_id, revision, body, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![note.id, *rev as i64, body, *created_at],
            )
            .map_err(db_err)?;
        }
        super::search_index::replace_note_row(&tx, &note.id, &title, &note.body)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Replace a note's footer tags (normalized; see
    /// [`normalize_note_tags`]). Does not bump `updated_at` — tags are
    /// metadata, not a body revision.
    pub fn set_note_tags(&mut self, id: &str, tags: &[String]) -> CoreResult<Vec<String>> {
        check_id(id)?;
        let normalized = normalize_note_tags(tags)?;
        let json = serde_json::to_string(&normalized)
            .map_err(|e| CoreError::Io(format!("could not encode note tags: {e}")))?;
        let changed = self
            .conn
            .execute("UPDATE notes SET tags=?1 WHERE id=?2", params![json, id])
            .map_err(db_err)?;
        if changed == 0 {
            return Err(CoreError::Io("note not found".to_string()));
        }
        Ok(normalized)
    }

    /// Move a note to Trash: stamps `deleted_at_unix` and removes its
    /// FTS rows (search must not surface trashed notes). Body,
    /// versions and attachments are kept for restore.
    pub fn trash_note(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        let changed = tx
            .execute(
                "UPDATE notes SET deleted_at_unix=?1 WHERE id=?2 AND deleted_at_unix IS NULL",
                params![now_secs(), id],
            )
            .map_err(db_err)?;
        if changed == 0 {
            return Err(CoreError::Io("note not found".to_string()));
        }
        super::search_index::delete_note_rows(&tx, id)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Restore a trashed note and re-add its FTS rows.
    pub fn restore_trashed_note(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        let changed = tx
            .execute(
                "UPDATE notes SET deleted_at_unix=NULL WHERE id=?1 AND deleted_at_unix IS NOT NULL",
                params![id],
            )
            .map_err(db_err)?;
        if changed == 0 {
            return Err(CoreError::Io("note not found in trash".to_string()));
        }
        let note = tx
            .query_row(
                "SELECT title, body FROM notes WHERE id=?1",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        if let Some((title, body)) = note {
            super::search_index::replace_note_row(&tx, id, &title, &body)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Trashed notes, most recently trashed first (Trash view rows).
    pub fn list_trashed_notes(&self) -> CoreResult<Vec<NoteSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, revision, updated_at, document_id, tags FROM notes WHERE deleted_at_unix IS NOT NULL ORDER BY deleted_at_unix DESC, id",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NoteSummary {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    revision: r.get::<_, i64>(2)? as u32,
                    updated_at: r.get(3)?,
                    document_id: r.get(4)?,
                    tags: parse_tags(&r.get::<_, String>(5)?),
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// Permanently delete a note, its version history and FTS rows.
    pub fn delete_note(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute("DELETE FROM notes WHERE id=?1", params![id])
            .map_err(db_err)?;
        super::search_index::delete_note_rows(&tx, id)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_crud_revision_and_stale_guard() {
        let mut db = Storage::in_memory().unwrap();
        let created = db.create_note("n1", "# Groceries\n\n- milk\n").unwrap();
        assert_eq!(created.revision, 1);
        assert_eq!(created.title, "Groceries");
        assert!(db.create_note("n1", "dup").is_err());

        let got = db.get_note("n1").unwrap().unwrap();
        assert_eq!(got.body, "# Groceries\n\n- milk\n");
        assert_eq!(got.revision, 1);

        // Unchanged body: no-op, no new revision.
        let same = db.save_note("n1", "# Groceries\n\n- milk\n", 1, 0).unwrap();
        assert_eq!(same.revision, 1);

        let saved = db
            .save_note("n1", "# Groceries\n\n- milk\n- eggs\n", 1, 0)
            .unwrap();
        assert_eq!(saved.revision, 2);

        // Stale writer rejected; its text is not stored.
        assert!(db.save_note("n1", "stale overwrite", 1, 0).is_err());
        assert_eq!(
            db.get_note("n1").unwrap().unwrap().body,
            "# Groceries\n\n- milk\n- eggs\n"
        );

        let list = db.list_notes().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Groceries");
        assert_eq!(list[0].revision, 2);

        db.delete_note("n1").unwrap();
        assert!(db.get_note("n1").unwrap().is_none());
        let versions: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM note_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(versions, 0);
    }

    #[test]
    fn note_max_versions_prunes_old_revisions() {
        let mut db = Storage::in_memory().unwrap();
        db.create_note("n1", "v1").unwrap();
        db.save_note("n1", "v2", 1, 2).unwrap();
        let saved = db.save_note("n1", "v3", 2, 2).unwrap();
        assert_eq!(saved.revision, 3);
        let count: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM note_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2); // newest two kept: v2, v3
        assert_eq!(db.get_note("n1").unwrap().unwrap().body, "v3");
    }

    #[test]
    fn document_note_registration_is_idempotent_and_linked() {
        let mut db = Storage::in_memory().unwrap();
        let doc_id = "a".repeat(64);
        let note = db.ensure_document_note(&doc_id, "# Title\n\nbody").unwrap();
        assert_eq!(note.document_id.as_deref(), Some(doc_id.as_str()));
        assert_eq!(note.title, "Title");
        assert!(note.id.len() <= 64);

        // Second registration returns the existing note unchanged.
        let again = db
            .ensure_document_note(&doc_id, "# Changed\n\nignored")
            .unwrap();
        assert_eq!(again.id, note.id);
        assert_eq!(again.body, "# Title\n\nbody");
        assert!(db.get_note_by_document(&doc_id).unwrap().is_some());

        let summaries = db.list_notes().unwrap();
        assert_eq!(summaries[0].document_id.as_deref(), Some(doc_id.as_str()));

        // Editing the linked note keeps the link; created notes have none.
        let saved = db.save_note(&note.id, "# Title\n\nedited", 1, 0).unwrap();
        assert_eq!(saved.document_id.as_deref(), Some(doc_id.as_str()));
        let plain = db.create_note("plain1", "x").unwrap();
        assert_eq!(plain.document_id, None);
    }

    #[test]
    fn note_tags_normalize_and_persist() {
        let mut db = Storage::in_memory().unwrap();
        db.create_note("n1", "# T\n\nbody").unwrap();
        let tags = db
            .set_note_tags(
                "n1",
                &[
                    " Research ".into(),
                    "#research".into(),
                    "ideas".into(),
                    "".into(),
                ],
            )
            .unwrap();
        assert_eq!(tags, vec!["Research".to_string(), "ideas".to_string()]);
        let note = db.get_note("n1").unwrap().unwrap();
        assert_eq!(note.tags, tags);
        assert_eq!(note.revision, 1, "tag changes do not bump revision");
        let summaries = db.list_notes().unwrap();
        assert_eq!(summaries[0].tags, tags);
        assert!(db.set_note_tags("n1", &["x".repeat(81)]).is_err());
        assert!(db.set_note_tags("missing", &["a".into()]).is_err());
    }

    #[test]
    fn note_bounds_and_title_derivation() {
        assert_eq!(derive_note_title(""), "Untitled");
        assert_eq!(
            derive_note_title("\n\n  ##  Hello world \ntext"),
            "Hello world"
        );
        assert_eq!(derive_note_title("plain first line"), "plain first line");
        let mut db = Storage::in_memory().unwrap();
        let too_big = "x".repeat(MAX_NOTE_BODY_BYTES + 1);
        assert!(db.create_note("big", &too_big).is_err());
        assert!(db.create_note("", "body").is_err());
        assert!(db.save_note("missing", "body", 1, 0).is_err());
    }
}

#[cfg(test)]
mod trash_tests {
    use super::*;

    #[test]
    fn trash_and_restore_round_trip() {
        let mut db = Storage::in_memory().unwrap();
        db.create_note("n1", "# Keep me\n\nbody\n").unwrap();
        db.create_note("n2", "# Trash me\n\nbody\n").unwrap();

        db.trash_note("n2").unwrap();
        let live: Vec<String> = db.list_notes().unwrap().into_iter().map(|n| n.id).collect();
        assert_eq!(
            live,
            vec!["n1".to_string()],
            "trashed note leaves the live list"
        );
        let trashed = db.list_trashed_notes().unwrap();
        assert_eq!(trashed.len(), 1);
        assert_eq!(trashed[0].id, "n2");
        assert_eq!(trashed[0].title, "Trash me");

        // Saving a trashed note is rejected (no live editor path), and
        // trashing/restoring unknown ids error instead of no-oping.
        assert!(db.save_note("n2", "# Trash me\n\nedited\n", 1, 0).is_err());
        assert!(db.trash_note("n2").is_err());
        assert!(db.restore_trashed_note("n1").is_err());

        db.restore_trashed_note("n2").unwrap();
        assert!(db.list_trashed_notes().unwrap().is_empty());
        let live: Vec<String> = db.list_notes().unwrap().into_iter().map(|n| n.id).collect();
        assert!(live.contains(&"n2".to_string()));
        // Body survives the round trip untouched.
        assert_eq!(
            db.get_note("n2").unwrap().unwrap().body,
            "# Trash me\n\nbody\n"
        );
    }
}
