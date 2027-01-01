# Architecture (v2 rebuild)

## Principles

1. **Originals are immutable.** Imports are copied into a content-addressed
   blob store; nothing ever writes back to a user file except an explicit
   “export/save a copy” through lopdf.
2. **Documents are hostile.** Every parser sits behind size/pixel/page caps
   and runs off the UI thread (v1 `zipguard` is the model).
3. **The UI thread never blocks.** Rendering, indexing, saving, and hashing
   happen on background executors; GPUI only paints landed results.
4. **Permissive licence, zero native deps in the core path.** Hayro + lopdf
   are pure Rust; no fetched `.so`, no C MuPDF, no AGPL code copied from Kitab.
5. **Small files, enforced.** No source file over ~1,500 lines without a
   recorded exception (v1's 3.7k-line `App.svelte` and Kitab's 9.8k-line
   `shell.rs` are the anti-patterns).
6. **Opening source decides editability.** Documents opened directly from
   disk are read-only viewers (no edit controls, no dirty state);
   documents opened from the library are read + edit — editing is a layer
   over the immutable blob (linked note for Markdown, marks overlay for
   PDF), never a write to the blob or the original file. "Add to library"
   promotes a disk tab to its editable library twin. Per-tab capabilities
   are derived from (source × kind) in `hippo-ui`; other formats
   (EPUB/DOCX/CSV/TXT/code) stay read-only in both modes for MVP.

## Stack choices (see ADR-0001 for rationale)

| Layer | Choice | Why / trade-off |
|---|---|---|
| UI | GPUI (one pinned line — see spike gate) | Native GPU-drawn, no webview; Kitab proves the pattern. Version line is *the* open decision (crates.io `gpui 0.2.2` vs `gpui-pre 0.3`) |
| PDF render/read | Hayro 0.10 | Pure Rust, highest correctness in class (1,600+ visual-regression PDFs); read-only by design. Gaps: no knockout groups/CMYK blending/3D, no glyph cache, robustness still maturing |
| PDF write | lopdf | Object-level editing: forms, annotations, merge/split/rotate, outline. No rendering — never use it to “display” a page |
| Other formats | Guarded ZIP/XML parsers (v1 `zipguard` lineage) | docx/xlsx/epub/pptx → extracted text for search/preview; native drawn PPTX slides deferred |
| Markdown | pulldown-cmark → sanitised block tree (Kitab `kitab-md` pattern) | Files/import/export parser (`hippo-md`); notes themselves are structured JSON via `hippo-notes` (ADR-0004) |
| Storage | SQLite (rusqlite, bundled) + FTS5 | One DB per workspace; see DATA_MODEL.md |
| CLI | Same core crates, binary `hippo` | `--json`, stable exit codes, never mutates inputs (Kitab pattern) |

### Engine split rules (Hayro vs lopdf)

- **Hayro is authoritative for display and search.** lopdf output is *never*
  shown until it has been re-parsed by Hayro and sanity-checked (page count,
  text presence).
- lopdf is used only on explicit write paths (save annotated/filled copy,
  tools). Every write produces a *new* blob; the source blob is untouched.
- Two parsers reading one file two ways *will* diverge (e.g. lopdf rewriting
  form appearances). The re-parse gate above is non-optional.

## Crate graph

```
hippo-core      models, locators, traits — no gpui/hayro/lopdf/sqlite deps
hippo-pdf       Hayro renderer + text Device; lopdf writer/tools; forms
hippo-store     SQLite, CAS blobs, FTS5, migrations, bundle import/export
hippo-md        Markdown/AsciiDoc parse → sanitised blocks, highlighting (viewer/import parser)
hippo-notes     structured note engine (doc/schema/steps/history/commands), headless — M3, spike-gated (ADR-0004)
hippo-formats   guarded zip parsers: docx/xlsx/epub/pptx text extraction
hippo-theme     colour tokens, themes (JSON), density — colours live ONLY here
hippo-print     OS print spooler glue (CUPS on Unix; Windows owed) — the only
                crate allowed to shell out, args-as-argv only
hippo-ui        GPUI views: shell, tabs, reader, library, notes, settings
hippo-cli       `hippo` command (shares core/pdf/store; no gpui)
hippo (bin)     startup, single instance, window/cloaked-first-frame trick
hippo-bench     startup/scroll/search benchmarks (non-shipped)
```

Rules: `hippo-core` stays dependency-free of engines/UI/DB. `hippo-cli` must
build and test headless. `hippo-ui` is the only GPUI consumer besides the bin.
No crate may shell out to external converters (v1's LibreOffice host lives
only in the old Tauri layer — dropped in v2).

## Threading model (Kitab-proven, adapted)

- **UI thread:** GPUI paint + input only. Displayed page is never blanked on
  zoom — the stale bitmap stays (rescaled) until the crisp re-render lands.
- **Render workers:** background executor renders visible pages/tiles via
  Hayro (`render_page_rgb` / `render_tile_rgb`). Jobs are cancellable by
  epoch/page; results arrive with (doc id, page, scale-bucket, rotation) keys.
- **Index workers:** text extraction → SQLite/FTS in one transaction per doc
  (v1 invariant: page text and FTS rows commit together).
- **Panics/timeouts:** render and parse jobs run under `catch_unwind` with a
  per-job pixel/time budget; a document that panics twice is quarantined with
  a user-visible error, never a crashed app (Kitab's 2-panic rule).
- **Single instance:** second launch forwards the file path to the running
  window (Kitab `kitab-os` pattern) instead of opening a second process.

## Rendering pipeline

1. Open: read bytes + Hayro-parse once on a background thread; page sizes are
   known up front so the scrollbar/virtual list is correct before any raster.
2. Virtualised continuous scroll: only pages near the viewport rasterise.
   Soft low-scale preview first, sharp tiles for the visible region at high
   zoom (`render_tile_rgb`), byte-bounded LRU cache (see PERFORMANCE.md).
3. Text layer: a custom Hayro `Device` extracts per-character boxes →
   selection, search hits, quote-anchored marks. This is real work (`gpui-pdf`
   markup is a starting point, not the finished Hippocodex geometry).
4. Encrypted PDFs: Hayro's standard security handler (RC4/AES-128/AES-256);
   locked state emits an event, host renders its own password prompt;
   passwords go to the OS credential store only, never into our DB/backups.

## GPUI version gate (blocker for M1 — see SPIKE_GPUI_PDF.md)

Kitab builds against crates.io `gpui 0.2.2` *plus* a patched `vendor/` copy
(cloaked window, XIM fix, mupdf-sys ARM) produced by a 3.4k-line Python patch
script — a fresh Kitab clone does not build without it. `gpui-pdf` instead
pins `gpui-pre 0.3`. **v2 rule: start on a stock, pinned GPUI line from
crates.io; adopt patches only for a proven, documented blocker.** The spike
decides which line, before `hippo-ui` grows anything that must be ported.

## Security boundaries (summary — details in SECURITY.md)

Guarded ZIP preflight (central-dir scan, part allowlist, ≤8 MiB/part caps),
input caps in tools (128 MiB in / 200 MiB out defaults, page/file counts),
pixel budgets per render job, sanitised Markdown HTML allow-list, no network
in core flows (opt-in manual update check only).
