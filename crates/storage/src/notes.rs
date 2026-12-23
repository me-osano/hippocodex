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
use sha2::{Digest, Sha256};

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

/// Plain-text snippet for note-list rows: body lines after the title
/// line (the line the title derives from), with light Markdown
/// decoration stripped and whitespace collapsed, capped at 140 chars.
pub(crate) fn derive_note_preview(body: &str) -> String {
    let mut skipped_title = false;
    let mut text = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !skipped_title {
            skipped_title = true;
            continue;
        }
        // Plain text only: list/checklist markers, quote/heading
        // prefixes, and table pipes never reach the list preview.
        let mut rest = trimmed;
        if let Some(after) = rest
            .strip_prefix("- [ ] ")
            .or_else(|| rest.strip_prefix("- [x] "))
        {
            rest = after;
        } else if let Some(after) = rest
            .strip_prefix("* [ ] ")
            .or_else(|| rest.strip_prefix("* [x] "))
        {
            rest = after;
        }
        let cleaned = rest
            .trim_start_matches(['#', '>', '-', '*', '+', ' '])
            .trim()
            .trim_matches(['*', '_', '`', '~'])
            .trim()
            .replace('|', " ");
        if cleaned.chars().all(|c| c == '-' || c.is_whitespace()) {
            continue;
        }
        if cleaned.is_empty() {
            continue;
        }
        // Links/images: keep the visible text, drop the target.
        let mut out = String::with_capacity(cleaned.len());
        let mut chars = cleaned.chars().peekable();
        while let Some(c) = chars.next() {
            if c == ']' && chars.peek() == Some(&'(') {
                chars.next();
                for c2 in chars.by_ref() {
                    if c2 == ')' {
                        break;
                    }
                }
                continue;
            }
            if c != '[' && c != '!' && c != '*' && c != '`' {
                out.push(c);
            }
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&out);
        if text.chars().count() >= 140 {
            break;
        }
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(140)
        .collect()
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

/// Lifecycle cascades from the note side apply only to Markdown twins
/// (mirrors `document_is_markdown` in documents.rs): a note attached
/// to a PDF is a companion and must not trash/delete the document.
/// Query failures default to no cascade (the safe direction).
/// The library entry a note belongs to: its linked document, or
/// (standalone notes) the `note:<uuid>` entry row itself.
fn entry_document_id(
    tx: &rusqlite::Transaction<'_>,
    note_id: &str,
    document_id: &Option<String>,
) -> CoreResult<Option<String>> {
    if let Some(d) = document_id {
        return Ok(Some(d.clone()));
    }
    let eid = format!("note:{note_id}");
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1)",
            params![eid],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n != 0)
        .map_err(db_err)?;
    Ok(if exists { Some(eid) } else { None })
}

