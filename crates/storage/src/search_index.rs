//! FTS5 library search index (Stage 1 of `docs/SEARCH.md`; query syntax
//! and reranking are Stage 2 in `search_query.rs`).
//!
//! Layout (Stage 3): one metadata row per document (`page = -1`,
//! title/author, empty body) plus one row per extracted *chunk*
//! (empty title/author, body = chunk text, `chunk_id` set), all with
//! `origin = 'document'`; plus one row per created note
//! (`origin = 'note'`, page 0, title + body). Chunk rows also land in
//! the trigram companion table (`search_tri`) for typo tolerance, and
//! chunk provenance (page + char offsets) in the `chunks` table. The
//! split keeps title hits (`page: None`) and chunk hits cleanly
//! separate, and makes documents searchable by title/author before
//! they have ever been opened/indexed.
//!
//! The index is disposable: it is populated in the same transaction
//! as `page_texts` and can be rebuilt deterministically from
//! `documents` + `page_texts` via [`Storage::rebuild_search_index`].

use super::{Storage, db_err};
use hippo_core::*;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// Sentinel `page` value for the per-document metadata row.
pub(crate) const METADATA_PAGE: i64 = -1;

fn document_meta(
    conn: &Connection,
    document_id: &str,
) -> CoreResult<Option<(Option<String>, Option<String>)>> {
    conn.query_row(
        "SELECT title, author FROM documents WHERE id=?1",
        params![document_id],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
            ))
        },
    )
    .optional()
    .map_err(db_err)
}

fn insert_metadata_row(
    conn: &Connection,
    document_id: &str,
    title: &Option<String>,
    author: &Option<String>,
) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO search_fts (document_id, page, origin, chunk_id, title, author, body) VALUES (?1, ?2, 'document', '', ?3, ?4, '')",
        params![document_id, METADATA_PAGE, title.as_deref().unwrap_or(""), author.as_deref().unwrap_or("")],
    )
    .map_err(db_err)?;
    Ok(())
}

fn insert_chunk_row(
    conn: &Connection,
    document_id: &str,
    chunk: &super::chunks::Chunk,
) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO search_fts (document_id, page, origin, chunk_id, title, author, body) VALUES (?1, ?2, 'document', ?3, '', '', ?4)",
        params![document_id, chunk.page as i64, chunk.chunk_id, chunk.text],
    )
    .map_err(db_err)?;
    conn.execute(
        "INSERT INTO search_tri (document_id, page, origin, chunk_id, body) VALUES (?1, ?2, 'document', ?3, ?4)",
        params![document_id, chunk.page as i64, chunk.chunk_id, chunk.text],
    )
    .map_err(db_err)?;
    conn.execute(
        "INSERT INTO chunks (document_id, chunk_id, page, char_start, char_end, heading) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            document_id,
            chunk.chunk_id,
            chunk.page as i64,
            chunk.char_start as i64,
            chunk.char_end as i64,
            chunk.heading
        ],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Refresh just the metadata row (title/author changed). No-op when
/// the document row does not exist.
pub(crate) fn refresh_metadata_row(conn: &Connection, document_id: &str) -> CoreResult<()> {
    let Some((title, author)) = document_meta(conn, document_id)? else {
        return Ok(());
    };
    conn.execute(
        "DELETE FROM search_fts WHERE document_id=?1 AND page=?2",
        params![document_id, METADATA_PAGE],
    )
    .map_err(db_err)?;
    insert_metadata_row(conn, document_id, &title, &author)
}

/// Replace all FTS rows for one document inside an existing
/// transaction. `pages` are the texts just stored in `page_texts`.
pub(crate) fn replace_document_rows(
    tx: &Transaction<'_>,
    document_id: &str,
    pages: &[(u32, String)],
) -> CoreResult<usize> {
    let meta = document_meta(tx, document_id)?;
    tx.execute(
        "DELETE FROM search_fts WHERE document_id=?1 AND origin='document'",
        params![document_id],
    )
    .map_err(db_err)?;
    tx.execute(
        "DELETE FROM search_tri WHERE document_id=?1 AND origin='document'",
        params![document_id],
    )
    .map_err(db_err)?;
    tx.execute(
        "DELETE FROM chunks WHERE document_id=?1",
        params![document_id],
    )
    .map_err(db_err)?;
    let mut chunk_count = 0usize;
    if let Some((title, author)) = meta {
        insert_metadata_row(tx, document_id, &title, &author)?;
        for chunk in super::chunks::chunk_pages(document_id, pages) {
            insert_chunk_row(tx, document_id, &chunk)?;
            chunk_count += 1;
        }
    }
    Ok(chunk_count)
}

