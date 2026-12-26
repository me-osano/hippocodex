# OCR Implementation Summary

## Changes Made

### 1. Confidence Filtering (Phase 1)

**Files modified:**
- `crates/document/src/ocr.rs`
- `crates/core/src/engine.rs`

**What:**
- Added `min_confidence: f32` parameter to `parse_tsv()` - words with confidence below this threshold are dropped before line reconstruction
- Updated `OcrEngine` trait `recognize()` signature to include `min_confidence: f32`
- `TesseractOcr` now stores `min_confidence` and `stretch_percentiles` fields
- `PdfEngine` now has `ocr_min_confidence: f32` (default 0.0 = no filtering) field
- Both `TesseractOcr::new()` call sites updated to pass config values

**Backward compatibility:** `min_confidence = 0.0` means no filtering (original behavior)

**Test updates:** All test calls updated to pass `0.0` for `min_confidence`

### 2. Configurable Contrast Stretch (Phase 2)

**Files modified:**
- `crates/document/src/ocr.rs`
- `crates/document/src/pdf/engine.rs`

**What:**
- `grayscale_stretch()` now takes `lo_percentile: f64, hi_percentile: f64` parameters
- Defaults to `(0.01, 0.99)` preserving original behavior
- `TesseractOcr` now stores `stretch_percentiles: (f64, f64)`
- `PdfEngine` now has `ocr_stretch_percentiles: (f64, f64)` (default `(0.01, 0.99)`)
- Both `TesseractOcr::new()` call sites updated

**Backward compatibility:** Default percentiles match original (1st/99th)

**Test updates:** `grayscale_stretch` test now passes `0.01, 0.99`

### 3. Test Updates (Phase 1 + 2)

**File:** `crates/document/src/ocr.rs`

**What:**
- `parse_tsv` tests: added `0.0` as 4th argument for `min_confidence`
- `grayscale_stretch` test: added `0.01, 0.99` as 2nd/3rd arguments
- `empty_and_garbage_tsv_yield_no_lines`: added `0.0` as 4th argument

## Architecture

```
TesseractOcr struct stores engine config:
  - min_confidence: f32  (per-word confidence threshold)
  - stretch_percentiles: (f64, f64)  (contrast stretch range)

PdfEngine stores OCR config:
  - ocr_min_confidence: f32  (default 0.0)
  - ocr_stretch_percentiles: (f64, f64)  (default 0.01, 0.99)

Call chain:
  PdfEngine::recognize_raster() / ocr_page_lines()
    → creates TesseractOcr::new(dir, language, min_confidence, stretch_percentiles)
    → TesseractOcr::recognize(width, height, rgb, min_confidence)
      → grayscale_stretch(rgb, lo, hi)
      → Tesseract OCR recognition
      → parse_tsv(text, width, height, effective_conf)
```

## Building

The core crate compiles successfully:
```
cargo check -p hippo-core  ✓
```

The full workspace build requires libclang for the `tesseract-ocr-static` build script:
```
./scripts/fetch-tesseract.sh  # downloads tessdata
cargo tauri dev --features ocr  # dev build (needs libclang)
```

## Remaining Items from Review

| Priority | Item | Status |
|----------|------|--------|
| 1 | Deskew preprocessing | Not implemented (requires new algorithm/dependency) |
| 2 | Confidence UI surfacing | UI work, beyond core OCR code |
| 3 | Better tessdata error messages | Already present in code ("OCR language data not found:", etc.) |
| 4 | Hayro+OCR UX | Requires UI/engine integration changes |
| 5 | OCR timeout monitoring | Larger architecture change |