# Search architecture

> **Status:** design authority for all search work. **Stage 1 (FTS5
> foundation) has shipped** — §1 describes the built system, §§4–11 are
> the target design for Stages 2–4. `TODO.md` Phase 6 is the checklist.
> **Decision, in one line:** SQLite **FTS5 first**, behind a Rust wrapper
> API that borrows Tantivy's feature ideas; Tantivy stays a reference
> implementation and benchmark competitor, not a dependency — unless a
> measured deficit (see Stage 3 exit gate) says otherwise.

## 1. Where we are today (as built)

| Piece | State |
| --- | --- |
| Extraction | Desktop worker indexes the open PDF in 16-page chunks (priority 4, yields to renders), streams pages into the in-memory searcher live, persists via `save_page_texts` on completion. Reopen reuses stored texts — no re-index. |
| In-document search | `hippo-search::InMemorySearcher` behind the `DocumentSearch` trait: substring search over the open document's `PageText`s, snippet ±40 chars. No ranking. |
| Library search | **Stages 1–2 shipped:** `Storage::search_library` parses the Stage-2 syntax (below), runs FTS5 `MATCH` + `bm25()`, applies `tag:`/`collection:`/`kind:` SQL predicates, and reranks (BM25 base + title/phrase/recency boosts), capped at 100 hits. Rows: one metadata row per document (`page=-1`), one per page, plus one per created note (`origin='note'`, schema v4). Snippets carry private-use markers (`\uE000`/`\uE001`) rendered as highlights by `SearchSnippet.svelte`. Parse errors are returned to the caller; FTS execution failures fall back to the legacy SQL `LIKE` search (documents only). |
| Frontend | Library search box debounces 150 ms, then title-filters locally and calls `search_library`; hits open the document at the hit page (note hits open the note). The command palette (Ctrl+K) debounces 150 ms (min 3 chars), strips its `tag:`/`collection:`/`has:pdf` tokens into client-side metadata filters over FTS hits (the backend parser also handles `tag:`/`collection:`/`kind:` natively), and opens hits the same way. Reader search (Ctrl+F) uses the in-memory searcher with hit cycling. |
| Storage | `page_texts(document_id, page, text, char_count, parser_version)` — replacement-per-document, one row per page. This is the canonical extracted text every future index must be rebuildable from. |
| Engine availability | Verified 2026-12-11: the bundled rusqlite SQLite compiles with `ENABLE_FTS5` (and RTREE); FTS5 create/insert/`snippet()` confirmed working. Stage 1 has no dependency risk. |

Limitations that remain after Stage 3: facet counts are computed over
the top matches `search_library` returns (distinct documents, not a
full-corpus `GROUP BY`), no backend
query cancellation (frontend generation guards only), and no
real-corpus/gold-set evaluation yet (harness is synthetic).
Facets (kinds/collections/tags over those distinct documents,
`Storage::search_facets` + LibraryView chips with a kind filter)
shipped after Stage 3; standalone image documents are OCR-indexed
(page-0 `image-ocr-v1` rows) when an OCR build with tessdata is present. Body text indexing is no longer open-only:
a background lopdf indexer queues imported/startup-scanned PDFs and
those restored from bundles, so unopened documents become searchable
shortly after import (title/author match immediately via the metadata
row). Measured perf (in-memory): worst-case common-term query 42 ms at
1k docs × 5 pages (debug); at 10k docs × 2 pages: 491 ms debug /
**198 ms release** (term in every document — the worst case) vs the
<300 ms @10k budget goal; title-field 181 ms debug / 79 ms release.
Ignored perf tests `search_perf_1k_docs` / `search_perf_10k_docs`;
eval harness `search_eval_harness` (recall@10 = MRR = 1.000).

## 2. Constraints (non-negotiable, from `ROADMAP.md`/`TODO.md`)

1. **Offline is the product.** No network calls in core flows (zero-budget:
   no paid APIs, keys, or hosted services). Any future semantic stage must
   run a local model or not run at all.
