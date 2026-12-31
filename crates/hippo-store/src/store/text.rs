//! Per-page text storage, FTS indexing, and library search.
use super::*;

impl Store {
    // ---- page text + FTS ----

    pub fn set_page_text(
        &mut self,
        doc: DocumentId,
        page: u32,
        text: &str,
    ) -> Result<(), StoreError> {
        let title: Option<String> = self
            .conn
            .query_row(
                "SELECT display_name FROM documents WHERE id = ?1",
                params![doc as i64],
                |r| r.get(0),
            )
            .optional()?;
        let Some(title) = title else {
            return Err(StoreError::DocumentNotFound(doc));
        };
        let tx = self.conn.transaction()?;
        insert_page_text_tx(&tx, doc as i64, page, &title, text)?;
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

    /// Library search over page texts + document titles (FTS5 MATCH syntax
    /// passes through; snippets are sliced from stored text, never generated).
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let fts_query = to_fts_query(query);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_id, page, snippet(pages_fts, 3, '[', ']', '…', 16), bm25(pages_fts) \
                 FROM pages_fts WHERE pages_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![fts_query, limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (doc_id, page, snippet, bm25) =
                row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            let clean: String = snippet
                .chars()
                .filter(|c| *c != '[' && *c != ']' && *c != '…')
                .collect();
            let clean = clean.trim().to_string();
            let char_range = self
                .page_text(doc_id as DocumentId, page as u32)?
                .and_then(|text| {
                    let byte_pos = text.find(clean.trim())?;
                    let start = text[..byte_pos].chars().count() as u32;
                    let end = start + clean.trim().chars().count() as u32;
                    Some((start, end))
                });
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: Some(page as u32),
                snippet: clean,
                char_range,
                score: (-bm25) as f32,
            });
        }
        Ok(out)
    }
}

/// quoted as phrases (so hyphens/colons can't become column syntax), while
/// Boolean operators and already-quoted phrases pass through unchanged.
pub(crate) fn to_fts_query(query: &str) -> String {
    let mut out = String::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('"') {
            // Quoted phrase: pass through up to the closing quote.
            match stripped.find('"') {
                Some(end) => {
                    out.push_str(&rest[..rest.len() - stripped.len() + end + 1]);
                    rest = rest[rest.len() - stripped.len() + end + 1..].trim_start();
                }
                None => {
                    out.push_str(rest);
                    break;
                }
            }
        } else {
            let term_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let term = &rest[..term_end];
            if matches!(term, "AND" | "OR" | "NOT" | "NEAR") {
                out.push_str(term);
            } else {
                out.push('"');
                out.push_str(&term.replace('"', "\"\""));
                out.push('"');
            }
            rest = rest[term_end..].trim_start();
        }
        if !rest.is_empty() {
            out.push(' ');
        }
    }
    out
}

pub(crate) fn insert_page_text_tx(
    tx: &rusqlite::Transaction<'_>,
    doc: i64,
    page: u32,
    title: &str,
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
        "INSERT INTO pages_fts (doc_id, page, title, body) VALUES (?1, ?2, ?3, ?4)",
        params![doc, page as i64, title, text],
    )?;
    Ok(())
}
