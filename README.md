# Hippocodex

Offline-first document viewer (Rust + Tauri 2 + Svelte 5), built foundation-first
so it can grow into a library / annotation / search / study application without
an architectural rewrite. See `docs/ARCHITECTURE.md` for the design and the
deliberate deviations from the original plan.

## Status: Phase 2 — complete reading experience ✅ (done)

- [x] Cargo workspace: `core`, `pdf-engine`, `viewer`, `storage`, `search`
- [x] PDFium rendering via `pdfium-render` (native lib fetched by script)
- [x] Open/close PDFs, page rendering over a `pdfpage://` custom protocol
      (disk cache, no base64-over-JSON)
- [x] Virtualized continuous scrolling (only nearby pages mounted),
      scale bucketing, LRU-cache + render-scheduler logic in `hippo-document`
- [x] Zoom in/out, fit width, fit page, page navigation, thumbnails sidebar
- [x] In-document search (extracted text, jump-to-hit)
- [x] Reading position persistence (SQLite), recent documents, drag & drop
- [x] Light / dark / sepia themes, keyboard shortcuts
- [x] Text selection/copy (char geometry text layer via PDFium)
- [x] Highlight annotations (drag-to-create with note, overlay, Notes tab, delete)
- [x] Bookmarks (Ctrl+D, panel, delete)
- [x] Table of contents from the PDF outline (sidebar Outline tab)
- [x] Two-page book-spread view, rotation 0–270°, fullscreen (F11)
- [x] Password-protected PDFs: detection + unlock prompt
- [x] Search result highlighting overlay on pages (text layer)

Roadmap and remaining phases: see `TODO.md`. Sidebar has Pages / Outline /
Bookmarks / Notes tabs; enable 🖍 Highlight and drag on a page to annotate.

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
cargo test --workspace                 # Rust tests (engine compiles with pdfium via the desktop crate's default feature)
cargo run -p hippo-document --features pdfium --example smoke -- path/to/file.pdf

# desktop (dev):
npm --prefix app/desktop install
npm --prefix app/desktop run tauri dev
```

Manual binary: `cargo build -p hippocodex-desktop && ./target/debug/hippocodex-desktop`
(run from the repo root so `third_party/pdfium/` resolves, or set
`PDFIUM_LIB_PATH`).

## Layout

```
crates/core        types, traits (DocumentRenderer/Search/Storage), errors — no UI/native deps
crates/pdf-engine  PDFium renderer + lopdf text extraction (feature `pdfium`)
crates/viewer      pure scheduling logic: scale bucketing, visible range, tiles, LRU, epochs
crates/storage     SQLite (rusqlite): documents, reading progress, bookmarks, annotations
crates/search      in-document search over extracted text
app/desktop        Tauri 2 shell + Svelte 5 frontend (virtualized viewer)
scripts/           fetch-pdfium.sh
docs/              architecture notes
```

Data locations (via Tauri path APIs): SQLite DB under the app-data dir,
rendered-page PNG cache under the app-cache dir. PDFs stay where they are
("linked" storage); the database only references them.
