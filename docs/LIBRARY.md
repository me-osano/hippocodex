# The library

> **Status:** describes the library **as built**, including FTS5 Stage 1
> search, blob reclamation, the thin notes slice, and the settings panel.
> §11 collects what is still proposed and is marked accordingly.
> (Phase numbers follow `TODO.md`; `ROADMAP.md` numbers from Phase 4 on
> differ — see its §4 mapping note.)
> Companion docs: [SEARCH.md](SEARCH.md) (how library search evolves),
> [DOCTOOLS.md](DOCTOOLS.md) (converters that read/write library documents),
> [ARCHITECTURE.md](ARCHITECTURE.md) (shell/threading decisions),
> [feature/](feature/README.md) (user-facing feature guides).

## 1. What the library is

The library is Hippocodex's persistent store of documents. It is deliberately
not a folder browser: documents are **managed copies** owned by the app,
identified by what they contain (a SHA-256 content hash), and organized by
metadata in SQLite. Three rules shape everything below:

1. **Content-addressed identity.** A document's library id *is* the SHA-256
   hash of its bytes. The same bytes adopted twice — from any filename, any
   folder, any number of times — are one document.
2. **No paths in the library.** The database stores no filesystem paths, and
   no path crosses to the frontend for a managed document. The UI holds
   hash ids plus display metadata only.
3. **Originals are never modified.** Copies are made on import; the source
   file is only ever read (hashing, sniffing, copying). Managed documents
   are read back from the app's own blob store, so moving/renaming/deleting
   the original cannot break the library copy.

Related stores that are *not* the library: the rendered-page image cache
(app-cache `pages/`, disposable) and the per-workspace identity metadata
(localStorage, see §9).

## 2. On-disk layout

Under the Tauri app-data directory (identifier `app.hippocodex.desktop`):

```
<app-data>/workspaces/<workspace-id>/
├── hippocodex.db        SQLite database (one per workspace; SQLCipher-encrypted in vaults)
├── vault.json           vault key envelope (vault workspaces only, §11.7)
├── attachments/         note image attachments (`<uuid>.<ext>`, see §11.4)
└── blobs/
    └── <hh>/<hash>.bin  managed copies, sharded by first 2 hex chars of the hash
```

- `blobs/{hh}/{hash}.bin` is content-agnostic: the extension is always
  `.bin`; the kind (PDF/image/text…) is recovered by magic-byte sniffing at
  open time, which is also why blobs with a "wrong" suffix reopen fine.
- Copies are written atomically: bytes stream to `<hash>.bin.part` in the
  shard directory, the byte count is verified against the source, then the
  temp file is renamed into place. A crash mid-copy leaves a `.part` file,
  never a truncated blob under the real name.
- **Workspace isolation is physical:** each workspace owns its own database
  and blob tree. Switching workspaces swaps both roots (§9); there is no
  cross-workspace search or sharing today.

## 3. Schema (SQLite, one database per workspace)

Created idempotently at open (`IF NOT EXISTS`; `PRAGMA foreign_keys = ON`).
Databases are created fresh at the current schema (`user_version`,
stamped at open); older databases are migrated in place by the
version-gated, idempotent chain in `schema::migrate` (v3 kind backfill
→ v5 FTS recreate → v6/v7 notes columns → v8 `group_id` → v10
annotation columns; new tables come from the DDL batch). A database
stamped newer than the build is refused at open. See
`docs/ARCHITECTURE.md` §Schema.

