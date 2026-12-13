# OCR (scanned pages)

Recognize text on scanned/image-only PDF pages so they become
searchable and selectable — entirely on-device with native
Tesseract. Implementation handbook: [`../OCR.md`](../OCR.md).

## Enabling

OCR is an opt-in build (`--features ocr`, needs libclang at build
time) and needs language data next to the app:

```sh
./scripts/fetch-tesseract.sh     # eng.traineddata → third_party/tessdata/
cargo tauri dev --features ocr   # or tauri build --features ocr
```

Without the feature or the data, OCR is absent and scanned pages
simply show quality 0 — nothing else changes.

## What happens

- During background indexing, pages with **no embedded text** are
  rendered at 300 dpi and recognized; the text is stored with an OCR
  provenance stamp (`pdfium-ocr-v1`) distinct from embedded text and
  flows into FTS like any other page text. Embedded text is never
  overwritten.
- In the reader, scanned pages get a working selection layer from
  OCR line boxes (persisted from indexing in `ocr_lines`), so copy
  and find-in-page work too.
- **Settings → Reading → OCR language** picks the recognition
  language from whatever `*.traineddata` files are installed
  (default `eng`); switching applies to new OCR runs.
- Recognition runs on the low-priority background worker with a
  contrast-stretched grayscale preprocessing step; quality scoring
  discounts garbage output the same way it discounts bad embedded
  text.

## Limits

- Deskew/threshold preprocessing for skewed phone photos is not yet
  included — clean scans read well, tilted ones may not.
- One language per run; languages must be present as tessdata.
- OCR'd portraits of handwriting will be poor (Tesseract is a
  print-OCR engine).

## Where things live

`crates/document/src/ocr.rs` (TSV parsing + Tesseract wrapper),
engine fallback in `crates/document/src/pdf.rs`, worker wiring in
`app/desktop/src-tauri/src/engine.rs`; full design, security notes,
and packaging in `../OCR.md`.
