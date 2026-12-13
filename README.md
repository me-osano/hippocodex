# Hippocodex

Offline-first document viewer (Rust + Tauri 2 + Svelte 5), built foundation-first
so it can grow into a library / annotation / search / study application without
an architectural rewrite. See `docs/ARCHITECTURE.md` for the design and the
deliberate deviations from the original plan.

## Status: viewer + library + tools ✅ · FTS5 search Stages 1–3 ✅ · rich-text notes ✅ · CSV/XLSX/PPTX/EPUB/HTML ✅ · focus mode ✅ · encrypted vault ✅

- [x] Cargo workspace: `core`, `document`, `storage`, `search`, `operations`, `tools`
- [x] PDFium rendering via `pdfium-render` (native lib fetched by script)
- [x] Open/close PDFs, page rendering over a `pdfpage://` custom protocol
      (disk cache, no base64-over-JSON)
- [x] Virtualized continuous scrolling (only nearby pages mounted),
      scale bucketing, LRU-cache + render-scheduler logic in `hippo-document`
- [x] Zoom in/out, fit width, fit page, page navigation, thumbnails sidebar
- [x] In-document search (extracted text, jump-to-hit)
- [x] Reading position persistence (SQLite), recent documents, drag & drop
- [x] Six themes (Light, Dark, AMOLED, Paper, Darkish, Whitish) + reduce-effects
      and text scale in Settings (Ctrl+,), keyboard shortcuts, command palette (Ctrl+K)
- [x] Text selection/copy (char geometry text layer via PDFium)
- [x] Highlight annotations (drag-to-create with note, overlay, Notes tab, delete)
- [x] Bookmarks (Ctrl+D, panel, delete)
- [x] Table of contents from the PDF outline (sidebar Outline tab)
- [x] Two-page book-spread view, rotation 0–270°, fullscreen (F11)
- [x] Password-protected PDFs: detection + unlock prompt
- [x] Search result highlighting overlay on pages (text layer)
- [x] Library: content-addressed blobs, trash/undo, collections/tags, import
      dialog, Hippobundle v1 export/import (optionally encrypted), workspaces
- [x] Library-wide FTS5 search (BM25, page-anchored highlighted snippets, query
      syntax with fields/phrases/Boolean, notes included; `docs/SEARCH.md`)
- [x] Local document tools (merge/split/rotate/compress/convert — pure Rust)
- [x] Notes workspace: versioned Markdown notes, revision-checked autosave,
      rich-text (ProseMirror) editing with Markdown round-trip (rich-only notes UI),
      Settings panel (Ctrl+,), command palette (Ctrl+K)
- [x] Word (.docx) viewer: guarded native parse to text blocks (heading/list/paragraph),
      library import + full-text indexing; other ZIP packages rejected with a message
- [x] Format breadth: CSV/TSV table viewer, XLSX worksheets, PPTX slide text, EPUB
      chapters, HTML text blocks — all bounded parsers behind the same guarded ZIP
      boundary, all full-text indexed; focus mode (Ctrl+Shift+F) for PDF/document/notes
- [x] Bundled libpdfium + generated app icons (`tauri build` verified)

Roadmap and remaining phases: see `TODO.md` (status snapshot included).
The reader sidebar has Pages / Outline / Bookmarks / Annotations tabs;
enable 🖍 Highlight and drag on a page to annotate. App views: Home,
Library, Notes, Tools, Trash — see `docs/LIBRARY.md` for the store,
`docs/SEARCH.md` for search, and `docs/DOCTOOLS.md` for converters.

## Prerequisites

- Rust (stable), Node 20+, Tauri 2 system deps
  (Linux: `webkit2gtk-4.1`, `gtk-3`, `libsoup-3`, … — see Tauri docs)
- A PDFium shared library:

```bash
./scripts/fetch-pdfium.sh        # downloads prebuilt PDFium into third_party/pdfium/
```

At runtime the app looks for libpdfium in `$PDFIUM_LIB_PATH`, then the
Tauri resource dir (installed bundles), then `third_party/pdfium/`
relative to the cwd or repo root, then next to the executable, then the
system library. Production bundles embed it via `bundle.resources` in
the per-platform `tauri.<platform>.conf.json` overlays — run
`./scripts/fetch-pdfium.sh` before `tauri build` so the library exists
to bundle (verified: the Linux `.deb` contains
`/usr/lib/Hippocodex/libpdfium.so`).

## Run

```bash
# from repo root
cargo test --workspace                 # 96 Rust tests (+3 ignored: 2 perf spikes + eval harness)
cargo clippy --workspace --all-targets && cargo fmt --check
cargo run -p hippo-document --features pdfium --example smoke -- path/to/file.pdf

# desktop (dev):
npm --prefix app/desktop install
npm --prefix app/desktop run tauri dev

# verify (same gates as CI):
npm --prefix app/desktop run check     # svelte-check 0/0
npm --prefix app/desktop run build     # production frontend build
npm --prefix app/desktop run tauri -- build   # bundles (needs fetch-pdfium.sh first)
```

Manual binary: `cargo build -p hippocodex-desktop && ./target/debug/hippocodex-desktop`
(run from the repo root so `third_party/pdfium/` resolves, or set
`PDFIUM_LIB_PATH`).

## Layout

```
crates/core        types, traits (DocumentRenderer/Search/Storage), errors — no UI/native deps
crates/document    PDFium renderer + lopdf text extraction (feature `pdfium`); guarded .docx text parser; scheduling: scale bucketing, visible range, LRU, epochs
crates/storage     SQLite (rusqlite): documents, blobs metadata, reading progress, bookmarks, annotations, labels, page texts, FTS5 index, notes
crates/search      in-document search over extracted text
crates/operations  Hippobundle v1 export/import (+ encryption)
crates/tools       pure-Rust document converters (byte-in/byte-out)
app/desktop        Tauri 2 shell + Svelte 5 frontend (virtualized viewer)
scripts/           fetch-pdfium.sh
docs/              architecture notes
```

Data locations (via Tauri path APIs): per-workspace SQLite DB + blob store
under the app-data dir (`workspaces/<id>/`), rendered-page PNG cache under
the app-cache dir. Documents are managed copies (content-addressed);
originals are only ever read.