| Table | Purpose | Key columns / notes |
|---|---|---|
| `documents` | One row per library document | `id` = `content_hash` (UNIQUE, 64-hex); `title`, `author`; `original_name` (display only, never a path); `page_count`; `file_size`; `needs_password`; `kind` (explicit `pdf`/`markdown`/`text`/`code`/`image`/`word`, `''` = derive from extension for pre-v3 rows); `deleted_at_unix` (trash marker, NULL = alive); `created_at`, `last_opened_at` (Unix secs) |
| `reading_progress` | Resume-where-you-left-off | PK `document_id` (FK cascade); `page`, `zoom`, `scroll_offset` |
| `bookmarks` | Per-document page bookmarks | `id`, `document_id` (cascade), `page`, `label`, `created_at` |
| `annotations` | PDF marks on pages (highlight/underline/strikethrough creation in UI; note/sticky/drawing kinds exist in schema) | `id`, `document_id` (cascade), `page`, `kind`, normalized rect (`x/y/width/height` 0–1), `color`, `text`, timestamps |
| `collections` / `document_collections` | Virtual folders (labels) | `collections.name` UNIQUE; join table PK `(document_id, collection_id)`, both cascade |
| `tags` / `document_tags` | Flat topic labels | Same shape as collections |
| `page_texts` | Extracted text per page — the search corpus | PK `(document_id, page)`; `text`, `char_count`, `quality` (0–1), `parser_version` (`pdfium-layout-v2`, or `pdfium-ocr-v1` when pages were OCR'd) |
| `ocr_lines` | Persisted OCR line boxes for scanned pages (selection layer) | PK `(document_id, page, line_idx)`; normalized rect, `text`, `confidence` |
| `jobs` | Background job tracking (indexing today) | `id`, `document_id` (cascade), `kind`, `status` (`running`/`done`/`error`), `pages_done/total`, `error`, timestamps |
| `search_fts` | FTS5 full-text index (disposable, rebuildable from `page_texts`) | Virtual table: `document_id`/`page` UNINDEXED (page `-1` = per-document title/author metadata row), `title`, `author`, `body`; `porter unicode61` |
| `notes` / `note_versions` | Created Markdown notes (thin Phase 4 slice — *not* documents/blobs) | `notes`: `id` (client-generated), derived `title`, `body`, `revision`, timestamps; `note_versions` PK `(note_id, revision)`, cascade. Body capped at 2 MiB; saves are revision-checked |

Indexes: `documents(last_opened_at DESC)`, `annotations(document_id, page)`,
`jobs(document_id, created_at DESC)`. All child rows cascade-delete with
their document (FTS rows are maintained explicitly — no FK reach).
Storage code lives in `crates/storage` (`schema`, `documents`, `reading`,
`bookmarks`, `annotations`, `labels`, `texts`, `search_index`, `notes`,
`jobs` modules behind one `Storage` type), with repository-style methods
the desktop shell calls under a mutex.

## 4. How documents enter the library

There are four ingestion paths, all converging on the same
copy-hash-register routine (`ensure_blob` + `upsert_document`):

### 4.1 Opening a file from disk (picker, drag-and-drop, file association)

Opening never registers anything silently. Every open hashes the file
(streamed SHA-256) and looks the hash up:

- **Already in the library →** the managed blob is opened (for PDFs, the
  blob is tried first with a one-shot fallback to the original if the blob
  open fails; for other kinds the same idea via `ensure_blob`). The reader
  shows it as a library document; library-only affordances (rename via
  library detail, annotations/bookmarks persistence, tools input by id)
  apply.
- **Not in the library →** an *external preview*: the original is read
  directly, nothing is copied or registered, and the reader offers an
  **"Add to library"** toggle. Toggling it copies the bytes in and flips
  the open document to its managed copy (non-PDF blobs re-point the
  `hippodoc://` protocol at the owned copy). Until then, library-only
  tools are hidden/disabled for that document.

This is the "open anything, import deliberately" model: reading a file to
peek at it never grows the library — or duplicates storage.

### 4.2 Library → Import (unified import dialog)

The Library view's **Import file** button opens a unified import dialog
(ported from the previous Hippocodex build, `ImportDialog.svelte`): pick
files and/or a folder in rounds, review the accumulated list, optionally
assign a collection to everything newly imported, then confirm. Each
picked path is previewed (canonicalized, sniffed, hashed — no copying) and
reported as `new`, `exists` (hash already registered), `unsupported`
(binary data posing as text), or `error`, with kind/size and a remove
button; only `new` entries are imported. Folder picks go through the
native `scan_import_folder` command (recursive, extension-filtered,
canonical paths confined to the picked root; ≤512 files / ≤10,000 entries).
Import runs in batches of 8 with dialog progress; partial failures stop
with a message saying how many completed. Dragging multiple files onto
the window opens the same dialog pre-filled. Import registration reads
PDF metadata with lopdf only (title/author/page count/`needs_password`
from the Info dict), which deliberately does not disturb the currently
open document in the PDFium worker.

### 4.3 Hippobundle import (whole-library restore)

See §7. Bundles restore blobs + rows (metadata, labels, bookmarks,
annotations, reading progress, page texts/qualities) into the active
workspace, replacing any existing document with the same content hash.

### 4.4 What identifies a document (kind detection)

At open/import time, **magic bytes win over extensions**: `%PDF-`, PNG,
JPEG, GIF, WebP, BMP signatures, and SVG (leading `<svg` or an XML prolog
containing `<svg` within the first 512 bytes) are sniffed from a bounded
head read. Anything else is treated as text, and must then be valid UTF-8
with no NUL in the first 8 KiB — binary data is rejected with an actionable
message. Text/code/Markdown distinction and the syntax-highlighting
language *are* derived from the filename extension at open time, but a
library row's displayed kind comes from its stored `kind` column (§5).
ZIP packages (Word/Excel/PowerPoint/EPUB) are sniffed as an archive and
then validated by guarded parse, routed by *content* (the extension
only chooses the first parser tried); other ZIP containers and legacy
OLE `.doc` are rejected with an explanation. Presentations imported
with Settings → Tools → “Convert presentations to PDF on import”
on (the default) are stored as LibreOffice-converted PDFs under the
presentation's own content hash — kind `pdf`, per-page indexed —
whenever a system LibreOffice is detected; otherwise (or on
conversion failure) they import natively as `pptx` documents.
CSV/TSV and HTML are text
files parsed into a table / text blocks at open. Open-time
bounds: text files ≤ 8 MiB, images ≤ 32 MiB, ZIP packages ≤ 64 MiB (the
guarded parser additionally caps declared/inflated ZIP sizes). Image
dimensions are hand-parsed per format (JPEG SOF walk, PNG IHDR,
GIF/BMP/WebP headers), and JPEGs get EXIF via kamadak-exif.

## 5. Deduplication and identity semantics

- **One row per byte-content.** Re-importing identical bytes (any name)
  returns the existing row, touches `last_opened_at`, copies nothing
  (the blob shortcut checks the destination size first).
- **Kind is stored, not derived.** `upsert_document` records the
  sniffed `info.kind` in `documents.kind` and reads prefer it (falling
  back to `kind_for_path(original_name)` for pre-v3 rows). Blob-path
  opens arrive with `original_name = "<hash>.bin"`; such names never
  overwrite a stored filename/kind. (Before v3 this overwriting flipped
  opened PDFs to "text" in lists; the v3 backfill plus a startup
  blob-header sniff repair rows already poisoned.)
- **Renames stick.** `upsert_document` is `INSERT … ON CONFLICT(content_hash)
  DO UPDATE` with `title = COALESCE(existing.title, incoming.title)`: a
  user rename in the library detail (≤120 chars, trimmed, non-empty) survives
  every later re-import/open of the same bytes. Author, original name and
  page count refresh from the newest sighting; `file_size` keeps the first
  non-null value.
- **Recents** merge two sources, newest first (max 10 shown): library
  documents ordered by `last_opened_at DESC` (non-trashed; opening one
  touches the timestamp), plus *external* opens tracked in localStorage
  (`hippocodex.external-recents.v1`, `lib/recents.ts`) for files opened
  from disk that were never imported — those have no `documents` row, so
  without this they would never appear in Recents. External entries
  dedupe by content hash: once the same bytes enter the library, the
  library entry replaces the external one. Removing a recent hides the
  library entry (local hidden-id list) or deletes the external entry;
  Clear recents does both. Display names fall back to the original
  filename stem when the stored title is null — recents never show the
  content-hash id. Reopening a document always un-hides it.
- Because identity is content, two *different* documents that happen to
  share bytes are intentionally indistinguishable — there is no
  "same content, different metadata" case in v1.

## 6. The Library view (what you can do with it)

`LibraryView.svelte` over the `list_library` query (all rows incl. trash,
with collection/tag names and mean extraction quality attached):

- **Layout** (previous-build parity): the heading block sits on top with
  **heading actions** on the right (Import + Hippobundle in Library;
  Empty trash in Trash); below it a two-column body — an **overview
  card** on the left ("At a glance" stats: documents/pages/stored bytes
  + per-kind counts, then scope, collections, tags) and a main column
  holding a bordered **toolbar card** (search, sort, list/grid layout
  toggle) and a bordered **list card**.
- **Browse:** list or grid layout; rows/cards show kind icon, title
  (renamed title or original name), kind + pages (PDFs) + size + author
  meta, relative last-opened time, up to 2 collection/tag chips, and a
  🔒 badge for `needs_password` PDFs. Single-click selects (opens the
  detail pane); double-click (list) opens. Row ⋯ menus (fixed-positioned
  so the scrolling list never clips them) offer Open / Open in new tab /
  Open in split view / Move to trash; the two open actions enable the
  tab strip (Settings → Appearance) when it is off.
- **Document tabs:** every opened document lives in its own titlebar tab
  (Home + one per document, plus note tabs — see §11.4); switching tabs
  to a PDF outside the single-document worker reloads it with its saved
  position. Closing the primary tab activates a neighbour; closing the
  split tab clears the split pane.
- **Search & filter:** the search box title/author/original-name filters
  locally *and* triggers debounced (150 ms) full-text search (§8 below).
  Collection and tag filters are independent toggles (AND across the two
  kinds shown in the sidebar with counts). Sort: recently opened, title,
  most pages, largest.
- **Detail pane:** a right-rail card beside the list (overview | list |
  details) with rename title; metadata rows (pages, size, author,
  extraction quality as ★/% , original name, added/last-opened); the
  latest indexing job live (§8); collection/tag toggle chips; actions —
  Open, **Export a copy…** (copies the managed blob's bytes to a
  user-chosen path via the save dialog; parent folders are created),
  trash/restore/delete. On narrow windows it becomes a fixed overlay.
- **Destructive-action dialogs:** moving to trash, deleting permanently,
  bulk variants, and Empty trash all confirm modally first (previous-build
  copy and layout; Esc/backdrop/Cancel abort, danger actions focus Cancel).
- **Bulk actions:** row/card checkboxes are hidden until hover/focus
  (always visible while anything is selected). The selection bar mirrors
  the previous build's `BulkSelectionActions`: Select all (filtered
  rows, indeterminate when partial) | "N selected", then Add to
  collection… / Add tag… selects, Move to trash (Library) or
  Restore + Delete forever (Trash), and Clear selection.