/// Insert (or replace) the single FTS row for a created note.
pub(crate) fn replace_note_row(
    conn: &Connection,
    note_id: &str,
    title: &str,
    body: &str,
) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM search_fts WHERE document_id=?1 AND origin='note'",
        params![note_id],
    )
    .map_err(db_err)?;
    conn.execute(
        "DELETE FROM search_tri WHERE document_id=?1 AND origin='note'",
        params![note_id],
    )
    .map_err(db_err)?;
    conn.execute(
        "INSERT INTO search_fts (document_id, page, origin, chunk_id, title, author, body) VALUES (?1, 0, 'note', '', ?2, '', ?3)",
        params![note_id, title, body],
    )
    .map_err(db_err)?;
    conn.execute(
        "INSERT INTO search_tri (document_id, page, origin, chunk_id, body) VALUES (?1, 0, 'note', '', ?2)",
        params![note_id, body],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Remove a note's FTS rows (hard delete / rebuild).
pub(crate) fn delete_note_rows(conn: &Connection, note_id: &str) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM search_fts WHERE document_id=?1 AND origin='note'",
        params![note_id],
    )
    .map_err(db_err)?;
    conn.execute(
        "DELETE FROM search_tri WHERE document_id=?1 AND origin='note'",
        params![note_id],
    )
    .map_err(db_err)?;
    Ok(())
}

