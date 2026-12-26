# OCR Handling Deep Review

## Project Overview
Hippocodex uses **native Tesseract** (via `tesseract-ocr-static` 0.1.2, Tesseract 5.5 + Leptonica 1.87) as its OCR engine, compiled behind the `ocr` cargo feature. OCR runs on the single PDFium worker thread, is cached per-page-per-session, and stores line boxes in an SQLite `ocr_lines` table (schema v9) for the selection layer.

---

## Architecture Diagram

```
indexing session (worker, priority 4)
  └─ engine.page_text(page) — PdfEngine (hippo-document)
     ├─ PDFium layout lines (embedded text) ──► page_texts (pdfium-layout-v2)
     └─ empty? → render 300 dpi → TesseractOcr::recognize()
                 → TSV parse → lines
                 → page_texts (pdfium-ocr-v1 when any page OCR'd)
  reader selection layer
    └─ engine.page_text_lines(page)
       ├─ PDFium chars → layout lines (unchanged)
       └─ empty? → same OCR path (session-cached per page)
                   → TextLine { rect, text } per OCR line
```

---

## Strengths

1. **In-process, no subprocess**: Tesseract runs statically linked on the existing worker thread. No shell, no command construction, no network at runtime. This is a major security advantage over WASM-based OCR approaches.

2. **Proper caching strategy**:
   - `ocr_cache` (per PdfEngine session) holds `HashMap<PageIndex, Vec<OcrLine>>`
   - `page_was_ocrd()` tracks which pages were OCR'd for provenance
   - Caches are cleared on `set_ocr_language()` to avoid stale results
   - Indexing persistently stores OCR lines in `ocr_lines` SQLite table

3. **Good preprocessing**: Grayscale conversion + 1–99 percentile contrast stretch (`grayscale_stretch` in `ocr.rs`). The stretch is anchored on extreme percentiles, so clean renders are barely affected while faded scans benefit.

4. **Language configuration**: Users can select OCR language via Settings → Reading. The language is persisted in Appearance settings and applied via `set_ocr_language()`, which drops the recognizer and clears caches.

5. **Provenance tracking**: `OCR_PARSER_VERSION = "pdfium-ocr-v1"` stamped on `page_texts` when any page is OCR'd. This allows detecting OCR-derived text vs native PDF text for potential reindexing.

6. **Pixel budget bounded**: OCR rasters obey the same caps as display renders (≤24 Mpx, ≤8192px/dim via `capped_render_scale`). This prevents OCR from allocating unbounded bitmaps on huge pages.

7. **Thread-safe recognizer caching**: The `TesseractOcr` recognizer is wrapped in `std::sync::Mutex` and lazily re-created when the language changes. The `Send` impl is sound because access is always behind the worker thread's Mutex.

---

## Areas for Improvement / Advice

### 1. OCR Quality Filtering & Scoring
**Current**: `parse_tsv` filters individual words with `conf < 0`, then computes per-line average confidence. No overall quality threshold or scoring is applied before persisting.

**Advice**: Consider adding a minimum average confidence threshold (e.g., 60%) when deciding whether to OCR a page and whether to surface OCR lines in the UI. Lines with very low confidence could be semi-transparent or otherwise visually de-emphasized in the selection layer.

### 2. Contrast Stretch Parameters
**Current**: `grayscale_stretch` uses 1st/99th percentile clip. This is a fixed hard-coded range.

**Advice**: Make the percentile thresholds configurable (via env vars or a config struct). Some documents may have very dark text on off-white background where the 1st percentile still clips legitimate text, or very light text where the 99th percentile clips too much. Expose these as tunable parameters.

### 3. Deskew / Rotation Correction
**Current**: Pages are rendered at 300dpi without deskewing. The docs explicitly note: "skewed phone photos will be poor — deskew is the first quality upgrade to consider."

**Advice**: If the roadmap includes improved OCR quality for photos, adding deskew (Hough transform or similar) before Tesseract recognition would have the biggest impact. This is the single most effective preprocessing step for real-world scanned documents.

### 4. Tessdata Resolution & Runtime Override Clarity
**Current**: Resolution order is `HIPPO_TESSDATA_DIR` env → bundle resource dir `tessdata/` → dev tree `third_party/tessdata/`. Missing tessdata disables OCR cleanly.

**Advice**: Consider adding a runtime check at engine init that validates the tessdata directory contains at least the default `eng.traineddata`, with a clear error message. The current "fails on first recognize" flow is functional but could be more user-friendly.

### 5. Standalone Image OCR is Single-Page Only
**Current**: Image documents get OCR on page 0 only (via `needs_indexing(Image, false, 1, 0, true)` in `engine.rs:673`). Multi-page image OCR is not supported.

**Advice**: If multi-page image support is a future requirement, the OCR raster job queue infrastructure already supports it (`submit_ocr_raster` enqueues per-page jobs). Would need to extend the indexing session to iterate over image pages and OCR each.

