//! Per-page text storage, FTS indexing, and library search.
use super::search::{matching_text_range, snippet_for_match, to_fts_query};
use super::*;

impl Store {
    // ---- page text + FTS ----

    pub fn set_page_text(
        &mut self,
        doc: DocumentId,
        page: u32,
        text: &str,
    ) -> Result<(), StoreError> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)",
            params![doc as i64],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(StoreError::DocumentNotFound(doc));
        }
        let tx = self.conn.transaction()?;
        insert_page_text_tx(&tx, doc as i64, page, text)?;
        Ok(tx.commit()?)
    }

    pub fn page_text(&self, doc: DocumentId, page: u32) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT text FROM page_texts WHERE doc_id = ?1 AND page = ?2",
                params![doc as i64, page as i64],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Library search over page text and document titles. Title matches are
    /// grouped into one document-level hit instead of repeating per page.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        let query = query.trim();
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let result_limit = limit.min(MAX_SEARCH_RESULTS);
        let sql_limit = result_limit as i64;
        let fts_query = to_fts_query(query);
        let mut out = Vec::new();

        let body_expression = format!("body : ({fts_query})");
        let mut stmt = self
            .conn
            .prepare(
                "SELECT pages_fts.doc_id, pages_fts.page, pages_fts.body, pages_fts.rank \
                 FROM pages_fts JOIN documents d ON d.id = pages_fts.doc_id \
                 WHERE pages_fts MATCH ?1 AND d.trash_at IS NULL \
                 ORDER BY pages_fts.rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![body_expression, sql_limit], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        for row in rows {
            let (doc_id, page, text, bm25) =
                row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            let range = matching_text_range(&text, query);
            let (snippet, snippet_range) = snippet_for_match(&text, range);
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: Some(page as u32),
                snippet,
                snippet_range,
                char_range: range.map(|(start, end)| (start as u32, end as u32)),
                score: (-bm25) as f32,
            });
        }

        let title_expression = format!("title : ({fts_query})");
        let mut stmt = self
            .conn
            .prepare(
                "SELECT documents_fts.doc_id, \
                        COALESCE(NULLIF(d.title, ''), d.display_name), documents_fts.rank \
                 FROM documents_fts JOIN documents d ON d.id = documents_fts.doc_id \
                 WHERE documents_fts MATCH ?1 AND d.trash_at IS NULL \
                 ORDER BY documents_fts.rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![title_expression, sql_limit], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        for row in rows {
            let (doc_id, title, bm25) = row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            let snippet_range =
                matching_text_range(&title, query).map(|(start, end)| (start as u32, end as u32));
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: None,
                snippet: title,
                snippet_range,
                char_range: None,
                score: (-bm25) as f32,
            });
        }

        out.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.document.cmp(&b.document))
                .then_with(|| a.page.cmp(&b.page))
        });
        out.truncate(result_limit);
        Ok(out)
    }
}

pub(crate) fn insert_page_text_tx(
    tx: &rusqlite::Transaction<'_>,
    doc: i64,
    page: u32,
    text: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO page_texts (doc_id, page, text) VALUES (?1, ?2, ?3) \
         ON CONFLICT(doc_id, page) DO UPDATE SET text = excluded.text",
        params![doc, page as i64, text],
    )?;
    tx.execute(
        "DELETE FROM pages_fts WHERE doc_id = ?1 AND page = ?2",
        params![doc, page as i64],
    )?;
    tx.execute(
        "INSERT INTO pages_fts (doc_id, page, body) VALUES (?1, ?2, ?3)",
        params![doc, page as i64, text],
    )?;
    Ok(())
}
