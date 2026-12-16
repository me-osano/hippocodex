# OCR in Hippocodex (implementation)

> **Status:** implemented behind the `ocr` cargo feature (off by
> default; desktop builds enable it with `--features ocr`).
> Research history lives in `docs/research/OCR.md`.
> Reference implementation studied: Paperwren (Tesseract.js WASM);
> Hippocodex uses **native Tesseract** instead — see Engine choice.

## What it does

Scanned/image-only PDF pages have no embedded text: unsearchable in
FTS and unselectable in the reader. With OCR enabled, those pages are
recognized on-device during background indexing and on demand for the
selection layer. Born-digital text always wins — OCR is a fallback
purely for pages where PDFium yields no characters, and the two
provenances stay distinguishable in storage.

Standalone image documents (photos of pages, slides, whiteboards) are
indexed the same way: the background indexer decodes the library
image (bounded to a 2600 px long edge), recognizes it on the PDFium
worker thread (`Job::OcrRaster` — the recognizer stays single-owner),
and stores one page-0 text row stamped `image-ocr-v1` plus the OCR
line boxes, so image documents become full-text searchable. Images
that cannot be decoded (SVG, HEIC, …) store a single empty row so the
startup scan does not retry them forever. Without an OCR build or
tessdata, image documents are simply not queued.

## Engine choice: native Tesseract via `tesseract-ocr-static`

- `tesseract-ocr-static` 0.1.2: statically-built, ergonomic Rust API
  over Tesseract 5.5 + Leptonica 1.87. Its build script downloads
  **hash-pinned prebuilt archives** (BLAKE2-verified) for known
  targets and generates bindings with bindgen — so the only build-time
  prerequisite is **libclang**; nothing is downloaded at runtime and
  no Tesseract shared libraries ship in the installer (statically
  linked). License: Apache-2.0 (engine + tessdata_fast).
- The trait seam (`OcrEngine` in `hippo-core`) keeps the engine
  replaceable (ocrs/PaddleOCR later) without touching callers.
- Paperwren precedent: their WASM build avoids native packaging at a
  ~6 s/A4-page speed cost; native in-process recognition measured
  here at ~1.1 s for a 300 dpi synthetic A4-class page.

## Architecture

```
indexing session (desktop worker, priority 4)
  └─ engine.page_text(page)                      PdfEngine (hippo-document)
       ├─ PDFium layout lines (embedded text) ──► page_texts (pdfium-layout-v2)
       └─ empty? → render 300 dpi (pixel-capped)
                    → TesseractOcr::recognize()  (60s-class pages bounded by raster cap)
                    → TSV parse → lines
                    → page_texts (pdfium-ocr-v1 when any page OCR'd)
       └─ FTS5 indexing unchanged downstream

reader selection layer
  └─ engine.page_text_lines(page)
       ├─ PDFium chars → XY-cut layout lines (unchanged)
       └─ empty? → same OCR path (session-cached per page)
                    → TextLine { rect, text } per OCR line
```

Placement (no new crate): trait/types in `hippo-core`
(`OcrEngine`, `OcrLine`, `OcrWord`); implementation in
`crates/document/src/ocr.rs` (feature `ocr`); orchestration is the
existing worker indexing session in `app/desktop/src-tauri` —
`IndexSession` tracks whether any page came from OCR
(`engine.page_was_ocrd`) and the save is stamped
`OCR_PARSER_VERSION = "pdfium-ocr-v1"` when so (the stamp is
provenance only now — reindexing is count-based, see the fresh-schema
policy in LIBRARY §3). OCR line boxes from indexing persist in
`ocr_lines` (schema v9) and `get_page_text_lines` serves them
directly; pages OCR'd live while viewing are session-cached in the
engine.

OCR settings: language is selectable in Settings → Reading (options
are the `*.traineddata` stems found in the resolved tessdata dir;
default `eng`, persisted in Appearance settings and applied to the
worker engine via `set_ocr_language`). Enablement = compile feature
+ tessdata present.

