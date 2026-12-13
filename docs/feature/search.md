# Search

Offline full-text search over every indexed document and note,
powered by SQLite FTS5 (BM25 + rerank), with a query syntax on top.

## Where to search

- **Library search box** (title/author/filename locally, then
  debounced full-text), **titlebar command search** (Ctrl+K), and
  **in-document find** (Ctrl+F in the PDF reader) all share the same
  backend. The Notes list search box matches titles, tags, and bodies
  (see [Notes](notes.md)).

## Query syntax

- Bare terms (ANDed), `"exact phrases"`, `OR`, `NOT` (`-term` too)
- Fields: `title:`, `author:`, `tag:`, `collection:`, `kind:`
  (e.g. `kind:pdf`, `tag:exam`), `has:pdf` in the command palette
- Typo tolerance kicks in only when an exact query finds nothing

## Results

Snippets show the matched text in context with the hits marked;
note hits open the Notes workspace at the note, document hits open
at the page. Results are ranked (BM25 base + title/phrase/recency
boosts), capped at 100, trashed documents excluded.

## Extraction quality (★/%)

Each document shows a mean extraction-quality score in the detail
pane: a saturating character-density curve (1−exp(−density/8))
discounted by unusable characters. It means “has a usable text
layer”: ~1.0 for full text pages, partial credit for sparse pages
(figures, slides, title pages), 0 for scanned pages until OCR runs
(see [OCR](ocr.md)). It is **not** a correctness judgement. Scores
refresh when a document is (re)indexed in the background.

## Corpus

Everything with extractable text is indexed: all PDF page text
(geometry-ordered), Word/CSV/XLSX/PPTX/EPUB/HTML extracts, and note
bodies. Password-protected PDFs are skipped until opened once with
the password.

## Where things live

`crates/storage/src/search_index.rs` + `search_query.rs` (parser,
translation, rerank), `crates/search` (in-document searcher);
measured stage-gate numbers in `../SEARCH.md`.
