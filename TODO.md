# Hippocodex roadmap

> **Status:** authoritative plan for the rebuilt project.
> **Reference:** The mature project at `~/Projects/hippocodex` is a read-only parts bin. Its `ROADMAP.md`, `TODO.md`, `REVIEW.md`, `ARCHITECTURE.md` and `FILELIBRARY.md` explain how the previous build worked and why decisions were made. They are not the plan for this rebuild, but inform the phase breakdown below.
>
> **Rebuild principle:** slowly, one phase at a time. **Phase 1 is a fully functional document viewer.** No phase starts until the previous phase's exit criteria are met.
>
> **Status snapshot (2026-12-19, v0.3.0):** Phases 0–3 complete; FTS5 Stages 1–3 shipped (chunking, typo tolerance, eval harness, Tantivy gate evaluated); rich-text notes editor shipped (vanilla ProseMirror, tasks/tables/slash+bubble menus/image attachments); format breadth shipped (CSV/XLSX/PPTX/EPUB/HTML bounded viewers + FTS indexing; native drawn-slide presentation viewer with per-slide search since v0.2.0); focus mode shipped; encrypted vaults shipped (SQLCipher + HCBL files, resumable conversion); document kind and a single library registry (schema v14 current: notes soft-delete v12, drawing strokes v13, entry ids v14). 146 Rust tests pass (+3 ignored: perf spikes + eval), fmt clean, `svelte-check` 0/0, 27 frontend unit tests. Remaining headline work: hosted CI verification recorded in-repo, live GUI pass (incl. vault unlock + format viewers), editor follow-ups (callout/Mermaid, frontmatter), Phase 7 evidence. See "Current focus" at the end. (Numbering note: `ROADMAP.md` phases differ from Phase 4 on — mapping in ROADMAP §4.)

**Tagline:** Your sources, remembered and quoted.

## Constraints that shape the plan

1. **Offline is the product.** No account, no telemetry, no required downloads, no network calls in core flows.
2. **Zero budget.** No paid APIs, hosted servers or project-owned keys. Free CI and open-source tooling only.
3. **No model through v1.** No LLM, embeddings, vector index, learned reranker or online AI in the core.
4. **Evidence first, eventually.** A result is a quote with provenance. The "answer" is a layout of quotes.
5. **Port, do not rewrite.** The archive contains tested code for the viewer. Copy the small pieces; rebuild the shell surface rather than porting a 4,700-line command file.
6. **Small surface.** Every format is a parser attack surface. Core viewer formats ship first; Office/CSV are gated additions.
7. **Boring underneath, calm on top.** A thin Rust shell, one platform boundary, pure TypeScript/Svelte domain logic with unit tests, restrained theming, honest empty and error states.

---

## Phase 0 — Foundations ✅ (done)

**Target:** v0.0 — Build, run, and verify the toolchain

- [x] Cargo workspace: `core`, `document`, `storage`, `search`, `operations`, `tools`
- [x] Tauri 2 + Svelte 5 frontend scaffold with Vite, TypeScript, strict CSP
- [x] Rust PDFium integration (`pdfium-render`, feature-gated, fetch script)
- [x] Strict CSP; no network capability; native picker/dialogs only
- [x] Workspace is `cargo fmt`-clean and clippy-clean (`cargo fmt --check` in CI); `rustfmt.toml`/`clippy.toml` config files still optional
- [ ] CI workflow added (`.github/workflows/ci.yml`: fmt check + cargo test + clippy, frontend type-check + build + editor/unit tests); first hosted green run not yet recorded in-repo
- [ ] Pre-commit hooks, dependabot, release automation skeleton

**Exit criteria:** `cargo build && npm run build && npm run tauri build` succeeds on Linux/macOS/Windows CI; type checks pass; no CSP violations.

---

## Phase 1 — The document viewer (v0.1)

**Goal:** A viewer that is genuinely pleasant and dependable for everyday reading, with annotations, bookmarks, and navigation that make it a study tool.

**Core formats:** **PDF, Markdown, plain text/code, images**.

### 1.1 Shell and boundary

- [x] Native file picker and OS drag-and-drop; one platform boundary: approved paths only
- [x] Recents with local persistence (SQLite); clear read-only indication for files opened from disk but not stored
- [x] Single document at a time (multiple-document tabs deferred to Phase 2)
- [x] Window state persistence (size, position, maximized) — debounced save to localStorage, restored on launch clamped to the current monitor

### 1.2 PDF first

- [x] PDFium rendering via `pdfium-render` (native lib); lazy page rendering via `pdfpage://` custom protocol + disk cache
- [x] Zoom in/out, fit-width, fit-page, continuous scroll, page navigation and jump-to-page (Ctrl+G)
- [x] Text layer, text selection, in-document search with hit highlighting, document outline (PDFium outline → sidebar)
- [x] Keyboard shortcuts (Vim-like + standard), loading and failure states, password-protected PDF detection + unlock prompt (lopdf)
- [x] Two-page book-spread view, rotation (0/90/180/270), fullscreen (F11)

### 1.3 Light formats and reading comfort

