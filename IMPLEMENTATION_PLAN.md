# OCR Implementation Plan

Based on the deep review, here are the concrete code changes to implement:

## Phase 1: Confidence Filtering (High Impact)

### Change 1: Add minimum confidence threshold to `parse_tsv`
- **File**: `crates/document/src/ocr.rs`
- **What**: Add a `min_confidence` parameter (default 0, meaning no filtering) to `parse_tsv`
- **Why**: Filter out low-confidence OCR words/lines that could mislead the selection layer

### Change 2: Pass threshold through `TesseractOcr::recognize`
- **File**: `crates/document/src/ocr.rs`
- **What**: Add `min_confidence` field to recognizer config or as parameter to `recognize()`
- **Why**: Configurable at engine level

### Change 3: Add confidence UI hint in `OcrLine` 
- **File**: `crates/core/src/types.rs` (check existing types)
- **What**: Add `avg_confidence` field or similar to `OcrLine`
- **Why**: So selection layer can surface reliability

## Phase 2: Configurable Contrast Stretch (Medium Impact)

### Change 4: Make `grayscale_stretch` parameters configurable
- **File**: `crates/document/src/ocr.rs`
- **What**: Add `lo_percentile` and `hi_percentile` parameters (default 1 and 99)
- **Why**: Better OCR on edge-case documents with unusual contrast

### Change 5: Configurable stretch in `TesseractOcr::recognize`
- **File**: `crates/document/src/ocr.rs`
- **Why**: Apply document-appropriate stretch settings

## Phase 3: Error Handling & UX (Low-Medium Impact)

### Change 6: Better tessdata missing error
- **File**: `crates/document/src/pdf/engine.rs` and `crates/document/src/ocr.rs`
- **What**: Improve error messages when tessdata directory is missing/invalid
- **Why**: Clearer DX when OCR is misconfigured

### Change 7: Hayro engine OCR unavailable message
- **File**: `app/desktop/src-tauri/src/engine.rs`
- **What**: Add user-visible message when OCR attempted under Hayro backend
- **Why**: Graceful failure instead of silent error

## Phase 4: Deskew (Research/Optional)

### Change 8: Optional deskew preprocessing
- **File**: `crates/document/src/ocr.rs` (new module or function)
- **What**: Add basic deskew using Hough transform or projection profile analysis
- **Why**: Biggest quality win for skewed scans (but add as optional feature)

---
**Start with Phase 1 and 2** as they're most directly actionable and high-impact.