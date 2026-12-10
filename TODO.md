# Hippocodex roadmap

## Phase 1 — Core viewer ✅ (done)

- [x] Tauri 2 + Svelte 5 frontend
- [x] Rust PDFium integration (`pdfium-render`, feature-gated, fetch script)
- [x] Open and close PDFs (+ drag & drop, recent documents)
- [x] Page rendering via `pdfpage://` custom protocol + disk cache
- [x] Zoom and navigation (fit width / fit page / custom, page input)
- [x] Virtual scrolling (viewport ± overscan pages only)
- [x] Page thumbnails (lazy, IntersectionObserver)
- [x] Reading position persistence (SQLite; page + zoom + scroll offset)
- [x] In-document search with jump-to-hit
- [x] Light / dark / sepia themes, keyboard shortcuts

## Phase 2 — Complete reading experience (mostly done)

- [ ] Text selection + copy (text layer positioned over rendered pages; use
      PDFium char geometry — remaining Phase 2 item)
- [x] Highlights/notes UI: drag on page → highlight with optional note,
      overlay rendering, Notes sidebar tab with delete
- [x] Bookmarks UI (commands + panel, Ctrl+D / 🔖 button, delete)
- [x] Table of contents (PDFium outline → sidebar Outline tab, indent by level)
- [x] Two-page layout (book spreads), rotation (0/90/180/270), fullscreen (F11/⛶)
- [x] Password-protected PDF detection (lopdf) + unlock prompt (verified with
      a Ghostscript-encrypted test PDF: no/wrong/correct password)
- [ ] Search result highlighting overlay on pages (positions need char geometry)

## Phase 3 — Document management

- [ ] Library view (grid/list from SQLite), collections/tags UI
- [ ] Import modes: managed copy vs linked reference
- [ ] Background prefetch rendering using `RenderScheduler` epochs + LRU
- [ ] Tantivy library-wide full-text index (rebuildable from SQLite+text)
- [ ] OCR (Tesseract) for scanned documents; extraction job tracking
- [ ] PDF operations crate: merge/split/extract/rotate pages, print
- [ ] Bundle libpdfium with the app (Tauri resources) + real icons

## Phase 4 — Advanced

- [ ] Document comparison (side-by-side, synced scroll)
- [ ] Study mode: notes/flashcards from annotations
- [ ] Optional local/cloud RAG assistant with page-cited answers
- [ ] Vault export/import, cross-device sync

## Phase 5 — Ecosystem

- [ ] Android target reusing `crates/*` (native PDFium packaging investigation)
- [ ] CLI front-end over `hippo-pdf-engine`

## Cross-cutting

- [ ] Test corpus: large/scanned/encrypted/complex-font/form PDFs + perf budgets
- [ ] Retina rendering: multiply render scale by devicePixelRatio (partially
      wired — frontend already requests `zoom * dpr`)
- [ ] Tile-based rendering for high zoom (`hippo_viewer::visible_tiles`)
- [ ] CI: cargo test/clippy + frontend build on push
