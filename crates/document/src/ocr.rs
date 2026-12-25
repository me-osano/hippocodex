//! OCR over rendered page rasters (feature `ocr`, native Tesseract).
//!
//! The recognizer is an in-process statically-linked Tesseract
//! (`tesseract-ocr-static`): no subprocess, no shell, no network —
//! language data is read from a local tessdata directory resolved by
//! the desktop app (bundle resources / `HIPPO_TESSDATA_DIR`). Output
//! arrives as Tesseract TSV (word boxes + confidences), parsed here
//! into normalized lines/words. See `docs/OCR.md`.
//!
//! Deskewing: optional preprocessing to correct rotation skew in
//! scanned documents. Uses projection-profile analysis to detect
//! skew angle and rotate the image before Tesseract recognition.
//! Particularly helpful for phone-captured scans that are not
//! perfectly upright.

#[cfg(feature = "ocr")]
use hippo_core::{CoreError, CoreResult, OcrEngine};
use hippo_core::{NormalizedRect, OcrLine, OcrWord};

/// Parse Tesseract TSV output (`TessBaseAPIGetTSVText`) into lines of
/// words with boxes normalized to the image (fractions of width/height)
/// and confidences in 0..100. Words are grouped by their
/// (block, paragraph, line) keys in document order.
///
/// `min_confidence` is a per-word confidence threshold (0.0 = no filtering).
/// Words below this threshold are dropped before line reconstruction.
pub fn parse_tsv(tsv: &str, image_w: u32, image_h: u32, min_confidence: f32) -> Vec<OcrLine> {
    if image_w == 0 || image_h == 0 {
        return Vec::new();
    }
    let norm = |px: f32, py: f32, pw: f32, ph: f32| NormalizedRect {
        x: (px / image_w as f32).clamp(0.0, 1.0),
        y: (py / image_h as f32).clamp(0.0, 1.0),
        width: (pw / image_w as f32).clamp(0.0, 1.0),
        height: (ph / image_h as f32).clamp(0.0, 1.0),
    };

    let mut lines: Vec<OcrLine> = Vec::new();
    let mut cur_key: Option<(i32, i32, i32)> = None;
    for row in tsv.lines() {
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 || cols[0] == "level" {
            continue;
        }
        let Ok(level) = cols[0].parse::<i32>() else {
            continue;
        };
        if level != 5 {
            continue; // words only; lines are rebuilt below
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let num = |i: usize| cols[i].parse::<f32>().unwrap_or(0.0);
        let conf: f32 = cols[10].parse().unwrap_or(-1.0);
        if conf < 0.0 || conf < min_confidence {
            continue;
        }
        let key = (
            cols[2].parse().unwrap_or(0),
            cols[3].parse().unwrap_or(0),
            cols[4].parse().unwrap_or(0),
        );
        let word = OcrWord {
            text: text.to_string(),
            confidence: conf,
            rect: norm(num(6), num(7), num(8), num(9)),
        };
        match lines.last_mut() {
            Some(line) if cur_key == Some(key) => {
                line.words.push(word);
            }
            _ => {
                cur_key = Some(key);
                lines.push(OcrLine {
                    text: String::new(),
                    confidence: 0.0,
                    rect: word.rect,
                    words: vec![word],
                });
            }
        }
    }
    for line in &mut lines {
        line.text = line
            .words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        line.confidence = if line.words.is_empty() {
            0.0
        } else {
            line.words.iter().map(|w| w.confidence).sum::<f32>() / line.words.len() as f32
        };
        if let (Some(first), Some(last)) = (line.words.first(), line.words.last()) {
            let x1 = first.rect.x;
            let y1 = line
                .words
                .iter()
                .map(|w| w.rect.y)
                .fold(f32::INFINITY, f32::min);
            let x2 = last.rect.x + last.rect.width;
            let y2 = line
                .words
                .iter()
                .map(|w| w.rect.y + w.rect.height)
                .fold(f32::NEG_INFINITY, f32::max);
            line.rect = NormalizedRect {
                x: x1,
                y: y1,
                width: (x2 - x1).max(0.0),
                height: (y2 - y1).max(0.0),
            };
        }
    }
    lines.retain(|l| !l.text.trim().is_empty());
    lines
}

/// Otsu threshold over a grayscale histogram pass (maximize
/// between-class variance). Returns a gray level in `0..=255`.
fn otsu_threshold(gray: &[u8]) -> u8 {
    let mut hist = [0u32; 256];
    for &pixel in gray {
        hist[pixel as usize] += 1;
    }
    let total: f64 = gray.len() as f64;
    let sum: f64 = hist
        .iter()
        .enumerate()
        .map(|(level, &count)| level as f64 * count as f64)
        .sum();
    let mut sum_b = 0.0f64;
    let mut w_b = 0.0f64;
    let mut max_var_b = 0.0f64;
    let mut threshold = 0u8;
    for t in 0..256usize {
        w_b += hist[t] as f64;
        let w_f = total - w_b;
        if w_b == 0.0 || w_f == 0.0 {
            continue;
        }
        sum_b += t as f64 * hist[t] as f64;
        let m_b = sum_b / w_b;
        let m_f = (sum - sum_b) / w_f;
        let var_b = w_b * w_f * (m_b - m_f).powi(2);
        if var_b > max_var_b {
            max_var_b = var_b;
            threshold = t as u8;
        }
    }
    threshold
}

/// Count dark pixels (value <= threshold) in `gray[start..end]`.
fn binary_pixel_count(gray: &[u8], threshold: u8, start: usize, end: usize) -> u32 {
    let start = start.min(gray.len());
    let end = end.min(gray.len()).max(start);
    gray[start..end]
        .iter()
        .filter(|&&px| px <= threshold)
        .count() as u32
}

/// Estimate a skew angle (radians) from a horizontal projection
/// profile by linear regression of dark-pixel count against row
/// index over the profiled region, normalized by image height and
/// clamped to \u{00B1}0.35 rad (~20\u{00B0}). This is a crude
/// estimator — it tracks where text mass sits, not true line
/// orientation — kept deliberately conservative: uniform pages
/// yield ~0.
fn estimate_skew_angle(projection: &[f32], height: f32, start_row: f32) -> f32 {
    let n = projection.len() as f32;
    if projection.len() < 2 || height <= 0.0 {
        return 0.0;
    }
    let mean_x = start_row + (n - 1.0) / 2.0;
    let mean_y = projection.iter().sum::<f32>() / n;
    let (mut num, mut den) = (0.0f32, 0.0f32);
    for (i, &y) in projection.iter().enumerate() {
        let dx = start_row + i as f32 - mean_x;
        num += dx * (y - mean_y);
        den += dx * dx;
    }
    if den == 0.0 {
        return 0.0;
    }
    (num / den / height).clamp(-0.35, 0.35)
}

/// Deskew an RGB image using projection-profile analysis.
/// Returns the estimated skew angle in radians (positive = clockwise
/// skew). `skew` controls whether estimation is active (true) or
/// returns 0.0. The actual rotation lives in [`deskew_image`].
///
/// The algorithm:
/// 1. Convert to grayscale (with percentile contrast stretch)
/// 2. Binarize using Otsu's method
/// 3. Compute the horizontal projection (dark pixels per row) over
///    the central image region (avoiding border effects)
/// 4. Estimate the angle via regression (see
///    [`estimate_skew_angle`])
///
/// Returns `0.0` when `skew` is false or the image is too simple to
/// detect skew (e.g. nearly uniform density).
pub fn deskew_angle(rgb: &[u8], width: u32, height: u32, skew: bool) -> f32 {
    if !skew || rgb.is_empty() || width == 0 || height == 0 {
        return 0.0;
    }
    let gray = grayscale_stretch(rgb, 0.01, 0.99);
    let threshold = otsu_threshold(&gray);
    let start_row = height / 4;
    let end_row = (3 * height / 4).max(start_row);
    let mut projection: Vec<f32> = Vec::with_capacity((end_row - start_row) as usize);
    for row in start_row..end_row {
        let row_start = (row * width) as usize;
        let row_end = ((row + 1) * width) as usize;
        projection.push(binary_pixel_count(&gray, threshold, row_start, row_end) as f32);
    }
    estimate_skew_angle(&projection, height as f32, start_row as f32)
}

/// Deskew an RGB image using projection-profile analysis.
/// Returns the deskewed RGB image and the estimated skew angle in
/// radians. `skew` controls whether deskew is applied (true) or the
/// image is returned as-is (false, angle 0.0).
///
/// Rotation is nearest-neighbour inverse mapping about the image
/// centre (the `image` crate has no arbitrary-angle rotate);
/// out-of-bounds samples are white. Dimensions are preserved.
pub fn deskew_image(rgb: &[u8], width: u32, height: u32, skew: bool) -> (Vec<u8>, f32) {
    let angle = deskew_angle(rgb, width, height, skew);
    if !skew || rgb.is_empty() || angle == 0.0 || width == 0 || height == 0 {
        return (rgb.to_vec(), 0.0);
    }
    let (w, h) = (width as usize, height as usize);
    if rgb.len() < w * h * 3 {
        return (rgb.to_vec(), 0.0);
    }
    let cx = (width as f32 - 1.0) / 2.0;
    let cy = (height as f32 - 1.0) / 2.0;
    // Forward-rotate by -angle to deskew; inverse-map with +angle.
    let (sin, cos) = angle.sin_cos();
    let mut out = vec![255u8; rgb.len()];
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            // Source = R(+angle) * (dst - centre) + centre.
            let sx = (dx * cos - dy * sin + cx).round() as i32;
            let sy = (dx * sin + dy * cos + cy).round() as i32;
            if sx < 0 || sy < 0 || sx >= width as i32 || sy >= height as i32 {
                continue;
            }
            let src = ((sy as usize) * w + sx as usize) * 3;
            let dst = ((y as usize) * w + x as usize) * 3;
            out[dst..dst + 3].copy_from_slice(&rgb[src..src + 3]);
        }
    }
    (out, angle)
}

