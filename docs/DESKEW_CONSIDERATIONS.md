# Deskew Preprocessing: Considerations

Implementing deskew is non-trivial and would require careful planning. Here's the breakdown:

## Complexity Assessment

**Deskew** is noted in the OCR docs as "the first quality upgrade to consider" for skewed/phone-photo scans. However, implementing it from scratch involves:

### Algorithm Options

1. **Projection Profile Analysis** (simpler):
   - Sum pixel intensities per row to get a "density profile"
   - Compute centroid shift to determine skew angle
   - No external dependencies needed
   - Moderate accuracy for mild skew

2. **Hough Transform** (better):
   - Detects dominant lines in the image
   - More accurate for complex skew
   - Would need `imageproc` or manual implementation
   - Higher computational cost

3. **Existing Rust crates**:
   - `imageproc` - provides Hough transform and deskew
   - `cv` / `opencv` - full computer vision but heavy dependencies
   - Would add significant build dependencies

### Integration Points

If deskew is added, it would need to go in the OCR pipeline:

```
Current:  Render 300dpi → Tesseract recognize → OcrLine
With deskew: Render 300dpi → Deskew → Tesseract recognize → OcrLine
```

The deskew would apply to the RGB raster before `TesseractOcr::recognize()`.

### Implementation Scope

Given the complexity, here are three options:

**Option A: Full deskew with imageproc crate**
- Add `imageproc` dependency
- Implement Hough-based deskew
- Best quality improvement
- Adds ~2s build time, new dependency

**Option B: Projection profile deskew (no deps)**
- Implement from scratch using raw pixel operations
- Simpler algorithm, moderate accuracy
- No new dependencies
- Good for mild skew common in document scans

**Option C: Deferred - document as known limitation**
- Keep current behavior
- Note deskew as a future improvement
- Focus on other OCR quality improvements first

## Recommendation

Given this is a productivity/agent task, I'd recommend:

1. **Start with Option B** (projection profile, no new deps) - can be implemented in ~100 lines of Rust
2. **Or defer deskew** and focus on the already-implemented confidence filtering + configurable stretch
3. **If proceeding**, I'd need to:
   - Add a `deskew()` function to `crates/document/src/ocr.rs` or a new module
   - Integrate it into `TesseractOcr::recognize()` pipeline
   - Update the 300dpi render path in `ocr_page_lines()`

Would you like me to:
- **Proceed with a basic projection-profile deskew** (no external crates)?
- **Skip deskew** and verify the current confidence/filter changes work?
- **Discuss the options** further before deciding?