- **Label management (sidebar):** create collections/tags (≤60 chars in
  the UI), rename inline (trimmed, non-empty, uniqueness enforced by the
  schema with a friendly duplicate message), delete with inline
  confirmation (memberships cascade; documents are untouched).
- **Trash:** soft-deleted documents keep their row, labels, children and
  blob. Restore clears the marker; delete-forever (per document, bulk, or
  Empty trash) removes the row and cascades children. Trash older than
  **30 days is purged permanently at startup** (and on workspace switch).
  Trashed **notes** share the Trash view (sidebar section): the note-list
  menu's "Move to trash" stamps `notes.deleted_at_unix` (schema v12) and
  drops the note's FTS rows; restore re-indexes it. Notes have no
  automatic retention purge — they leave Trash only via per-note
  delete-forever or Empty trash (which also GCs their attachments).

Permanent delete (per-document, Empty trash, 30-day purge at startup /
workspace switch) also reclaims the blob file: storage returns the
deleted hashes (`empty_trash_ids` / `purge_expired_trash_ids`) and the
desktop removes `blobs/{hh}/{hash}.bin` best-effort — the hash is
unique to its row, so no surviving document can reference it. (Bundle
import's replace-by-hash does not go through this path and correctly
keeps the blob.) Workspace deletion removes the whole tree.