fn linked_doc_is_markdown(tx: &rusqlite::Transaction<'_>, doc_id: &str) -> bool {
    let row = tx
        .query_row(
            "SELECT kind, original_name FROM documents WHERE id=?1",
            params![doc_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional();
    match row {
        Ok(Some((kind, _))) if kind == "markdown" => true,
        Ok(Some((kind, name))) if kind.is_empty() => {
            let lower = name.to_lowercase();
            lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mkd")
        }
        _ => false,
    }
}

/// Mirror a note's tags onto its library document (standalone
/// `note:<uuid>` entries and Markdown twins share one tag set, so
/// Library and Notes views never disagree). PDF/other companions
/// keep their note tags separate from the document's tags.
fn sync_document_tags_for_note(
    tx: &rusqlite::Transaction<'_>,
    note_id: &str,
    tags: &[String],
) -> CoreResult<()> {
    let document_id: Option<String> = tx
        .query_row(
            "SELECT document_id FROM notes WHERE id=?1",
            params![note_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?
        .flatten();
    let Some(doc_id) = entry_document_id(tx, note_id, &document_id)? else {
        return Ok(());
    };
    if !linked_doc_is_markdown(tx, &doc_id) {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM document_tags WHERE document_id=?1",
        params![doc_id],
    )
    .map_err(db_err)?;
    for tag in tags {
        let existing: Option<String> = tx
            .query_row("SELECT id FROM tags WHERE name=?1", params![tag], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db_err)?;
        let tag_id = existing.unwrap_or_else(|| {
            let digest = Sha256::digest(tag.as_bytes());
            format!(
                "tag-{}",
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()[..16]
                    .to_string()
            )
        });
        tx.execute(
            "INSERT OR IGNORE INTO tags (id, name) VALUES (?1, ?2)",
            params![tag_id, tag],
        )
        .map_err(db_err)?;
        tx.execute(
            "INSERT OR IGNORE INTO document_tags (document_id, tag_id) VALUES (?1, ?2)",
            params![doc_id, tag_id],
        )
        .map_err(db_err)?;
    }
    Ok(())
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
        // Standalone notes are library entries too: register the
        // document row (surrogate `note:<uuid>` id) in the same tx.
        // Its blob file is written by the desktop layer on create/save.
        if document_id.is_none() {
            let hash: String = Sha256::digest(body.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            tx.execute(
                "INSERT INTO documents (id, content_hash, title, author, original_name, page_count, file_size, needs_password, kind, deleted_at_unix, created_at, last_opened_at)
                 VALUES (?1, ?2, NULL, NULL, ?3, 1, ?4, 0, 'markdown', NULL, ?5, ?5)",
                params![
                    format!("note:{id}"),
                    hash,
                    format!("{}.md", title.replace('/', "-")),
                    body.len() as i64,
                    now,
                ],
            )
            .map_err(db_err)?;
        }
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
        // Standalone-note entries (`note:<uuid>`) link by convention:
        // adopt that note instead of minting a duplicate twin.
        if let Some(nid) = document_id.strip_prefix("note:") {
            if let Some(existing) = self.get_note(nid)? {
                match existing.document_id.as_deref() {
                    Some(d) if d == document_id => return Ok(existing),
                    None => {
                        let tx = self.conn.transaction().map_err(db_err)?;
                        tx.execute(
                            "UPDATE notes SET document_id=?1 WHERE id=?2",
                            params![document_id, nid],
                        )
                        .map_err(db_err)?;
                        tx.commit().map_err(db_err)?;
                        return self.get_note(nid)?.ok_or_else(|| {
                            CoreError::Io("note vanished during adoption".to_string())
                        });
                    }
                    _ => {}
                }
            }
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
                "SELECT id, title, revision, updated_at, document_id, tags, substr(body, 1, 8192) FROM notes WHERE deleted_at_unix IS NULL ORDER BY updated_at DESC, id",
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
                    preview: derive_note_preview(&r.get::<_, String>(6)?),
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
        // Keep the linked Markdown document's hash/size in sync with
        // the saved body (the desktop layer rewrites its blob to match).
        let entry_doc_id = entry_document_id(&tx, id, &current.document_id)?;
        if let Some(doc_id) = &entry_doc_id {
            if linked_doc_is_markdown(&tx, doc_id) {
                let hash: String = Sha256::digest(body.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                tx.execute(
                    "UPDATE documents SET content_hash=?1, file_size=?2 WHERE id=?3",
                    params![hash, body.len() as i64, doc_id],
                )
                .map_err(db_err)?;
            }
        }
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
        let tx = self.conn.transaction().map_err(db_err)?;
        let changed = tx
            .execute("UPDATE notes SET tags=?1 WHERE id=?2", params![json, id])
            .map_err(db_err)?;
        if changed == 0 {
            return Err(CoreError::Io("note not found".to_string()));
        }
        sync_document_tags_for_note(&tx, id, &normalized)?;
        tx.commit().map_err(db_err)?;
        Ok(normalized)
    }

    /// Mirror a Markdown document's library tags back onto its linked
    /// note (the reverse of `sync_document_tags_for_note`), so edits
    /// made in either view converge on one tag set.
    pub(crate) fn sync_note_tags_from_document(&mut self, document_id: &str) -> CoreResult<()> {
        let is_markdown: bool = {
            let row = self.conn.query_row(
                "SELECT kind, original_name FROM documents WHERE id=?1",
                params![document_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            );
            match row {
                Ok((kind, _)) if kind == "markdown" => true,
                Ok((kind, name)) if kind.is_empty() => {
                    let lower = name.to_lowercase();
                    lower.ends_with(".md")
                        || lower.ends_with(".markdown")
                        || lower.ends_with(".mkd")
                }
                _ => false,
            }
        };
        if !is_markdown {
            return Ok(());
        }
        let note_id: Option<String> = if let Some(nid) = document_id.strip_prefix("note:") {
            Some(nid.to_string())
        } else {
            self.conn
                .query_row(
                    "SELECT id FROM notes WHERE document_id=?1",
                    params![document_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err)?
        };
        let Some(note_id) = note_id else {
            return Ok(());
        };
        let mut stmt = self
            .conn
            .prepare(
                "SELECT t.name FROM tags t JOIN document_tags dt ON t.id = dt.tag_id WHERE dt.document_id=?1 ORDER BY t.name",
            )
            .map_err(db_err)?;
        let rows = stmt.query_map(params![document_id], |r| r.get::<_, String>(0));
        let mut names = Vec::new();
        for row in rows.map_err(db_err)? {
            names.push(row.map_err(db_err)?);
        }
        drop(stmt);
        let json = serde_json::to_string(&names)
            .map_err(|e| CoreError::Io(format!("could not encode note tags: {e}")))?;
        self.conn
            .execute(
                "UPDATE notes SET tags=?1 WHERE id=?2",
                params![json, note_id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Move a note to Trash: stamps `deleted_at_unix` and removes its
    /// FTS rows (search must not surface trashed notes). Body,
    /// versions and attachments are kept for restore.
    pub fn trash_note(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        let document_id: Option<String> = tx
            .query_row(
                "SELECT document_id FROM notes WHERE id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .flatten();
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
        // Same lifecycle in every view: a linked library document
        // (e.g. the Markdown original) trashes with its note.
        if let Some(doc_id) = entry_document_id(&tx, id, &document_id)
            .ok()
            .flatten()
            .filter(|d| linked_doc_is_markdown(&tx, d))
        {
            tx.execute(
                "UPDATE documents SET deleted_at_unix=?1 WHERE id=?2 AND deleted_at_unix IS NULL",
                params![now_secs(), doc_id],
            )
            .map_err(db_err)?;
        }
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
        // Restore the linked library document with its note.
        let document_id: Option<String> = tx
            .query_row(
                "SELECT document_id FROM notes WHERE id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .flatten();
        if let Some(doc_id) = entry_document_id(&tx, id, &document_id)
            .ok()
            .flatten()
            .filter(|d| linked_doc_is_markdown(&tx, d))
        {
            tx.execute(
                "UPDATE documents SET deleted_at_unix=NULL WHERE id=?1",
                params![doc_id],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Remove duplicate twins created before convention adoption:
    /// pairs where a convention note (`id = X`, no document link) and
    /// an explicit twin (`document_id = 'note:X'`) coexist for the
    /// same entry. Keeps the newer (updated_at, revision) of the pair,
    /// adopting it as the entry's note; raw-deletes the loser (no
    /// document cascade). Returns how many notes were removed.
    pub fn dedupe_convention_twins(&mut self) -> CoreResult<u64> {
        let pairs: Vec<(String, String, i64, i64, i64, i64)> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT c.id, e.id, c.revision, e.revision, c.updated_at, e.updated_at
                     FROM notes c
                     JOIN notes e ON e.document_id = 'note:' || c.id
                     WHERE c.document_id IS NULL",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })
                .map_err(db_err)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
            out
        };
        if pairs.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction().map_err(db_err)?;
        let mut removed = 0u64;
        for (conv_id, expl_id, conv_rev, expl_rev, conv_upd, expl_upd) in &pairs {
            let keep_conv = (conv_upd, conv_rev) > (expl_upd, expl_rev);
            let (keep, drop) = if keep_conv {
                (conv_id, expl_id)
            } else {
                (expl_id, conv_id)
            };
            let entry_id = format!("note:{conv_id}");
            // Delete the loser first: document_id is unique, so the
            // winner cannot be adopted while the loser still holds it.
            super::search_index::delete_note_rows(&tx, drop)?;
            tx.execute("DELETE FROM notes WHERE id=?1", params![drop])
                .map_err(db_err)?;
            tx.execute(
                "UPDATE notes SET document_id=?1 WHERE id=?2",
                params![entry_id, keep],
            )
            .map_err(db_err)?;
            removed += 1;
        }
        tx.commit().map_err(db_err)?;
        Ok(removed)
    }

    /// Permanently purge trashed notes older than the retention window
    /// (same policy as documents). Returns the purged note ids so the
    /// caller can reclaim attachment files.
    pub fn purge_expired_trashed_notes(&mut self, retention_secs: i64) -> CoreResult<Vec<String>> {
        let cutoff = now_secs() - retention_secs.max(0);
        let tx = self.conn.transaction().map_err(db_err)?;
        let mut stmt = tx
            .prepare(
                "SELECT id FROM notes WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![cutoff], |r| r.get::<_, String>(0))
            .map_err(db_err)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(db_err)?);
        }
        drop(stmt);
        for nid in &ids {
            super::search_index::delete_note_rows(&tx, nid)?;
            tx.execute("DELETE FROM notes WHERE id=?1", params![nid])
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(ids)
    }

    /// Trashed notes, most recently trashed first (Trash view rows).
    pub fn list_trashed_notes(&self) -> CoreResult<Vec<NoteSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, revision, updated_at, document_id, tags, substr(body, 1, 8192) FROM notes WHERE deleted_at_unix IS NOT NULL ORDER BY deleted_at_unix DESC, id",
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
                    preview: derive_note_preview(&r.get::<_, String>(6)?),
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
    /// A linked library document is deleted with it (same lifecycle in
    /// every view); the caller reclaims the document's blob file.
    pub fn delete_note(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        let document_id: Option<String> = tx
            .query_row(
                "SELECT document_id FROM notes WHERE id=?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .flatten();
        tx.execute("DELETE FROM notes WHERE id=?1", params![id])
            .map_err(db_err)?;
        super::search_index::delete_note_rows(&tx, id)?;
        if let Some(doc_id) = entry_document_id(&tx, id, &document_id)
            .ok()
            .flatten()
            .filter(|d| linked_doc_is_markdown(&tx, d))
        {
            tx.execute(
                "DELETE FROM search_fts WHERE document_id=?1",
                params![doc_id],
            )
            .map_err(db_err)?;
            tx.execute(
                "DELETE FROM search_tri WHERE document_id=?1",
                params![doc_id],
            )
            .map_err(db_err)?;
            tx.execute("DELETE FROM documents WHERE id=?1", params![doc_id])
                .map_err(db_err)?;
        }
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
        // Preview: lines after the title line, decoration stripped.
        assert_eq!(derive_note_preview(""), "");
        assert_eq!(derive_note_preview("# Only a title\n"), "");
        assert_eq!(
            derive_note_preview(
                "# Title\n\nSome **body** text here.\n\n- and a [link](https://x.test) item\n"
            ),
            "Some body text here. and a link item"
        );
        assert_eq!(
            derive_note_preview("Title line\nSecond line\nthird"),
            "Second line third"
        );
        assert_eq!(
            derive_note_preview("# T\n\n- [ ] buy milk\n| a | b |\n| --- | --- |\n| 1 | 2 |\n"),
            "buy milk a b 1 2"
        );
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

#[cfg(test)]
mod cascade_tests {
    use super::*;

    fn markdown_pair(db: &mut Storage, hash: &str) -> Note {
        let info = DocumentInfo {
            id: hash.to_string(),
            title: None,
            author: None,
            page_count: 1,
            page_sizes: vec![],
            needs_password: false,
            source_path: None,
            kind: DocumentKind::Markdown,
        };
        db.upsert_document(&info, hash, "doc.md", Some(12)).unwrap();
        db.ensure_document_note(hash, "# Title\n\nquixotic body\n")
            .unwrap()
    }

    fn doc_deleted_at(db: &Storage, hash: &str) -> Option<i64> {
        db.get_document_by_hash(hash)
            .unwrap()
            .expect("document row")
            .deleted_at_unix
    }

    #[test]
    fn document_and_linked_note_share_lifecycle() {
        let mut db = Storage::in_memory().unwrap();
        let hash = "c".repeat(64);
        let note = markdown_pair(&mut db, &hash);
        assert_eq!(db.list_notes().unwrap().len(), 1);
        assert!(doc_deleted_at(&db, &hash).is_none());
        assert!(!db.search_library("quixotic").unwrap().is_empty());

        // Trash from the document side trashes the note too.
        db.trash_document(&hash).unwrap();
        assert!(db.list_notes().unwrap().is_empty());
        assert_eq!(db.list_trashed_notes().unwrap().len(), 1);
        assert!(doc_deleted_at(&db, &hash).is_some());
        assert!(db.search_library("quixotic").unwrap().is_empty());

        // Restore from the document side restores the note (and its FTS).
        db.restore_document(&hash).unwrap();
        assert_eq!(db.list_notes().unwrap().len(), 1);
        assert!(doc_deleted_at(&db, &hash).is_none());
        assert!(!db.search_library("quixotic").unwrap().is_empty());

        // Trash from the note side trashes the document too.
        db.trash_note(&note.id.clone()).unwrap();
        assert!(doc_deleted_at(&db, &hash).is_some());

        // Restore from the note side restores the document.
        db.restore_trashed_note(&note.id.clone()).unwrap();
        assert!(doc_deleted_at(&db, &hash).is_none());
        assert_eq!(db.list_notes().unwrap().len(), 1);

        // Permanent delete from the document side removes the note.
        db.delete_document(&hash).unwrap();
        assert!(db.get_note(&note.id.clone()).unwrap().is_none());
        assert!(db.get_document_by_hash(&hash).unwrap().is_none());
    }

    #[test]
    fn delete_note_removes_linked_document_and_purge_expires() {
        let mut db = Storage::in_memory().unwrap();
        let hash = "d".repeat(64);
        let note = markdown_pair(&mut db, &hash);
        db.delete_note(&note.id.clone()).unwrap();
        assert!(db.get_document_by_hash(&hash).unwrap().is_none());

        // Standalone trashed notes expire on the same retention policy
        // as documents.
        db.create_note("solo", "# Solo\n").unwrap();
        db.trash_note("solo").unwrap();
        db.conn
            .execute(
                "UPDATE notes SET deleted_at_unix=?1 WHERE id='solo'",
                params![now_secs() - 100],
            )
            .unwrap();
        let purged = db.purge_expired_trashed_notes(60).unwrap();
        assert_eq!(purged, vec!["solo".to_string()]);
        assert!(db.get_note("solo").unwrap().is_none());
    }
}

#[cfg(test)]
mod companion_tests {
    use super::*;

    #[test]
    fn pdf_companion_note_does_not_cascade() {
        let mut db = Storage::in_memory().unwrap();
        let hash = "e".repeat(64);
        let info = DocumentInfo {
            id: hash.to_string(),
            title: None,
            author: None,
            page_count: 3,
            page_sizes: vec![],
            needs_password: false,
            source_path: None,
            kind: DocumentKind::Pdf,
        };
        db.upsert_document(&info, &hash, "paper.pdf", Some(100))
            .unwrap();
        let note = db.ensure_document_note(&hash, "my marginalia").unwrap();

        // Trashing/deleting the companion note leaves the PDF alone,
        // and trashing the PDF leaves the note alone.
        db.trash_note(&note.id.clone()).unwrap();
        assert!(
            db.get_document_by_hash(&hash)
                .unwrap()
                .unwrap()
                .deleted_at_unix
                .is_none()
        );
        db.restore_trashed_note(&note.id.clone()).unwrap();
        db.trash_document(&hash).unwrap();
        assert_eq!(db.list_notes().unwrap().len(), 1);
        db.delete_note(&note.id.clone()).unwrap();
        assert!(db.get_document_by_hash(&hash).unwrap().is_some());
    }
}

#[cfg(test)]
mod entry_tests {
    use super::*;

    #[test]
    fn standalone_note_gets_library_entry_and_save_syncs_hash() {
        let mut db = Storage::in_memory().unwrap();
        let note = db.create_note("n1", "# Hello\n\nfirst body\n").unwrap();
        let entry_id = format!("note:{}", note.id);
        let all_ids: Vec<String> = db
            .list_library()
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        let doc = db
            .get_document_by_hash(&entry_id)
            .unwrap()
            .unwrap_or_else(|| panic!("note entry document missing; library ids: {all_ids:?}"));
        assert_eq!(doc.kind, DocumentKind::Markdown);
        assert!(doc.deleted_at_unix.is_none());
        let hash1 = db.document_content_hash(&entry_id).unwrap().unwrap();
        assert_eq!(doc.file_size, Some("# Hello\n\nfirst body\n".len() as i64));

        db.save_note("n1", "# Hello\n\nsecond body, longer\n", 1, 0)
            .unwrap();
        let hash2 = db.document_content_hash(&entry_id).unwrap().unwrap();
        assert_ne!(hash1, hash2);
        let doc2 = db.get_document_by_hash(&entry_id).unwrap().unwrap();
        assert_eq!(
            doc2.file_size,
            Some("# Hello\n\nsecond body, longer\n".len() as i64)
        );

        // The entry and the note trash together from either side.
        db.trash_document(&entry_id).unwrap();
        assert!(db.list_notes().unwrap().is_empty());
        assert_eq!(db.list_trashed_notes().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod twin_tests {
    use super::*;

    #[test]
    fn ensure_adopts_convention_note_instead_of_duplicating() {
        let mut db = Storage::in_memory().unwrap();
        let note = db.create_note("n1", "# Hello\n\nbody\n").unwrap();
        let ensured = db
            .ensure_document_note("note:n1", "ignored replacement body")
            .unwrap();
        assert_eq!(ensured.id, note.id);
        assert_eq!(ensured.document_id.as_deref(), Some("note:n1"));
        assert_eq!(db.list_notes().unwrap().len(), 1);
    }

    #[test]
    fn dedupe_convention_twins_keeps_newer() {
        // Convention note edited after the explicit twin was minted:
        // convention wins and is adopted; explicit is removed.
        let mut db = Storage::in_memory().unwrap();
        db.create_note("c1", "# T\n\norig\n").unwrap();
        let explicit = db
            .create_note_inner("e1", "# T\n\norig\n", Some("note:c1"))
            .unwrap();
        db.save_note("c1", "# T\n\norig edited\n", 1, 0).unwrap();
        assert_eq!(db.dedupe_convention_twins().unwrap(), 1);
        let notes = db.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, "c1");
        assert_eq!(notes[0].document_id.as_deref(), Some("note:c1"));
        assert!(db.get_note(&explicit.id).unwrap().is_none());
        // Entry document survived the dedupe (raw delete, no cascade).
        assert!(db.get_document_by_hash("note:c1").unwrap().is_some());
        // Idempotent second run.
        assert_eq!(db.dedupe_convention_twins().unwrap(), 0);

        // Explicit twin newer: it wins, convention note is removed.
        let mut db = Storage::in_memory().unwrap();
        db.create_note("c1", "# T\n\norig\n").unwrap();
        let explicit = db
            .create_note_inner("e1", "# T\n\norig\n", Some("note:c1"))
            .unwrap();
        db.save_note(&explicit.id.clone(), "# T\n\ntwin edited\n", 1, 0)
            .unwrap();
        assert_eq!(db.dedupe_convention_twins().unwrap(), 1);
        let notes = db.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, explicit.id);
        assert!(db.get_note("c1").unwrap().is_none());
    }
}
