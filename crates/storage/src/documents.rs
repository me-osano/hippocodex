//! Document rows: registration, listing, blob ownership, and trash.

use super::{Storage, db_err, now_secs};
use hippo_core::*;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

/// Effective kind for a row: the explicit `kind` column when present,
/// otherwise the historical extension derivation from `original_name`.
fn kind_of(stored: &str, original_name: &str) -> DocumentKind {
    match stored {
        "pdf" => DocumentKind::Pdf,
        "markdown" => DocumentKind::Markdown,
        "text" => DocumentKind::Text,
        "code" => DocumentKind::Code,
        "image" => DocumentKind::Image,
        "word" => DocumentKind::Word,
        "csv" => DocumentKind::Csv,
        "xlsx" => DocumentKind::Xlsx,
        "pptx" => DocumentKind::Pptx,
        "epub" => DocumentKind::Epub,
        "html" => DocumentKind::Html,
        _ => kind_for_path(std::path::Path::new(original_name)),
    }
}

/// True for content-addressed blob file names (`<64-hex>.bin`). Such a
/// name carries no user filename information and must never overwrite
/// a stored `original_name`/`kind` (blob-path opens pass this name).
pub(crate) fn is_blob_name(name: &str) -> bool {
    name.len() == 68 && name.ends_with(".bin") && name[..64].chars().all(|c| c.is_ascii_hexdigit())
}