### 6. Confidence UI Surface
**Current**: OCR words carry confidence (0–100), and lines compute average confidence, but the selection layer currently shows plain lines without confidence indication. The docs note: "No confidence-based UI surfacing yet."

**Advice**: If the selection layer could surface confidence (e.g., dimmer/invisible low-confidence lines, or a confidence badge), users could distinguish reliable from unreliable OCR text. This would require UI changes beyond the core OCR code.

### 7. Malformed TSV Edge Cases
**Current**: `parse_tsv` uses `unwrap_or(0.0)` and `unwrap()` for TSV column parsing. While Tesseract output is generally well-formed, edge cases could cause panics.

**Advice**: Add defensive checks / `panic!` guards with descriptive messages instead of raw `unwrap()`. The TSV parser is a single point of failure if Tesseract output format changes between versions.

### 8. Hayro Engine OCR Incompatibility
**Current**: `AnyEngine::recognize_raster` returns `EngineUnavailable` for Hayro backend. OCR raster recognition requires PDFium.

**Advice**: If Hayro is the preferred engine, OCR raster recognition is simply unavailable. Document this clearly in the UI — if a user switches to Hayro and tries to OCR an image-only page, they should get a graceful message rather than a silent failure.

### 9. OCR Line Box Persistence Granularity
**Current**: `save_ocr_lines` replaces all lines for a page in a single transaction. No per-line versioning or incremental updates.

**Advice**: This is fine for the current use case (selection layer needs full-page line boxes). If future work needs incremental updates (e.g., user corrections to OCR lines), consider adding a `revision` column or incremental merge logic.

### 10. No OCR Timeout / Cancellation
**Current**: The docs mention: "The crate's timeout-monitor API segfaulted in local testing — 0.1.2 — so bounding is by raster budget + worker isolation instead."

**Advice**: The current approach (pixel budget + worker thread isolation) is reasonable, but add monitoring/alerting if OCR jobs consistently take >X seconds. Consider a per-page OCR timeout via `std::thread::Builder` name or a watchdog that cancels long-running recognitions.

### 11. Language Change During Session
**Current**: `set_ocr_language` drops the recognizer and clears `ocr_cache` + `ocrd_pages`. New pages will use the new language, but already-indexed pages retain old OCR results until the session restarts.

**Advice**: This is correct behavior — stale results would be worse than no results. However, document this: changing language mid-session only affects *new* OCR runs. Users must close/reopen the document for the new language to apply to all pages.

### 12. OCR for Scanned PDFs: 300dpi Render Cap
**Current**: `ocr_page_lines` renders at `300.0 / 72.0` scale (≈4.17×). Pixel budget caps apply.

**Advice**: Verify that 300dpi is optimal for the target document types. Some very fine print may benefit from 400dpi, while coarse documents work fine at 300dpi. Make this configurable if the quality budget allows.

---

## Security Properties (Verified)

- ✅ In-process, no subprocess — no injection surface from document content
- ✅ No network at runtime — tessdata_fast (~4 MB) bundled locally, downloaded only at build time with BLAKE2 verification
- ✅ Bounded work — raster budget + worker isolation (timeout-monitor known issue, revisit)
- ✅ Tessdata path sanitization — C-string conversion with NUL check prevents path injection
- ✅ Untrusted input discipline — page images from own PDFium renders; Tesseract output treated as plain text never markup/HTML

---

## Summary of OCR Data Flow

1. **Indexing**: Worker renders page at 300dpi → `TesseractOcr::recognize()` → `parse_tsv()` → `OcrLine` vec → `save_ocr_lines()` → SQLite `ocr_lines` table + `page_texts` with `pdfium-ocr-v1` version
2. **Reader**: `page_text_lines()` → if embedded text empty → check `ocr_cache` → if miss → `ocr_page_lines()` → render+recognize → cache + stamp `ocrd_pages`
3. **Language change**: `set_ocr_language()` → drop recognizer → clear caches → new recognizer created on next OCR run
4. **Selection layer**: `get_ocr_lines()` from SQLite → serves `TextLine` boxes with joined text
5. **Search**: FTS uses `page_texts` (full page text), not individual OCR lines — separate provenance

---

## Recommendations Priority

| Priority | Recommendation | Effort | Impact |
|----------|----------------|--------|--------|
| 1 | Add OCR quality threshold / confidence filtering | Low | Medium — improves reliability of OCR-dependent features |
| 2 | Make contrast stretch percentiles configurable | Low | Medium — better OCR on edge-case documents |
| 3 | Add deskew preprocessing | Medium | High — biggest quality win for skewed/scanned photos |
| 4 | Surface confidence in UI | Low/Medium | Medium — users can judge OCR reliability |
| 5 | Better tessdata missing-dir error message | Low | Low/ Medium — improves DX when OCR is misconfigured |
| 6 | Hayro+OCR UX improvement | Low | Low — graceful message when OCR unavailable under Hayro |
| 7 | OCR timeout monitoring | Medium | Medium — prevent hangs on problematic pages |