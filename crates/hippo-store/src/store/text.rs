//! Per-page text storage, FTS indexing, and library search.
use super::*;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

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

    /// Library search over page text and document titles. Title matches are
    /// grouped into one document-level hit instead of repeating per page.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StoreError> {
        let query = query.trim();
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let fts_query = to_fts_query(query);
        let mut out = Vec::new();

        let body_expression = format!("body : ({fts_query})");
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_id, page, body, rank FROM pages_fts \
                 WHERE pages_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![body_expression, limit as i64], |r| {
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
            let snippet = range
                .map(|range| text_snippet(&text, range))
                .unwrap_or_else(|| text.chars().take(120).collect());
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: Some(page as u32),
                snippet,
                char_range: range.map(|(start, end)| (start as u32, end as u32)),
                score: (-bm25) as f32,
            });
        }

        let title_expression = format!("title : ({fts_query})");
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_id, title, rank FROM pages_fts \
                 WHERE pages_fts MATCH ?1 GROUP BY doc_id, title ORDER BY rank LIMIT ?2",
            )
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        let rows = stmt
            .query_map(params![title_expression, limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })
            .map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
        for row in rows {
            let (doc_id, title, bm25) = row.map_err(|e| StoreError::InvalidQuery(e.to_string()))?;
            out.push(SearchHit {
                document: doc_id as DocumentId,
                page: None,
                snippet: title,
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
        out.truncate(limit);
        Ok(out)
    }
}

fn matching_text_range(text: &str, query: &str) -> Option<(usize, usize)> {
    let terms = search_terms(query);
    let folded_text: Vec<(char, usize, usize)> = text
        .chars()
        .enumerate()
        .flat_map(|(char_index, character)| {
            character
                .to_string()
                .nfd()
                .filter(|character| !is_combining_mark(*character))
                .flat_map(char::to_lowercase)
                .map(move |folded| (folded, char_index, char_index + 1))
                .collect::<Vec<_>>()
                .into_iter()
        })
        .collect();

    terms.into_iter().find_map(|term| {
        let folded_term: Vec<char> = term
            .nfd()
            .filter(|character| !is_combining_mark(*character))
            .flat_map(char::to_lowercase)
            .collect();
        if folded_term.is_empty() {
            return None;
        }
        folded_text
            .windows(folded_term.len())
            .position(|window| {
                window
                    .iter()
                    .map(|(character, _, _)| *character)
                    .eq(folded_term.iter().copied())
            })
            .map(|start| {
                (
                    folded_text[start].1,
                    folded_text[start + folded_term.len() - 1].2,
                )
            })
    })
}

fn search_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            if let Some(end) = quoted.find('"') {
                terms.push(quoted[..end].to_owned());
                rest = quoted[end + 1..].trim_start();
            } else {
                terms.push(quoted.to_owned());
                break;
            }
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let term = rest[..end].trim_matches(|ch: char| matches!(ch, '(' | ')' | '*'));
            if !matches!(term, "AND" | "OR" | "NOT" | "NEAR") && !term.is_empty() {
                terms.push(term.to_owned());
                terms.extend(
                    term.split(|character: char| !character.is_alphanumeric())
                        .filter(|token| !token.is_empty() && *token != term)
                        .map(str::to_owned),
                );
            }
            rest = rest[end..].trim_start();
        }
    }
    terms
}

fn text_snippet(text: &str, range: (usize, usize)) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = range.0.saturating_sub(56);
    let end = (range.1 + 56).min(chars.len());
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    snippet.extend(chars[start..end].iter());
    if end < chars.len() {
        snippet.push('…');
    }
    snippet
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