## 7. Portable bundles (Hippobundle v1) and encryption

Whole-library backup/restore lives in `crates/storage`
(`bundle.rs` + `bundle_crypto.rs`); the desktop exposes thin commands
(`export_bundle`, `import_bundle`). The Library toolbar's single
**Hippobundle** button opens one dialog (`HippobundleDialog.svelte`,
ported from the previous build) with Export and Import sections:
workspace scope note, optional collection-scoped export, optional
encryption (checkbox + passphrase/confirm, forced when the workspace
metadata says encrypted), inline errors/progress, and report grids
(export: saved name, documents, annotations, pages, stored bytes;
import: imported, deduplicated, skipped, annotations, pages, labels
linked). An encrypted import that first lacks a passphrase keeps the
picked file, so retrying after typing it doesn't re-open the picker.
Desktop wrappers are in `app/desktop/src-tauri/src/bundle.rs`.

### 7.1 Container

A `.hippobundle` is a ZIP. **Plain:** `manifest.json` + `blobs/<hash>` per
document. **Encrypted:** `envelope.json` + `manifest.enc` +
`blobs/<opaque-id>` per document (manifest written last).
The manifest (`format: hippocodex-bundle, version: 1, exported_at`) carries,
per document: title, author, page count, file size, needs-password flag,
kind, original name, blob hash, collection/tag *names*, bookmarks,
annotations, reading position, page texts and per-page qualities. Trashed
documents are excluded. Export can be scoped to one collection (documents
carrying that label, case-insensitive) or cover the whole library.

### 7.2 Cryptography (encrypted bundles)

Mirrors the reference build's mature design:

- A random 256-bit data key is wrapped by an Argon2id-derived key
  (64 MiB, 3 iterations, 1 lane; 16-byte salt) under XChaCha20-Poly1305
  with AAD `hippocodex-vault-key:v1` (`VaultKeyEnvelope`; new passphrases
  must be ≥12 chars, ≤1024 bytes).
- Per-blob keys derive via HKDF-SHA256 (context salt `hippobundle`);
  blobs are `HCBL`-framed XChaCha20-Poly1305 ciphertexts whose AAD binds
  context + content hash. Archive names are keyed HMAC ids
  (`opaque_blob_id`) — neither plaintext hashes nor names leak.
