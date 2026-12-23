# Architecture (as built)

> **Status:** current architecture after the library/tools/search/notes
> slices. Companion docs: [LIBRARY.md](LIBRARY.md) (store, bundles,
> workspaces), [SEARCH.md](SEARCH.md) (FTS5 design and staged plan),
> [DOCTOOLS.md](DOCTOOLS.md) (converters). `TODO.md` is the checklist;
> `ROADMAP.md` phase numbers differ from `TODO.md` from Phase 4 on —
> see the mapping note in `ROADMAP.md` §4.

## Crate map

| Crate | Role |
|---|---|
| `crates/core` | Shared types (`DocumentInfo`, `Note`, `LibrarySearchHit`, …), traits (`DocumentRenderer`/`DocumentSearch`), and the std-only in-memory `InMemorySearcher` (merged from the former `hippo-search` crate). No UI/native deps. |
| `crates/document` | PDFium renderer + lopdf text extraction (feature `pdfium`), outline/password handling; guarded Word (.docx) text-block parser (`docx.rs`); pure scheduling helpers (scale quantization + pixel budget, byte LRU). |
| `crates/storage` | SQLite (rusqlite, bundled) behind one mutex-held `Storage`: documents/blobs metadata, reading progress, bookmarks, annotations, labels, `page_texts`, the FTS5 `search_fts` index, background `jobs`, versioned `notes`/`note_versions`, and Hippobundle v1 export/import (`bundle`/`bundle_crypto` modules, merged from the former `hippo-operations` crate). |
| `crates/tools` | Eleven pure-Rust converters (lopdf surgery/conversion, own layout writer). No paths, no IO, no shell-outs. |
| `app/desktop` | Tauri 2 shell + Svelte 5 frontend. `src-tauri` owns the PDFium worker, protocol handlers, commands, import/bundle/tool glue, and workspace roots. |

## Decisions kept

- **Cargo workspace with the engine separated from the Tauri shell**
  (`crates/*` are reusable without Tauri; `app/desktop` is a thin adapter).
- **PDFium in Rust** via `pdfium-render`, behind the `DocumentRenderer`
  trait in `hippo-core`. PDFium handles are `!Send/!Sync` by design, so
  the engine lives on one dedicated worker thread behind a priority
  queue (`src-tauri/src/engine.rs`), not a generic mutex.
- **Page transport**: rendered pages are fetched over the async
  `pdfpage://` custom protocol (`page_url` command → protocol handler →
  worker render queue), backed by a 192 MiB in-memory LRU plus a disk
  cache under the app-cache `pages/` dir. Priorities: 0 control
  (open/close/epoch), 1 visible pages, 2 overscan/text/outline,
  3 thumbnails, 4 background text indexing. Render epochs drop stale
  work when the document, zoom bucket, or rotation changes.
  (An earlier `render_page_bytes`/Blob-URL design was replaced by this
  queue+protocol path; the protocol handler is the load-bearing piece,
  so page URL shapes and cache keys must stay in sync — see
  `parse_page_path`.)
- **Virtualized scrolling**: the frontend mounts only pages near the
  viewport (overscan ±2) inside a full-height spacer; the range math
  mirrors `hippo_document::visible_page_range` so both sides agree.