/// Native Tesseract recognizer over raw RGB rasters. Constructed once
/// per engine/session; language data is read from `tessdata_dir`
/// (must contain `<lang>.traineddata`, e.g. `eng`).
#[cfg(feature = "ocr")]
pub struct TesseractOcr {
    recognizer: tesseract_ocr_static::TextRecognizer,
    /// Minimum word confidence threshold (0.0 = no filtering).
    min_confidence: f32,
    /// Contrast stretch percentile range (lo, hi) in [0.0, 1.0].
    /// Defaults to (0.01, 0.99) for backward compatibility.
    stretch_percentiles: (f64, f64),
}

// SAFETY: the recognizer holds a raw TessBaseAPI pointer. It is only
// ever accessed behind the engine's Mutex from the single PDFium
// worker thread (same discipline as PdfiumInner), never concurrently.
#[cfg(feature = "ocr")]
unsafe impl Send for TesseractOcr {}

#[cfg(feature = "ocr")]
impl TesseractOcr {
    pub fn new(
        tessdata_dir: &std::path::Path,
        language: &str,
        min_confidence: f32,
        stretch_percentiles: (f64, f64),
    ) -> CoreResult<Self> {
        use std::ffi::CString;
        let trained = tessdata_dir.join(format!("{language}.traineddata"));
        if !trained.is_file() {
            return Err(CoreError::Parse(format!(
                "OCR language data not found: {}",
                trained.display()
            )));
        }
        let dir_c = CString::new(tessdata_dir.to_string_lossy().as_bytes())
            .map_err(|_| CoreError::Parse("tessdata path contains NUL".into()))?;
        let lang_c = CString::new(language)
            .map_err(|_| CoreError::Parse("OCR language contains NUL".into()))?;
        let config = tesseract_ocr_static::Config {
            data_dir: Some(&dir_c),
            languages: &lang_c,
            ocr_engine_mode: tesseract_ocr_static::OcrEngineMode::LstmOnly,
        };
        let recognizer = tesseract_ocr_static::TextRecognizer::with_config(config)
            .map_err(|_| CoreError::Parse("Tesseract init failed (bad tessdata?)".into()))?;
        Ok(Self {
            recognizer,
            min_confidence,
            stretch_percentiles,
        })
    }
}

