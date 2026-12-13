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
| **Tesseract.js** (WASM in a Web Worker) | Zero native dependencies; the approach Paperwren ships (see below): LSTM core ≈3 MB raw / ~1 MB brotli, `tessdata_fast` ≈0.6–1.8 MB brotli per language; TSV word boxes + confidence; 100+ languages. Runs in a dedicated worker, so batch background OCR works (Paperwren: ~6 s/A4 page at 200 dpi on a laptop CPU, 41–57 MB heap). | WASM speed ceiling (~native Tesseract is faster); one language per run; Nastaliq-class scripts poor; JS-side engine behind the trait (still no network: core + data are local assets). |

## What Paperwren does (studied 2026-12-14)

Paperwren (Tauri, pdf.js viewer) ships OCR as **Tesseract.js in a
worker** (`tesseract.js-core` LSTM/SIMD WASM), chosen over native
builds on measured size/speed/accuracy (`docs/ocr-evaluation.md` in
that repo): native Tesseract packaging, PaddleOCR (~8 MB/script →
~45 MB for their script set, size-only comparison), ML Kit
(~4 MB/script/arch, Android-only, missing Arabic), and OS system OCR
(language-pack dependent) were all evaluated and rejected.
Pipeline: skip pages that already have text → draw page at 200 dpi →
`cleanPage` preprocessing (decisive: without it, harsh synthetic scans
were 86–100% character errors) → Tesseract TSV → lines/words with
normalized boxes and confidence thresholds. Results persist per
document content-key in the app store (incremental per page, with
Settings undo), and delivery can embed an invisible text layer into a
*copy* of the PDF (original untouched; +~12 KB). Self-noted gaps:
real scans/multi-column/tables untested, one language per run,
long-document memory untested.

## Recommendation (revised after Paperwren study)

Benchmark **two** zero-native-dependency horses behind an
`OcrEngine` trait in `hippo-document` / worker layer: **ocrs**
(pure Rust, Latin-only, preview accuracy) vs **Tesseract.js**
(multilingual, mature TSV/confidence, Paperwren-proven in a Tauri
webview). The native-Tesseract path's bundling cost (libtesseract +
leptonica per OS) is what both alternatives exist to avoid.
Evaluation follows Paperwren's template: `TODO 1.5`-style golden set
(clean scans + harsh synthetic degradations), character-error-rate
per language/script, seconds/page, heap, and installer delta —
then pick. A PaddleOCR/ONNX backend remains the later swap-in if
both fall short on hard layouts. Design points adopted from the
external proposal under review: provenance separation (our
`parser_version` stamp is the equivalent of a `source` column;
embedded and OCR text never overwrite each other), page-incremental
processing with cancellation/progress, normalized boxes with the
crop/rotation transform preserved (the class of bug fixed for
embedded text this quarter), and searchable-OCR-in-database before
any searchable-PDF export. Embeddings/sqlite-vec and Android/ML Kit
are out of scope: no-embeddings is a standing v1 decision, and
Hippocodex is desktop-only today.

## Code placement (no new crate required)

OCR slots into the existing layout; a new crate is not needed:

- **Trait + result types** in `crates/core` (`engine.rs`/`types.rs`),
  next to `DocumentRenderer` — the pattern every engine already follows.
- **Engine implementation** in `crates/document/src/ocr.rs` behind an
  `ocr` cargo feature (mirroring `pdfium`): that crate already owns
  page rasterization (`render_page_png` → `DynamicImage`), which is
  OCR's input, and the `image` dependency. For native Tesseract this
  means a vendored/static binding (the SQLCipher vendored-OpenSSL
  precedent) or dynamic linking with per-OS fetch scripts like
  PDFium's; for ocrs it is a plain cargo dependency. Language data
  ships as Tauri bundle resources either way.
- **Orchestration** as a desktop worker job in
  `app/desktop/src-tauri/src/engine.rs`, beside `StartIndex`: page
  selection (no usable text), rendering, OCR, `save_page_texts` with
  the OCR parser version, progress/cancellation via the existing
  `jobs` rows. Storage and FTS need no changes in phase 1.

A separate `crates/ocr` becomes worthwhile only if a second consumer
appears (e.g. OCR for standalone image documents, which don't need
PDFium). If Tesseract.js (WASM) wins the benchmark instead, there is
no Rust engine crate at all — a TypeScript worker module behind the
same trait-shaped interface, with the Rust worker handing it page
rasters over IPC; workable, but strictly more plumbing than an
in-process engine for background batch jobs.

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

**Engine decision: benchmark ocrs vs Tesseract.js behind a trait.**
Both avoid native-library bundling (the PDFium fetch-script pattern);
ocrs is pure Rust but Latin-only/preview-quality, Tesseract.js is
multilingual with TSV boxes+confidence and a shipped Tauri precedent
(Paperwren) but WASM-speed-bound. An `OcrEngine` trait
(`fn recognize(page_image, w, h) -> Vec<OcrLine>`) in
`hippo-document` / the desktop worker layer keeps a PaddleOCR/ONNX
backend swap-in later without touching callers. Models/language data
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
baseline. Ship the winner if it is within ~2 CER points of the best
candidate on clean documents; if both lag badly on hard layouts,
evaluate the PaddleOCR/ONNX backend behind the same trait instead.
Also measure installer-size delta (models) and seconds/page
on a mid-range laptop to set the background-job budget. Include
harsh degradations (low dpi, tilt, noise, shadow) in the corpus —
Paperwren's numbers show preprocessing, not the engine, decides
those pages.

**Rollout:** (1) trait + both engines spiked (ocrs under an `ocr`
cargo feature; Tesseract.js in a worker) with
the eval harness, not user-visible; (2) indexing integration + detail
pane/reader triggers; (3) persisted line boxes for selection;
(4) multilingual backend only if user corpus demands it.