2. **No model through v1.** No embeddings/vector index before the post-1.0
   decision gate. Semantic search is designed-for but *gated* (Stage 4).
3. **Provenance from day one.** Results are quotes with `document_id` + page
   (+ char offsets as chunking lands) — never bare document hits. This is
   the seed of Phase 7's evidence system.
4. **Indexes are disposable.** Canonical data lives in SQLite rows
   (`documents`, `page_texts`; `notes` exist as records but are not yet
   indexed); every index (FTS5 today, vectors later) must be rebuildable
   deterministically from the database, and a rebuild test belongs in CI.
5. **One platform boundary.** The frontend speaks a stable search API over
   Tauri commands; it never sees FTS5 `MATCH` syntax or engine internals,
   so the engine can be swapped without touching the UI.
6. **Per-workspace isolation (Phase 5).** Workspaces are separate vaults/DBs,
   so a database-resident index scopes for free; a sidecar index would need
   per-workspace lifecycle management.

## 3. FTS5 vs Tantivy — the comparison that drove the decision

| Capability | Tantivy | SQLite FTS5 |
| --- | --- | --- |
| Full-text search + BM25 | Excellent | Excellent |
| Phrase / Boolean / prefix | Yes | Yes (native `MATCH` syntax) |
| Fuzzy search | Query support via edit-distance terms | Not native — trigram candidates + Rust rerank (Stage 3) |
| Stemming | Extensive tokenizer support | Built-in Porter (English-oriented `porter unicode61`) |
| Custom tokenizers | Yes | Extension API / preprocessing |
| Snippets & highlighting | Custom implementation | Built-in `snippet()` / `highlight()` |
| Faceted search | Built-in | SQL `GROUP BY` over metadata columns |
| Indexing | Segment-based, multithreaded pipeline | Incremental, inside SQLite writes |
| Storage | Separate index directory to sync with SQLite | Inside the existing database |
| Rust integration | Native library | Via rusqlite (already our storage layer) |

The architectural difference matters more than the feature table: FTS5 is a
database feature (one storage system, transactional with the documents it
indexes, no sync problem on update/delete/crash), while Tantivy is a
dedicated engine (better ceiling for faceting/ranking/query control, but we
would own index↔SQLite synchronization forever: updates, deletions,
migrations, rebuilds, per-workspace index dirs).

**Decision:** start with FTS5. Study Tantivy as the feature/benchmark
reference and reproduce the *useful* capabilities in our wrapper (below).
Revisit Tantivy only if the Stage 3 benchmark gate (§8) shows a concrete,
measured deficit that FTS5 cannot close — not on speculation. Never run
both engines in production simultaneously.

## 4. Target architecture

```
Svelte (Library + Reader)
        │  Tauri commands: search_library(request), search_in_document(...)
        ▼
hippo-search (crate)                      ← unified, engine-agnostic API
  traits + types: SearchRequest/Response, SearchFilters, boosts
  query parser → AST → validation         (never raw FTS5 syntax from UI)
  reranking (BM25 inversion + title/phrase/recency boosts)
  fuzzy candidate scoring (edit distance)  [Stage 3]
        │
        ├── lexical engine (FTS5 wrapper) ──► hippo-storage
        └── (gated, post-v1) vector engine ─► sqlite-vec tables
  fusion (RRF) only when both engines exist [Stage 4]
        │
hippo-storage (SQLite per workspace/vault)
  documents · page_texts (+ future chunks/notes)   ← canonical, rebuildable
  search_fts (FTS5) · chunk_embeddings (vec0)      ← disposable indexes
        ▲
desktop worker: extraction/indexing pipeline (already chunked, priority 4)
```

Responsibilities:

- **`hippo-search` owns the API and query semantics.** It already hosts
  `DocumentSearch` (in-document today). Library search grows here: parser,
  AST, translation to FTS5 `MATCH` + SQL predicates, reranking, fuzzy
  scoring. The trait stays the swap point (ARCHITECTURE.md's crate map
  already frames it this way).