- **Scale quantization** (round up to quarter steps ≤ 8.0, mirrored in
  Rust `bucket_scale` and Svelte `bucketOf`) so zooming reuses cached
  renders instead of re-rendering per fraction, plus a hard pixel budget
  in the renderer (`capped_render_scale`: ≤ 24 Mpx and ≤ 8192px per
  dimension — the pdf.js `maxCanvasPixels` analogue). The previous fixed
  ladder capped at 4.0 and softened zooms beyond 400%×DPR. The frontend
  keeps the previous bitmap stretched until the new scale's render swaps
  in (pdf.js-viewer behavior). Tiled rendering for extreme zooms on huge
  pages remains a possible follow-up (PDFium clip rendering exists in
  pdfium-render's `PdfRenderConfig`).
- **SQLite per workspace is the source of truth** (`hippocodex.db` under
  `workspaces/<id>/`); documents are content-addressed managed copies
  (`blobs/{hh}/{sha256}.bin`, deduplicated) — originals are only read.
  Files opened from disk but not yet in the library are external
  previews served read-only; "Add to library" copies them in.
  Annotation rects are normalized (0..1) coordinates.
- **Schema (migrated in place)**: idempotent `IF NOT EXISTS` DDL at the
  current `user_version` (13, `annotations.strokes` for freehand
  Drawing marks), stamped at open.
  Older databases are upgraded by `schema::migrate` — a version-gated,
  idempotent ALTER chain (v3 kind backfill → v5 FTS recreate → v6
  `notes.document_id` → v7 `notes.tags` → v8 `annotations.group_id` →
  v10 `opacity`/`note`; new tables come from the DDL batch) — and the
  new version is stamped only after every step succeeds, so a failed
  migration retries on next open. A database stamped *newer* than the
  build is refused (downgrade protection), never re-stamped.
  `search_fts` is disposable and maintained transactionally with
  `page_texts` on every save (and rebuilt after <v5 migrations).
- **Bundle libpdfium per platform**: `tauri.<platform>.conf.json`
  overlays map the fetched library into `bundle.resources`; the
  resolver order is `$PDFIUM_LIB_PATH` → Tauri resource dir → repo
  `third_party/pdfium/` (compile-time anchor, dev) → executable
  ancestors → cwd. Run `scripts/fetch-pdfium.sh` before `tauri build`.
  The Linux `.deb` build was verified to contain the library; macOS/
  Windows overlays follow the same pattern but are unverified.
- **Security boundary**: strict CSP (`default-src 'self'`, plus the
  `pdfpage:`/`hippodoc:` image schemes and IPC connect-src), minimal
  Tauri capability set (dialog/window/event only), no network
  capability. The webview never chooses filesystem paths for managed
  documents — it sends content-hash IDs (documents) or note IDs plus
  bounded text; paths exist only inside native code. Destination
  guards refuse writes into any workspace's storage tree.
- **Kind is stored explicitly** (`documents.kind`, schema v3), set from
  sniffing at import/open. Blob-path opens must never overwrite it —
  `<hash>.bin` names carry no filename information (this was a real bug:
  opened PDFs flipped to "text" in lists). A startup repair pass
  re-sniffs non-PDF blobs' headers and restores `kind=pdf` for rows
  poisoned before v3.
- **Word documents are parsed natively and rendered as text blocks**
  (paragraph/heading/list from `word/document.xml` via a guarded ZIP
  reader in `hippo-document`); no HTML injection, no webview ZIP
  parsing. Legacy OLE `.doc` and other ZIP packages (`.xlsx`/`.pptx`)
  are rejected with an explanation.
- **Notes are a separate record type, not documents**: created notes
  live in `notes`/`note_versions` with revision-checked saves (the
  document identity *is* a content hash, which cannot survive edits).
  They ride in Hippobundles and FTS search. Editing is vanilla
  ProseMirror (chosen over Tiptap): `lib/editor.ts` composes the
  basic+list+tables schema, and `prosemirror-markdown` (markdown-it,
  raw HTML off) is the only Markdown↔doc converter — Markdown text in
  SQLite stays canonical, rich edits serialize back through the same
  revision-checked save path. Round-trip checks run in CI
  (`npm run test:editor`).
- **Window restore happens before first paint**: the window starts
  hidden, the frontend applies saved geometry/maximized state, then
  shows it (a 4 s Rust timer shows it anyway if the frontend never
  loads). Window state also flushes immediately on close-request —
  the 400 ms debounce alone could lose an unmaximize+quit and stick
  `maximized=true` in storage, making every later launch restore
  maximized. New PDFs open at 150% magnification; a saved reading
  position keeps its own zoom.
- **Toasts double as notifications**: every toast is also prepended to
  a capped (8) recent-activity list behind the titlebar bell popover
  (dot badge while non-empty, Clear all, Esc/outside-click close) —
  the reference build's model. Theme switching lives only in Settings
  (theme cards); there are no theme-cycle toggles anywhere in the
  chrome.
- **Display identity/settings are localStorage-only** (global, not
  per-workspace): identity (name/avatar display/workspace list),
  appearance, notes settings, sidebar/window state. Text scale is the
  reference build's discrete persisted model (`lib/textScale.ts`:
  80%–200% in fixed steps, applied via native webview zoom with CSS
  zoom fallback; legacy percent values migrate on read). The settings
  panel itself follows the reference layout: sidebar-first grid with
  in-sidebar section search, sticky per-section header, and theme
  cards with mock-window swatches. No credential, sync, or telemetry
  anywhere.

## Deviations from the original plan

