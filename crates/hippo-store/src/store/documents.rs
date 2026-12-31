//! Document import/listing/trash operations.
use super::text::insert_page_text_tx;
use super::*;

impl Store {
    // ---- documents ----

    pub fn import_bytes(
        &mut self,
        bytes: &[u8],
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let (hash, size) = self.blobs.put(bytes)?;
        self.insert_document(hash, size, meta)
    }

    pub fn import_file(
        &mut self,
        path: &Path,
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let (hash, size) = self.blobs.put_file(path)?;
        self.insert_document(hash, size, meta)
    }

    fn insert_document(
        &mut self,
        hash: BlobHash,
        size: u64,
        meta: ImportMeta,
    ) -> Result<DocumentRecord, StoreError> {
        let hex = hash.to_hex();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO blobs (sha256, size_bytes) VALUES (?1, ?2) \
             ON CONFLICT(sha256) DO NOTHING",
            params![hex, size as i64],
        )?;
        tx.execute(
            "INSERT INTO documents (blob_sha256, title, display_name, mime, page_count, size_bytes) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![hex, meta.title, meta.display_name, meta.mime, meta.page_count.map(|p| p as i64), size as i64],
        )?;
        let id = tx.last_insert_rowid();
        for (page, text) in &meta.page_texts {
            insert_page_text_tx(&tx, id, *page, &meta.display_name, text)?;
        }
        tx.commit()?;
        self.get_document(id as DocumentId)?
            .ok_or(StoreError::DocumentNotFound(id as DocumentId))
    }

    pub fn get_document(&self, id: DocumentId) -> Result<Option<DocumentRecord>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
                 FROM documents WHERE id = ?1",
                params![id as i64],
                row_to_document,
            )
            .optional()?;
        Ok(row)
    }

    /// First non-trashed document with this blob (drop-open dedupe).
    pub fn document_by_hash(&self, hash: BlobHash) -> Result<Option<DocumentRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
                 FROM documents WHERE blob_sha256 = ?1 AND trash_at IS NULL ORDER BY id LIMIT 1",
                params![hash.to_hex()],
                row_to_document,
            )
            .optional()?)
    }

    /// Most recently opened documents (never-opened last).
    pub fn list_recent(&self, limit: usize) -> Result<Vec<DocumentRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
             FROM documents WHERE trash_at IS NULL \
             ORDER BY (last_opened_at IS NULL) ASC, last_opened_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_document)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_documents(&self, include_trash: bool) -> Result<Vec<DocumentRecord>, StoreError> {
        let sql = if include_trash {
            "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
             FROM documents ORDER BY imported_at DESC, id DESC"
        } else {
            "SELECT id, blob_sha256, display_name, title, mime, page_count, size_bytes, trash_at \
             FROM documents WHERE trash_at IS NULL ORDER BY imported_at DESC, id DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], row_to_document)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn trash_document(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(
            id,
            "UPDATE documents SET trash_at = datetime('now') WHERE id = ?1",
        )?;
        Ok(())
    }

    pub fn restore_document(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(id, "UPDATE documents SET trash_at = NULL WHERE id = ?1")?;
        Ok(())
    }

    pub fn touch_opened(&mut self, id: DocumentId) -> Result<(), StoreError> {
        self.update_doc(
            id,
            "UPDATE documents SET last_opened_at = datetime('now') WHERE id = ?1",
        )?;
        Ok(())
    }

    fn update_doc(&mut self, id: DocumentId, sql: &str) -> Result<(), StoreError> {
        let n = self.conn.execute(sql, params![id as i64])?;
        if n == 0 {
            return Err(StoreError::DocumentNotFound(id));
        }
        Ok(())
    }
}

pub(crate) fn row_to_document(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRecord> {
    let hex: String = row.get(1)?;
    Ok(DocumentRecord {
        id: row.get::<_, i64>(0)? as DocumentId,
        blob: BlobHash::from_hex(&hex).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
        })?,
        display_name: row.get(2)?,
        title: row.get(3)?,
        mime: row.get(4)?,
        page_count: row.get::<_, Option<i64>>(5)?.map(|p| p as u32),
        size_bytes: row.get::<_, i64>(6)? as u64,
        trashed: row.get::<_, Option<String>>(7)?.is_some(),
    })
}