- **`hippo-storage` owns the index.** FTS5 schema, population, rebuild,
  and the `search_library` implementation move behind the same request/
  response types re-exported from `hippo-search` (storage must not depend
  on search; define request/response types in `hippo-core` if a cycle
  threatens — `LibrarySearchHit` already lives there).
- **Desktop orchestrates.** Commands stay thin; ingestion already streams
  chunks from the worker — FTS population joins `save_page_texts` in the
  same transaction (§5), so index and canonical text can never diverge
  half-way through a crash.

### Module layout (Stage 1 as landed; query modules are Stage 2–3)

```
crates/storage/src/
  texts.rs          (existing: page_texts + search SQL — gains FTS population)
  search_index.rs   (new: FTS5 schema, rebuild, MATCH query execution)
crates/search/src/
  lib.rs            (existing in-document searcher)
  query.rs          (parser + AST + validation)        [Stage 2]
  ranking.rs        (bm25 inversion, boosts, rerank)   [Stage 2]
  fuzzy.rs          (trigram candidates, edit distance)[Stage 3]
```

## 5. Index design (Stage 1)

- **Standalone FTS5 table** (not external-content), keyed by provenance:
  `search_fts(document_id UNINDEXED, page UNINDEXED, title, author, body)`
  with `tokenize='porter unicode61'` (stemming from day one; trigram is a
  Stage-3 addition via a second table or tokenizer swap — decide by spike).
  Standalone + transactional population beats external-content+triggers
  here: one write path (`save_page_texts` already replaces per document in
  a transaction), obvious rebuild semantics, no trigger drift.
- **Population**: inside the existing `save_page_texts` transaction —
  delete the document's FTS rows, insert new ones from the same page texts
  plus the document's title/author. As built, title/author live on a
  dedicated metadata row (`page=-1`, empty body) rather than being
  denormalized onto every page row — so documents are title-searchable
  before first indexing, and title/author edits refresh just that row
  (`refresh_metadata_row` on upsert/rename). Character counts/parser
  version already stored ride along unused by the index.
- **Rebuild**: `rebuild_search_index(document_id?)` — drop + refill from
  `page_texts`/`documents`. Deterministic: same rows in, same index out;
  covered by a round-trip test like the hippobundle one. Expose as a
  diagnostics action later; run opportunistically if the index is empty
  but texts exist.
- **Updates/deletes**: trash is a visibility filter at query time (index
  rows stay; queries join/exclude trashed ids — cheap and reversible).
  Hard delete removes rows in the same transaction as the document delete
  (FK cascade does not reach FTS5; do it explicitly).
- **Notes (joined in Stage 2, schema v4)** share the FTS table via the
  `origin` column (`document`/`note`), one row per note maintained
  transactionally with note create/save/delete; provenance for notes is
  the note id itself (no page/chunk offsets).

## 6. Query API sketch (Stages 1–2)

The frontend sends a *request*, never FTS5 syntax:

```rust
pub struct SearchRequest {
    pub query: String,              // user syntax, §7
    pub scope: SearchScope,         // Library | Document(DocumentId)
    pub filters: SearchFilters,     // kinds, collections, tags, trashed=false
    pub limit: usize,
    pub offset: usize,
}

pub struct SearchHitOut {
    pub document_id: DocumentId,
    pub page: Option<u32>,          // exact open-at target
    pub title: Option<String>,
    pub snippet: String,            // ±100 chars, highlight markup stripped to markers
    pub score: f64,                 // post-rerank, higher is better
}

pub trait SearchEngine {
    fn search(&self, request: &SearchRequest) -> CoreResult<Vec<SearchHitOut>>;
}
```

`LibrarySearchHit` (current) is the Stage-0 subset of `SearchHitOut`;
migrate it rather than inventing a parallel type. In-document search
converges onto the same API with `scope = Document(id)` executed against
the FTS index (the in-memory searcher remains the live-indexing path until
persistence catches up — worker streams pages into both).

## 7. Borrowing from Tantivy (wrapper roadmap)

