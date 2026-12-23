//! Per-page extracted text: storage, retrieval, and library search.

use super::schema::PARSER_VERSION;
use super::{Storage, db_err};
use hippo_core::*;
use rusqlite::{OptionalExtension, params};

/// Extraction-quality heuristic (0.0–1.0): saturating character-density
/// curve. The previous linear density/60 saturated only at ~3,000
/// chars/A4 page, so perfectly extracted sparse pages (figures, slides,
/// title pages) scored near zero and most real documents averaged low.
/// `1 - exp(-density/8)` credits any substantial text layer: ~500 chars
/// on A4 (density 10) scores ≈0.71, a full text page saturates at 1.0,
/// and only genuinely empty pages score 0. Density is still a proxy —
/// surfaced in the UI as stars + %.
pub fn extraction_quality(chars: usize, width_pt: f32, height_pt: f32) -> f64 {
    if chars == 0 {
        return 0.0;
    }
    let area = (width_pt as f64 * height_pt as f64).max(1.0);
    let density = chars as f64 / (area / 10_000.0); // chars per 10k pt²
    1.0 - (-density / 8.0).exp()
}

/// Density score discounted by unusable characters and scaled by
/// readability (adapted from archive1's multi-term gate):
/// - unusable weight: Private-Use/control chars count 1× (the
///   signature of CID fonts without a ToUnicode map, which extract
///   at full density as gibberish) and U+FFFD replacement chars
///   count 3× (decoder failures are stronger evidence of garbage);
/// - readable ratio: share of alphanumeric/whitespace characters
///   (CJK counts alphabetic, so non-space scripts are not penalized
///   the way a word-count term would penalize them), applied as a
///   0.65–1.0 factor so symbol soup scores below real text while
///   punctuation-heavy code stays near the density score.
pub fn extraction_quality_of(text: &str, width_pt: f32, height_pt: f32) -> f64 {
    let total = text.chars().count();
    if total == 0 {
        return 0.0;
    }
    let mut bad_weight = 0.0f64;
    let mut readable = 0usize;
    for c in text.chars() {
        if c == '\u{FFFD}' {
            bad_weight += 3.0;
        } else if (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
            || ('\u{E000}'..='\u{F8FF}').contains(&c)
        {
            bad_weight += 1.0;
        }
        if c.is_alphanumeric() || c.is_whitespace() {
            readable += 1;
        }
    }
    let usable = (1.0 - bad_weight / total as f64).clamp(0.0, 1.0);
    let readable_ratio = readable as f64 / total as f64;
    extraction_quality(total, width_pt, height_pt) * usable * (0.65 + 0.35 * readable_ratio)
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
    /// One page's persisted text, if that page was indexed.
    pub fn get_page_text(&self, document_id: &str, page: u32) -> CoreResult<Option<String>> {
        let row = self.conn.query_row(
            "SELECT text FROM page_texts WHERE document_id=?1 AND page=?2",
            params![document_id, page as i64],
            |r| r.get::<_, String>(0),
        );
        match row {
            Ok(t) => Ok(Some(t)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(db_err(e)),
        }
    }

    /// Number of persisted text rows for a document (startup scan:
    /// counting without loading every page's text).
    /// Parser version stamped on the stored page texts (all rows of a
    /// document share one version per save), or `None` when unindexed.
    /// Used to detect rows saved by an older parser (e.g. pptx-v1
    /// page-0 corpora) that need reindexing under the current scheme.
    pub fn page_texts_parser_version(&self, document_id: &str) -> CoreResult<Option<String>> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT parser_version FROM page_texts WHERE document_id = ?1 ORDER BY page LIMIT 1",
                params![document_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        Ok(v)
    }

    pub fn count_page_texts(&self, document_id: &str) -> CoreResult<usize> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM page_texts WHERE document_id = ?1",
                params![document_id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        Ok(n.max(0) as usize)
    }

    /// Replace the persisted OCR line boxes for one page (selection
    /// layer for scanned pages; words are not persisted — lines carry
    /// the joined text the layer needs).
    pub fn save_ocr_lines(
        &mut self,
        document_id: &str,
        page: u32,
        lines: &[hippo_core::OcrLine],
    ) -> CoreResult<()> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "DELETE FROM ocr_lines WHERE document_id=?1 AND page=?2",
            params![document_id, page],
        )
        .map_err(db_err)?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO ocr_lines (document_id, page, line_idx, x, y, width, height, text, confidence)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                )
                .map_err(db_err)?;
            for (i, line) in lines.iter().enumerate() {
                let r = &line.rect;
                stmt.execute(params![
                    document_id,
                    page,
                    i as i64,
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    line.text,
                    line.confidence,
                ])
                .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)
    }

    /// Persisted OCR lines for one page, in order (empty when none).
    pub fn get_ocr_lines(
        &self,
        document_id: &str,
        page: u32,
    ) -> CoreResult<Vec<hippo_core::OcrLine>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT x, y, width, height, text, confidence FROM ocr_lines
                 WHERE document_id=?1 AND page=?2 ORDER BY line_idx",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![document_id, page], |r| {
                Ok(hippo_core::OcrLine {
                    text: r.get(4)?,
                    confidence: r.get(5)?,
                    rect: hippo_core::NormalizedRect {
                        x: r.get(0)?,
                        y: r.get(1)?,
                        width: r.get(2)?,
                        height: r.get(3)?,
                    },
                    words: Vec::new(),
                })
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
    /// Library-wide search over titles/authors, indexed page text and
    /// created notes, with the Stage 2 query syntax (`search_query.rs`):
    /// bare terms, "exact phrases", AND/OR/NOT, `title:`/`author:` field
    /// filters, and `tag:`/`collection:`/`kind:` metadata filters.
    /// Trashed documents are excluded; results are reranked
    /// (BM25 base + title/phrase/recency boosts). Parse/translation
    /// errors are returned to the caller; FTS execution failures fall
    /// back to the legacy `LIKE` search.
    pub fn search_library(&self, query: &str) -> CoreResult<Vec<LibrarySearchHit>> {
        let q = query.trim();
        if q.is_empty() || !q.chars().any(|c| c.is_alphanumeric()) {
            return Ok(Vec::new());
        }
        let expr = super::search_query::parse_query(q).map_err(CoreError::Io)?;
        let translated = super::search_query::translate(&expr).map_err(CoreError::Io)?;
        let hits = match self.search_library_translated(&translated, None) {
            Ok(hits) => hits,
            Err(_) => return self.search_library_like(q),
        };
        if !hits.is_empty() {
            return Ok(hits);
        }
        // Typo tolerance (Stage 3): only as a fallback when the exact
        // query matched nothing, and only for plain term queries.
        if let Ok(fuzzy) = self.search_library_fuzzy(&expr, &translated)
            && !fuzzy.is_empty()
        {
            return Ok(fuzzy);
        }
        Ok(hits)
    }

    /// Facet counts (kinds / collections / tags) over the distinct
    /// documents and notes matching `query` — the same result set
    /// `search_library` surfaces (including its typo fallback), so
    /// counts always correspond to the displayed matches.
    pub fn search_facets(&self, query: &str) -> CoreResult<SearchFacets> {
        use rusqlite::types::Value;
        use std::collections::{BTreeMap, HashSet};
        let hits = self.search_library(query)?;
        let mut doc_ids: Vec<String> = Vec::new();
        let mut note_ids: HashSet<String> = HashSet::new();
        for hit in &hits {
            if hit.kind == "note" {
                note_ids.insert(hit.document_id.clone());
            } else if !doc_ids.contains(&hit.document_id) {
                doc_ids.push(hit.document_id.clone());
            }
        }
        let mut facets = SearchFacets {
            documents: doc_ids.len() as u64,
            notes: note_ids.len() as u64,
            ..Default::default()
        };
        if doc_ids.is_empty() {
            return Ok(facets);
        }
        let placeholders = doc_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let params: Vec<Value> = doc_ids.iter().map(|id| Value::Text(id.clone())).collect();

        // Kinds (legacy empty kinds derive from the original name).
        let mut kind_counts: BTreeMap<String, u64> = BTreeMap::new();
        {
            let sql = format!(
                "SELECT kind, original_name, page_count FROM documents WHERE id IN ({placeholders})"
            );
            let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params.iter().cloned()), |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(db_err)?;
            for row in rows {
                let (kind, original_name, page_count) = row.map_err(db_err)?;
                let parsed = match kind.as_str() {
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
                    _ => {
                        if page_count > 1 {
                            DocumentKind::Pdf
                        } else {
                            kind_for_path(std::path::Path::new(&original_name))
                        }
                    }
                };
                let name = match parsed {
                    DocumentKind::Pdf => "pdf",
                    DocumentKind::Markdown => "markdown",
                    DocumentKind::Text => "text",
                    DocumentKind::Code => "code",
                    DocumentKind::Image => "image",
                    DocumentKind::Word => "word",
                    DocumentKind::Csv => "csv",
                    DocumentKind::Xlsx => "xlsx",
                    DocumentKind::Pptx => "pptx",
                    DocumentKind::Epub => "epub",
                    DocumentKind::Html => "html",
                };
                *kind_counts.entry(name.to_string()).or_default() += 1;
            }
        }
        facets.kinds = kind_counts
            .into_iter()
            .map(|(name, count)| FacetCount { name, count })
            .collect();

        let grouped = |sql: String| -> CoreResult<Vec<FacetCount>> {
            let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(params.iter().cloned()), |r| {
                    Ok(FacetCount {
                        name: r.get(0)?,
                        count: r.get::<_, i64>(1)? as u64,
                    })
                })
                .map_err(db_err)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(db_err)?);
            }
            Ok(out)
        };
        facets.collections = grouped(format!(
            "SELECT c.name, COUNT(DISTINCT dc.document_id) FROM document_collections dc \
             JOIN collections c ON c.id = dc.collection_id \
             WHERE dc.document_id IN ({placeholders}) \
             GROUP BY c.name ORDER BY 2 DESC, c.name"
        ))?;
        facets.tags = grouped(format!(
            "SELECT t.name, COUNT(DISTINCT dt.document_id) FROM document_tags dt \
             JOIN tags t ON t.id = dt.tag_id \
             WHERE dt.document_id IN ({placeholders}) \
             GROUP BY t.name ORDER BY 2 DESC, t.name"
        ))?;
        Ok(facets)
    }

    fn search_library_translated(
        &self,
        translated: &super::search_query::TranslatedQuery,
        fts_override: Option<&str>,
    ) -> CoreResult<Vec<LibrarySearchHit>> {
        use rusqlite::types::Value;
        let effective_fts: Option<&str> = fts_override.or(translated.fts.as_deref());
        let has_fts = effective_fts.is_some();
        let snippet_sql = if has_fts {
            "snippet(search_fts, 6, '\u{E000}', '\u{E001}', '…', 16)"
        } else {
            "substr(f.body, 1, 180)"
        };
        let rank_sql = if has_fts {
            "bm25(search_fts, 0.0, 0.0, 0.0, 0.0, 5.0, 2.0, 1.0)"
        } else {
            "0.0"
        };
        let mut sql = format!(
            "SELECT f.document_id, f.page, f.origin, f.title, f.author,
                    {snippet_sql}, {rank_sql},
                    COALESCE(d.last_opened_at, 0) AS doc_opened,
                    (SELECT updated_at FROM notes n WHERE n.id = f.document_id) AS note_updated,
                    c.char_start, c.char_end
             FROM search_fts f
             LEFT JOIN documents d ON d.id = f.document_id
             LEFT JOIN chunks c ON c.document_id = f.document_id AND c.chunk_id = f.chunk_id AND f.chunk_id <> ''
             WHERE (f.origin = 'note' OR d.deleted_at_unix IS NULL)"
        );
        let mut sql_params: Vec<Value> = Vec::new();
        if let Some(fts) = effective_fts {
            sql.push_str(" AND search_fts MATCH ?");
            sql_params.push(Value::Text(fts.to_string()));
        }
        for (fragment, params) in &translated.predicates {
            sql.push_str(&format!(" AND {fragment}"));
            sql_params.extend(params.iter().cloned());
        }
        if has_fts {
            sql.push_str(
                " ORDER BY bm25(search_fts, 0.0, 0.0, 0.0, 0.0, 5.0, 2.0, 1.0) ASC,                  COALESCE(note_updated, doc_opened, 0) DESC LIMIT 200",
            );
        } else {
            sql.push_str(" ORDER BY COALESCE(note_updated, doc_opened, 0) DESC LIMIT 200");
        }
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(sql_params), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, f64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, Option<i64>>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, Option<i64>>(10)?,
                ))
            })
            .map_err(db_err)?;
        struct RawHit {
            document_id: String,
            page: i64,
            origin: String,
            title: String,
            author: String,
            snippet: String,
            rank: f64,
            recency: i64,
            score: f64,
            char_start: Option<u32>,
            char_end: Option<u32>,
        }
        let now = super::now_secs();
        let mut raw_hits: Vec<RawHit> = Vec::new();
        for row in rows {
            let (
                document_id,
                page,
                origin,
                title,
                author,
                snippet,
                rank,
                doc_opened,
                note_updated,
                char_start,
                char_end,
            ) = row.map_err(db_err)?;
            let recency = note_updated.unwrap_or(doc_opened);
            // BM25 here is lower-is-better (negative); logistic map to (0, 1].
            let base = if has_fts {
                1.0 / (1.0 + rank.exp())
            } else {
                0.5
            };
            let title_lower = title.to_lowercase();
            let title_bonus = if translated
                .bare_terms
                .iter()
                .any(|t| title_lower.contains(&t.to_lowercase()))
            {
                0.5
            } else {
                0.0
            };
            let plain_snippet: String = snippet
                .chars()
                .filter(|c| *c != '\u{E000}' && *c != '\u{E001}')
                .collect();
            let phrase_bonus = if translated.phrases.iter().any(|ph| {
                let needle = ph.to_lowercase();
                plain_snippet.to_lowercase().contains(&needle) || title_lower.contains(&needle)
            }) {
                0.25
            } else {
                0.0
            };
            let age_days = ((now - recency).max(0) / 86_400) as f64;
            let recency_bonus = 0.1 / (1.0 + age_days / 30.0);
            raw_hits.push(RawHit {
                document_id,
                page,
                origin,
                title,
                author,
                snippet,
                rank,
                recency,
                score: base + title_bonus + phrase_bonus + recency_bonus,
                char_start: char_start.filter(|v| *v >= 0).map(|v| v as u32),
                char_end: char_end.filter(|v| *v >= 0).map(|v| v as u32),
            });
        }
        raw_hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.rank
                        .partial_cmp(&b.rank)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| b.recency.cmp(&a.recency))
        });
        raw_hits.truncate(100);
        Ok(raw_hits
            .into_iter()
            .map(|h| {
                let is_note = h.origin == "note";
                let (snippet, page, title) = if is_note {
                    (h.snippet, Some(0u32), Some(h.title.clone()))
                } else if h.page < 0 {
                    let display = if !h.title.is_empty() {
                        h.title.clone()
                    } else {
                        h.author.clone()
                    };
                    (display.clone(), None, Some(display))
                } else {
                    (h.snippet, Some(h.page as u32), None)
                };
                LibrarySearchHit {
                    document_id: h.document_id,
                    page,
                    snippet,
                    char_start: if h.origin == "note" {
                        None
                    } else {
                        h.char_start
                    },
                    char_end: if h.origin == "note" { None } else { h.char_end },
                    kind: h.origin,
                    title,
                    score: (h.score * 1000.0).round() / 1000.0,
                }
            })
            .collect())
    }

    /// Stage 3 typo fallback: expand each bare term to vocabulary words
    /// within bounded edit distance (found via the trigram table) and
    /// re-run. Only invoked when the exact query matched nothing.
    fn search_library_fuzzy(
        &self,
        expr: &super::search_query::Expr,
        translated: &super::search_query::TranslatedQuery,
    ) -> CoreResult<Vec<LibrarySearchHit>> {
        let Some(terms) = super::search_query::simple_terms(expr) else {
            return Ok(Vec::new());
        };
        if terms.iter().any(|t| t.chars().count() < 4) {
            return Ok(Vec::new());
        }
        let mut frags: Vec<String> = Vec::new();
        for term in &terms {
            let corrections = self.fuzzy_corrections(term)?;
            if corrections.is_empty() {
                return Ok(Vec::new());
            }
            frags.push(
                corrections
                    .iter()
                    .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" OR "),
            );
        }
        let fts = frags
            .iter()
            .map(|f| format!("({f})"))
            .collect::<Vec<_>>()
            .join(" AND ");
        let mut hits = self.search_library_translated(translated, Some(&fts))?;
        for hit in &mut hits {
            hit.score = (hit.score * 0.8 * 1000.0).round() / 1000.0;
        }
        Ok(hits)
    }

    fn fuzzy_corrections(&self, term: &str) -> CoreResult<Vec<String>> {
        use std::collections::BTreeMap;
        let allowed = if term.chars().count() >= 7 { 2 } else { 1 };
        let term_lower = term.to_lowercase();
        let tri_query = format!("\"{}\"", term.replace('"', "\"\""));
        let mut stmt = self
            .conn
            .prepare("SELECT body FROM search_tri WHERE search_tri MATCH ?1 LIMIT 500")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![tri_query], |r| r.get::<_, String>(0))
            .map_err(db_err)?;
        let mut found: BTreeMap<(usize, String), ()> = BTreeMap::new();
        for row in rows {
            let body = row.map_err(db_err)?;
            for word in super::search_query::tokens_of(&body) {
                let lower = word.to_lowercase();
                if lower == term_lower {
                    continue;
                }
                let dist = super::search_query::edit_distance(&lower, &term_lower, allowed);
                if dist <= allowed {
                    found.insert((dist, word), ());
                }
            }
        }
        Ok(found.into_keys().map(|(_, w)| w).take(8).collect())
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
                    kind: "document".to_string(),
                    title: None,
                    score: 0.0,
                    char_start: None,
                    char_end: None,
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
                    kind: "document".to_string(),
                    title: None,
                    score: 0.0,
                    char_start: None,
                    char_end: None,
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