| Plan | Built | Why |
| --- | --- | --- |
| SQLx | rusqlite (bundled SQLite) | Sync API fits the mutex-held storage; zero native build deps; repository modules are the swap point if async SQLx is ever needed. WAL mode + `synchronous=NORMAL` enabled (0.1.4) so the background indexer and UI reads no longer serialize on a rollback journal. |
| Tailwind CSS | Hand-written CSS with theme tokens | Fewer moving parts; utility classes can be adopted incrementally. |
| Text extraction via PDFium | lopdf (+ PDFium char geometry for the text layer) | pdfium-render 0.8's text API is awkward for full-document extraction; lopdf is pure Rust and adequate for search. Both sit behind the document engine. The selection layer reconstructs layout from char geometry (row grouping by overlap, gutter splitting, recursive XY-cut reading order in `layout_text_lines`) so multi-column pages select/copy column-by-column; the frontend stretches each line to its PDF width (`scaleX`, as in PDF.js) and serializes copies line-by-line. |
| Selection highlights (Paperwren study) | DOM-range-derived line boxes, grouped marks | Paperwren (Tauri/pdf.js) derives highlight boxes from the live selection's own client rects: per text node → normalized per page → merged per visual line, splitting at gaps > 3× line height (columns), stored by content-hash key with the file untouched, rendered as an SVG overlay. We adopted the capture half: selecting PDF text shows a floating Highlight/Underline/Strikeout/Copy bar; boxes are captured the same way (per-page parts, line-merged, column-split) and stored as one annotation row per box under a shared `group_id` (schema v8), listed/deleted as one mark. Drag-rectangle annotation (toolbar tools) remains for non-text areas, and freehand **Drawing** marks capture normalized stroke polylines (schema v13 `annotations.strokes`), rendered as SVG overlays and exported as live Ink annotations or flattened strokes. OCR for scanned PDFs (native Tesseract, feature `ocr`) is implemented per [OCR.md](OCR.md), including standalone image documents indexed as page-0 `image-ocr-v1` rows. |
| Tantivy library search | SQLite FTS5 behind the existing `search_library` signature | One storage system, transactional index+texts, no index↔SQLite sync to own. Tantivy stays the benchmark reference; revisit only on a measured Stage-3 deficit ([SEARCH.md](SEARCH.md)). |
| Operations via external tools | Pure-Rust `hippo-tools` (lopdf + own layout writer) | Keeps the no-shell-out / no-network rules; layout fidelity limits accepted (DOCTOOLS.md §9). |
| Multi-document sessions | One open document at a time; optional titlebar tab strip shows Home + the current document | Still Phase-1 scope. IDs/reading state support real multi-doc later; it is not built. |
| OCR | Native Tesseract behind `ocr` feature (off by default) | Scanned pages are OCR'd during background indexing and for the selection layer when tessdata is present; language selectable from installed tessdata, grayscale contrast-stretch preprocessing, boxes persisted (`ocr_lines`). See [OCR.md](OCR.md). |

## Threading model

- Tauri async commands → `spawn_blocking` for engine/storage work;
  storage is one `Mutex<Storage>` per active workspace.
- One PDFium worker thread owns the engine and serves a priority
  queue (see above). Text extraction for page texts runs as chunked
  background index sessions (16 pages/chunk, priority 4, yields to
  renders): pages stream into the in-memory searcher live for instant
  in-document search and persist via `save_page_texts` — inside the
  same transaction that refreshes the FTS5 rows — when complete.
  A separate background indexer thread covers *unopened* library PDFs
  with pure lopdf extraction (it must not disturb the worker's open
  document), fed by a deduped queue (batch import, bundle import,
  startup scan) and tracked through the same `jobs` rows.
  Reopening a document with complete stored `page_texts` skips
  re-extraction. Unopened library documents are title/author-searchable
  (FTS metadata row) but their body text is indexed only after opening.

## Known limitations

- **PDF type coverage**: rendering handles rotation, CropBox, mixed
  page sizes, transparency, embedded annotations (listed read-only in
  the Marks pane under "In this file"), and AcroForm appearances.
  Text/indexing is PDFium-geometry-first (column/reading order,
  crop- and rotation-aware rects) with lopdf as fallback. Still
  limited: scanned pages get OCR text/selection only in `ocr`-feature
  builds with tessdata present, English only and without deskew/
  contrast preprocessing ([OCR.md](OCR.md)); form fields are
  *viewable* but not fillable
  (filling would fork the content-addressed blob); intrinsically
  rotated text keeps horizontal selection spans (rects are correct,
  glyphs run vertical); CID fonts without ToUnicode extract as
  garbage (the char-density quality heuristic flags them ★/low);
  digital signatures are rendered but never validated.