- Wrong passphrase and damaged envelope deliberately produce the same
  error. Keys are held in `Zeroizing` buffers.

### 7.3 Import safety and limits

Import is **validate-everything-before-writing-rows**: entry set must be
exactly the expected files (unexpected entries are rejected by name),
manifest format/version checked, then a blob phase (decrypt if needed,
verify SHA-256 against the manifest hash, store deduplicated) runs before
any rows are touched — a corrupt archive restores nothing. Row phase then
replaces by hash (existing row deleted, children re-inserted strictly,
labels found-or-created case-insensitively by name). Caps: 512 documents,
1024 entries, 8 MiB manifest, 200 MiB per blob, 1 GiB total. Documents
whose blob file was missing at export are recorded without one and counted
as *skipped* on import. Round-trip and wrong-passphrase tests are in
`crates/storage/src/bundle.rs`.

**Deferred:** importing bundles written by the *old* Hippocodex build needs
a manifest-translation layer and is not yet implemented (§11.5). Notes are
not part of bundles yet (thin-slice records stay in the workspace DB).

## 8. Indexing, extraction quality, and search (today)

- **On open (PDFs):** if stored `page_texts` cover the page count, they are
  reused instantly; otherwise a background indexing session runs on the
  worker (yields to renders), streaming pages into the in-memory searcher
  live and persisting them transactionally at the end. Each session is a
  `jobs` row (`index-{short}-{millis}`): progress updates per chunk, final
  status `done`/`error` (e.g. `superseded` when you switch documents);
  the Library detail pane polls the latest job every 1.5 s while open.
  External previews index in memory only — no job row (there is no library
  row to attach it to).
- **Background indexing of unopened PDFs:** a desktop indexer thread
  drains a deduped queue (enqueued on batch import, bundle import, and a
  startup scan) and extracts text with lopdf — deliberately not the
  PDFium worker, which owns the open document — saving via
  `save_page_texts` (same transaction as FTS) with `jobs` progress rows
  like open-time indexing. Password-protected PDFs are skipped (the
  reader prompt remains their only path).
- **Extraction quality** is a per-page heuristic — a saturating
  character-density curve (`1 - exp(-density/8)`, density = chars per
  10k pt²) discounted by unusable characters (control/private-use
  codepoints, the CID-without-ToUnicode signature) — stored per page
  and averaged over the document in library rows. It is a proxy for
  "has a usable text layer", surfaced as stars + %; it is not an OCR or
  correctness judgement. (The previous linear density/60 curve scored
  most mixed-content documents low because it saturated only at
  ~3,000 chars/A4 page.) `parser_version` is recorded (`pdfium-layout-v2`
  current); stored texts stamped with older versions reindex in the
  background on startup/open (version-gated `needs_indexing`).
- **Library search today** (`search_library` in storage `texts.rs`,
  index in `search_index.rs`): FTS5 (Stage 1 of [SEARCH.md](SEARCH.md)) —
  `MATCH` + BM25 + built-in `snippet()` over `search_fts`, populated in
  the same transaction as `page_texts`, 100-hit cap, trashed documents
  excluded at query time. Corpus-format documents (Word, CSV, Excel,
  EPUB, HTML) store their extracted text as a single
  page-0 row at import (`parser_version` = `docx-v1`/`csv-v1`/`xlsx-v1`/
  `epub-v1`/`html-v1`), so they are full-text searchable too.
  Presentations instead store one row per slide (page = slide index,
  `pptx-v2`), so hits open at the responsible slide; legacy `pptx-v1`
  page-0 rows reindex automatically; the background indexer
  backfills any corpus row missing one. Created notes join the same index
  (`origin='note'`, one row per note maintained transactionally with
  note create/save/delete) and surface as `kind="note"` hits that open
  the Notes workspace. One metadata row per document (page `-1`)
  keeps unindexed documents findable by title/author; page rows carry
  the extracted text. The index is disposable: `rebuild_search_index`
  (+ opportunistic rebuild on open for pre-FTS5 databases) restores it
  deterministically from `documents` + `page_texts`. The former SQL
  `LIKE` search remains as an in-code fallback. Phrase/Boolean field
  syntax, filters, and typo tolerance are Stages 2–3.

## 9. Workspaces and the local profile

- **Workspaces** are separate libraries on one device: own `hippocodex.db`
  + own `blobs/` under `workspaces/<id>/`. The desktop supports
  ensure (create), switch (close open doc, purge expired trash, swap
  storage/blob roots, reset the in-memory searcher), and delete (refuses
  the active workspace; removes the whole directory tree). Workspace ids
  are validated (`[A-Za-z0-9_-]{1,64}`) so they are safe path components.