| Tantivy capability | Our FTS5-wrapper strategy | Stage |
| --- | --- | --- |
| Query parser | Rust parser → AST → validated FTS5 `MATCH` + SQL predicates. Syntax: `"exact phrase"`, `AND/OR/NOT`, `title:…`, `author:…`, `tag:…`, `collection:…`, `kind:pdf`. Unknown fields are errors, never passed through. | 2 |
| BM25 ranking | FTS5 `bm25(search_fts, weights…)` — **note it returns lower-is-better**; invert/normalize before combining with positive boosts. | 2 |
| Field boosting | FTS5 column weights (title ≫ body) + app rerank: `score = f(bm25) + title_hit + exact_phrase + recency`. | 2 |
| Snippets/highlighting | Native `snippet()`/`highlight()`; one wrapper shape for every result kind. | 1 |
| Faceted search | `GROUP BY` over indexed metadata columns (kind, collection, tag, author, year when present). | 2–3 |
| Prefix search | Native FTS5 prefix terms (`term*`), as-you-type. | 1 |
| Fuzzy search | Trigram-tokenized candidate table → Rust edit-distance (bounded ≤1–2 by length) → rerank. Short queries (<4 chars) skip fuzzy. | 3 |
| Stemming | `porter unicode61` at index time; multilingual/custom later only with eval evidence. | 1 (porter) |
| Fast fields | Ordinary indexed SQLite columns + SQL. | as needed |
| Range/aggregation queries | SQL predicates/aggregates. | as needed |
| Multithreaded indexing | Parallel *extraction* (worker chunks today), serialized SQLite writes (single-writer model already). | existing |
| Segment management / index compression / native fast-field storage | **Do not reproduce.** FTS5's internals are not our problem to reimplement. | — |
| Collectors | Implement only the collectors the UI needs (top-k, facet counts, per-document counts). | as needed |

Query parsing safety: the AST is the security boundary. Translation builds
`MATCH` strings only from parser-produced terms (escaped, quoted where
needed) and binds metadata predicates as parameters. Raw user input never
reaches SQL text.

## 8. Stages and exit gates

| Stage | Deliverables | Exit gate |
| --- | --- | --- |
| **0 — historical** | `LIKE` library search + in-memory in-document search. | shipped (Phase 2), superseded by Stage 1 |
| **1 — FTS5 foundation** ✅ shipped | `search_fts` in storage, transactional population in `save_page_texts`, `bm25()` + `snippet()` execution behind existing `search_library` signature, rebuild fn + round-trip test, trash/hard-delete maintenance. Trigram tokenizer verified present in bundled SQLite (probe test in `search_index.rs`). One deviation from the sketch above: title/author live on a dedicated metadata row (`page=-1`) instead of being denormalized onto every page row, so documents are title-searchable before first indexing and no page rows are duplicated by title matches. | Tests: index==texts equivalence, rebuild determinism, trash exclusion, delete cleanup. Perf spike: worst-case common-term query 42 ms on 1k docs × 5 pages (ignored test `search_perf_1k_docs`). |
| **2 — Query surface** ✅ shipped (with noted gaps) | Parser/AST/translation (`"phrase"`, AND/OR/NOT, `title:`/`author:` column filters, `tag:`/`collection:`/`kind:` predicates), column weights + rerank (logistic BM25 base + title 0.5 / phrase 0.25 / recency ≤0.1 boosts), 150 ms debounce in Library + palette, notes joined via `origin` (schema v4), golden query tests. Deviations/gaps: parser lives in `hippo-storage` (`search_query.rs`) rather than `hippo-search` (storage must not depend on search; revisit with the unified API); facet counts shipped post-Stage-3 over the top-match documents (`search_facets`, LibraryView chips) rather than a full-corpus aggregation; cancellation is frontend generation guards only (Library query-compare, palette sequence) — rusqlite interrupt not implemented. Metadata filters are top-level-AND only and `NOT` is top-level/binary only; other placements are clear errors. | Golden query tests (phrase/Boolean/field/filter), 1k-doc latency spot-check (42 ms, Stage 1). |
| **3 — Advanced retrieval** ✅ shipped (gate evaluated) | Chunking shipped: paragraph-bounded chunks ≤1200 chars with stable ids + page/char offsets + heading context (`chunks` table, schema v5); FTS rows are per-chunk. Fuzzy shipped: trigram candidate table + bounded edit distance (≤1, ≤2 for ≥7-char terms; ≥4 chars only) as an only-on-miss fallback with 0.8 score penalty. Eval harness shipped (ignored test, synthetic 200-doc corpus): **recall@5 = recall@10 = 1.000, MRR = 1.000**, avg 1.6 ms/query. 10k-doc latency (release): **198 ms worst-case** (term in all docs), 79 ms title-field — inside the <300 ms goal. **Tantivy gate: not adopted** — no measured quality deficit (perfect harness recall) and latency meets goal in release; revisit only if a future corpus shows a quality/latency deficit FTS5 cannot close. Related-passage ranking experiments remain open. | Eval harness numbers above; deterministic rebuild covers chunks (derived from `page_texts`). |
| **4 — Semantic (post-v1 gate)** | Embedding provider interface (separate subsystem; search stores/searches vectors, never generates them), `chunk_embeddings` + `embedding_models` tables, sqlite-vec KNN, RRF fusion with lexical. | Blocked until the ROADMAP no-model gate lifts; Android packaging spike for sqlite-vec required before committing. |