/// Grayscale conversion + percentile contrast stretch. Faded
/// scans/photocopies benefit most; clean renders are barely affected
/// (the stretch is anchored on specified percentiles).
///
/// `lo_percentile` and `hi_percentile` control the clipping range as
/// fractions in [0.0, 1.0]; default (0.01, 0.99) preserves the original
/// behavior for backward compatibility.
pub fn grayscale_stretch(rgb: &[u8], lo_percentile: f64, hi_percentile: f64) -> Vec<u8> {
    let mut gray: Vec<u8> = Vec::with_capacity(rgb.len() / 3);
    let mut hist = [0u32; 256];
    for px in rgb.as_chunks::<3>().0 {
        let g = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32).round() as u32;
        let g = g.min(255) as u8;
        hist[g as usize] += 1;
        gray.push(g);
    }
    if gray.is_empty() {
        return gray;
    }
    let pct = |p: f64| -> u8 {
        let target = ((gray.len() as f64 * p).ceil() as u32).max(1);
        let mut acc = 0u32;
        for (v, count) in hist.iter().enumerate() {
            acc += count;
            if acc >= target {
                return v as u8;
            }
        }
        255
    };
    let (lo, hi) = (pct(lo_percentile), pct(hi_percentile));
    if hi <= lo {
        return gray;
    }
    let scale = 255.0 / (hi - lo) as f32;
    for g in &mut gray {
        let v = (*g as f32 - lo as f32) * scale;
        *g = v.round().clamp(0.0, 255.0) as u8;
    }
    gray
}