impl Storage {
    /// Insert or refresh a managed document row keyed by content hash;
    /// returns the document id (which equals the hash). A user-renamed
    /// title sticks across re-imports (existing title wins).
    /// Origin bucket for the Library detail pane: notes authored in
    /// Hippocodex live in surrogate `note:<uuid>` entries, everything
    /// else entered the library as an imported file.
    pub(crate) fn origin_of(id: &str) -> &'static str {
        if id.starts_with("note:") {
            "created"
        } else {
            "imported"
        }
    }

    pub fn upsert_document(
        &mut self,
        info: &DocumentInfo,
        content_hash: &str,
        original_name: &str,
        byte_size: Option<i64>,
    ) -> CoreResult<DocumentId> {
        let now = now_secs();
        // Blob-path opens (managed PDFs are opened via their blob file)
        // arrive with original_name = "<hash>.bin" and a derived kind.
        // Never let that overwrite the stored user filename/kind.
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT original_name, kind FROM documents WHERE content_hash=?1",
                params![content_hash],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        let (eff_original_name, eff_kind) = match &existing {
            Some((stored_name, stored_kind)) if is_blob_name(original_name) => {
                (stored_name.clone(), kind_of(stored_kind, stored_name))
            }
            _ => (original_name.to_string(), info.kind),
        };
        self.conn
            .execute(
                "INSERT INTO documents (id, content_hash, title, author, original_name, page_count, file_size, needs_password, kind, created_at, last_opened_at)
                 VALUES (?1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)
                 ON CONFLICT(id) DO UPDATE SET
                   title=COALESCE(documents.title, excluded.title),
                   author=excluded.author,
                   original_name=excluded.original_name,
                   page_count=excluded.page_count,
                   file_size=COALESCE(excluded.file_size, documents.file_size),
                   needs_password=excluded.needs_password,
                   kind=excluded.kind,
                   last_opened_at=excluded.last_opened_at",
                // Display-name semantics: `title` stores only an
                // explicit user rename. Metadata titles from the file
                // are deliberately NOT persisted — the library list
                // shows the original filename (title ?? original_name
                // in the UI) until the user renames. ON CONFLICT below
                // preserves any existing (renamed) title.
                params![content_hash, Option::<String>::None, info.author, eff_original_name, info.page_count as i64, byte_size, info.needs_password as i64, eff_kind.as_str(), now],
            )
            .map_err(db_err)?;
        // Title/author may have been refreshed: keep the FTS5
        // metadata row in sync so the document is findable by its
        // (possibly pre-existing, renamed) title before indexing.
        super::search_index::refresh_metadata_row(&self.conn, content_hash)?;
        Ok(content_hash.to_string())
    }
    /// Update a document's stored content hash + size (note-entry
    /// blob write-through and startup healing).
    pub fn set_document_content_hash(&self, id: &str, hash: &str, size: i64) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE documents SET content_hash=?1, file_size=?2 WHERE id=?3",
                params![hash, size, id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Current content hash for a document id (surrogate entries such
    /// as notes have id != content_hash; used by storage verification).
    pub fn document_content_hash(&self, id: &str) -> CoreResult<Option<String>> {
        let row = self.conn.query_row(
            "SELECT content_hash FROM documents WHERE id=?1",
            rusqlite::params![id],
            |r| r.get::<_, String>(0),
        );
        match row {
            Ok(h) => Ok(Some(h)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(db_err(e)),
        }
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
    pub fn list_recent(&self, limit: usize) -> CoreResult<Vec<DocumentInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, original_name, title, author, page_count, needs_password, kind FROM documents WHERE deleted_at_unix IS NULL ORDER BY last_opened_at DESC, rowid DESC LIMIT ?1",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let original_name: String = r.get(1)?;
                Ok(DocumentInfo {
                    id: r.get(0)?,
                    source_path: None,
                    kind: kind_of(&r.get::<_, String>(6)?, &original_name),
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
    pub fn list_all_documents(&self) -> CoreResult<Vec<DocumentInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, original_name, title, author, page_count, needs_password, kind FROM documents WHERE deleted_at_unix IS NULL ORDER BY last_opened_at DESC, rowid DESC",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                let original_name: String = r.get(1)?;
                Ok(DocumentInfo {
                    id: r.get(0)?,
                    source_path: None,
                    kind: kind_of(&r.get::<_, String>(6)?, &original_name),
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
    pub fn get_document(&self, id: &str) -> CoreResult<Option<DocumentInfo>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, original_name, title, author, page_count, needs_password, kind FROM documents WHERE id=?1",
            )
            .map_err(db_err)?;
        stmt.query_row(params![id], |r| {
            let original_name: String = r.get(1)?;
            Ok(DocumentInfo {
                id: r.get(0)?,
                source_path: None,
                kind: kind_of(&r.get::<_, String>(6)?, &original_name),
                title: r.get(2)?,
                author: r.get(3)?,
                page_count: r.get::<_, i64>(4)? as u32,
                page_sizes: Vec::new(),
                needs_password: r.get::<_, i64>(5)? != 0,
            })
        })
        .optional()
        .map_err(db_err)
    }

    /// Look up a managed document by content hash (the import-dedup check:
    /// "is this file already in the library?").
    pub fn get_document_by_hash(&self, content_hash: &str) -> CoreResult<Option<LibraryDocument>> {
        let mut doc = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, original_name, title, author, page_count, file_size,
                            needs_password, created_at, last_opened_at, deleted_at_unix,
                            (SELECT AVG(quality) FROM page_texts WHERE document_id = documents.id), kind
                     FROM documents WHERE id=?1 OR content_hash=?1 ORDER BY (id=?1) DESC LIMIT 1",
                )
                .map_err(db_err)?;
            stmt.query_row(params![content_hash], |r| {
                let id: String = r.get(0)?;
                let original_name: String = r.get(1)?;
                Ok(LibraryDocument {
                    origin: Self::origin_of(&id).to_string(),
                    id,
                    kind: kind_of(&r.get::<_, String>(11)?, &original_name),
                    title: r.get(2)?,
                    author: r.get(3)?,
                    original_name,
                    page_count: r.get::<_, i64>(4)? as u32,
                    file_size: r.get(5)?,
                    needs_password: r.get::<_, i64>(6)? != 0,
                    created_at: r.get(7)?,
                    last_opened_at: r.get(8)?,
                    deleted_at_unix: r.get(9)?,
                    extraction_quality: r.get(10)?,
                    collections: Vec::new(),
                    tags: Vec::new(),
                    content_title: None,
                    has_linked_note: false,
                })
            })
            .optional()
            .map_err(db_err)?
        };
        if let Some(doc) = doc.as_mut() {
            for (sql, into_collections) in [
                (
                    "SELECT c.name FROM document_collections dc JOIN collections c
                     ON c.id = dc.collection_id WHERE dc.document_id=?1 ORDER BY c.name",
                    true,
                ),
                (
                    "SELECT t.name FROM document_tags dt JOIN tags t
                     ON t.id = dt.tag_id WHERE dt.document_id=?1 ORDER BY t.name",
                    false,
                ),
            ] {
                let mut stmt = self.conn.prepare(sql).map_err(db_err)?;
                let rows = stmt
                    .query_map(params![doc.id], |r| r.get::<_, String>(0))
                    .map_err(db_err)?;
                for row in rows {
                    let name = row.map_err(db_err)?;
                    if into_collections {
                        doc.collections.push(name);
                    } else {
                        doc.tags.push(name);
                    }
                }
            }
        }
        Ok(doc)
    }

    /// Rename a library document (user display title; sticks across
    /// re-imports — see `upsert_document`).
    pub fn rename_document(&mut self, id: &str, title: &str) -> CoreResult<()> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Io("title must not be empty".to_string()));
        }
        if trimmed.chars().count() > 120 {
            return Err(CoreError::Io(
                "title is too long (max 120 characters)".to_string(),
            ));
        }
        self.conn
            .execute(
                "UPDATE documents SET title=?1 WHERE id=?2",
                params![trimmed, id],
            )
            .map_err(db_err)?;
        super::search_index::refresh_metadata_row(&self.conn, id)?;
        Ok(())
    }
    /// Set a document's explicit kind (used by the desktop shell's
    /// startup repair for rows poisoned before the kind column).
    pub fn set_document_kind(&mut self, id: &str, kind: DocumentKind) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE documents SET kind=?1 WHERE id=?2",
                params![kind.as_str(), id],
            )
            .map_err(db_err)?;
        Ok(())
    }
    /// Update the stored page count (e.g. presentation reindexing
    /// discovers the real slide count for legacy rows imported with
    /// the placeholder count of 1).
    pub fn set_document_page_count(&mut self, id: &str, page_count: u32) -> CoreResult<()> {
        self.conn
            .execute(
                "UPDATE documents SET page_count=?1 WHERE id=?2",
                params![page_count as i64, id],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn delete_document(&mut self, id: &str) -> CoreResult<()> {
        // FTS5 rows do not cascade with the FK; delete them in the
        // same transaction (SEARCH.md §5). A linked note (Markdown
        // documents open as notes) is deleted with its document so
        // the pair never splits across views.
        let tx = self.conn.transaction().map_err(db_err)?;
        if document_is_markdown(&tx, id)? {
            // Linked either by document_id (imported twins) or by the
            // `note:<uuid>` entry convention (standalone notes).
            let stripped = id.strip_prefix("note:").unwrap_or(id);
            let note_ids = collect_ids(
                &tx,
                "SELECT id FROM notes WHERE document_id=?1 OR id=?2",
                params![id, stripped],
            )?;
            for nid in &note_ids {
                super::search_index::delete_note_rows(&tx, nid)?;
            }
            tx.execute(
                "DELETE FROM notes WHERE document_id=?1 OR id=?2",
                params![id, stripped],
            )
            .map_err(db_err)?;
        }
        tx.execute("DELETE FROM search_fts WHERE document_id=?1", params![id])
            .map_err(db_err)?;
        tx.execute("DELETE FROM documents WHERE id=?1", params![id])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Every document (library + trash) with collection/tag names, newest
    /// opened first. Callers split on `deleted_at_unix`.
    pub fn list_library(&self) -> CoreResult<Vec<LibraryDocument>> {
        let mut docs: Vec<LibraryDocument> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, original_name, title, author, page_count, file_size,
                            needs_password, created_at, last_opened_at, deleted_at_unix,
                            (SELECT AVG(quality) FROM page_texts WHERE document_id = documents.id), kind
                     FROM documents ORDER BY last_opened_at DESC, rowid DESC",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| {
                    let id: String = r.get(0)?;
                    let original_name: String = r.get(1)?;
                    Ok(LibraryDocument {
                        origin: Self::origin_of(&id).to_string(),
                        id,
                        kind: kind_of(&r.get::<_, String>(11)?, &original_name),
                        title: r.get(2)?,
                        author: r.get(3)?,
                        original_name,
                        page_count: r.get::<_, i64>(4)? as u32,
                        file_size: r.get(5)?,
                        needs_password: r.get::<_, i64>(6)? != 0,
                        created_at: r.get(7)?,
                        last_opened_at: r.get(8)?,
                        deleted_at_unix: r.get(9)?,
                        extraction_quality: r.get(10)?,
                        collections: Vec::new(),
                        tags: Vec::new(),
                        content_title: None,
                        has_linked_note: false,
                    })
                })
                .map_err(db_err)?;
            for row in rows {
                let doc = row.map_err(db_err)?;
                index.insert(doc.id.clone(), docs.len());
                docs.push(doc);
            }
        }
        let mut add_names = |sql: &str, into_collections: bool| -> CoreResult<()> {
            let mut stmt = self.conn.prepare(sql).map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(db_err)?;
            for row in rows {
                let (document_id, name) = row.map_err(db_err)?;
                if let Some(&pos) = index.get(&document_id) {
                    if into_collections {
                        docs[pos].collections.push(name);
                    } else {
                        docs[pos].tags.push(name);
                    }
                }
            }
            Ok(())
        };
        add_names(
            "SELECT dc.document_id, c.name FROM document_collections dc
             JOIN collections c ON c.id = dc.collection_id ORDER BY c.name",
            true,
        )?;
        add_names(
            "SELECT dt.document_id, t.name FROM document_tags dt
             JOIN tags t ON t.id = dt.tag_id ORDER BY t.name",
            false,
        )?;
        // Markdown display names come from the content (like notes):
        // the linked note's derived title when one exists, else the
        // title derived from page-0 text. Only when the user has not
        // explicitly renamed the document.
        {
            let mut note_titles: HashMap<String, String> = HashMap::new();
            {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT id, document_id, title FROM notes WHERE deleted_at_unix IS NULL",
                    )
                    .map_err(db_err)?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    })
                    .map_err(db_err)?;
                for row in rows {
                    let (note_id, document_id, title) = row.map_err(db_err)?;
                    // Standalone notes link to their entry by convention.
                    let entry_id = document_id.unwrap_or_else(|| format!("note:{note_id}"));
                    note_titles.insert(entry_id, title);
                }
            }
            for doc in &mut docs {
                doc.has_linked_note = note_titles.contains_key(&doc.id);
                if doc.kind != DocumentKind::Markdown || doc.title.is_some() {
                    continue;
                }
                let derived = match note_titles.get(&doc.id) {
                    Some(title) if !title.is_empty() && title != "Untitled" => Some(title.clone()),
                    _ => {
                        let text: Option<String> = self
                            .conn
                            .query_row(
                                "SELECT text FROM page_texts
                                 WHERE document_id=?1 AND page=0",
                                params![doc.id],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(db_err)?;
                        text.and_then(|body| {
                            let title = super::derive_note_title(&body);
                            if title == "Untitled" {
                                None
                            } else {
                                Some(title)
                            }
                        })
                    }
                };
                doc.content_title = derived;
            }
        }
        Ok(docs)
    }
    /// Soft-delete: move to trash. Row, labels and blob stay intact.
    /// A linked note is trashed with its document (same lifecycle in
    /// every view) and loses its FTS rows; restore brings both back.
    pub fn trash_document(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "UPDATE documents SET deleted_at_unix=?1 WHERE id=?2 AND deleted_at_unix IS NULL",
            params![now_secs(), id],
        )
        .map_err(db_err)?;
        if document_is_markdown(&tx, id)? {
            let stripped = id.strip_prefix("note:").unwrap_or(id);
            let note_ids = collect_ids(
                &tx,
                "SELECT id FROM notes WHERE (document_id=?1 OR id=?2) AND deleted_at_unix IS NULL",
                params![id, stripped],
            )?;
            tx.execute(
                "UPDATE notes SET deleted_at_unix=?1 WHERE (document_id=?2 OR id=?3) AND deleted_at_unix IS NULL",
                params![now_secs(), id, stripped],
            )
            .map_err(db_err)?;
            for nid in &note_ids {
                super::search_index::delete_note_rows(&tx, nid)?;
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(())
    }
    pub fn restore_document(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "UPDATE documents SET deleted_at_unix=NULL WHERE id=?1",
            params![id],
        )
        .map_err(db_err)?;
        if !document_is_markdown(&tx, id)? {
            tx.commit().map_err(db_err)?;
            return Ok(());
        }
        let stripped = id.strip_prefix("note:").unwrap_or(id);
        let trashed: Vec<String> = collect_ids(
            &tx,
            "SELECT id FROM notes WHERE (document_id=?1 OR id=?2) AND deleted_at_unix IS NOT NULL",
            params![id, stripped],
        )?;
        tx.execute(
            "UPDATE notes SET deleted_at_unix=NULL WHERE (document_id=?1 OR id=?2) AND deleted_at_unix IS NOT NULL",
            params![id, stripped],
        )
        .map_err(db_err)?;
        for nid in &trashed {
            let row = tx
                .query_row(
                    "SELECT title, body FROM notes WHERE id=?1",
                    params![nid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(db_err)?;
            if let Some((title, body)) = row {
                super::search_index::replace_note_row(&tx, &nid, &title, &body)?;
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(())
    }
    /// Permanently delete every trashed document. Returns the count.
    pub fn empty_trash(&mut self) -> CoreResult<u64> {
        Ok(self.empty_trash_ids()?.len() as u64)
    }
    /// Empty the trash and return the deleted document ids (== content
    /// hashes), so callers can reclaim the corresponding blob files.
    pub fn empty_trash_ids(&mut self) -> CoreResult<Vec<String>> {
        let tx = self.conn.transaction().map_err(db_err)?;
        let ids = collect_ids(
            &tx,
            "SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL",
            [],
        )?;
        // Linked notes purge with their documents.
        let note_ids = collect_ids(
            &tx,
            "SELECT id FROM notes WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND kind='markdown')
             OR id IN (SELECT substr(id, 6) FROM documents WHERE deleted_at_unix IS NOT NULL AND kind='markdown' AND id LIKE 'note:%')",
            [],
        )?;
        for nid in &note_ids {
            super::search_index::delete_note_rows(&tx, nid)?;
        }
        tx.execute(
            "DELETE FROM notes WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND kind='markdown')
             OR id IN (SELECT substr(id, 6) FROM documents WHERE deleted_at_unix IS NOT NULL AND kind='markdown' AND id LIKE 'note:%')",
            [],
        )
        .map_err(db_err)?;
        tx.execute(
            "DELETE FROM search_fts WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL)",
            [],
        )
        .map_err(db_err)?;
        tx.execute(
            "DELETE FROM documents WHERE deleted_at_unix IS NOT NULL",
            [],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(ids)
    }
    /// Permanently delete trashed documents older than the retention.
    /// Returns the count purged.
    pub fn purge_expired_trash(&mut self, retention_secs: i64) -> CoreResult<u64> {
        Ok(self.purge_expired_trash_ids(retention_secs)?.len() as u64)
    }
    /// Purge expired trash and return the deleted document ids (==
    /// content hashes), so callers can reclaim the blob files.
    pub fn purge_expired_trash_ids(&mut self, retention_secs: i64) -> CoreResult<Vec<String>> {
        let cutoff = now_secs() - retention_secs.max(0);
        let tx = self.conn.transaction().map_err(db_err)?;
        let ids = collect_ids(
            &tx,
            "SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1",
            params![cutoff],
        )?;
        // Linked notes purge with their expired documents.
        let note_ids = collect_ids(
            &tx,
            "SELECT id FROM notes WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1 AND kind='markdown')
             OR id IN (SELECT substr(id, 6) FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1 AND kind='markdown' AND id LIKE 'note:%')",
            params![cutoff],
        )?;
        for nid in &note_ids {
            super::search_index::delete_note_rows(&tx, nid)?;
        }
        tx.execute(
            "DELETE FROM notes WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1 AND kind='markdown')
             OR id IN (SELECT substr(id, 6) FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1 AND kind='markdown' AND id LIKE 'note:%')",
            params![cutoff],
        )
        .map_err(db_err)?;
        tx.execute(
            "DELETE FROM search_fts WHERE document_id IN
             (SELECT id FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1)",
            params![cutoff],
        )
        .map_err(db_err)?;
        tx.execute(
            "DELETE FROM documents WHERE deleted_at_unix IS NOT NULL AND deleted_at_unix < ?1",
            params![cutoff],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(ids)
    }
}

/// True when the document is a Markdown twin of its linked note.
/// Lifecycle cascades (trash/restore/delete) apply only to those
/// pairs; a note attached to a PDF is a companion, not a twin.
fn document_is_markdown(tx: &rusqlite::Transaction<'_>, id: &str) -> CoreResult<bool> {
    let row = tx
        .query_row(
            "SELECT kind, original_name FROM documents WHERE id=?1",
            params![id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(db_err)?;
    Ok(match row {
        Some((kind, name)) => kind_of(&kind, &name) == DocumentKind::Markdown,
        None => false,
    })
}

fn collect_ids(
    tx: &rusqlite::Transaction<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> CoreResult<Vec<String>> {
    let mut stmt = tx.prepare(sql).map_err(db_err)?;
    let rows = stmt
        .query_map(params, |r| r.get::<_, String>(0))
        .map_err(db_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_err)?);
    }
    Ok(out)
}
