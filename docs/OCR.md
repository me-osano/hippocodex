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

## Recommended implementation plan (best approach)

**Engine decision: `ocrs` first, behind a trait.** ocrs is pure Rust
(RTen ONNX inference, no native libraries to fetch or bundle per OS —
the PDFium fetch-script pattern is avoided entirely), returns word and
line boxes, and is a plain cargo dependency. Its weaknesses (Latin-only,
early-preview accuracy) are acceptable for phase 1 and are exactly what
the evaluation gate below measures. A `OcrEngine` trait in
`hippo-document` (`fn recognize(page_image, w, h) -> Vec<OcrLine>`)
keeps a PaddleOCR/ONNX backend swap-in later for multilingual support
without touching callers. Models (~a few MB detection + recognition)
ship as Tauri bundle resources loaded from bytes — never downloaded
at runtime, per the offline invariant.

**Pipeline reuses existing machinery end to end:**

1. **Trigger** — pages whose stored text is empty or whose quality is
   0 (scanned/image pages). Surface in the library detail pane
   ("No text layer — scanned page" + *Recognize text* button), a reader
   banner on scanned documents, and an opt-in Settings toggle for
   auto-recognize on import (default off).
2. **Work queue** — a background job at the lowest worker priority
   (below renders, text lines, indexing), rendered through the existing
   PDFium path at 300 dpi with the render pixel budget applied
   (`capped_render_scale`), cancellable on document close/epoch change
   like `StartIndex` sessions. OCR is CPU-heavy; it must never compete
   with first paint or scrolling.
3. **Storage (phase 1: text only)** — OCR text lands in `page_texts`
   stamped with its own parser version (`pdfium-ocrs-v1`), so FTS
   indexing, chunking, snippets, and the version-gated reindex all work
   unchanged, and OCR-derived text stays distinguishable from embedded
   text. Quality scored with `extraction_quality_of`; pages whose
   usable-character ratio is very low (< 0.8) are *not* indexed
   (photo noise would pollute search) but still count as attempted.
4. **Storage (phase 2: selection boxes)** — persist OCR line boxes in a
   new table (schema v9) keyed by (document, page); `page_text_lines`
   falls back to them when PDFium yields no chars, giving scanned
   pages a working selection/copy layer with word-level spans fed
   through the existing line reconstruction. Phase 1 deliberately
   ships search-only to bound scope.
5. **Never overwrite** embedded text: OCR runs only where PDFium
   extraction is empty.

**Evaluation gate before shipping phase 1:** a golden set of ~20 real
scanned pages (clean documents, book pages, forms, low-contrast
photocopies) scored by character error rate against a Tesseract CLI
baseline. Ship ocrs if it is within ~2 CER points of Tesseract on
clean documents (its preprocessing-free pipeline usually is); if it
lags badly, evaluate the PaddleOCR/ONNX backend behind the same trait
instead. Also measure installer-size delta (models) and seconds/page
on a mid-range laptop to set the background-job budget.

**Rollout:** (1) trait + ocrs spike under an `ocr` cargo feature with
the eval harness, not user-visible; (2) indexing integration + detail
pane/reader triggers; (3) persisted line boxes for selection;
(4) multilingual backend only if user corpus demands it.