#[cfg(feature = "ocr")]
impl OcrEngine for TesseractOcr {
    fn recognize(
        &mut self,
        width: u32,
        height: u32,
        rgb: &[u8],
        min_confidence: f32,
    ) -> CoreResult<Vec<OcrLine>> {
        // Use the maximum of the stored default and the caller-provided threshold.
        let effective_conf = self.min_confidence.max(min_confidence);
        // Contrast-stretched grayscale, expanded back to RGB for the
        // binding (no from_gray constructor in tesseract-ocr-static).
        let gray = grayscale_stretch(rgb, self.stretch_percentiles.0, self.stretch_percentiles.1);
        let mut stretched: Vec<u8> = Vec::with_capacity(gray.len() * 3);
        for g in &gray {
            stretched.extend_from_slice(&[*g, *g, *g]);
        }
        let image = tesseract_ocr_static::Image::from_rgb(width, height, &stretched)
            .map_err(|_| CoreError::Parse("OCR rejected the raster".into()))?;
        let results = self
            .recognizer
            .recognize_text(&image)
            .map_err(|_| CoreError::Parse("Tesseract recognition failed".into()))?;
        let tsv = results.get_tsv_text(0);
        let text = tsv.as_c_str().to_string_lossy();
        Ok(parse_tsv(&text, width, height, effective_conf))
    }

    fn engine_name(&self) -> &'static str {
        "tesseract"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TSV: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
        1\t1\t0\t0\t0\t0\t0\t0\t800\t1000\t-1\t\n\
        4\t1\t1\t1\t1\t0\t100\t200\t300\t40\t-1\t\n\
        5\t1\t1\t1\t1\t1\t100\t200\t80\t30\t95.5\tHello\n\
        5\t1\t1\t1\t1\t2\t190\t200\t90\t30\t88.0\tworld\n\
        5\t1\t1\t1\t2\t1\t100\t260\t70\t30\t40.0\tsecond\n\
        5\t1\t1\t1\t2\t2\t180\t260\t60\t30\t-1\t\n\
        5\t1\t1\t1\t2\t3\t250\t260\t50\t30\t72.0\tline\n";

    #[test]
    fn parses_words_into_lines_normalized() {
        let lines = parse_tsv(TSV, 800, 1000, 0.0);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello world");
        assert!((lines[0].confidence - 91.75).abs() < 0.01);
        assert_eq!(lines[0].words.len(), 2);
        // 100/800, 200/1000, union width (280-100)/800, height 30/1000
        assert!((lines[0].rect.x - 0.125).abs() < 1e-6);
        assert!((lines[0].rect.y - 0.2).abs() < 1e-6);
        assert!((lines[0].rect.width - 0.225).abs() < 1e-6);
        assert!((lines[0].rect.height - 0.03).abs() < 1e-6);
        // Negative-confidence word dropped; line 2 keeps the other two.
        assert_eq!(lines[1].text, "second line");
        assert_eq!(lines[1].words.len(), 2);
    }

    #[test]
    fn grayscale_stretch_normalizes_faded_range() {
        // RGB pixels spanning only 100..=150 gray.
        let mut rgb = Vec::new();
        for v in [100u8, 120, 150, 150] {
            rgb.extend_from_slice(&[v, v, v]);
        }
        let gray = grayscale_stretch(&rgb, 0.01, 0.99);
        assert_eq!(gray.len(), 4);
        assert_eq!(gray[0], 0);
        assert_eq!(gray[2], 255);
        assert_eq!(gray[3], 255);
        assert!(gray[1] > 0 && gray[1] < 255);
        assert!(grayscale_stretch(&[], 0.01, 0.99).is_empty());
    }

    #[test]
    fn empty_and_garbage_tsv_yield_no_lines() {
        assert!(parse_tsv("", 800, 1000, 0.0).is_empty());
        assert!(parse_tsv("nonsense\n1\t2\t3", 800, 1000, 0.0).is_empty());
        assert!(parse_tsv(TSV, 0, 0, 0.0).is_empty());
    }
}