Chunking note (Stage 3, shipped): chunks are paragraph-bounded passages
with `(document_id, chunk_id, page, char_start, char_end, heading)` —
the provenance unit Phase 7 quotes need; FTS rows key by chunk and
`page_texts` remains the canonical store chunks are derived from
(rebuilt deterministically on every `save_page_texts`/rebuild).

## 9. Indexing pipeline (target)

```
ingest (open/import/bundle)
  → extraction (worker chunks, priority 4 — exists)
  → canonical texts in SQLite (page_texts; chunks derived)   [rebuildable source]
  → FTS5 rows (same transaction)                            [Stage 1]
  → (post-v1) embeddings → sqlite-vec rows                  [Stage 4]
```

Incremental by construction: re-extraction of a document replaces its rows
in one transaction (the pattern `save_page_texts` already uses). Background
job progress (TODO 6.1) surfaces through the existing indexer channel when
the Library grows a status affordance — search correctness must not depend
on it.

## 10. sqlite-vec placement (Stage 4, gated)

When the no-model gate lifts: `sqlite-vec` lives **alongside** FTS5 inside
the storage/search boundary as a separate vector engine module — not inside
the FTS5 wrapper. Embedding *generation* is a separate provider subsystem
(local model behind an interface; model id + dimensions versioned in an
`embedding_models` table; re-embed on model change). Hybrid results fuse
via Reciprocal Rank Fusion (rank-based, k≈60) rather than mixing BM25 and
cosine scales. Treat sqlite-vec as experimental: verify maintenance status,
SQLite version fit, filtering support, and Android packaging with an early
spike before committing (Phase 9 constraint).

## 11. Open questions

- ~~Trigram tokenizer present in our bundled SQLite build?~~ **Resolved:**
  verified present (probe test in `search_index.rs`); Stage-3 fuzzy can
  use a trigram table, with the retained `LIKE` fallback
  (`search_library_like` + `snippet_around`) as the alternative.
- Porter stemming quality on medical terminology vs no stemming — measure
  in the Stage 3 harness before locking the tokenizer (`unicode61` tokenize
  args are chosen at table creation; changing them means a full rebuild).
- Cancellation: frontend generation guards shipped (Stage 2). Backend
  interruption (rusqlite `interrupt` handle under the mutex-held storage
  model) remains open if long queries ever matter at 10k-doc scale.
- Per-workspace indexes (Phase 5, shipped) are free with DB-per-vault
  FTS5; there is no cross-workspace/global search today — confirm whether
  iterating vault DBs is ever needed beyond the active workspace.