impl Storage {
    /// Rebuild the FTS5 index from `documents` + `page_texts`.
    /// `None` rebuilds the whole library; `Some(id)` rebuilds one
    /// document. Returns the number of FTS rows written.
    pub fn rebuild_search_index(&mut self, document_id: Option<&str>) -> CoreResult<u64> {
        let ids: Vec<String> = match document_id {
            Some(id) => vec![id.to_string()],
            None => {
                let mut stmt = self
                    .conn
                    .prepare("SELECT id FROM documents")
                    .map_err(db_err)?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(db_err)?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.map_err(db_err)?);
                }
                out
            }
        };
        let tx = self.conn.transaction().map_err(db_err)?;
        let mut written: u64 = 0;
        for id in &ids {
            let pages: Vec<(u32, String)> = {
                let mut stmt = tx
                    .prepare("SELECT page, text FROM page_texts WHERE document_id=?1 ORDER BY page")
                    .map_err(db_err)?;
                let rows = stmt
                    .query_map(params![id], |r| {
                        Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))
                    })
                    .map_err(db_err)?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.map_err(db_err)?);
                }
                out
            };
            let had_meta = document_meta(&tx, id)?.is_some();
            let chunk_count = replace_document_rows(&tx, id, &pages)?;
            if had_meta {
                written += 1 + chunk_count as u64;
            }
        }
        // Notes rows: full rebuild refreshes all of them; a single-id
        // rebuild for a note id refreshes just that note.
        match document_id {
            None => {
                tx.execute("DELETE FROM search_fts WHERE origin='note'", [])
                    .map_err(db_err)?;
                let notes: Vec<(String, String, String)> = {
                    let mut stmt = tx
                        .prepare("SELECT id, title, body FROM notes")
                        .map_err(db_err)?;
                    let rows = stmt
                        .query_map([], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                            ))
                        })
                        .map_err(db_err)?;
                    let mut out = Vec::new();
                    for row in rows {
                        out.push(row.map_err(db_err)?);
                    }
                    out
                };
                for (note_id, title, body) in &notes {
                    replace_note_row(&tx, note_id, title, body)?;
                    written += 1;
                }
            }
            Some(id) => {
                let note = tx
                    .query_row(
                        "SELECT title, body FROM notes WHERE id=?1",
                        params![id],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()
                    .map_err(db_err)?;
                if let Some((title, body)) = note {
                    replace_note_row(&tx, id, &title, &body)?;
                    written += 1;
                }
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(written)
    }

    /// Opportunistic upgrade path: a pre-FTS5 database has
    /// `page_texts`/`documents` but an empty index. Rebuild once.
    pub(crate) fn rebuild_search_index_if_empty(&mut self) -> CoreResult<()> {
        let fts_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM search_fts", [], |r| r.get(0))
            .map_err(db_err)?;
        let chunk_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .map_err(db_err)?;
        let text_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM page_texts", [], |r| r.get(0))
            .map_err(db_err)?;
        if fts_count > 0 && (chunk_count > 0 || text_count == 0) {
            return Ok(());
        }
        let doc_count: i64 = self
            .conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM documents) + (SELECT COUNT(*) FROM notes)
                 + CASE WHEN (SELECT COUNT(*) FROM chunks) = 0
                        AND (SELECT COUNT(*) FROM page_texts) > 0 THEN 1 ELSE 0 END",
                [],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if doc_count > 0 {
            self.rebuild_search_index(None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippo_core::{DocumentInfo, DocumentKind};

    fn sample(db: &mut Storage, hash_seed: &str, title: &str, author: &str) -> String {
        let info = DocumentInfo {
            id: format!("/tmp/{hash_seed}.pdf"),
            title: Some(title.into()),
            author: Some(author.into()),
            page_count: 2,
            page_sizes: vec![],
            needs_password: false,
            source_path: Some(format!("/tmp/{hash_seed}.pdf").into()),
            kind: DocumentKind::Pdf,
        };
        db.upsert_document(
            &info,
            &hash_seed.repeat(32),
            &format!("{hash_seed}.pdf"),
            Some(4),
        )
        .unwrap()
    }

    fn result_tuples(hits: &[LibrarySearchHit]) -> Vec<(String, Option<u32>, String)> {
        hits.iter()
            .map(|h| (h.document_id.clone(), h.page, h.snippet.clone()))
            .collect()
    }

    #[test]
    fn fts_title_searchable_before_indexing_and_body_after() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Consciousness Studies", "Ada");
        // Never opened/indexed: title + author still find it.
        let by_title = db.search_library("studies").unwrap();
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].page, None);
        let by_author = db.search_library("ada").unwrap();
        assert_eq!(by_author.len(), 1);
        assert_eq!(by_author[0].page, None);
        // After extraction the body is searchable (porter stemming:
        // "conscious" matches "consciousness").
        db.save_page_texts(&id, &[(0, "Levels of consciousness vary.".into())], &[])
            .unwrap();
        // "conscious" stems into both the title ("Consciousness
        // Studies") and the page body: expect a title hit and a
        // page hit for the same document.
        let by_body = db.search_library("CONSCIOUS").unwrap();
        let page_hit = by_body.iter().find(|h| h.page == Some(0)).unwrap();
        assert!(page_hit.snippet.contains("consciousness"));
    }

    #[test]
    fn fts_rebuild_is_deterministic() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Sample", "Ada");
        db.save_page_texts(
            &id,
            &[
                (0, "Alpha beta gamma delta epsilon zeta.".into()),
                (1, "Beta again with different words here.".into()),
            ],
            &[],
        )
        .unwrap();
        let before = result_tuples(&db.search_library("beta").unwrap());
        assert!(!before.is_empty());
        db.conn.execute("DELETE FROM search_fts", []).unwrap();
        assert!(db.search_library("beta").unwrap().is_empty());
        let written = db.rebuild_search_index(None).unwrap();
        assert_eq!(written, 3); // 1 metadata + 2 pages
        let after = result_tuples(&db.search_library("beta").unwrap());
        assert_eq!(before, after);
    }

    #[test]
    fn fts_resave_replaces_rows_and_delete_cleans_up() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Sample", "Ada");
        db.save_page_texts(&id, &[(0, "alpha unicorn text".into())], &[])
            .unwrap();
        assert_eq!(db.search_library("unicorn").unwrap().len(), 1);
        db.save_page_texts(&id, &[(0, "beta replaced text".into())], &[])
            .unwrap();
        assert!(db.search_library("unicorn").unwrap().is_empty());
        assert_eq!(db.search_library("replaced").unwrap().len(), 1);
        // Trash hides, restore brings back, hard delete removes rows.
        db.trash_document(&id).unwrap();
        assert!(db.search_library("replaced").unwrap().is_empty());
        db.restore_document(&id).unwrap();
        assert_eq!(db.search_library("replaced").unwrap().len(), 1);
        db.delete_document(&id).unwrap();
        let remaining: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE document_id=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 0);
        assert!(db.search_library("replaced").unwrap().is_empty());
    }

    #[test]
    fn fts_ranks_repeated_term_first() {
        let mut db = Storage::in_memory().unwrap();
        let sparse = sample(&mut db, "a", "Sparse", "Ada");
        let dense = sample(&mut db, "b", "Dense", "Ada");
        let filler = "common words fill this page with ordinary prose today";
        db.save_page_texts(&sparse, &[(0, format!("quixotic {filler}"))], &[])
            .unwrap();
        db.save_page_texts(
            &dense,
            &[(
                0,
                format!("quixotic quixotic quixotic quixotic quixotic {filler}"),
            )],
            &[],
        )
        .unwrap();
        let hits = db.search_library("quixotic").unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].document_id, dense);
    }

    #[test]
    fn trigram_tokenizer_availability_probe() {
        // SEARCH.md Stage-1 spike: Stage 3 fuzzy needs this. If the
        // bundled SQLite lacks trigram, this test failing is the
        // signal to use the LIKE fallback for fuzzy candidates.
        let db = Storage::in_memory().unwrap();
        db.conn
            .execute_batch(
                "CREATE VIRTUAL TABLE temp.trigram_probe USING fts5(x, tokenize='trigram');",
            )
            .expect("bundled SQLite should provide the trigram tokenizer");
    }

    /// Perf spike (SEARCH.md Stage 1 exit gate): 1k documents x 5
    /// pages, search latency must stay well under the 200 ms budget.
    /// Run explicitly:
    /// `cargo test -p hippo-storage search_perf -- --ignored --nocapture`
    #[test]
    #[ignore = "perf spike; run manually"]
    fn search_perf_1k_docs() {
        let mut db = Storage::in_memory().unwrap();
        let start = std::time::Instant::now();
        for d in 0..1000 {
            let id = sample(&mut db, &format!("d{d:04}"), "Synthetic", "Ada");
            let pages: Vec<(u32, String)> = (0..5)
                .map(|p| {
                    (
                        p,
                        format!(
                            "document {d} page {p} lorem ipsum dolor sit amet \
                             antecedent remarkable vocabulary filler text"
                        ),
                    )
                })
                .collect();
            db.save_page_texts(&id, &pages, &[]).unwrap();
        }
        eprintln!("indexed 1000 docs x 5 pages in {:?}", start.elapsed());
        for query in ["antecedent", "remarkable", "synthetic"] {
            let t = std::time::Instant::now();
            let hits = db.search_library(query).unwrap();
            eprintln!("query {query:?}: {} hits in {:?}", hits.len(), t.elapsed());
        }
    }

    #[test]
    fn stage2_phrase_or_not_and_text_fields() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Consciousness Studies", "Ada");
        db.save_page_texts(
            &id,
            &[
                (
                    0,
                    "Levels of consciousness vary greatly. Alpha beta gamma.".into(),
                ),
                (1, "Nothing relevant here.".into()),
            ],
            &[],
        )
        .unwrap();
        // Exact phrase.
        let hits = db.search_library("\"levels of consciousness\"").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, Some(0));
        // OR across body terms.
        let hits = db.search_library("consciousness OR alpha").unwrap();
        assert!(hits.iter().any(|h| h.page == Some(0)));
        // NOT removes the vary page, title hit survives.
        let hits = db.search_library("consciousness NOT vary").unwrap();
        assert!(hits.iter().all(|h| h.page != Some(0)));
        assert!(hits.iter().any(|h| h.page.is_none()));
        // title:/author: column filters.
        let hits = db.search_library("title:studies").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, None);
        let hits = db.search_library("author:ada").unwrap();
        assert_eq!(hits.len(), 1);
        // Unknown fields are errors, never silently passed through.
        let err = db.search_library("foo:bar").unwrap_err();
        assert!(err.to_string().contains("unknown search field"), "{err}");
        // No-token queries stay empty (Stage 1 behaviour).
        assert!(db.search_library("%").unwrap().is_empty());
    }

    #[test]
    fn stage2_metadata_filters() {
        let mut db = Storage::in_memory().unwrap();
        let a = sample(&mut db, "a", "Alpha Doc", "Ada");
        let b = sample(&mut db, "b", "Beta Doc", "Bob");
        for id in [&a, &b] {
            db.save_page_texts(id, &[(0, "commonword here".into())], &[])
                .unwrap();
        }
        db.create_tag("t1", "exam").unwrap();
        db.add_tag_to_document(&a, "t1").unwrap();
        db.create_collection("c1", "Study").unwrap();
        db.add_document_to_collection(&b, "c1").unwrap();

        let hits = db.search_library("commonword tag:exam").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document_id, a);
        let hits = db.search_library("commonword collection:study").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document_id, b);
        let hits = db.search_library("commonword kind:pdf").unwrap();
        assert_eq!(hits.len(), 2);
        assert!(
            db.search_library("commonword kind:image")
                .unwrap()
                .is_empty()
        );
        // Metadata-only query (no MATCH) still finds tagged docs.
        let hits = db.search_library("tag:exam").unwrap();
        assert!(hits.iter().any(|h| h.document_id == a));
    }

    #[test]
    fn stage2_notes_join_fts() {
        let mut db = Storage::in_memory().unwrap();
        db.create_note("n1", "# Shopping\n\nquixotic supplies")
            .unwrap();
        let hits = db.search_library("quixotic").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "note");
        assert_eq!(hits[0].page, Some(0));
        assert_eq!(hits[0].title.as_deref(), Some("Shopping"));
        // kind:note narrows to notes; kind:pdf excludes them.
        assert_eq!(db.search_library("kind:note quixotic").unwrap().len(), 1);
        assert!(db.search_library("kind:pdf quixotic").unwrap().is_empty());
        // Save replaces the indexed body.
        db.save_note("n1", "# Shopping\n\nordinary supplies", 1, 0)
            .unwrap();
        assert!(db.search_library("quixotic").unwrap().is_empty());
        assert_eq!(db.search_library("ordinary").unwrap().len(), 1);
        // Delete removes the rows.
        db.delete_note("n1").unwrap();
        assert!(db.search_library("ordinary").unwrap().is_empty());
    }

    #[test]
    fn stage2_rerank_title_bonus_wins() {
        let mut db = Storage::in_memory().unwrap();
        let titled = sample(&mut db, "a", "Quixotic Studies", "Ada");
        let body_doc = sample(&mut db, "b", "Plain", "Bob");
        db.save_page_texts(&titled, &[(0, "filler words here today".into())], &[])
            .unwrap();
        db.save_page_texts(
            &body_doc,
            &[(
                0,
                "quixotic quixotic quixotic quixotic quixotic filler words".into(),
            )],
            &[],
        )
        .unwrap();
        let hits = db.search_library("quixotic").unwrap();
        assert_eq!(hits[0].document_id, titled);
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn v5_migration_recreates_fts_chunks_and_rebuilds() {
        let path = std::env::temp_dir().join("hippo-fts-v4-migration-test.db");
        let _ = std::fs::remove_file(&path);
        {
            let mut db = Storage::open(&path).unwrap();
            let id = sample(&mut db, "a", "Sample", "Ada");
            db.save_page_texts(&id, &[(0, "antecedent remarkable page".into())], &[])
                .unwrap();
        }
        // Downgrade: old 5-column FTS table + user_version 3.
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP TABLE search_fts;
                 CREATE VIRTUAL TABLE search_fts USING fts5(
                    document_id UNINDEXED, page UNINDEXED, title, author, body,
                    tokenize='porter unicode61');
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        }
        let db = Storage::open(&path).unwrap();
        let version: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::schema::SCHEMA_VERSION);
        let hits = db.search_library("remarkable").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "document");
        assert!(hits[0].char_start.is_some() && hits[0].char_end.is_some());
        let chunk_count: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .unwrap();
        assert!(chunk_count >= 1);
        let _ = std::fs::remove_file(&path);
    }

    /// Perf spike at the TODO 6.3 budget scale: 10k documents x 2 pages.
    /// Run explicitly:
    /// `cargo test -p hippo-storage search_perf_10k -- --ignored --nocapture`
    #[test]
    #[ignore = "perf spike; run manually"]
    fn search_perf_10k_docs() {
        let mut db = Storage::in_memory().unwrap();
        let start = std::time::Instant::now();
        for d in 0..10_000u32 {
            let id = sample(&mut db, &format!("d{d:05}"), "Synthetic", "Ada");
            let pages: Vec<(u32, String)> = (0..2)
                .map(|p| {
                    (
                        p,
                        format!(
                            "document {d} page {p} lorem ipsum dolor sit amet \
                             antecedent remarkable vocabulary filler text"
                        ),
                    )
                })
                .collect();
            db.save_page_texts(&id, &pages, &[]).unwrap();
        }
        eprintln!("indexed 10000 docs x 2 pages in {:?}", start.elapsed());
        for query in ["antecedent", "remarkable", "synthetic", "title:synthetic"] {
            let t = std::time::Instant::now();
            let hits = db.search_library(query).unwrap();
            eprintln!("query {query:?}: {} hits in {:?}", hits.len(), t.elapsed());
        }
    }

    #[test]
    fn stage3_typo_tolerance_fallback() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Sample", "Ada");
        db.save_page_texts(
            &id,
            &[(0, "Levels of consciousness vary greatly.".into())],
            &[],
        )
        .unwrap();
        // Exact query misses (typo), trigram+edit-distance fallback hits.
        let hits = db.search_library("consciousnes").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, Some(0));
        assert!(hits[0].score > 0.0);
        // Short terms never fuzzy-expand (and prefix search above misses them).
        assert!(db.search_library("zzq").unwrap().is_empty());
        // Distant non-words still miss.
        assert!(db.search_library("zebraxylophone").unwrap().is_empty());
    }

    #[test]
    fn stage3_hits_carry_chunk_char_provenance() {
        let mut db = Storage::in_memory().unwrap();
        let id = sample(&mut db, "a", "Sample", "Ada");
        let page0 = "Intro paragraph one is here.\n\nThe remarkable antecedent appears in this second paragraph block.";
        db.save_page_texts(&id, &[(0, page0.to_string())], &[])
            .unwrap();
        let hits = db.search_library("antecedent").unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.page, Some(0));
        let (start, end) = (hit.char_start.unwrap(), hit.char_end.unwrap());
        let slice: String = page0
            .chars()
            .skip(start as usize)
            .take((end - start) as usize)
            .collect();
        assert!(slice.contains("antecedent"), "slice: {slice}");
        // Both short paragraphs fit one 1200-char chunk starting at 0.
        assert_eq!(start, 0, "slice: {slice}");
    }

    /// Stage 3 retrieval eval harness (SEARCH.md §8): synthetic corpus
    /// with known relevant sets; reports recall@5/@10, MRR and per-query
    /// latency. Manual run:
    /// `cargo test -p hippo-storage search_eval_harness -- --ignored --nocapture`
    #[test]
    #[ignore = "eval harness; run manually"]
    fn search_eval_harness() {
        // Deterministic pseudo-text: LCG over a fixed vocabulary.
        let vocab = [
            "alpha", "bravo", "cedar", "delta", "ember", "fjord", "granite", "harbor", "indigo",
            "juniper", "kindle", "lagoon", "marble", "nectar", "onyx", "prairie", "quartz",
            "rowan", "saffron", "tundra", "umbra", "velvet", "willow", "xenon", "yonder", "zephyr",
            "amber", "birch", "cinder", "dune",
        ];
        let mut state: u64 = 0x5eed_1234_5678_9abc;
        let next_word = |state: &mut u64| -> &'static str {
            *state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            vocab[((*state >> 33) as usize) % vocab.len()]
        };
        // 200 docs x 3 pages; every 10th doc also plants group term g{j}
        // (10 groups x 3 docs each share a planted marker for recall math:
        // docs g, g+50, g+100 where g in 0..10 step 10 → use doc%50 in 0..10?
        // Simpler: docs where (doc % 50) < 10 plant marker{m = doc%50};
        // each marker is in exactly 4 docs (doc, doc+50, doc+100, doc+150).
        let mut db = Storage::in_memory().unwrap();
        let mut doc_ids: Vec<String> = Vec::new();
        for d in 0..200u32 {
            let id = sample(&mut db, &format!("e{d:03}"), &format!("Doc {d}"), "Ada");
            let marker: Option<String> = if (d % 50) < 10 {
                Some(format!("marker{}", d % 50))
            } else {
                None
            };
            let mut pages: Vec<(u32, String)> = Vec::new();
            for p in 0..3u32 {
                let mut paras: Vec<String> = Vec::new();
                for _ in 0..4 {
                    let words: Vec<&str> = (0..18).map(|_| next_word(&mut state)).collect();
                    paras.push(words.join(" "));
                }
                if p == 1
                    && let Some(m) = &marker
                {
                    paras.push(format!("the {m} passage dwells here"));
                }
                pages.push((p, paras.join("\n\n")));
            }
            db.save_page_texts(&id, &pages, &[]).unwrap();
            doc_ids.push(id);
        }
        // Relevant sets by construction.
        let relevant_for = |m: u32| -> Vec<String> {
            doc_ids
                .iter()
                .enumerate()
                .filter(|(i, _)| (*i as u32 % 50) == m)
                .map(|(_, id)| id.clone())
                .collect()
        };
        let mut recall5_sum = 0.0;
        let mut recall10_sum = 0.0;
        let mut mrr_sum = 0.0;
        let mut queries = 0u32;
        let mut total_latency = std::time::Duration::ZERO;
        for m in 0..10u32 {
            for query in [format!("marker{m}"), format!("\"marker{m} passage\"")] {
                let relevant = relevant_for(m);
                let t = std::time::Instant::now();
                let hits = db.search_library(&query).unwrap();
                total_latency += t.elapsed();
                queries += 1;
                let top = |k: usize| -> f64 {
                    let got: std::collections::HashSet<&str> = hits
                        .iter()
                        .take(k)
                        .map(|h| h.document_id.as_str())
                        .collect();
                    let hit_count = relevant
                        .iter()
                        .filter(|id| got.contains(id.as_str()))
                        .count();
                    hit_count as f64 / relevant.len() as f64
                };
                recall5_sum += top(5);
                recall10_sum += top(10);
                let rank = hits
                    .iter()
                    .position(|h| relevant.contains(&h.document_id))
                    .map(|pos| 1.0 / (pos as f64 + 1.0))
                    .unwrap_or(0.0);
                mrr_sum += rank;
                eprintln!(
                    "q={query:?} hits={} recall@5={:.2} recall@10={:.2} rr={:.2} {:?}",
                    hits.len(),
                    top(5),
                    top(10),
                    rank,
                    t.elapsed()
                );
            }
        }
        let recall5 = recall5_sum / queries as f64;
        let recall10 = recall10_sum / queries as f64;
        let mrr = mrr_sum / queries as f64;
        eprintln!(
            "EVAL: queries={queries} recall@5={recall5:.3} recall@10={recall10:.3} MRR={mrr:.3} avg_latency={:?}",
            total_latency / queries
        );
        assert!(recall10 >= 0.9, "recall@10 {recall10}");
        assert!(mrr >= 0.8, "MRR {mrr}");
    }

    #[test]
    fn legacy_database_rebuilds_index_on_open() {
        // Simulate a pre-FTS5 database: rows in documents/page_texts,
        // empty search_fts. Reopening must rebuild opportunistically.
        let path = std::env::temp_dir().join("hippo-fts-legacy-test.db");
        let _ = std::fs::remove_file(&path);
        {
            let db = Storage::open(&path).unwrap();
            db.conn
                .execute(
                    "INSERT INTO documents (id, content_hash, title, author, original_name, page_count, created_at, last_opened_at)
                     VALUES ('legacy', 'legacy', 'Legacy Doc', 'Ada', 'legacy.pdf', 1, 1, 1)",
                    [],
                )
                .unwrap();
            db.conn
                .execute(
                    "INSERT INTO page_texts (document_id, page, text, char_count, quality, parser_version)
                     VALUES ('legacy', 0, 'antecedent remarkable page', 24, 1.0, 'pdfium-lopdf-v1')",
                    [],
                )
                .unwrap();
            db.conn.execute("DELETE FROM search_fts", []).unwrap();
        }
        let db = Storage::open(&path).unwrap();
        let hits = db.search_library("remarkable").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, Some(0));
        let _ = std::fs::remove_file(&path);
    }
}