- **Identity metadata** (username ≤40 chars collapsed, optional
  PNG/JPEG/WebP avatar ≤512 KiB as a data URL, workspace names/flags,
  active workspace) lives in webview localStorage
  (`hippocodex.identity.v1`) — it is display identity, not authentication:
  no credential, no sync, nothing leaves the device. The frontend model
  already carries `encrypted`/`locked` workspace flags (normalized
  fail-closed), but **workspaces themselves are not encrypted today** —
  only bundles are (§7). Encrypted workspaces are Phase 11 work (§11.7).
- Startup: the `default` workspace ("Personal") is opened and its expired
  trash purged before the window shows.

## 10. Invariants the rest of the app relies on

1. **ID-only boundary.** Library ids (content hashes) are the only handles
   the frontend/tools ever receive for managed documents; paths exist only
   inside native code (pickers, blob store, protocol handlers) and are
   canonicalized before use. The `hippodoc://` protocol ignores its URL
   path and serves only the single approved `current_file`.
2. **Sources are immutable.** Nothing writes to an original, a recorded
   source path, or the blob store except the atomic copy-in path and
   bundle restore (tools additionally refuse destinations inside library
   storage — see [DOCTOOLS.md](DOCTOOLS.md)).
3. **Derived data is disposable.** Page renders (disk cache) and the
   FTS5 `search_fts` index can be rebuilt from `page_texts`/blobs — the
   database + blobs are the canonical state.
4. **No network anywhere in these flows** (strict CSP; native dialogs only).
5. **One document open at a time**; the worker owns the PDF handle, and
   library identity never replaces the worker's internal id (render cache
   keys depend on keeping those separate).

## 11. Proposed features (not yet implemented)

Ordered roughly by the roadmap (`TODO.md`) they belong to. Nothing here is
shipped; §3's schema is the v2 baseline these would extend.

### 11.1 FTS5 library search (Phase 6, Stages 1–2 ✅ shipped)
Stages 1–2 have landed (see §8 and SEARCH.md): FTS5 populated
transactionally, Stage-2 query parser (phrase/Boolean/`title:`/`author:`/
`tag:`/`collection:`/`kind:`), BM25 + reranking boosts, 150 ms debounce
with frontend generation guards, notes in the index. Stage 3 has since
shipped chunking (per-chunk FTS rows + `chunks` provenance) and trigram
typo tolerance. Remaining: facet counts and backend query cancellation.
Full design and gates: [SEARCH.md](SEARCH.md).

### 11.2 Storage hygiene: integrity checks and blob garbage collection
- ✅ Blob reclamation on permanent delete shipped (see §6).
- ✅ Verifier shipped: Settings → About → *Library storage → Verify*
  (`verify_library_storage`) re-hashes every blob (vault-aware, via
  decrypted reads) against its row id and reports checked/OK counts,
  missing and corrupt ids (first 20 sampled), orphaned `<hash>.bin`
  files not referenced by any row, and per-workspace usage
  (database incl. WAL/SHM, blobs, render cache) in bytes. Repair path
  for a missing/corrupt blob is re-importing a Hippobundle (§7), whose
  blob phase re-copies missing content deduplicated by hash.
- ✅ Storage-usage view shipped with the verifier report above
  (documents referenced bytes vs on-disk blobs/cache/database).

### 11.3 Library-scale indexing (Phase 6, §6.1)
Background indexing of unopened documents **shipped** (see §8: deduped
lopdf queue on import/bundle-import/startup scan, `jobs` tracking).
Remaining: chunking with page/char provenance (Stage 3), priority/
backpressure beyond FIFO, and a desktop diagnostics command for
`rebuild_search_index` (storage-level rebuild exists and is tested).
OCR for scanned pages stays gated/out of core (Phase 6 notes).

### 11.4 Notes (Phase 4: thin slice + rich-text ✅ shipped)
Created notes are their own versioned records — *not* library
document rows/blobs, because a document id is a content hash and cannot
survive edits: `notes`/`note_versions` in the workspace DB, client-
generated ids, revision-checked saves, debounced autosave, and a
two-pane Notes workspace whose editor is **rich-text only** (vanilla
ProseMirror; Markdown is canonical storage, no Source/Preview modes —
Editing/Reading toggles editing lock). The editor supports headings,
marks, lists incl. task lists, tables, code blocks, links, images,
slash/bubble menus, and input rules; images insert via
toolbar/slash/paste/drop into the workspace `attachments/` store
(≤16 MiB, PNG/JPEG/GIF/WebP) referenced as
`hippo-attach://localhost/<file>`, garbage-collected when unreferenced
(startup sweep + on note delete) and carried in Hippobundles.
Still open: editing imported text/code records (needs a
versioned-document model), callout/math/Mermaid nodes, frontmatter and
raw-HTML preservation in rich mode, and trash integration for notes.
Whether notes should eventually become document rows is an explicit
future decision — the separate-record model is the current architecture.

