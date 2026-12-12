//! Per-page extracted text: storage, retrieval, and library search.

use super::schema::PARSER_VERSION;
use super::{Storage, db_err};
use hippo_core::*;
use rusqlite::params;

/// Extraction-quality heuristic (0.0–1.0): character density relative to
/// page area. A full A4 text page (~3,000 chars over ~500k pt²) scores
/// ≈1.0; a scanned/image page (0 chars) scores 0.0. This is a density
/// proxy, not a semantic judgement — surfaced in the UI as stars + %.
pub fn extraction_quality(chars: usize, width_pt: f32, height_pt: f32) -> f64 {
    let area = (width_pt as f64 * height_pt as f64).max(1.0);
    let density = chars as f64 / (area / 10_000.0); // chars per 10k pt²
    (density / 60.0).clamp(0.0, 1.0)
}

impl Storage {
    /// Persist extracted per-page text (the search index). Replaces any
    /// previously stored rows for the document in one transaction.
    /// `qualities` carries per-page scores (missing entries store 0.0).
    pub fn save_page_texts(
        &mut self,
        document_id: &str,
        pages: &[(u32, String)],
        qualities: &[(u32, f64)],
    ) -> CoreResult<()> {
        self.save_page_texts_versioned(document_id, pages, qualities, PARSER_VERSION)
    }