## Security properties

- **In-process, no subprocess**: Tesseract runs as a statically
  linked library on the existing single PDFium worker thread. No
  shell, no command construction — there is no injection surface
  from document content.
- **No network at runtime**: engine code and `eng.traineddata`
  (≈4 MB, tessdata_fast) are bundled locally. The only download is
  at *build* time (the static crate's hash-pinned prebuilt archive,
  verified BLAKE2 before extraction; `scripts/fetch-tesseract.sh`
  similarly SHA-256-pins the language data).
- **Bounded work**: recognized rasters pass through the same pixel
  budget as display renders (≤24 Mpx, ≤8192px/dim
  via `capped_render_scale`); OCR runs only on pages with no embedded
  text, at worker priority 4 (below renders/text), cancellable by
  epoch/document close like indexing. (The crate's timeout-monitor
  API segfaulted in local testing — 0.1.2 — so bounding is by raster
  budget + worker isolation instead; revisit if upstream fixes it.)
- **Tessdata resolution** (first match wins, each must contain
  `eng.traineddata`): `HIPPO_TESSDATA_DIR` env → bundle resource dir
  `tessdata/` (Tauri `bundle.resources`) → dev tree
  `third_party/tessdata/`. Paths are passed as C strings after a NUL
  check; a missing/unreadable data dir disables OCR cleanly
  (embedded-text extraction is unaffected).
- **Untrusted input discipline**: page images come from our own
  PDFium renders of the user's documents (same trust boundary as
  display rendering); Tesseract output is treated as untrusted text
  — quality scoring discounts control/private-use-heavy output, and
  everything downstream is plain text (never markup/HTML).

## Building & bundling

```sh
./scripts/fetch-tesseract.sh          # eng.traineddata → third_party/tessdata/ (+ libclang check)
cargo tauri dev --features ocr        # dev with OCR (needs libclang for bindgen)
cargo tauri build --features ocr      # packaged build (tessdata via bundle.resources)
```

Prerequisites by OS (build-time only): Debian/Ubuntu
`apt install libclang-dev`; Arch `pacman -S clang`; macOS
`brew install llvm` (+ `LIBCLANG_PATH`); Windows: LLVM installer.
CI has a dedicated `ocr` job (ubuntu + `libclang-dev`) that tests
`hippo-document --features pdfium,ocr`; the default workspace build
stays feature-off so existing contributor builds are unaffected.

Manual runtime override: `HIPPO_TESSDATA_DIR=/path/to/tessdata`.

## Testing

- Unit: TSV parsing/grouping fixtures in `crates/document/src/ocr.rs`
  (word→line grouping, confidence filtering, normalization).
- End-to-end (ignored by default, needs libpdfium + fixture):
  `pdf::tests::ocr_scanned_pdf_end_to_end` — image-only PDF in,
  recognized lines + provenance flag out:
  `HIPPO_TEST_SCANNED_PDF=… HIPPO_TESSDATA_DIR=… cargo test -p hippo-document --features pdfium,ocr -- --ignored ocr`
- CI: `ocr` job above (pure-logic tests; PDFium-dependent test
  self-skips without the library).

## Limitations / follow-ups

- Language must be present as tessdata (`eng.traineddata` ships via
  `scripts/fetch-tesseract.sh`; other languages are fetched the same
  way once the script grows options — the Settings select lists
  whatever is installed).
- Preprocessing is grayscale + percentile contrast stretch only;
  no deskew/thresholding: clean scans read well, skewed phone photos
  will be poor — Paperwren's data shows preprocessing decides harsh
  scans, so deskew is the first quality upgrade to consider.
- OCR line boxes persist in `ocr_lines` (schema v9) from indexing;
  pages OCR'd only via live viewing (never indexed) are recomputed
  per session (engine cache).
- No confidence-based UI surfacing yet (words carry confidence in
  the engine types; the selection layer currently shows plain lines).