- [x] Markdown viewer (sanitised HTML — marked + DOMPurify, link hardening; GitHub-flavoured tables/code)
- [x] Text/code viewer with language hints, line numbers, wrap toggle (highlight.js with theme syntax tokens)
- [x] Image viewer with zoom/fit, EXIF display, format info (dimensions hand-parsed per format; EXIF via kamadak-exif; served over the `hippodoc://` protocol, current approved file only)
- [x] Content-based format detection (magic bytes win over extensions — hand-rolled sniffers for PDF/PNG/JPEG/GIF/WebP/BMP/SVG/ZIP; no `filetype` crate needed)
- [x] Word (.docx) viewer: guarded native ZIP/XML parse to text blocks (heading/list/paragraph), library import + FTS indexing (`docx-v1` page-0 text); legacy OLE `.doc` unsupported with a clear message
- [x] Format breadth (bounded, text-only, guarded ZIP/XML behind one extractor): CSV/TSV table viewer (auto-delimiter), XLSX worksheets (shared strings + cached values), EPUB spine-ordered chapters, HTML text blocks (script/style stripped); all library-imported and FTS-indexed as page-0 corpus (`csv-v1`/`xlsx-v1`/`epub-v1`/`html-v1`); packages routed by content, extension is only a hint
- [x] Focus mode: Ctrl+Shift+F / toolbar buttons (PDF reader, document viewer, notes) fill the window with the document (topbar/sidebar/notes-list hidden, ported shell CSS); Esc exits (context-aware: pane/annotate/slash dismissal first), auto-exits on navigation away
- [x] Split view: second pane beside the primary (50/50, pane bar with title/focus/close), opened from Library row / Home recents split buttons and from the Library/Notes row ⋯ menus ("Open in split view" auto-enables the tab strip); PDF+PDF refused (single-document PDFium worker) — shipped
- [x] Split tab as one merged titlebar tab ("A | B"): opening split with no primary opens the chosen item plus an empty half with a document/note picker (SplitPicker); the other half can be a note (embedded NotesView); dragging a tab onto another (dwell ~650 ms or drop) prompts to join them into the split pair (dropping on the merged tab replaces its other half) — shipped
- [x] Multi-tab documents: one titlebar tab per opened document (switch reloads PDFs into the worker with saved positions), "Open in new tab" in Library and Notes row ⋯ menus (notes get their own titlebar tabs targeted at the note); row menus are fixed-positioned so they overlay the scrolling list and the empty area below the last row — shipped
- [x] Six transplanted themes — Light, Dark, AMOLED, Paper, Darkish, Whitish — CSS custom properties on `<html data-theme>` applied pre-paint, plus Reduce effects (supersedes the earlier four-theme sketch)

### 1.4 Annotations, bookmarks, and navigation

