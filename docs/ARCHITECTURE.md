# Architecture (Phase 1 as built)

Implements the modular plan with a few pragmatic deviations, recorded here so
future phases don't re-litigate them.

## Decisions kept

- **Cargo workspace**, engine separated from the Tauri shell
  (`crates/*` are reusable without Tauri; `app/desktop` is a thin adapter).
- **PDFium in Rust** via `pdfium-render`, behind the `DocumentRenderer`
  trait in `hippo-core`. PDFium handles are `!Send/!Sync` by design, so the
  engine lives behind a `Mutex` and the trait requires `Send` only.
- **Page transport**: rendered PNGs are disk-cached and returned as bytes
  by the `render_page_bytes` command; the frontend displays them via Blob
  object URLs. (An earlier custom-protocol design (`pdfpage://`) was
  replaced after repeated blank-page failures on WebKitGTK — deterministic
  hash + URL-format bugs — in favour of this boring, robust path. Both
  reference viewers the user pointed at (previous Hippocodex, Paperwren)
  likewise keep rendering inside the webview rather than fighting
  custom-scheme image loading.)
- **Virtualized scrolling**: the frontend mounts only pages near the
  viewport (overscan ±2) inside a full-height spacer; the range math mirrors
  `hippo_document::visible_page_range` so both sides agree.
- **Scale bucketing** (`SCALE_LADDER`) on both sides so zooming reuses
  cached renders instead of re-rendering at every fractional zoom.
- **SQLite is the source of truth**; PDFs are tracked by path (linked
  mode) and, on open, also copied into a content-addressed blob store
  (SHA-256, deduplicated; managed mode). Annotation rects are normalized
  (0..1) coordinates.
- **Cancellation**: `RenderScheduler` epochs in `hippo-document`; the current
  desktop shell renders synchronously per request (dedupe via the disk
  cache), so epochs become load-bearing when prefetch/background rendering
  lands.

## Deviations from the original plan

| Plan | Built | Why |
| --- | --- | --- |
| SQLx | rusqlite (bundled SQLite) | Sync API fits the mutex-held storage; zero native build deps; repository layer is the swap point if async SQLx is ever needed. |
| Tailwind CSS | Hand-written CSS with theme tokens | Fewer moving parts for Phase 1; utility classes can be adopted incrementally. |
| Text extraction via PDFium | lopdf | pdfium-render 0.8's text API is awkward to use for full-document extraction; lopdf is pure Rust and adequate for search. Both sit behind `page_text()`. |
| Multi-document sessions | One open document at a time | Phase 1 scope; `DocumentId` (path) and per-document caches already support multiple later. |
| Tantivy / OCR / operations crates | Not yet | Phase 3+. `hippo-search` implements in-document search behind the same trait. Library search strategy (FTS5-first): [SEARCH.md](SEARCH.md). |

## Threading model

- Tauri async commands → `spawn_blocking` for engine/storage work.
- One `PdfEngine` behind `Mutex` (serialises all PDFium access).
- Text extraction for the open document happens once at open (blocking),
  powering instant in-document search.

## Known Phase 1 limitations

- Password-protected PDFs: open fails with a parse error (pdfium-render 0.8
  has no typed password error); needs-password detection is TODO.
- libpdfium is resolved from disk, not bundled yet.
- Icons are placeholders (solid RGBA squares) — regenerate with `tauri icon`.

## Performance notes / test corpus (TODO)

Build a corpus early (large, scanned, encrypted, complex-font, form-heavy
PDFs) and measure: open time, time-to-first-page, scroll jank at fit-width,
memory with a 500-page document. The smoke example
(`cargo run -p hippo-document --features pdfium --example smoke -- file.pdf`)
is the current harness for render correctness.
