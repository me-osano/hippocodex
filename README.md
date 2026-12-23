![Hippocodex — Read · Search · Explore](assets/brand/hippocodex-wordmark-bg.png)

# Hippocodex

![Hippocodex — Home screen](assets/screenshots/hippocodex-home.png)

Offline-first document viewer and personal library (Rust + Tauri 2 + Svelte 5).
Open a paper, a chapter, or a page of notes — everything renders, searches,
and is stored on this device, with no accounts and no telemetry. Hippocodex
is built foundation-first so it can keep growing (library, annotation,
search, notes, study tools) without architectural rewrites; see
`docs/ARCHITECTURE.md` for the design and the deliberate deviations from the
original plan.

## Features

- **Library** — content-addressed blob store (originals are only ever read),
  collections/tags, trash with undo, bulk actions, import dialog and
  drag-and-drop, document thumbnails, explicit renames with content-derived
  display names, workspaces, and Hippobundle v1 export/import (optionally
  encrypted) for portable whole-library backups.
- **PDF reader** — virtualized continuous scrolling over a `pdfpage://`
  custom protocol (disk cache, no base64-over-JSON), zoom/fit-width/fit-page,
  two-page book spread, rotation, fullscreen, thumbnails sidebar, table of
  contents from the outline, bookmarks, password-protected PDF unlock, and
  reading-position persistence.
- **Text selection & marks** — selection is driven by PDFium per-character
  geometry (drag, double-click word, triple-click line, full keyboard
  control) and stays independent across columns and text sections. Select
  text to highlight, underline, strikethrough, or squiggle it — with colour,
  opacity, and an attached note; marks are grouped, listed in the Marks
  pane, recoloured/annotated/deleted from a click popover, and undoable.
  Embedded PDF annotations can be adopted, and annotated copies exported
  (live annotations or flattened) without ever modifying the original.
  Scanned pages are handled by optional OCR (Tesseract).
- **Notes** — versioned rich-text notes (vanilla ProseMirror) with Markdown
  as the canonical storage format: tasks, tables, code blocks with syntax
  highlighting, math, image attachments, text colour/highlight, and link
  editing. Library Markdown documents get a linked editable note (the file
  blob stays immutable), notes carry tags/version history/properties, and
  saving is revision-checked autosave plus manual Ctrl+S.
- **Tabs & split view** — one tab per document/note, and a fixed 50/50 split
  pairing a document with a document, an embedded note, or an empty picker
  (drag one tab onto another to join them). Focus mode (Ctrl+Shift+F) is
  available in the PDF reader, document viewer, and notes.
- **Search** — library-wide FTS5 full-text search (BM25, highlighted
  page-anchored snippets with character provenance, field/phrase/Boolean
  query syntax, typo fallback, notes included) plus in-document find.
  Search results quote your own documents — nothing is generated.
- **Formats** — PDFium-first PDF extraction with a guarded, bounded parser
  boundary shared by Word (.docx), Excel (.xlsx), PowerPoint (.pptx), and EPUB; CSV/TSV table viewer and HTML text blocks round out the set. Every
  format is full-text indexed (presentations per slide). PowerPoint files
  open in a native drawn-slide viewer (continuous scroll, thumbnail pages,
  speaker notes, slide show + presenter view; see `docs/PRESENTATION.md`).
- **Tools** — local document utilities (merge/split/rotate/compress/convert)
  implemented in pure Rust; no files leave the machine. PowerPoint/Excel →
  PDF conversion (and the default for Word) uses a feature-detected system
  LibreOffice when present.
- **Encrypted vault** — optional per-workspace encryption (SQLCipher store,
  encrypted blobs/attachments, Argon2id-wrapped data key) with unlock,
  lock, and passphrase-management flows.
- **Shell** — six themes (incl. Pure black, Matte lavish) plus reduce-effects and text scale, command palette
  (Ctrl+K), shortcuts sheet, notifications, and signed self-updates from
  GitHub releases (manual check in Settings → About; the opt-in startup
  check is off by default — see `docs/RELEASING.md`).

## Status

Viewer + library + tools, FTS5 search (Stages 1–3), rich-text notes
(inline/display math, code blocks with languages and copy buttons,
blockquotes), multi-format breadth incl. the native presentation viewer,
split view, selection-driven marks with PDF export, optional OCR,
encrypted vaults, system-tray launch, and signed updates are all
implemented.
Roadmap and remaining work: see `TODO.md` (status snapshot included).

Feature guides live in `docs/feature/` (library, notes, PDF reader, search,
OCR, vault, tools); design notes in `docs/ARCHITECTURE.md`, `docs/LIBRARY.md`,
`docs/SEARCH.md`, `docs/DOCTOOLS.md`, `docs/PRESENTATION.md`, and
`docs/RELEASING.md`.

## Prerequisites

- Rust (stable, ≥ 1.94 — see `rust-version` in `Cargo.toml`; the locked
  dependencies already require it), Node 20+, Tauri 2 system deps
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

Optional: OCR builds (`--features ocr`) additionally need `libclang` and
Tesseract language data — `./scripts/fetch-tesseract.sh` fetches a pinned
English model; see `docs/OCR.md`.

## Run

```bash
# from repo root
cargo test --workspace                  # Rust test suite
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
crates/core        types, traits (DocumentRenderer/Search + in-memory search), errors — no UI/native deps
crates/document    PDFium renderer + geometry-first text extraction (XY-cut layout, per-char boxes); lopdf fallback/export; guarded ZIP text parsers (docx/xlsx/epub); CSV/HTML; OCR; thumbnails
crates/storage     SQLite: documents, blobs metadata, reading progress, bookmarks, annotations (+quads), OCR lines, labels, page texts, FTS5 index, notes + versions, Hippobundle v1 export/import (+ encryption)
crates/tools       pure-Rust document converters (byte-in/byte-out)
app/desktop        Tauri 2 shell + Svelte 5 frontend (virtualized viewer, notes editor)
scripts/           fetch-pdfium.sh, fetch-tesseract.sh
docs/              architecture notes + per-feature guides (docs/feature/)
assets/            logo, file-type icons, screenshots
```

Data locations (via Tauri path APIs): per-workspace SQLite DB + blob store
under the app-data dir (`workspaces/<id>/`; vault workspaces are encrypted
in place), rendered-page PNG cache under the app-cache dir. Documents are
managed copies (content-addressed); originals are only ever read.