    /// Like `save_page_texts` but records `parser_version` explicitly
    /// (Word text uses `WORD_PARSER_VERSION`, stored as page 0).
    pub fn save_page_texts_versioned(
        &mut self,
        document_id: &str,
        pages: &[(u32, String)],
        qualities: &[(u32, f64)],
        parser_version: &str,
    ) -> CoreResult<()> {
        let quality_map: std::collections::HashMap<u32, f64> = qualities.iter().copied().collect();
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "DELETE FROM page_texts WHERE document_id=?1",
            params![document_id],
        )
        .map_err(db_err)?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO page_texts (document_id, page, text, char_count, quality, parser_version)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(db_err)?;
            for (page, text) in pages {
                let quality = quality_map.get(page).copied().unwrap_or(0.0);
                stmt.execute(params![
                    document_id,
                    *page as i64,
                    text,
                    text.chars().count() as i64,
                    quality,
                    parser_version
                ])
                .map_err(db_err)?;
            }
        }
        // Keep the disposable FTS5 index in the same transaction, so
        // canonical text and index can never diverge (SEARCH.md §5).
        super::search_index::replace_document_rows(&tx, document_id, pages)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }
    /// Load persisted per-page text ordered by page. Empty when the
    /// document was never indexed (or the stored index is incomplete —
    /// callers compare against the page count).
    pub fn get_page_texts(&self, document_id: &str) -> CoreResult<Vec<(u32, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT page, text FROM page_texts WHERE document_id=?1 ORDER BY page")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| {
                Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
    /// Per-page extraction quality scores ordered by page.
    pub fn get_page_qualities(&self, document_id: &str) -> CoreResult<Vec<(u32, f64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT page, quality FROM page_texts WHERE document_id=?1 ORDER BY page")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id], |r| {
                Ok((r.get::<_, i64>(0)? as u32, r.get::<_, f64>(1)?))
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }
    /// Library-wide search over titles/authors and indexed per-page text.
    /// Trashed documents are excluded. Title hits carry no page; text hits
    /// carry a page number and a snippet around the match.
    ///
    /// Stage 1 (SEARCH.md): FTS5 BM25 behind this unchanged signature.
    /// The legacy `LIKE` implementation remains as a fallback if the
    /// index query itself fails.
    pub fn search_library(&self, query: &str) -> CoreResult<Vec<LibrarySearchHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        match self.search_library_fts(q) {
            Ok(hits) => Ok(hits),
            Err(_) => self.search_library_like(q),
        }
    }

    fn search_library_fts(&self, q: &str) -> CoreResult<Vec<LibrarySearchHit>> {
        let Some(match_query) = super::search_index::build_match_query(q) else {
            return Ok(Vec::new());
        };
        let mut stmt = self
            .conn
            .prepare(
                "SELECT f.document_id, f.page, f.title, f.author,
                        snippet(search_fts, 4, '\u{E000}', '\u{E001}', '…', 16)
                 FROM search_fts f
                 JOIN documents d ON d.id = f.document_id
                 WHERE d.deleted_at_unix IS NULL AND search_fts MATCH ?1
                 ORDER BY bm25(search_fts, 0.0, 0.0, 5.0, 2.0, 1.0), d.last_opened_at DESC
                 LIMIT 100",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![match_query], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(db_err)?;
        let mut hits = Vec::new();
        for row in rows {
            let (document_id, page, title, author, snippet) = row.map_err(db_err)?;
            if page < 0 {
                hits.push(LibrarySearchHit {
                    snippet: if !title.is_empty() { title } else { author },
                    document_id,
                    page: None,
                });
            } else {
                hits.push(LibrarySearchHit {
                    snippet,
                    document_id,
                    page: Some(page as u32),
                });
            }
        }
        Ok(hits)
    }

    fn search_library_like(&self, query: &str) -> CoreResult<Vec<LibrarySearchHit>> {
        let q = query.trim();
        let pattern = format!("%{}%", escape_like(&q.to_lowercase()));
        let mut hits: Vec<LibrarySearchHit> = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, title, author FROM documents
                     WHERE deleted_at_unix IS NULL
                       AND (lower(COALESCE(title,'')) LIKE ?1 ESCAPE '\\'
                         OR lower(COALESCE(author,'')) LIKE ?1 ESCAPE '\\')
                     ORDER BY last_opened_at DESC LIMIT 50",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pattern], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })
                .map_err(db_err)?;
            for row in rows {
                let (id, title, author) = row.map_err(db_err)?;
                hits.push(LibrarySearchHit {
                    snippet: title.or(author).unwrap_or_default(),
                    document_id: id,
                    page: None,
                });
            }
        }
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT pt.document_id, pt.page, pt.text FROM page_texts pt
                     JOIN documents d ON d.id = pt.document_id
                     WHERE d.deleted_at_unix IS NULL AND lower(pt.text) LIKE ?1 ESCAPE '\\'
                     ORDER BY d.last_opened_at DESC, pt.page LIMIT 200",
                )
                .map_err(db_err)?;
            let rows = stmt
                .query_map(params![pattern], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)? as u32,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(db_err)?;
            for row in rows {
                if hits.len() >= 100 {
                    break;
                }
                let (document_id, page, text) = row.map_err(db_err)?;
                hits.push(LibrarySearchHit {
                    snippet: snippet_around(&text, q),
                    document_id,
                    page: Some(page),
                });
            }
        }
        Ok(hits)
    }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Whitespace-collapsed window of ±60 chars around the first
/// case-insensitive match, with ellipses where truncated.
fn snippet_around(text: &str, query: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.chars().flat_map(|c| c.to_lowercase()).collect();
    let needle: Vec<char> = query.chars().flat_map(|c| c.to_lowercase()).collect();
    let found = if needle.is_empty() || lower.len() != chars.len() {
        None
    } else {
        lower
            .windows(needle.len())
            .position(|window| window == needle.as_slice())
    };
    let Some(start) = found else {
        let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        return collapsed.chars().take(140).collect();
    };
    let from = start.saturating_sub(60);
    let to = (start + needle.len() + 60).min(chars.len());
    let window: String = chars[from..to].iter().collect();
    let collapsed = window.split_whitespace().collect::<Vec<_>>().join(" ");
    let prefix = if from > 0 { "…" } else { "" };
    let suffix = if to < chars.len() { "…" } else { "" };
    format!("{prefix}{collapsed}{suffix}")
}