- **Password PDFs**: detection (lopdf) + unlock prompt with retry work
  in the reader; document tools reject encrypted PDFs and PDF→JPG
  fails to open them. No password-aware tools path yet.
- **One document open at a time**; the worker owns the PDF handle.
  Library identity never replaces the worker's internal id (render
  cache keys depend on keeping those separate).
- **FTS5 library search is at Stage 3**: user query syntax (phrases,
  Boolean, `title:`/`author:`/`tag:`/`collection:`/`kind:`), BM25 +
  rerank boosts, per-chunk rows with char provenance, trigram typo
  fallback (only on miss), 100-hit cap. Still missing: facet counts
  and backend query cancellation. The command palette applies
  its `tag:`/`collection:`/`has:pdf` tokens as client-side metadata
  filters on top of the same backend search.
- **Office/EPUB/HTML viewers are text-only**: DOCX/EPUB render
  extracted text blocks, presentations render as drawn slides from a
  guarded native model parser (`hippo-document::presentation`, with a
  text mode), XLSX/CSV render bounded tables; no images,
  charts, slide layouts, footnotes, or run styling. HTML is reduced to
  text blocks (scripts/styles stripped) — markup is never injected
  into the webview. ZIP parts over 8 MiB inflated are rejected.
- **Notes editor is rich-only by design**: vanilla ProseMirror with
  Markdown canonical storage (no Source/Preview modes), task lists,
  bubble/slash menus, grouped toolbar (Insert menu with table grid
  picker, style select, history, lists), table editing, and image
  attachments (`hippo-attach://`). Still open: callout/math/Mermaid nodes,
  frontmatter and raw-HTML preservation in rich mode; imported text
  records are not editable in place (content-hash identity) — except
  Markdown documents, which register a linked editable note
  (`notes.document_id`, schema v6) while the blob stays immutable.
- **Split view is single-PDF**: the PDFium worker holds one loaded
  document, so a second PDF cannot split against a primary PDF (the
  UI refuses with a toast). Documents also support real multi-tab
  browsing (one titlebar tab per opened document, plus note tabs);
  explicit "Open in new tab" / "Open in split view" actions enable the
  tab strip (Settings → Appearance) when it is off. A split pair
  renders as one merged titlebar tab ("A | B"); the other half can be
  a document, an embedded note, or an empty picker pane (opened when
  split is invoked with no primary). Dragging a tab onto another and
  dwelling (~650 ms) or dropping prompts to join them into the pair;
  dropping on the merged tab replaces its other half. Split remains
  anchored on a document primary: joining two note tabs is refused
  with a toast.
- **Icons** derive from `assets/brand/` (the app-icon PNG tile for
  the Tauri window/app set, the mono SVG for favicon/titlebar, and a
  dedicated trimmed 64×64 rendering of the mono PNG embedded for the
  tray; see `docs/RELEASING.md` § App icon);
  macOS/Windows installers are unverified (Linux `.deb` verified).
- **Live GUI verification is incomplete**: flows are unit/type/build
  verified; malformed-file handling and full click-through of the
  reader/library/settings panes still need a manual pass (TODO 1.5).
  The committed CI workflow (fmt + clippy + test + svelte-check +
  build + editor/unit tests) has not yet had its hosted results
  recorded in-repo.

## Verification status

- `cargo test --workspace`: 118 passed + 3 ignored (FTS perf spikes at
  1k/10k docs and the search eval harness). Clippy clean,
  `cargo fmt --check` clean.
- `npm run check` (svelte-check): 0 errors / 0 warnings, SettingsPanel
  included. `npm run test:unit`: 21 passed. `npm run build`: clean.
- `npm run tauri build --bundles deb`: built; `.deb` contains the
  bundled `libpdfium.so`.
- Corpus/perf TODO remains: large/scanned/complex-font/form-heavy PDFs
  and memory with a 500-page document (10k-document search latency is
  measured: 198 ms worst-case in release, see `docs/SEARCH.md`). The
  smoke example
  (`cargo run -p hippo-document --features pdfium --example smoke -- file.pdf`)
  is the render-correctness harness.