The note list is resizable by drag or arrow keys (340px default,
220–520px bounds, editor minimum 320px — the previous build's layout
constants), with the width persisted locally like the sidebar's. The
workspace chrome mirrors the previous build: a single toolbar
(formatting left; list toggle, title, save, mode, reading-width, focus,
versions, and a More menu right), a status-bar footer (version state,
word count, created/edited dates), and a list pane in a slightly darker
palette (`--sidebar-bg`) than the editor/toolbar/footer
(`--bg-elevated`). The list header carries a collection filter
(linked notes inherit their document's collections), new-note and sort
controls, with search below. Reading width (Comfortable/Wide/Full) and
font size are toolbar MenuSelects; notes call them
**versions** in the UI (Version history and Properties are dialogs
opened from the toolbar's More menu and from each note-list row's ⋯
menu; `list_note_versions`/`get_note_version` commands; restoring a
version loads it as a draft that saves as a new version). The footer
carries the tag editor (schema v7 `notes.tags`, JSON array; linked
notes seed tags from their document at registration) instead of version
text. The Word/EPUB/HTML viewer has the same reading-width
and font-size selects (locally persisted), plus previous-build reading
backgrounds: Settings → Reading chooses a Light/Dark page for Word
documents and a Light/Dark sheet for Excel tables
(`wordDocumentTheme`/`sheetDocumentTheme` in NotesSettings, applied as
CSS variables over the reading surface). Text color and highlight are
palette marks (`hc-color-*`/`hc-highlight-*` spans in Markdown, parsed
back into marks on load) with split toolbar pickers mirroring the
previous build. The slash menu has per-item icons, group dividers,
match highlighting, keyboard scrolling, viewport clamping, and a
key-hint footer. Autosave is off by default for new installs. Tables gained the previous build's floating
+Row/+Column appenders, a ⋯ options menu (insert/delete row/column,
delete table), Tab-through-cells with append-at-last-cell, and the
toolbar submenu grew Add-row-above / Add-column-before. Tables span the
full reading width (`table-layout: fixed; width: 100%`) with equal
columns by default and drag-resizable columns (prosemirror-tables
handles, subtle highlight on hover); resized widths are session-only —
Markdown storage carries no column widths, so they reset to equal on
reload. (Settings note:
`.settings-field` uses the previous build's stacked label-over-control
layout — a row layout squeezed the theme-card grid to 33px columns.) The floating
table appenders only appear while the caret is inside the table
(`is-active` wrapper class maintained by a plugin, as in the previous
build). Note-list rows carry a hover ⋯ menu (Open / Open in new tab /
Open in split view for linked documents / Properties / Version history /
Export / Delete) with the button inside the row chip at its end; the
menu is fixed-positioned so it overlays rows and the empty area below
the last entry instead of being clipped by the scrolling list. "Open
in new tab" opens a titlebar tab targeted at the note (previous-build
parity); "Open in split view" splits the linked document. The
hide-list toggle is the last header icon, borderless. The list search
box matches title and tags immediately and bodies via the library FTS
index (debounced, like library search); body-only matches show the
search snippet in the row instead of the date.
Properties and Version history are dialogs (also reachable from the
toolbar More menu). Style/font-size toolbar selects are borderless;
icon-only selects (sort, reading width) pad correctly so glyphs render
full-size.

**Linked notes for library Markdown documents (schema v6).** Importing
a Markdown document also registers a note (`notes.document_id`, partial
unique index) seeded with the document's text, so every library `.md`
is viewable/editable in the Notes workspace. The library blob stays the
immutable original; the note is the versioned working copy (edits do
not rewrite the blob — its id is its content hash). Registration is
idempotent (`ensure_document_note`, deterministic `doc-<hash prefix>`
ids): it runs at import (single + batch), after bundle import, at
startup, and on workspace activation, so legacy libraries backfill
automatically. Deleting a linked note is healed by the next backfill
from the still-immutable document; deleting the document keeps the
note. Documents over the 2 MiB note bound are skipped. Bundles carry
`document_id` (serde-defaulted for older bundles).

### 11.5 Old-app bundle compatibility
A manifest-translation layer so Hippobundles exported by the previous
Hippocodex build restore into this one (the container/crypto in
`crates/storage/src/bundle.rs` already mirror the old build).