- [x] Text selection + copy (text layer positioned over rendered pages; PDFium char geometry via `page_text_lines`)
- [x] Confirmation dialogs: trash / delete-permanently / empty-trash (single + bulk) confirm modally (previous-build copy); unsaved-note guard (Save & close / Don't save / Cancel) on note switch, creating a note, leaving the Notes workspace, opening documents/tabs, workspace switch, and window close — shipped
- [x] Library detail pane as right-rail card (was a bottom strip); MenuSelect triggers toggle closed on second click; slash-menu Enter applies the item (plugin registered before the Enter keymaps, modifier keys fall through) — shipped
- [x] Column-aware selection: char→line reconstruction groups rows by vertical overlap, splits rows at column gutters, and orders lines by recursive XY-cut (horizontal band peels, then vertical gutter cuts), so multi-column pages select/copy column-by-column; frontend stretches lines to PDF glyph widths (`scaleX`, PDF.js-style) and serializes copies line-by-line. Drags starting in empty margins/gutters still anchor only on text (no `endOfContent` trick) — shipped
- [x] Highlight annotations (drag-to-create with note, overlay, Notes sidebar tab, delete; page-scoped coordinates)
- [x] Selection-driven marks (Paperwren-style): selecting PDF text shows Highlight/Underline/Strikeout/Copy; boxes come from the selection's own rects (per-line, column-split), stored per-box under one `group_id` (schema v8), listed/deleted as one mark — shipped. OCR for scanned PDFs assessed in `docs/OCR.md` (ocrs prototype recommended; not implemented)
- [x] PDF type coverage pass: cropbox- and rotation-aware text-layer rects (were collapsed/offset on rotated/cropped pages), PDFium-geometry-first extraction text for FTS (column-major, lopdf fallback), embedded annotations listed read-only in Marks pane — shipped. Deferred: form filling (blob-fork problem), tiled rendering, OCR
- [x] OCR for scanned PDFs — native Tesseract behind `ocr` feature (`tesseract-ocr-static`, statically linked; tessdata via `scripts/fetch-tesseract.sh` + bundle resources): background indexing OCRs textless pages into `page_texts` (stamped `pdfium-ocr-v1`) with line boxes persisted in `ocr_lines` (schema v9) for the selection layer; Settings → Reading language select (installed tessdata stems), grayscale contrast-stretch preprocessing; see `docs/OCR.md`. Remaining: deskew/threshold preprocessing, more shipped languages, upstream timeout-API fix
- [x] Bookmarks UI (commands + panel, Ctrl+D / 🔖 button, delete; persistent per-document)
- [x] Table of contents (PDFium outline → sidebar Outline tab, indent by level, click to jump)
- [x] Two-page layout (book spreads), rotation (0/90/180/270), fullscreen (F11/⛶)
- [x] Password-protected PDF detection (lopdf) + unlock prompt with retry
- [x] Search result highlighting overlay on pages (char geometry positions via text layer `<mark>` elements)
- [x] Reading progress persisted (page, zoom, scroll) per document

### 1.5 Exit criteria for Phase 1

- [x] Open any core-format file from picker or drag-and-drop (PDF, Markdown, text/code, images — magic-byte routed, verified live per kind)
- [x] PDF jump-to-page works; in-document search finds hits; outline navigates
- [x] Recents persist; themes and keyboard shortcuts work; core flows usable keyboard-only
- [ ] Malformed, empty, textless and wrong-extension files produce useful messages, not crashes (error toasts + password retry implemented; malformed-file live pass still pending)
- [ ] Annotations persist across reopens; bookmarks navigate; outline works; search highlights visible on pages (code-complete incl. SQLite persistence; final live click-through pending)
- [ ] Automated tests cover detection, page jump, error states and no-network behaviour; CI green (118 Rust tests + 3 ignored, clippy/fmt clean, `svelte-check` 0/0 locally; CI workflow committed, hosted run not recorded in-repo)

> **Slice verification note (2026-12-11):** shell/Home/Recents/PDF-reader slice audited end-to-end — `npm run check` 0 errors/0 warnings, `cargo test --workspace` 21 passed, clippy clean, production build clean, all shipped controls wired to real commands/state, no undefined CSS variables in shipped code. Live GUI click-through of search-outline-highlight panes is still pending: the compositor requires interactive consent for synthetic input, so those flows are code-verified but not yet click-verified in-session.

---

## Phase 2 — Library and storage (v0.2)

**Goal:** Imported sources become durable, inspectable records with content-addressed storage.

### 2.1 SQLite schema and content-addressed storage

- [x] SQLite schema: `documents`, `reading_progress`, `bookmarks`, `annotations`, `collections`, `tags`, `page_texts`, `document_collections`, `document_tags`
- [x] Content-addressed immutable copies of original bytes (SHA-256); content-hash deduplication (library-owned working copies in `blobs/{hh}/{hash}.bin`, size-verified on copy; every open imports the file, hash-checks the original, then reads the owned copy; linked fallback only if the copy fails)
- [x] Soft delete with trash and undo (30-day auto-expiry configurable — purge runs at startup)
- [x] Per-page extraction quality, character counts and parser version stored as bounded native records (density heuristic per page; mean quality shown in library)
- [x] Versioned portable hippobundle export/import with native pickers and round-trip restore (v1 ZIP format in `crates/storage/src/bundle.rs`; optional passphrase encryption mirroring the reference build — Argon2id-wrapped key envelope, HCBL blobs, keyed opaque ids; round-trip + wrong-passphrase tests)

### 2.2 Library view and organization

- [x] Library view (grid/list from SQLite), collections/tags UI (sidebar filters)
- [x] Import modes: managed copy (into content-addressed store) vs linked reference (external path tracked) — both coexist: originals tracked by path, managed blob copy created on open; bundle imports land as managed blobs
- [x] Virtual folders/tags filtering in library view (saved searches) — collections/tags filters + sort + title/author/full-text search in the Library view
- [x] Trash with restore and permanent delete (bulk actions)
- [x] Hippobundle v1 format defined and round-trip tested (schema versioned)
- [x] Import review (multi-file preview with dedup-by-hash decisions before copying into the library)
- [x] Per-document export (copy a managed document out to a user-chosen path)

### 2.3 Background rendering and indexing

- [x] Background prefetch rendering using `RenderScheduler` epochs + LRU cache eviction (priority worker queue, overscan prefetch, epoch drops stale work, L1 LRU)
- [x] Library-wide full-text search engine decided: **FTS5** (Stage 1 shipped below), not Tantivy — Tantivy remains a benchmark reference, revisited only on a measured Stage-3 deficit (strategy: [docs/SEARCH.md](docs/SEARCH.md))
- [x] SQLite FTS5 library search (Stage 1 shipped: `search_fts` populated transactionally in `save_page_texts`, BM25 + `snippet()` behind the unchanged `search_library` signature, disposable/rebuildable via `rebuild_search_index`, trigram tokenizer verified present; see [docs/SEARCH.md](docs/SEARCH.md) Stage 1)
- [ ] OCR (Tesseract) for scanned documents; extraction job tracking with progress UI — deferred

### 2.4 PDF operations

- [x] PDF operations: shipped as Phase 3 (`crates/tools` — merge/split/organize/rotate/compress/extract); print-to-PDF remains out of scope
- [x] Bundle libpdfium with the app (Tauri `bundle.resources` via per-platform `tauri.<platform>.conf.json` overlays; resolver probes the resource dir first; verified inside the Linux `.deb`) + real icons regenerated from the 512×512 source (`tauri icon`: valid `.icns`/`.ico`)

### 2.5 Exit criteria for Phase 2

- [x] Import → reopen → trash → undo works; originals are never modified (storage tests cover trash/restore/purge; CAS copies are read-only w.r.t. originals; final live click-through pending)
- [x] Restore from an export works on clean install (bundle round-trip test: fresh storage + empty blob dir → byte-identical restore)
- [x] No network calls anywhere (strict CSP `default-src 'self'`; audit found no fetch/XHR/WebSocket/URL use in shipped frontend code)
- [x] Library search and filtering responsive (<200ms on 1k docs) — measured: worst-case common-term FTS query 42 ms on a synthetic 1k-doc × 5-page vault (ignored perf test `search_perf_1k_docs`); 10k-doc latency still unmeasured

> **Phase 2 slice note (2026-12-11):** Library view wired into the shell (sidebar Library/Trash, grid/list, search incl. full-text hits that open at page, collections/tags CRUD + per-document toggles, bulk trash/restore/delete, bundle export/import). Verified: `cargo test` 28 passed (incl. storage trash/search/migration and bundle round-trip), `svelte-check` 0/0, production build clean. Deferred with intent: Tantivy/FTS5 (SQL search ships), OCR, PDF-ops crate, pdfium bundling, extraction-quality heuristic. *(Historical note — FTS5, PDF ops, and pdfium bundling have since shipped; see the 2026-12-12 snapshot at the top.)*

---

## Phase 3 — Local document tools (v0.2)

**Goal:** Keep common PDF, image and Word conversions on-device without weakening the library's immutability or no-network rules.

### 3.1 Tools workspace

- [x] Tools workspace with eleven local converters (`crates/tools`, pure byte-in/byte-out Rust):
  - PDF: merge, organize (reorder/delete/rotate), split, rotate (lopdf object surgery)
  - PDF ↔ JPG: PDF to JPG (worker-rendered, JPEG re-encoded), JPG to PDF (JPEG passthrough; other formats decoded + FlateDecode)
  - Word to PDF (docx zip/XML parse + own layout writer — no LibreOffice shell-out)
  - PDF to text (lopdf extraction)
  - Compress PDF (lopdf stream recompression + pruning — no Ghostscript/qpdf shell-out)
  - PDF to Markdown (heuristic headings/bullets from the text layer)
  - Markdown to PDF (subset parser + own layout writer — no comrak dependency)
- [x] Searchable catalog, category filters, explicit local workflow
- [x] Tools toggle in bottom sidebar section above Trash (expanded sidebar and collapsed rail); command palette wired (Ctrl/Cmd+K: actions, recents, FTS document search with `tag:`/`collection:`/`has:pdf` metadata filters)
- [x] Native pickers and library IDs as opaque handles (library inputs are content-hash ids; external files are approved paths used only to read bytes at pick time)

### 3.2 Converter architecture

- [x] Pure Rust converters read no paths and write no files; PDF-to-JPG renders through the single PDFium worker (the previous document is reopened afterwards) and returns JPEG bytes to native code
- [ ] Markdown to PDF reads the current saved note text by ID inside native code (notes shipped as a thin Phase 4 slice, but as separate records — the tool still reads picked/library Markdown documents only)
- [x] Outputs written through native save/folder dialogs; writes refuse vault originals, recorded source paths and content-addressed files directory
- [x] Inputs capped at 128 MB each / 200 MB per run, 64 files, 5,000 pages, 500 outputs, 32 MB per rendered JPEG; encrypted PDFs rejected; no OCR or model runtime

### 3.3 Exit criteria for Phase 3

- [x] Sources unchanged; every output uses a native dialog (destination guards enforce it in code)
- [x] Automated converter checks pass (lopdf merge/split/organize/compress round-trips + Markdown subset tests)
- [x] All converters complete within resource limits; errors produce actionable messages

> Known v1 limits: Word/Markdown→PDF use a simple layout engine (standard
> fonts, approximate metrics, non-WinAnsi glyphs become `?`); organize is a
> numeric page list (no thumbnails); compress gains depend on the source
> producer's stream filters.

---

## Phase 4 — ProseMirror Markdown editor (v0.3)

**Goal:** Make Hippocodex a place to write and mark up Markdown notes with a polished rich-text editor, without turning disk originals into editable documents.

### 4.1 Architecture decisions (settle before implementation)

- [x] **Editor framework:** Vanilla **ProseMirror** (chosen over Tiptap 2026-12-12) — direct schema/plugin control, no framework layer; `lib/editor.ts` owns schema + Markdown adapter
- [x] **Primary document format:** Markdown text as canonical storage (body stored directly as Markdown in SQLite `notes` table; ProseMirror doc tree is the in-memory editing model only)
- [x] **Editing experience:** Rich-text only for notes (decision 2026-12-13: no Source/Preview mode — Markdown remains the storage format, the editor is always the rich surface; Editing/Reading toggle locks/unlocks editing). Markdown file *viewing* (DocumentView) is unchanged
- [ ] **Markdown dialect:** GitHub-flavored via markdown-it (tables + strikethrough enabled); custom extensions (callouts, wikilinks, frontmatter, math, Mermaid) remain open
- [ ] **Round-trip strategy:** Explicit handling of unsupported syntax, frontmatter preservation, dirty-state tracker — dirty/revision tracking shipped; unsupported syntax (raw HTML) is dropped by the rich editor on save (no source-mode escape hatch in the notes workspace by design), frontmatter not yet preserved

### 4.2 Editor layer (TypeScript/ProseMirror)

- [x] ProseMirror schema design (slice 1):
  - Nodes: `doc`, `paragraph`, `heading` (1-6), `blockquote`, `bulletList`, `orderedList`, `listItem`, `task_list`/`task_item`, `code_block`, `horizontal_rule`, `image`, `table`/`table_row`/`table_cell`/`table_header` — deferred: `callout`, `mathBlock`
  - Marks: `strong`, `em`, `strike`, `code`, `link` — deferred: `underline`, `highlight`, `subscript`, `superscript` (no Markdown syntax; would need HTML round-trip)
- [ ] Custom nodes (vanilla ProseMirror, no Tiptap):
  - `callout` (attrs: `kind`: note|tip|warning|danger, `title`)
  - `wikilink` (internal document linking)
  - `image` (drag-drop/paste/toolbar/slash insert shipped via the attachments store; see §4.6)
  - `math` (KaTeX, block + inline)
  - `mermaid` (diagram rendering)
  - `frontmatter` (YAML block at document start)
- [x] Editor toolbar (slice 1): formatting marks, headings/paragraph, lists, blockquote, code block, divider, link, undo/redo, table insert/column/row/delete, image insert — callouts/math/Mermaid deferred
- [x] Slash commands (`/`) and bubble menu for inline formatting (plugin-tracked, keyboard navigable)
- [x] Keyboard shortcuts for common actions (base + list Enter/Tab keymaps, Mod-Z/Y/Shift-Z history, input rules for headings/lists/code/quote/hr/marks; configurable bindings remain open)
- [x] Undo/redo via prosemirror-history
- [ ] Multiple document tabs with independent editor instances (persisted per workspace)

### 4.3 Markdown adapter (import/export subsystem)

- [x] Markdown importer: .md → ProseMirror doc (`prosemirror-markdown` configured with our schema incl. GFM table + strikethrough specs, raw HTML disabled)
- [x] Markdown serializer: ProseMirror doc → .md (custom GFM table renderer, tight lists, code-block language; frontmatter preservation open)
- [x] Round-trip tests for supported nodes/marks (`app/desktop/scripts/check-editor-roundtrip.mjs`, run in CI via `npm run test:editor`); property-based testing remains open
- [ ] Unsupported syntax handling: preserve as raw HTML comments or custom metadata in ProseMirror JSON
- [ ] Frontmatter preservation (YAML) through import/export cycle

### 4.4 Document lifecycle and autosave

- [x] Editor owns live state; Rust never receives keystrokes
- [x] Dirty-state manager marks document dirty on transactions
- [x] Debounced autosave scheduler (~700ms after typing stops)
- [x] Serializer converts current doc to Markdown → existing revision-checked `save_note` IPC (SQLite transaction in storage)
- [ ] Per-document write serialization to prevent out-of-order saves
- [x] Revision numbers to reject stale save completions (optimistic `expected_revision`; stale writers are rejected and reload)
- [ ] Crash recovery: periodic recovery snapshots (localStorage), restore on restart
- [ ] External change detection via `notify`; content hash comparison before overwrite

### 4.5 Library integration

- [x] Library Markdown documents register as linked editable notes (`notes.document_id`, schema v6): import + startup/activation/bundle backfill create the note seeded from the document; the blob stays immutable, edits live in note versions — shipped
- [x] Notes chrome parity: single toolbar (no header bar, no toolbar bottom border), status-bar footer (version/words/created/edited), darker list pane, list header with collection filter + new + sort + search below, reading-width and font-size selects (notes editor and Word/block viewer), Versions menu with restore-as-new-version — shipped
- [x] Notes round 2: footer tag editor (schema v7 `notes.tags`, seeded from linked documents), per-row ⋯ menu in the note list, Properties + Version-history dialogs, hide-list button inside the list header, borderless style/font selects, floating table appenders + options menu + Tab-through-cells, reading backgrounds (Word/sheet Light|Dark in Settings → Reading), autosave off by default — shipped
- [x] Notes round 3: table appenders only visible while the caret is in the table; row ⋯ toggle inside the row chip with proper overlay; hide-list is the last, borderless header icon; sort icon centered; Appearance tab icon differentiates from the sidebar gear (sliders); Settings `.settings-field` restored to the previous build's stacked layout (theme cards were squeezed to 33px by the row layout) — shipped
- [ ] Editing other imported text/code records in place — **deferred deliberately**: a library document's identity is its content hash, so in-place editing needs a versioned-document model (like notes) rather than a textarea save; notes (separate records) are the editable surface today
- [ ] Opened disk originals never edited in place (immutable blobs)
- [ ] Notes workspace: searchable note list (left pane) + editor (right pane) with Reading/Source/Editing modes
- [ ] Toolbar adapts to document type:
  - Text/code get Reading/Editing toggle
  - Markdown adds Reading/Source toggle
  - Library PDFs get colour and highlight/underline/strikeout/note tools — mark-kind creation shipped (Highlight/Underline/Strikeout with per-kind colours, drag-to-create with optional note); colour picker and dedicated note/sticky/drawing creation remain open
  - Other records get no edit controls
- [ ] Each library row gets Export action (native save dialog, safe filename)
- [ ] Notes: "Export as PDF" in row menu and editor More menu

### 4.6 Advanced editor features (Phase 4.2+)

- [x] Drag-and-drop/paste images → saved as attachments, referenced in Markdown as `hippo-attach://localhost/<file>` (app-private store, not relative paths — notes are DB records, not files; attachments ride in Hippobundles)
- [ ] Mermaid diagram rendering (lazy, outside typing path, cached SVG)
- [ ] KaTeX math rendering (block and inline, server-side compatible)
- [ ] Callout/admonition editing with kind selector (note, tip, warning, danger)
- [ ] Document outline sidebar (from headings, click to jump)
- [ ] Word/character count, reading time (status bar)
- [ ] Focus mode (dim everything but current paragraph)
- [ ] Export to PDF and HTML (via Rust backend or webview print)

### 4.7 Rust backend commands

- [x] `create_note` — creates a Markdown note record (SQLite `notes`, body = Markdown), returns it
- [x] `get_note` (read_note) — returns content + metadata by ID
- [x] `save_note` — versioned save by ID with revision check (each body-changing save appends a `note_versions` row)
- [ ] `export_note_pdf` — Markdown → PDF via Rust (comrak + pdfium or headless chromium); `.md` export ships instead (`export_note` via native save dialog)
- [x] `list_notes` — for note list pane (summaries, most-recent first; UI-side filter)
- [x] `delete_note` — hard delete by ID (+ version history cascade); trash integration deferred

> **Thin-slice note:** the first slice shipped versioned note records + source editor. **Rich-text slice 1 (2026-12-12)** adds vanilla ProseMirror editing (schema above, Markdown round-trip via `prosemirror-markdown`, toolbar, tables, input rules, history) as the only notes surface (Editing/Reading toggle; no Source/Preview modes — removed 2026-12-13); autosave/revision flow unchanged. Still open: slash commands, bubble menu, task/callout/math/mermaid nodes, image insert/attachments, frontmatter, raw-HTML preservation in rich mode, imported-record editing, and the §4.5 document-type toolbars. Notes are in Hippobundles and FTS search (shipped later); they remain separate records, not library documents.

### 4.8 Exit criteria for Phase 4

- [x] Create → edit → reopen → export works for new `.md` notes (thin slice: `.md` export; PDF export pending)
- [ ] Existing `.txt` library files remain editable
- [x] Imported originals and stored blobs remain immutable
- [x] Text and annotation records stay within native bounds (ID + bounded text only; note bodies capped at 2 MiB in storage)
- [x] No network call is added
- [ ] Round-trip Markdown fidelity passes test suite (100% node/mark coverage) — rich-text slice
- [ ] Autosave recovers unsaved edits after crash — debounced autosave persists to SQLite, but edits inside the 700 ms window (and with autosave off, unsaved drafts) are not crash-recovered; no localStorage recovery snapshot yet
- [ ] Editor responsive: no IPC on keystrokes, debounced saves only (<16ms frame budget) — no-IPC-on-keystrokes holds by construction; frame budget unmeasured

---

## Phase 5 — Local spaces and settings (v0.4)

**Goal:** Give one device several independent libraries without adding an account service or any network flow.

### 5.1 Settings panel

- [x] Dedicated settings panel (gear in sidebar footer / Ctrl+, / palette) with Appearance, Editor, Reading, Workspaces, Account and About sections; fields pruned to behaviours that exist (no fake reading-width/PDF-surface/encrypted-workspace controls — those return with their features)
- [ ] Settings persisted per workspace + global (theme, shortcuts, editor preferences) — global localStorage persistence shipped (appearance, notes settings, text scale); per-workspace scoping remains
- [ ] Keyboard-only navigation; search settings (Ctrl+Shift+,) — Ctrl+, toggles settings, Esc closes panels, `?`/sidebar toggle opens the shortcuts sheet (reference-style modal listing only shortcuts actually wired); full keyboard-only audit remains

### 5.2 Local profile

- [ ] A local profile is display identity only: a bounded display name (≤40 chars) and optional small picture (≤256KB) stored app-privately outside every library and every backup. No login, password, sync, telemetry or upload. — display name shipped and reaches the home greeting; avatar picture is display-supported (`avatarDataUrl`) but the chooser is not yet wired (`canChoosePicture={false}`)

### 5.3 Workspaces

- [x] The existing vault is adopted as the default **Personal** workspace. Further top-level workspaces (Study, Hobbies, Research, etc.) each own a separate app-private vault and content-addressed blob tree.
- [x] Workspace creation by name via the Add Workspace dialog (sidebar menu + Settings → Workspaces; ported from the previous build — name, optional encryption with passphrase/confirm + show/hide, busy/error states); location picker not offered (app-private roots only)
- [ ] Workspace switching: instant, preserves UI state per workspace — switching shipped (storage/blob roots swap, expired trash purged); per-workspace UI-state preservation remains
- [x] Workspaces scope the library only. The home view remains global and greets the saved display name.
- [x] Export/tool destination guards cover every registered workspace (destinations under the whole `workspaces/` root are refused), not just the active one.

### 5.4 Collections and Tags

- [x] Collections and Tags are flat, local labels on library documents. Native commands canonicalize names (lowercase, trim), resolve case-insensitively and own every label change (rename propagates). (Shipped Phase 2)

### 5.5 Exit criteria for Phase 5

- [x] Default Personal workspace opens existing data
- [x] Creating and switching workspaces isolates libraries completely
- [ ] Settings tabs work keyboard-only; changes persist — changes persist (global); full keyboard-only pass remains
- [x] Display name reaches the home greeting
- [x] No network call is added

---

## Phase 6 — Offline search (v0.5)

**Goal:** Find a passage in the whole vault, fast.

> **Design authority:** [docs/SEARCH.md](docs/SEARCH.md) — FTS5-first wrapper
> (Tantivy as reference/benchmark), staged plan, and the post-v1 semantic gate.

### 6.1 Indexing pipeline

- [x] Structure-aware chunking with page and character provenance (paragraph-bounded chunks ≤1200 chars, stable ids, heading context, schema v5); tables-kept-intact remains open (chunker is paragraph/line based)
- [x] FTS5 index inside SQLite (BM25), treated as disposable and rebuildable from `page_texts`; versioned schema (`user_version` 1 FTS, 2 notes, 3 document kind, 4 FTS origin, 5 chunks); rebuild via `Storage::rebuild_search_index` + opportunistic rebuild on open for pre-FTS5 databases — Stages 1–3 shipped (per-chunk rows with char provenance since v5; 1k-doc worst-case 42 ms, 10k release 198 ms in the ignored perf tests). Word text is indexed as page-0 rows (`docx-v1`)
- [x] Incremental indexing on document add/update/delete; background job with progress (FTS syncs transactionally with `save_page_texts`/upsert/rename/delete; background lopdf indexer queues unopened PDFs on batch import, bundle import, and startup scan, with `jobs` progress in the library detail pane)
- [x] Per-workspace indexes (DB-per-workspace FTS5 scopes for free); global search aggregates with workspace scoring — not built (search is active-workspace only)

### 6.2 Query features

- [x] Search-as-you-type with debounce (150ms) and cancellation — frontend generation guards (Library query-compare, palette sequence); backend rusqlite-interrupt cancellation remains open. Typo tolerance shipped Stage 3: trigram candidates + bounded edit distance (≤1, ≤2 for ≥7 chars) as an only-on-miss fallback
- [x] Phrase queries ("exact phrase"), field filters (`title:`, `author:`, `tag:`, `collection:`, `kind:`), stemming (porter, since Stage 1)
- [ ] Offline domain dictionaries remain gated (Phase 10)
- [x] Snippets with "open at page" (FTS snippet() with marker highlighting via SearchSnippet; note hits open the note)

### 6.3 Evaluation and fallback

- [x] Retrieval eval harness (recall@k, MRR, latency) with fixture corpus — synthetic 200-doc harness (ignored test): recall@5/@10 = 1.000, MRR = 1.000; real-corpus/gold-set evaluation remains Phase 7 work
- [x] Revisit Tantivy only if the Stage 3 benchmark gate shows a measured deficit FTS5 cannot close — **gate evaluated 2026-12-13: not adopted** (eval recall@10/MRR = 1.000; 10k worst-case latency 198 ms release < 300 ms goal; see SEARCH.md §8)
- [x] Search latency budget: p95 <300ms on 10k documents — measured: debug 491 ms worst-case (term in all 10k docs), **release 198 ms** (title-field 79 ms) — inside goal in release (`search_perf_10k_docs`)

### 6.4 Exit criteria for Phase 6

- [x] A hit opens the exact page (PDF/Word page-0; note hits open the note). Text/Markdown line targets remain (no line-level index for those kinds)
- [x] Search stays responsive on a 10k-document vault (<200ms typical) — release worst-case 198 ms measured; typical terms far below
- [x] Index rebuild is deterministic and tested (reproducible from SQLite — `rebuild_search_index` equivalence/determinism tests)

---

## Phase 7 — Extractive answers and evidence (v0.6)

**Goal:** Feel like an answer engine without generating a word.

### 7.1 Answer construction

- [ ] Rule-based query classification and passage scoring; answer templates that arrange verbatim sentences only
- [ ] Quote records with document, page, exact offsets, slot, support label and rule version; verifier fails closed on drift, empty or cross-page spans
- [ ] Evidence panel with support labels: **supported** / **partial** / **contradicted** / **not found**

### 7.2 Transparency

- [ ] Explicit "Not found in your sources" path when no passages meet threshold
- [ ] Visible source scope on every answer (which workspaces, date ranges, collections)
- [ ] "Show retrieved but unused passages" for auditability

### 7.3 Evaluation

- [ ] Gold set with refusal, false-premise and conflicting-source cases
- [ ] Support precision ≥95%, refusal rate ≥90% on gold set

### 7.4 Exit criteria for Phase 7

- [ ] 100% of displayed answer text resolves to stored source text
- [ ] Zero fabricated citations
- [ ] Support precision and refusal targets met on the gold set

---

## Phase 8 — Study tools (v0.7)

**Goal:** Turn verified passages into active recall material.

- [ ] Verified page/character spans that connect Phase 1 annotations to study passages; no new mark storage is needed
- [ ] Quote-only flashcards; spaced repetition (SM-2); cloze deletion; quiz mode
- [ ] Anki import/export (`.apkg`), Markdown export, citation export (BibTeX/RIS/CSL-JSON)
- [ ] Weak-topic tracking (by tag/collection; spaced repetition intervals)

### 8.1 Exit criteria for Phase 8

- [ ] Flashcard creation from highlights/annotations works end-to-end
- [ ] Spaced repetition scheduling persists; review sessions work offline
- [ ] Anki export imports cleanly into Anki desktop/mobile
- [ ] No network calls

---

## Phase 9 — Android companion (v0.8)

**Goal:** Read and search a desktop-built vault offline on a phone without turning Android into a second full library manager.

**Approach:** Tauri 2 Android. Reuse the Svelte UI, TypeScript domain logic and Rust store behind the existing ID-only boundary. Add a thin Android capability layer for Storage Access Framework import, share/export and app-private storage. Do not start a Kotlin or React Native rewrite, add Tantivy, or enable OCR/models on the phone.

### 9.1 Build and permissions

- [ ] Ship a signed 64-bit AAB/APK with the mobile capability schema, release CSP and no dev-server origin. Audit the manifest and Tauri config so the offline build has no network permission or network capability.

### 9.2 Data transfer

- [ ] Import desktop Hippobundles through the local picker or USB file transfer. Rust validates entries, hashes and caps, copies bytes into app-private storage, and deduplicates by content hash; the webview never sees a desktop path.

### 9.3 Storage and search

- [ ] Reuse SQLite, content-addressed originals, versioned notes/annotations and the FTS5 prefix/fuzzy index. No second mobile database, vector index or prebuilt search index until a measured benchmark justifies it.

### 9.4 Mobile UI

- [ ] Provide a touch-first Library / Notes / Search / Settings shell with larger targets, compact rows and a Performance mode that lowers PDF canvas DPR and lazy-rendering work.
- [ ] First-release readers: PDF with page jump, Markdown, text/code and images. Keep Office/ZIP parsing, local converters, OCR and heavy tools desktop-only or hidden.
- [ ] Keep note editing behind the same ID + bounded text + revision rule if enabled; test stale revisions explicitly on device.

### 9.5 Exit criteria for Phase 9

- [ ] Import → open → page jump → full-text search → fuzzy query → note open → share/export works on an emulator and a low-end physical device with network disabled
- [ ] 10k-chunk search latency, cold start and memory ceilings recorded with hardware/version details
- [ ] No `INTERNET` permission, network capability or localhost release CSP
- [ ] No OCR, model runtime or heavy parser present in the Android build

---

## Phase 10 — Domain packs (v0.9)

**Goal:** Curated, declarative domain knowledge that improves answer quality without code execution.

- [ ] Medicine pack as declarative data: sources (open-access), section rules, synonyms, evidence labels, disclaimers, eval set
- [ ] Law pack: jurisdiction/as-of dates, statute/case chunking, guardrails
- [ ] No plugin API; packs never execute code — they are data consumed by the Phase 7 pipeline

### 10.1 Exit criteria for Phase 10

- [ ] Domain packs install via Hippobundle; no code execution
- [ ] Answer quality improves measurably on domain eval sets
- [ ] Pack versioning and compatibility matrix documented

---

## Phase 11 — Trust and distribution (v1.0)

**Goal:** Production-ready, auditable, distributable application.

- [x] Passphrase-protected encrypted vaults shipped (SQLCipher DB + HCBL blobs/attachments, `vault.json` Argon2id envelope, in-place resumable conversion, unlock screen, lock/change-passphrase; encrypted Hippobundle backup already shipped)
- [ ] Full accessibility pass (WCAG 2.1 AA): focus, labels, keyboard access, contrast, text scaling, reduced motion
- [ ] Installers for Windows (MSIX/NSIS), macOS (DMG, notarized), Linux (AppImage, .deb, .rpm, Flatpak)
- [ ] Signed optional updates off by default (Tauri updater with signature verification)
- [ ] Dependency audits (cargo-audit, npm audit), parser fuzzing (cargo-fuzz), and an updated threat model
- [x] Encryption covers SQLite (SQLCipher), content blobs and attachments (HCBL XChaCha20-Poly1305); blob filenames remain content hashes (documented limit)
- [ ] SBOM generation; reproducible builds

### 11.1 Exit criteria for Phase 11

- [ ] All installers pass platform verification (Windows SmartScreen, macOS Gatekeeper, Linux distro review)
- [ ] Encrypted vault round-trip tested; migration from plaintext documented and tested
- [ ] Accessibility audit passes automated + manual testing
- [ ] Update mechanism verified with signed/unsigned payloads
- [ ] Threat model and `SECURITY.md` published

---

## Cross-cutting commitments

- **Provenance from day one.** Stable IDs, page numbers and character offsets even in the viewer phase; they are the seed of later quote verification.
- **Encryption boundary early.** Decide schema and key handling before real user data exists. An encrypted vault must never silently open as plaintext.
- **Backup is not sync.** A portable, inspectable export is a trust feature; sync is a later, opt-in experiment.
- **Version the pipeline.** Record parser, chunker, index schema, rule and pack versions with derived data so answers can be reproduced or invalidated.
- **Security at boundaries.** Guarded ZIP inflation, HTML sanitisation, bounded reads, strict CSP, fuzz targets for parsers, and a `SECURITY.md` that names residual risks instead of claiming zero risk.
- **Honest evaluation.** State the fixture set, hardware, versions, failures and what was not tested. The headline metric is support precision, not citation validity.
- **Accessibility from Phase 1.** Focus, labels, keyboard access, contrast, text scaling, reduced motion.

---

## Budgets (goals, not guarantees)

| Area | Target |
|---|---|
| Cold start, desktop | Window usable in about 1–2 s |
| Search-as-you-type | Under about 200 ms on typical vaults |
| Search at 10k documents | p95 under about 300 ms |
| First answer card, once shipped | Under about 1 s |
| Import | Background, bounded, never freezes the UI |
| Network | Zero calls in core flows |
| Install size | Small; no bundled models, ever |
| Frame budget (editor) | <16ms per frame (60fps) typing |

---

## Current focus (2026-12-12)

**Done since the Phase 2 plan below was written:** content-addressed
library + trash/undo + Hippobundles, background priority rendering,
FTS5 Stage 1 library search (BM25, transactional, rebuildable),
libpdfium bundling + generated icons (Linux `.deb` verified), blob
reclamation on permanent delete, the eleven document tools, command
palette, notes thin + rich-text slices, settings panel, and SEARCH Stage 3. The checked-off
Phase 2 list this section used to carry is preserved in §2.1–2.5 above.

**Next steps (in order):**

1. **Hosted CI first green run** — the committed workflow (fmt/clippy/test/check/build + editor/unit tests) has only been verified locally; record its first hosted green run here.
2. **Live GUI pass** — malformed/textless/wrong-extension files, annotation persistence click-through, and the new Notes/Settings/palette flows (TODO 1.5 items still open; everything so far is unit/type/build-verified).
3. ~~**SEARCH Stage 2**~~ — ✅ shipped: parser/AST (phrase/Boolean/field syntax), reranking boosts, 150 ms debounce + frontend cancellation, notes in FTS (`origin`, schema v4).
4. ~~**Library-scale indexing**~~ — ✅ shipped v1: background lopdf indexer for unopened PDFs (import/bundle/startup scan).
5. ~~**SEARCH Stage 3**~~ — ✅ shipped: chunking with char provenance (schema v5), trigram typo tolerance (only-on-miss), eval harness (recall@10/MRR = 1.000), Tantivy gate evaluated (FTS5 retained; release 10k worst-case 198 ms < 300 ms goal).
6. ~~**Rich-text editor decision + slice**~~ — ✅ shipped: vanilla ProseMirror chosen (TODO §4.1), rich-only notes surface with tasks/tables/slash+bubble menus/image attachments; callout/math/Mermaid/frontmatter remain follow-ups.
7. ~~**Smaller queued items**~~ — ✅ avatar picture chooser shipped (native picker + bounded magic-sniffed data URL, ≤512 KiB PNG/JPEG/WebP); ✅ `rebuild_search_index` diagnostics command wired to Settings → About; ✅ notes in Hippobundles (manifest `notes`, whole-library exports, encrypted too); ✅ 10k-doc latency measured (491 ms worst-case debug — over the 300 ms goal). Per-workspace settings persistence remains deliberately deferred (settings are global by design today).
8. ~~**Format breadth + focus mode + encrypted vault**~~ — ✅ shipped: CSV/XLSX/PPTX/EPUB/HTML bounded viewers (guarded ZIP, FTS-indexed), focus mode (Ctrl+Shift+F), encrypted vault workspaces (SQLCipher + HCBL, unlock/lock/change-passphrase, resumable conversion). GUI pass still owed for all three.

---

## Architecture reference (for implementers)

See `docs/ARCHITECTURE.md` for the as-built architecture. Summary:

### Layered architecture (as built)

```
┌─────────────────────────────────────────────────────────────┐
│  Presentation — Svelte 5                                    │
│  Home · Library · Reader · Notes · Tools · Settings · Palette │
├─────────────────────────────────────────────────────────────┤
│  Notes editor (vanilla ProseMirror, rich-only)              │
│  Markdown canonical; debounced revision-checked autosave    │
├─────────────────────────────────────────────────────────────┤
│  Tauri IPC — typed commands · pdfpage:// + hippodoc://      │
│  protocols · native dialogs · events                        │
├─────────────────────────────────────────────────────────────┤
│  Rust backend (crates/*)                                    │
│  hippo-document (PDFium worker queue) · hippo-storage       │
│  (SQLite/workspace, FTS5, notes) · hippo-tools (pure)       │
│  hippo-storage (SQLite/FTS/bundles)    │
├─────────────────────────────────────────────────────────────┤
│  App-private storage (per-workspace DB + blobs) · SQLite    │
└─────────────────────────────────────────────────────────────┘
```

### Key architectural invariants

1. **Editor owns live state** — Rust never receives keystrokes; IPC only on save/load/export (notes autosave is debounced, revision-checked)
2. **ID-only boundary** — Webview sends/receives library IDs (content hashes), note IDs and bounded text; never filesystem paths for managed data
3. **Immutable originals** — Imported bytes never modified; note edits create new versions, not new blobs
4. **Content-addressed storage** — SHA-256 of original bytes = blob address; deduplication automatic; permanent delete reclaims the blob file
5. **Single SQLite per workspace** — FTS5 for library search (disposable/rebuildable); schema versioned minimally via `PRAGMA user_version` (v2) over idempotent DDL; WAL not enabled
6. **No network in core** — minimal Tauri capabilities (dialog/window/event); CSP `default-src 'self'` plus `pdfpage:`/`hippodoc:` image schemes

### Dependencies (as built)

| Area | Crates in use |
|-------|--------|
| Shell/engine | `tauri` 2, `pdfium-render`, `lopdf`, `serde`/`serde_json`, `rusqlite` (bundled SQLite, FTS5+trigram verified) |
| Storage/bundles | `rusqlite` (SQLCipher build, `bundled-sqlcipher-vendored-openssl`), `zip`, `flate2`, `sha2`, `argon2`/`chacha20poly1305` (bundle + vault encryption) |
| Tools | `lopdf`, `image`, `zip`, `flate2`, `quick-xml` (all pure Rust; no system binaries) |
| Frontend | `marked` + `dompurify` (Markdown), `highlight.js` (code), Svelte 5, Vite 6 |
| Gated/future | Tantivy (benchmark only, on measured deficit), OCR engine (opt-in only) |

---

*Last updated: 2026-12-19 — Phases 0–3 + SEARCH Stages 1–3 + rich-text notes shipped; next: push/CI, live GUI pass, editor follow-ups (callout/math/Mermaid), Phase 7 evidence*