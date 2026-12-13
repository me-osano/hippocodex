# OCR: options assessment (not yet implemented)

> **Status:** research note for a possible future phase. No OCR engine is
> bundled today; scanned PDFs show low extraction quality and no text
> layer (selection/search limited to metadata only).
> Constraints carried over from the whole project: offline-first,
> zero budget (no paid APIs/keys), Rust + Tauri 2, per-platform bundling
> already solved once for PDFium (`scripts/fetch-pdfium.sh` +
> `tauri.<platform>.conf.json` overlays).

## Why OCR would matter here

1. **Search**: FTS indexes `page_texts`; scanned pages currently index
   little or nothing, so full-text search misses them.
2. **Selection/highlights**: the text layer (`page_text_lines`) needs
   char geometry; OCR word boxes could populate it approximately.
3. **Reading**: scanned books/papers are unreadable to find-in-page and
   copy/paste without a text layer.

Costs: CPU seconds per page (background job, must not block UI),
model/native payload size in installers, and accuracy variance on poor
scans (garbage text indexed/confidently wrong selections).

## Candidates

| Engine | Pros | Cons |
|---|---|---|
| **ocrs** (Rust, RTen ONNX inference) | Pure Rust — no native libs to fetch/bundle per OS; `cargo` dependency + model files as Tauri resources. Word/line boxes in output (selection layer friendly). Fast to evaluate in CI. | Early preview ("expect more errors than commercial engines"); **Latin script only** today; accuracy below Tesseract/PaddleOCR on hard scans; single-maintainer project. |
| **Tesseract** (`tesseract`/`leptess` dynamic, or `tesseract-ocr-static`) | Most mature for clean typed documents; 100+ languages; TSV/hOCR box output; battle-tested via ocrmypdf. | Native `libtesseract` + `leptonica` per platform (fetch scripts ×3 OSes, like PDFium but more libs); static builds are slow/fragile; each language's `tessdata` is ~10–30 MB; needs preprocessing (deskew/upscaling) for photos. |
| **RapidOCR / PaddleOCR** via ONNX (`ort` crate) | Best multilingual accuracy (CJK, Arabic, …); small models (English recognition ≈13 MB, PP-OCRv6-tiny ≈6 MB); Apache-2.0. | `onnxruntime` native library per platform (fetch + rpath/lib-load quirks, esp. macOS); three-model pipeline (detect/classify/recognize) more code; model downloads must be vendored for offline use. |
| **Python sidecar** (ocrmypdf, PaddleOCR, Surya, EasyOCR) | ocrmypdf is the reference searchable-PDF pipeline; Surya accuracy excellent. | Python + Ghostscript + deps = hundreds of MB, slow cold start, hardest Tauri packaging story. Rejected for this app's size/offline goals. |
| **Tesseract.js** (WASM in webview) | Zero native dependencies. | Slow on the UI thread, large WASM+data payloads, poor fit for batch background OCR. Rejected. |

## Recommendation

Prototype **ocrs** behind an `ocr` cargo feature in `hippo-document`
(mirroring the `pdfium` feature pattern), evaluated against a
`TODO 1.5`-style real-corpus pass: accuracy on our own scanned samples
vs a Tesseract CLI baseline, installer size delta, and tokens/sec.
Keep the engine behind a small `OcrEngine` trait so a PaddleOCR/ONNX
backend can replace it later if Latin-only accuracy disappoints —
the integration points below don't change.

## Integration sketch (when prioritized)

- **Trigger**: documents whose extraction quality is low/absent
  (already computed for the ★/% display), via the existing background
  indexer `jobs` system; opt-in per document ("Recognize text") plus a
  Settings toggle for auto-on-import. Never block opening/reading.
- **Pipeline**: render page via PDFium at 200–300 dpi → OCR → store as
  `page_texts` rows stamped with a new `PARSER_VERSION`
  (`…+ocrs-v1`) so re-indexing & bundle portability keep working →
  FTS picks it up through the existing chunking path unchanged.
- **Selection layer**: map OCR word boxes back to `TextLine`s in
  `page_text_lines` when PDFium yields no chars for a page; word-level
  spans are approximate (no per-char boxes) but enable copy/search
  highlights. Our column-aware line reconstruction can consume word
  boxes as pseudo-char runs.
- **Provenance**: record OCR'd pages (quality score already exists) so
  search snippets can be treated accordingly; do not overwrite a real
  embedded text layer — OCR is a fallback only.