### 11.6 Organization depth
- Saved searches / virtual folders beyond single collection+tag toggles
  (`TODO.md` §2.2 lists them; today: AND of one collection, one tag, and
  the text query).
- Batch metadata editing (labels applied to bulk selections), label
  merge/cleanup, and duplicate-*content* reporting (trivial by hash —
  surfacing near-duplicates needs fuzzy hashing, deliberately not core).
- Folder watching / auto-import of a chosen directory, reconciling the
  managed-copy model with on-disk changes (hash re-check on open already
  detects changed originals; watching would make it proactive).

### 11.7 Encrypted workspaces (Phase 11 ✅ shipped)
A workspace can be passphrase-encrypted at rest — database *and* files:

- **Keys.** Each vault owns a random 256-bit data key, wrapped by an
  Argon2id-derived key (XChaCha20-Poly1305 envelope in `vault.json`,
  ≥12-char passphrase). HKDF subkeys derive the SQLCipher database key
  (bound to the workspace id) and the blob key. Wrong passphrase and a
  damaged envelope are the same error, by design. Code:
  `crates/storage/src/vault.rs`.
- **Database.** SQLCipher (`bundled-sqlcipher-vendored-openssl`,
  compatibility pinned at 4). The same binary opens plain workspaces
  with no key pragma; a vault DB refuses to open without the right key
  (verification read in `Storage::open_encrypted`).
- **Files.** Blobs and note attachments are HCBL-framed
  XChaCha20-Poly1305 ciphertext (AAD binds workspace + content-hash
  digest / attachment filename). Readers decrypt via
  `read_blob_bytes`; the PDF engine/lopdf open session-scoped
  decrypted copies under the pages cache (`vault-temp/`), wiped on
  lock, workspace switch, and window close (`prepare_for_exit`).
- **Lifecycle.** Startup on a vault enters *locked* state (in-memory
  placeholder storage; maintenance sweeps/indexer stay off) behind an
  unlock screen. `unlock_vault`/`lock_vault`/`encrypt_current_workspace`/
  `change_vault_passphrase` commands drive it; Settings → Workspaces
  encrypts in place, the Add Workspace dialog (sidebar menu + Settings)
  creates plain or already-encrypted workspaces, and the sidebar lock
  button re-locks.
- **Migration.** Conversion writes `vault.json` first, encrypts files
  (idempotent — HCBL files skipped), then `sqlcipher_export`s the DB
  into the vault format and swaps files. A crash anywhere resumes on
  the next unlock (plain DB + mixed files are handled).
- **Limits.** Blob filenames remain content hashes (equality with known
  files leaks; contents do not). Decrypted temp copies exist only
  while unlocked; a powered-off machine leaves only ciphertext.

The Phase 5 settings panel has shipped (gear button / Ctrl+, / palette;
Appearance/Editor/Reading/Workspaces/Account/About) with controls pruned
to behaviours that exist.

### 11.8 Robustness of the store itself
- Schema is fresh-created at the current version and older databases
  are migrated in place on open (`schema::migrate`, idempotent
  version-gated steps; newer-stamped databases are refused).
  Rebuild/export guarantees are tested: bundle round-trip, migration,
  and FTS rebuild determinism tests exist and run in the workspace
  suite.
- Scale benchmarks: 1k-doc FTS query measured (42 ms worst-case,
  `search_perf_1k_docs`); 10k-document vaults, WAL mode evaluation, and
  blob-store compaction guidance remain open.
- Multi-document sessions (Phase 1 deferred it): the titlebar tab strip
  (opt-in) shows Home + the current document only; one document is open
  at a time. Library ids and reading state already support real
  multi-doc later; session restore per workspace would follow.

### 11.9 Explicitly not proposed
Sync/accounts/telemetry (offline is the product), linked-path documents
(the managed-copy model replaced them), and embeddings/vector search
before the post-v1 gate in SEARCH.md. Android (Phase 9) reuses this exact
model: bundle import + read/search-only library via the same id boundary.

---

*Implementation anchors:* storage — `crates/storage/src/` (incl.
`search_index.rs`, `notes.rs`); ingestion, blob store, workspaces, notes
commands, import dialog backend — `app/desktop/src-tauri/src/lib.rs`;
bundles/crypto — `crates/storage/src/bundle.rs` + `bundle_crypto.rs`; UI — `LibraryView.svelte`,
`ImportDialog.svelte`, `NotesView.svelte`, `SettingsPanel.svelte`,
`CommandPalette.svelte`, `lib/api.ts`, `lib/identity.ts`, `lib/theme.ts`.
