//! PDFium engine: [`PdfEngine`] rendering/text/outline/annotations plus
//! page-frame helpers and first-page thumbnails. Split from the former
//! monolithic `pdf.rs`; text-layout reconstruction lives in
//! [`super::layout`].

#[cfg(all(feature = "pdfium", feature = "ocr"))]
use super::layout::ocr_line_chars;
#[cfg(feature = "pdfium")]
use super::layout::{
    CharBox, Segment, display_dims, layout_segments, line_from, rotate_charbox, rotate_point,
    rotate_segment, segment_to_line, tightened_x_range,
};
use hippo_core::*;
use std::path::{Path, PathBuf};

/// An axis-aligned region of a page in *display* points: origin at the
/// top-left corner of the displayed page (crop box, intrinsic rotation
/// applied, then the user rotation passed to [`PdfEngine::render_tile_rgb`]),
/// `x` right, `y` down. This is the space full-page renders are cropped in,
/// so a tile at `(x, y, w, h)` should equal the matching crop of
/// `render_page_rgb(page, scale, rotation)` (see that method for the
/// device-alignment caveat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub struct PdfEngine {
    path: Option<PathBuf>,
    /// Explicit path to libpdfium, if the host app resolved one.
    lib_path: Option<PathBuf>,
    #[cfg(feature = "pdfium")]
    inner: Option<PdfiumInner>,
    /// Cached lopdf parse of the current file, so per-page text
    /// extraction loads the document once instead of once per page.
    #[cfg(feature = "pdfium")]
    lopdf_cache: std::sync::Mutex<Option<(PathBuf, lopdf::Document)>>,
    /// OCR language-data directory (feature `ocr`); OCR is disabled
    /// entirely until the desktop resolves one.
    #[cfg(feature = "ocr")]
    tessdata_dir: Option<PathBuf>,
    #[cfg(feature = "ocr")]
    ocr_language: std::sync::Mutex<String>,
    /// Minimum word confidence threshold for OCR (0.0 = no filtering).
    #[cfg(feature = "ocr")]
    ocr_min_confidence: f32,
    /// Contrast stretch percentile range for OCR (lo, hi) in [0.0, 1.0].
    /// Defaults to (0.01, 0.99) for backward compatibility.
    #[cfg(feature = "ocr")]
    ocr_stretch_percentiles: (f64, f64),
    #[cfg(feature = "ocr")]
    ocr_recognizer: std::sync::Mutex<Option<(String, crate::ocr::TesseractOcr)>>,
    #[cfg(feature = "ocr")]
    ocr_cache: std::sync::Mutex<std::collections::HashMap<PageIndex, Vec<hippo_core::OcrLine>>>,
    /// Pages whose text came from OCR in this session (provenance for
    /// the indexer; cleared on open/close).
    ocrd_pages: std::sync::Mutex<std::collections::HashSet<PageIndex>>,
}

#[cfg(feature = "pdfium")]
struct PdfiumInner {
    // Drop order is load-bearing (fields drop in declaration order):
    // the document must close BEFORE the Pdfium bindings are dropped,
    // because Pdfium::drop calls FPDF_DestroyLibrary() while
    // PdfDocument::drop calls FPDF_CloseDocument() through those same
    // bindings. Destroying the library first is use-after-free and
    // segfaulted the worker thread on close/reopen.
    document: pdfium_render::prelude::PdfDocument<'static>,
    #[allow(dead_code)]
    pdfium: pdfium_render::prelude::Pdfium,
}

// SAFETY: PDFium handles are not thread-safe for concurrent use. This type
// is only ever accessed serially (the owner parks it behind a Mutex and
// moves it between tasks only while holding that lock), so sending it to
// another thread is sound as long as it is never used concurrently.
// Deliberately no `Sync` impl.
#[cfg(feature = "pdfium")]
unsafe impl Send for PdfiumInner {}

impl Default for PdfEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfEngine {
    pub fn new() -> Self {
        Self {
            path: None,
            lib_path: None,
            #[cfg(feature = "pdfium")]
            inner: None,
            #[cfg(feature = "pdfium")]
            lopdf_cache: std::sync::Mutex::new(None),
            #[cfg(feature = "ocr")]
            tessdata_dir: None,
            #[cfg(feature = "ocr")]
            ocr_language: std::sync::Mutex::new("eng".to_string()),
            #[cfg(feature = "ocr")]
            ocr_min_confidence: 0.0,
            #[cfg(feature = "ocr")]
            ocr_stretch_percentiles: (0.01, 0.99),
            #[cfg(feature = "ocr")]
            ocr_recognizer: std::sync::Mutex::new(None),
            #[cfg(feature = "ocr")]
            ocr_cache: std::sync::Mutex::new(std::collections::HashMap::new()),
            ocrd_pages: std::sync::Mutex::new(std::collections::HashSet::new()),
        }
    }

    /// Best-effort encryption check via lopdf (for password UX).
    #[cfg(feature = "pdfium")]
    fn is_encrypted(path: &Path) -> bool {
        lopdf::Document::load(path)
            .map(|d| d.is_encrypted())
            .unwrap_or(false)
    }

    /// Point the engine at a specific libpdfium shared library.
    pub fn with_library(mut self, lib_path: PathBuf) -> Self {
        self.lib_path = Some(lib_path);
        self
    }

    /// Point OCR at a tessdata directory (must contain
    /// `eng.traineddata`). Without this, OCR stays disabled.
    #[cfg(feature = "ocr")]
    pub fn with_tessdata(mut self, tessdata_dir: PathBuf) -> Self {
        self.tessdata_dir = Some(tessdata_dir);
        self
    }

    /// Whether `page`'s text in this session came from OCR rather
    /// than the embedded text layer (indexer provenance).
    pub fn page_was_ocrd(&self, page: PageIndex) -> bool {
        self.ocrd_pages.lock().unwrap().contains(&page)
    }

    /// Switch the OCR language (must have matching traineddata in the
    /// tessdata dir). Drops the recognizer and cached OCR lines —
    /// results in another language would be stale.
    #[cfg(feature = "ocr")]
    pub fn set_ocr_language(&self, language: &str) {
        *self.ocr_language.lock().unwrap() = language.to_string();
        *self.ocr_recognizer.lock().unwrap() = None;
        self.reset_ocr_caches();
    }

    /// Session-cached OCR lines for `page`, if OCR already ran on it
    /// (indexer persistence path).
    #[cfg(all(feature = "ocr", feature = "pdfium"))]
    pub fn cached_ocr_lines(&self, page: PageIndex) -> Option<Vec<hippo_core::OcrLine>> {
        self.ocr_cache.lock().unwrap().get(&page).cloned()
    }

    fn reset_ocr_caches(&self) {
        #[cfg(feature = "ocr")]
        self.ocr_cache.lock().unwrap().clear();
        self.ocrd_pages.lock().unwrap().clear();
    }

    #[cfg(feature = "pdfium")]
    fn render_err(context: &str, e: impl std::fmt::Display) -> CoreError {
        CoreError::Parse(format!("{context}: {e}"))
    }

    /// Render one page to an image (shared by PNG transport and OCR).
    #[cfg(feature = "pdfium")]
    fn render_page_image(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<image::DynamicImage> {
        use pdfium_render::prelude::*;
        let inner = self
            .inner
            .as_ref()
            .ok_or(CoreError::NotFound("no document open".into()))?;
        let idx: PdfPageIndex = u16::try_from(page).map_err(|_| CoreError::InvalidPage(page))?;
        let pdf_page = inner
            .document
            .pages()
            .get(idx)
            .map_err(|_| CoreError::InvalidPage(page))?;
        let size = PageSize {
            width: pdf_page.width().value,
            height: pdf_page.height().value,
        };
        let swap = rotation % 2 == 1;
        let (rw, rh) = if swap {
            (size.height, size.width)
        } else {
            (size.width, size.height)
        };
        // Pixel budget: extreme zooms on huge pages render at the
        // capped scale instead of allocating unbounded bitmaps.
        let scale = crate::capped_render_scale(rw, rh, scale);
        let width = ((rw * scale).round() as i32).max(1);
        let height = ((rh * scale).round() as i32).max(1);
        let rot = match rotation % 4 {
            1 => Some(PdfPageRenderRotation::Degrees90),
            2 => Some(PdfPageRenderRotation::Degrees180),
            3 => Some(PdfPageRenderRotation::Degrees270),
            _ => None,
        };
        if rotation % 2 == 1 {
            // Odd user rotations through `PdfPage::render` come out
            // anisotropically stretched: pdfium-render passes both target
            // dimensions to `FPDF_RenderPageBitmap`, which scales by the
            // unrotated page size and then rotates (~72% pixel-identical
            // to a correctly rotated render; see tile tests). Render via
            // the explicit matrix instead. Trade-off: the matrix path
            // cannot draw AcroForm field data (no `FPDF_FFLDraw`
            // composition in vanilla PDFium), so filled form values are
            // absent at odd rotations until a form-capable path exists.
            let (_, _, crop_w, crop_h, intrinsic_q) = page_frame(&pdf_page);
            let (wi, hi) = display_dims(crop_w, crop_h, intrinsic_q);
            let rect = TileRect {
                x: 0.0,
                y: 0.0,
                width: rw,
                height: rh,
            };
            let (w, h, rgb) = render_display_rect_rgb(&pdf_page, wi, hi, rect, scale, rotation)?;
            return image::RgbImage::from_raw(w, h, rgb)
                .map(image::DynamicImage::ImageRgb8)
                .ok_or_else(|| CoreError::Parse("matrix render size mismatch".into()));
        }
        let bitmap = pdf_page
            .render(width, height, rot)
            .map_err(|e| Self::render_err("render failed", e))?;
        Ok(bitmap.as_image())
    }

    /// Convert a rendered page image to raw RGB8 (row-major, no padding),
    /// dropping the alpha channel PDFium bitmaps carry.
    #[cfg(feature = "pdfium")]
    fn dynamic_image_to_rgb(img: image::DynamicImage) -> (u32, u32, Vec<u8>) {
        match img {
            image::DynamicImage::ImageRgb8(rgb) => {
                let (w, h) = (rgb.width(), rgb.height());
                (w, h, rgb.into_raw())
            }
            other => {
                let rgb = other.to_rgb8();
                let (w, h) = (rgb.width(), rgb.height());
                (w, h, rgb.into_raw())
            }
        }
    }

    /// Render one tile (sub-rectangle) of a page as raw RGB8 at `scale`
    /// device pixels per point (NOT pixel-budget capped like full-page
    /// renders: a tile's cost is bounded by its own dimensions, which are
    /// validated against the same per-render caps). Returns
    /// `(width_px, height_px, rgb)`; the rect is clamped to the displayed
    /// page, so edge tiles may come back smaller than requested.
    ///
    /// `rect` is in display points (see [`TileRect`]) at the *user*
    /// `rotation` (clockwise quarter-turns, as in `render_page_rgb`).
    /// Tiles are rendered with an explicit transform matrix (see
    /// `render_display_rect_rgb`), so neighbouring tiles agree with
    /// each other exactly when the rect lands on whole device pixels
    /// (`rect.x * scale` etc. are integers — tile grids at a fixed
    /// device size guarantee this); compositing callers should still
    /// overlap tiles by a pixel or so to hide any edge anti-aliasing.
    /// Against the legacy full-page path, tiles are pixel-identical at
    /// rotation 0 and whole-page-identical at odd rotations (which now
    /// share this matrix path); at 180° a small fraction of glyph-edge
    /// pixels differ (~0.5%) because PDFium hints glyphs differently
    /// on the two paths.
    ///
    /// Caveat: rendering with a transform matrix disables PDFium
    /// form-data rendering, so user-filled AcroForm values are NOT drawn
    /// in tiles (page content and embedded annotations are). Pages with
    /// forms should use the full-page render until a matrix-capable
    /// form path exists.
    pub fn render_tile_rgb(
        &self,
        page: PageIndex,
        rect: TileRect,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return Err(CoreError::Parse(format!(
                "invalid tile rect ({}, {}, {}x{})",
                rect.x, rect.y, rect.width, rect.height
            )));
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Parse(format!("invalid tile scale {scale}")));
        }
        #[cfg(feature = "pdfium")]
        {
            use pdfium_render::prelude::*;
            let inner = self
                .inner
                .as_ref()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            let idx: PdfPageIndex =
                u16::try_from(page).map_err(|_| CoreError::InvalidPage(page))?;
            let pdf_page = inner
                .document
                .pages()
                .get(idx)
                .map_err(|_| CoreError::InvalidPage(page))?;
            let (crop_w, crop_h, intrinsic_q) = {
                let (_, _, w, h, q) = page_frame(&pdf_page);
                (w, h, q)
            };
            let (wi, hi) = display_dims(crop_w, crop_h, intrinsic_q);
            let user_q = rotation % 4;
            let (wf, hf) = if user_q % 2 == 1 { (hi, wi) } else { (wi, hi) };
            // Clamp to the displayed page.
            let x0 = rect.x.max(0.0);
            let y0 = rect.y.max(0.0);
            let x1 = (rect.x + rect.width).min(wf);
            let y1 = (rect.y + rect.height).min(hf);
            if x1 <= x0 || y1 <= y0 {
                return Err(CoreError::Parse(format!(
                    "tile rect ({}, {}, {}x{}) outside displayed page {wf}x{hf}",
                    rect.x, rect.y, rect.width, rect.height
                )));
            }
            let clamped = TileRect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            };
            let tw = (clamped.width * scale).round() as i32;
            let th = (clamped.height * scale).round() as i32;
            if tw < 1
                || th < 1
                || tw as f32 > crate::scheduling::MAX_RENDER_DIM
                || th as f32 > crate::scheduling::MAX_RENDER_DIM
                || tw as f64 * th as f64 > crate::scheduling::MAX_RENDER_PIXELS
            {
                return Err(CoreError::Parse(format!(
                    "tile size {tw}x{th}px exceeds render budget"
                )));
            }
            render_display_rect_rgb(&pdf_page, wi, hi, clamped, scale, user_q)
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = (page, rect, scale, rotation);
            Err(CoreError::EngineUnavailable(
                "built without the `pdfium` feature. Run scripts/fetch-pdfium.sh, \
                 then build with --features pdfium"
                    .into(),
            ))
        }
    }

    /// Recognize an arbitrary RGB raster (feature `ocr`): standalone
    /// image documents, OCR'd by the background indexer through the
    /// worker. Same lazy recognizer as scanned-PDF OCR.
    #[cfg(feature = "ocr")]
    pub fn recognize_raster(
        &self,
        width: u32,
        height: u32,
        rgb: &[u8],
    ) -> CoreResult<Vec<hippo_core::OcrLine>> {
        use hippo_core::OcrEngine;
        let dir = self
            .tessdata_dir
            .clone()
            .ok_or_else(|| CoreError::EngineUnavailable("OCR tessdata not configured".into()))?;
        let language = self.ocr_language.lock().unwrap().clone();
        let mut guard = self.ocr_recognizer.lock().unwrap();
        if guard.as_ref().map(|(lang, _)| lang.as_str()) != Some(language.as_str()) {
            *guard = Some((
                language.clone(),
                crate::ocr::TesseractOcr::new(
                    &dir,
                    &language,
                    self.ocr_min_confidence,
                    self.ocr_stretch_percentiles,
                )?,
            ));
        }
        guard.as_mut().expect("just initialized").1.recognize(
            width,
            height,
            rgb,
            self.ocr_min_confidence,
        )
    }

    /// OCR one scanned page (feature `ocr`): render at 300 dpi
    /// (pixel-budget capped) and recognize. Results are cached per
    /// page for the session; the recognizer is created lazily once.
    #[cfg(all(feature = "ocr", feature = "pdfium"))]
    fn ocr_page_lines(&self, page: PageIndex) -> CoreResult<Vec<hippo_core::OcrLine>> {
        use hippo_core::OcrEngine;
        if let Some(cached) = self.ocr_cache.lock().unwrap().get(&page) {
            return Ok(cached.clone());
        }
        let dir = self
            .tessdata_dir
            .clone()
            .ok_or_else(|| CoreError::EngineUnavailable("OCR tessdata not configured".into()))?;
        let img = self.render_page_image(page, 300.0 / 72.0, 0)?;
        let rgb = img.to_rgb8();
        let language = self.ocr_language.lock().unwrap().clone();
        let mut guard = self.ocr_recognizer.lock().unwrap();
        if guard.as_ref().map(|(lang, _)| lang.as_str()) != Some(language.as_str()) {
            *guard = Some((
                language.clone(),
                crate::ocr::TesseractOcr::new(
                    &dir,
                    &language,
                    self.ocr_min_confidence,
                    self.ocr_stretch_percentiles,
                )?,
            ));
        }
        let lines = guard.as_mut().expect("just initialized").1.recognize(
            rgb.width(),
            rgb.height(),
            rgb.as_raw(),
            self.ocr_min_confidence,
        )?;
        drop(guard);
        self.ocr_cache.lock().unwrap().insert(page, lines.clone());
        self.ocrd_pages.lock().unwrap().insert(page);
        Ok(lines)
    }
}

impl DocumentRenderer for PdfEngine {
    // unreachable_code: the no-pdfium stub returns early; the tail is for pdfium builds.
    #[allow(unreachable_code)]
    fn open(&mut self, path: &Path, password: Option<&str>) -> CoreResult<DocumentInfo> {
        self.close();
        #[cfg(feature = "pdfium")]
        {
            use pdfium_render::prelude::*;
            // Never use Pdfium::default(): it can panic when no library is
            // installed. Resolve bindings explicitly and report clearly.
            let bindings = match &self.lib_path {
                Some(p) => Pdfium::bind_to_library(p),
                None => Pdfium::bind_to_system_library(),
            }
            .map_err(|e| {
                CoreError::EngineUnavailable(format!(
                    "could not load libpdfium ({e}). Run scripts/fetch-pdfium.sh \
                     or set PDFIUM_LIB_PATH"
                ))
            })?;
            let pdfium = Pdfium::new(bindings);
            let t0 = std::time::Instant::now();
            let document = pdfium.load_pdf_from_file(path, password).map_err(|e| {
                if Self::is_encrypted(path) {
                    CoreError::PasswordProtected
                } else {
                    CoreError::Parse(format!("failed to open {}: {e}", path.display()))
                }
            })?;
            // SAFETY: pdfium-render requires the Pdfium bindings to outlive
            // the document. We own one document at a time and drop the
            // bindings together with it in close()/Drop order below.
            let document: PdfDocument<'static> = unsafe { std::mem::transmute(document) };
            self.inner = Some(PdfiumInner { pdfium, document });
            if std::env::var_os("HIPPO_DEBUG_LOG").is_some() {
                eprintln!(
                    "[timing] pdfium open {} in {}ms",
                    path.display(),
                    t0.elapsed().as_millis()
                );
            }
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = (path, password);
            return Err(CoreError::EngineUnavailable(
                "built without the `pdfium` feature. Run scripts/fetch-pdfium.sh, \
                 then build with --features pdfium"
                    .into(),
            ));
        }
        self.path = Some(path.to_path_buf());
        self.info()
    }

    fn close(&mut self) {
        self.path = None;
        self.reset_ocr_caches();
        #[cfg(feature = "pdfium")]
        {
            self.inner = None;
            self.lopdf_cache = std::sync::Mutex::new(None);
        }
    }

    fn is_open(&self) -> bool {
        self.path.is_some()
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn info(&self) -> CoreResult<DocumentInfo> {
        let path = self
            .path
            .clone()
            .ok_or(CoreError::NotFound("no document open".into()))?;
        #[cfg(feature = "pdfium")]
        {
            use pdfium_render::prelude::*;
            let inner = self
                .inner
                .as_ref()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            let page_count = inner.document.pages().len() as u32;
            let mut page_sizes = Vec::with_capacity(page_count as usize);
            for i in 0..page_count {
                let idx: PdfPageIndex = u16::try_from(i).map_err(|_| CoreError::InvalidPage(i))?;
                let page = inner
                    .document
                    .pages()
                    .get(idx)
                    .map_err(|e| CoreError::Parse(format!("page {i}: {e}")))?;
                page_sizes.push(PageSize {
                    width: page.width().value,
                    height: page.height().value,
                });
            }
            let title = inner
                .document
                .metadata()
                .get(PdfDocumentMetadataTagType::Title)
                .map(|t| t.value().to_string());
            let author = inner
                .document
                .metadata()
                .get(PdfDocumentMetadataTagType::Author)
                .map(|t| t.value().to_string());
            return Ok(DocumentInfo {
                id: path.to_string_lossy().into_owned(),
                title: title.filter(|s| !s.trim().is_empty()),
                author: author.filter(|s| !s.trim().is_empty()),
                page_count,
                page_sizes,
                needs_password: Self::is_encrypted(&path),
                source_path: Some(path),
                kind: DocumentKind::Pdf,
            });
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = path;
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn render_page_png(&self, page: PageIndex, scale: f32, rotation: u8) -> CoreResult<Vec<u8>> {
        #[cfg(feature = "pdfium")]
        {
            let t0 = std::time::Instant::now();
            let img = self.render_page_image(page, scale, rotation)?;
            let t1 = std::time::Instant::now();
            // Fast PNG settings. Measured alternatives at bucket 2 (debug
            // build): default PNG ~500ms, JPEG q88 ~900ms — the encoder,
            // not PDFium (~5ms), dominates; Fast compression is cheapest
            // and lossless for text. Release builds shrink all of these.
            let mut png = Vec::new();
            {
                use image::codecs::png::{CompressionType, FilterType, PngEncoder};
                let cursor = std::io::Cursor::new(&mut png);
                let encoder =
                    PngEncoder::new_with_quality(cursor, CompressionType::Fast, FilterType::Sub);
                img.write_with_encoder(encoder)
                    .map_err(|e| CoreError::Parse(format!("png encode: {e}")))?;
            }
            if std::env::var_os("HIPPO_DEBUG_LOG").is_some() {
                eprintln!(
                    "[timing] render p={} {}x{} render={}ms encode={}ms png={}B",
                    page,
                    img.width(),
                    img.height(),
                    t1.duration_since(t0).as_millis(),
                    t1.elapsed().as_millis(),
                    png.len()
                );
            }
            return Ok(png);
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = (page, scale, rotation);
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn render_page_rgb(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        #[cfg(feature = "pdfium")]
        {
            let img = self.render_page_image(page, scale, rotation)?;
            return Ok(Self::dynamic_image_to_rgb(img));
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = (page, scale, rotation);
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn page_text_lines(&self, page: PageIndex) -> CoreResult<Vec<TextLine>> {
        #[cfg(feature = "pdfium")]
        {
            use pdfium_render::prelude::*;
            let inner = self
                .inner
                .as_ref()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            let idx: PdfPageIndex =
                u16::try_from(page).map_err(|_| CoreError::InvalidPage(page))?;
            let pdf_page = inner
                .document
                .pages()
                .get(idx)
                .map_err(|_| CoreError::InvalidPage(page))?;
            let (crop_l, crop_b, crop_w, crop_h, quarters) = page_frame(&pdf_page);
            let text = pdf_page
                .text()
                .map_err(|e| Self::render_err("text extraction failed", e))?;
            // Char bounds are in unrotated user space (MediaBox origin).
            // Translate into crop space, drop glyphs outside the crop
            // (invisible in the render), lay out rows there, then rotate
            // segment boxes into display space — rotated/cropped pages
            // previously normalized against the wrong frame entirely.
            let mut chars: Vec<CharBox> = Vec::new();
            for ch in text.chars().iter() {
                let Some(c) = ch.unicode_char() else { continue };
                let Ok(b) = ch.loose_bounds() else { continue };
                // Tight glyph x-extent (GetCharBox) kept alongside the
                // loose advance box: layout/gap logic stays on loose
                // geometry (tight ink gaps would read as word spaces),
                // while selection rects use the tight extent for
                // precise widths in CJK/mixed fonts. Falls back to
                // the loose range when tight is unavailable,
                // degenerate, or wider than loose.
                let tight = ch
                    .tight_bounds()
                    .ok()
                    .map(|t| (t.left().value, t.right().value));
                let (tight_left, tight_right) =
                    tightened_x_range(b.left().value, b.right().value, tight);
                let mut cb = CharBox {
                    top: b.top().value,
                    bottom: b.bottom().value,
                    left: b.left().value,
                    right: b.right().value,
                    tight_left,
                    tight_right,
                    ch: c,
                };
                let cx = (cb.left + cb.right) / 2.0;
                let cy = (cb.top + cb.bottom) / 2.0;
                if cx < crop_l || cx > crop_l + crop_w || cy < crop_b || cy > crop_b + crop_h {
                    continue;
                }
                cb.left -= crop_l;
                cb.right -= crop_l;
                cb.top -= crop_b;
                cb.bottom -= crop_b;
                chars.push(cb);
            }
            let mut segments = layout_segments(chars, crop_w, crop_h);
            for seg in &mut segments {
                rotate_segment(seg, quarters, crop_w, crop_h);
                for cb in &mut seg.chars {
                    rotate_charbox(cb, quarters, crop_w, crop_h);
                }
            }
            let (pw, ph) = display_dims(crop_w, crop_h, quarters);
            let lines: Vec<TextLine> = segments
                .into_iter()
                .map(|s| segment_to_line(pw, ph, s))
                .collect();
            // Scanned/image pages have no embedded chars: fall back to
            // OCR over a 300 dpi render so selection/search still work.
            // Embedded text always wins when present (never overwritten).
            #[cfg(all(feature = "ocr", feature = "pdfium"))]
            if lines.is_empty()
                && self.tessdata_dir.is_some()
                && let Ok(ocrd) = self.ocr_page_lines(page)
            {
                return Ok(ocrd
                    .into_iter()
                    .map(|l| {
                        let chars = ocr_line_chars(&l);
                        TextLine {
                            rect: l.rect,
                            text: l.text,
                            chars,
                        }
                    })
                    .collect());
            }
            return Ok(lines);
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = page;
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn embedded_annotations(&self) -> CoreResult<Vec<EmbeddedAnnotation>> {
        #[cfg(feature = "pdfium")]
        {
            use pdfium_render::prelude::*;
            let inner = self
                .inner
                .as_ref()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            let mut out = Vec::new();
            for (page_idx, pdf_page) in inner.document.pages().iter().enumerate() {
                let (crop_l, crop_b, crop_w, crop_h, quarters) = page_frame(&pdf_page);
                let (pw, ph) = display_dims(crop_w, crop_h, quarters);
                for mut annot in pdf_page.annotations().iter() {
                    // Only markup/note/shape kinds are listed; links,
                    // widgets, popups and media stay functional-only.
                    let kind = match annot.annotation_type() {
                        PdfPageAnnotationType::Highlight => "highlight",
                        PdfPageAnnotationType::Underline => "underline",
                        PdfPageAnnotationType::Strikeout => "strikethrough",
                        PdfPageAnnotationType::Squiggly => "squiggly",
                        PdfPageAnnotationType::Text | PdfPageAnnotationType::FreeText => "note",
                        PdfPageAnnotationType::Square
                        | PdfPageAnnotationType::Circle
                        | PdfPageAnnotationType::Line
                        | PdfPageAnnotationType::Polygon
                        | PdfPageAnnotationType::Polyline
                        | PdfPageAnnotationType::Ink => "drawing",
                        PdfPageAnnotationType::Stamp => "stamp",
                        PdfPageAnnotationType::Caret => "caret",
                        _ => continue,
                    };
                    // True QuadPoints for markup kinds when the file
                    // carries them (attachment points in pdfium terms);
                    // empty otherwise (callers derive a quad from bounds).
                    let quads: Vec<NormalizedQuad> = {
                        let mut out = Vec::new();
                        let mut collect = |points: Vec<PdfQuadPoints>| {
                            for q in points {
                                let conv = |x: f32, y: f32| {
                                    let (rx, ry) = rotate_point(
                                        x - crop_l,
                                        y - crop_b,
                                        quarters,
                                        crop_w,
                                        crop_h,
                                    );
                                    (rx / pw, 1.0 - ry / ph)
                                };
                                let (x1, y1) = conv(q.x1.value, q.y1.value);
                                let (x2, y2) = conv(q.x2.value, q.y2.value);
                                let (x3, y3) = conv(q.x3.value, q.y3.value);
                                let (x4, y4) = conv(q.x4.value, q.y4.value);
                                out.push(NormalizedQuad {
                                    x1,
                                    y1,
                                    x2,
                                    y2,
                                    x3,
                                    y3,
                                    x4,
                                    y4,
                                });
                            }
                        };
                        match annot.annotation_type() {
                            PdfPageAnnotationType::Highlight => {
                                if let Some(a) = annot.as_highlight_annotation_mut() {
                                    collect(a.attachment_points_mut().iter().collect());
                                }
                            }
                            PdfPageAnnotationType::Underline => {
                                if let Some(a) = annot.as_underline_annotation_mut() {
                                    collect(a.attachment_points_mut().iter().collect());
                                }
                            }
                            PdfPageAnnotationType::Strikeout => {
                                if let Some(a) = annot.as_strikeout_annotation_mut() {
                                    collect(a.attachment_points_mut().iter().collect());
                                }
                            }
                            PdfPageAnnotationType::Squiggly => {
                                if let Some(a) = annot.as_squiggly_annotation_mut() {
                                    collect(a.attachment_points_mut().iter().collect());
                                }
                            }
                            _ => {}
                        }
                        out
                    };
                    let Ok(bounds) = annot.bounds() else { continue };
                    let mut seg = Segment {
                        left: bounds.left().value - crop_l,
                        right: bounds.right().value - crop_l,
                        bottom: bounds.bottom().value - crop_b,
                        top: bounds.top().value - crop_b,
                        text: String::new(),
                        chars: Vec::new(),
                    };
                    rotate_segment(&mut seg, quarters, crop_w, crop_h);
                    let line = line_from(
                        pw,
                        ph,
                        seg.top,
                        seg.bottom,
                        seg.left,
                        seg.right,
                        String::new(),
                    );
                    out.push(EmbeddedAnnotation {
                        page: page_idx as u32,
                        kind: kind.to_string(),
                        rect: line.rect,
                        quads,
                        text: annot.contents().filter(|t| !t.trim().is_empty()),
                    });
                }
            }
            return Ok(out);
        }
        #[cfg(not(feature = "pdfium"))]
        {
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn outline(&self) -> CoreResult<Vec<OutlineItem>> {
        #[cfg(feature = "pdfium")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            let mut out = Vec::new();
            if let Some(root) = inner.document.bookmarks().root() {
                // PdfBookmarks::root() is the first top-level bookmark, not
                // an invisible container: emit node, then its children,
                // then move to its next sibling.
                fn walk<'a>(
                    mut node: pdfium_render::prelude::PdfBookmark<'a>,
                    level: u32,
                    out: &mut Vec<OutlineItem>,
                ) {
                    loop {
                        let page = node
                            .destination()
                            .and_then(|d| d.page_index().ok())
                            .map(u32::from);
                        out.push(OutlineItem {
                            title: node.title().unwrap_or_default(),
                            page,
                            level,
                        });
                        if let Some(child) = node.first_child() {
                            walk(child, level + 1, out);
                        }
                        match node.next_sibling() {
                            Some(next) => node = next,
                            None => break,
                        }
                    }
                }
                walk(root, 0, &mut out);
            }
            return Ok(out);
        }
        #[cfg(not(feature = "pdfium"))]
        {
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }

    #[allow(clippy::needless_return)] // cfg blocks return early per-feature
    fn page_text(&self, page: PageIndex) -> CoreResult<String> {
        #[cfg(feature = "pdfium")]
        {
            // PDFium geometry first: layout_text_lines yields reading-order
            // (column-major, crop/rotation-aware) text consistent with
            // the selection layer, unlike lopdf's content-stream order
            // (which interleaves columns row-by-row in indexed text and
            // snippets). lopdf remains the fallback for pages where
            // PDFium exposes no characters.
            let lines = self.page_text_lines(page)?;
            let text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if !text.trim().is_empty() {
                return Ok(text);
            }
            let path = self
                .path
                .clone()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            // Load lopdf once and cache it on the engine; extraction from
            // the cached parse is per-page cheap. Encrypted/unparseable
            // documents simply yield no fallback text.
            let lopdf_text = {
                let mut cache = self.lopdf_cache.lock().unwrap();
                let stale = !matches!(&*cache, Some((p, _)) if p == &path);
                if stale {
                    *cache = lopdf::Document::load(&path).ok().map(|d| (path.clone(), d));
                }
                match &*cache {
                    Some((_, doc)) => doc.extract_text(&[page + 1]).ok(),
                    None => None,
                }
            };
            return Ok(lopdf_text.unwrap_or(text));
        }
        #[cfg(not(feature = "pdfium"))]
        {
            let _ = page;
            Err(CoreError::EngineUnavailable(
                "pdfium feature disabled".into(),
            ))
        }
    }
}

/// Display frame for a page: (crop_left, crop_bottom, crop_w, crop_h,
/// clockwise quarter-turns) in unrotated user-space points. The crop
/// box is what PDFium renders; char/annotation bounds come back in
/// MediaBox user space, so callers translate by the crop origin.
#[cfg(feature = "pdfium")]
fn page_frame(page: &pdfium_render::prelude::PdfPage) -> (f32, f32, f32, f32, u8) {
    use pdfium_render::prelude::*;
    let bounds = page
        .boundaries()
        .crop()
        .map(|b| b.bounds)
        .or_else(|_| page.boundaries().bounding().map(|b| b.bounds))
        .or_else(|_| page.boundaries().media().map(|b| b.bounds));
    let (l, b, w, h) = match bounds {
        Ok(r) => (
            r.left().value,
            r.bottom().value,
            (r.right().value - r.left().value).max(1.0),
            (r.top().value - r.bottom().value).max(1.0),
        ),
        Err(_) => (
            0.0,
            0.0,
            page.width().value.max(1.0),
            page.height().value.max(1.0),
        ),
    };
    let quarters = match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 1,
        Ok(PdfPageRenderRotation::Degrees180) => 2,
        Ok(PdfPageRenderRotation::Degrees270) => 3,
        _ => 0,
    };
    (l, b, w, h, quarters)
}

/// 2D affine as `[a, b, c, d, e, f]`: `x' = a·x + c·y + e`,
/// `y' = b·x + d·y + f` (PDF convention).
#[cfg(feature = "pdfium")]
type Affine = [f32; 6];

/// Compose affines: apply `m1` first, then `m2`.
#[cfg(feature = "pdfium")]
fn affine_mul(m1: Affine, m2: Affine) -> Affine {
    let [a1, b1, c1, d1, e1, f1] = m1;
    let [a2, b2, c2, d2, e2, f2] = m2;
    [
        a2 * a1 + c2 * b1,
        b2 * a1 + d2 * b1,
        a2 * c1 + c2 * d1,
        b2 * c1 + d2 * d1,
        a2 * e1 + c2 * f1 + e2,
        b2 * e1 + d2 * f1 + f2,
    ]
}

/// Clockwise quarter-turn in y-down display space for a `(w, h)` box:
/// 90° maps `(x, y) -> (h - y, x)`, etc.
#[cfg(feature = "pdfium")]
fn affine_cw(q: u8, w: f32, h: f32) -> Affine {
    match q % 4 {
        0 => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        1 => [0.0, 1.0, -1.0, 0.0, h, 0.0],
        2 => [-1.0, 0.0, 0.0, -1.0, w, h],
        _ => [0.0, -1.0, 1.0, 0.0, 0.0, w],
    }
}

/// Render `rect` (final display points, already clamped to the page) of
/// `pdf_page` to raw RGB8 via an explicit transform matrix — the same
/// construction EmbedPDF's engine uses (`renderMatrix` in its
/// `deviceRaster`, Apache-2.0): turn by the user rotation, translate to
/// the tile origin, scale. PDFium concatenates this matrix onto its own
/// display transform (crop box + intrinsic rotation + flip), so the
/// matrix lives in intrinsic-display space; empirical verification
/// against undistorted full-page references (see tests) shows this
/// composition is exact at rotation 0 and glyph-hinting-close at other
/// quarters for plain, intrinsically rotated, and cropped pages alike.
///
/// `pdf_page` must still be owned by the caller (borrowed here only for
/// the duration of the render).
#[cfg(feature = "pdfium")]
fn render_display_rect_rgb(
    pdf_page: &pdfium_render::prelude::PdfPage<'_>,
    wi: f32,
    hi: f32,
    rect: TileRect,
    scale: f32,
    user_q: u8,
) -> CoreResult<(u32, u32, Vec<u8>)> {
    use pdfium_render::prelude::*;
    let tw = (rect.width * scale).round() as i32;
    let th = (rect.height * scale).round() as i32;
    let m = affine_mul(
        affine_mul(
            affine_cw(user_q, wi, hi),
            [1.0, 0.0, 0.0, 1.0, -rect.x, -rect.y],
        ),
        [scale, 0.0, 0.0, scale, 0.0, 0.0],
    );
    // Scale factors stay at pdfium-render's default (1.0): the matrix
    // above already carries the scale, and `apply_to_page` multiplies
    // the user matrix by those factors last. Do NOT call
    // `scale_page_by_factor` or `rotate()` here — either would compose
    // a second scale/rotation bake on top of this matrix.
    let config = PdfRenderConfig::new()
        .set_fixed_size(tw, th)
        .transform(m[0], m[1], m[2], m[3], m[4], m[5])
        .map_err(|e| CoreError::Parse(format!("tile config failed: {e}")))?;
    let bitmap = pdf_page
        .render_with_config(&config)
        .map_err(|e| CoreError::Parse(format!("tile render failed: {e}")))?;
    Ok(PdfEngine::dynamic_image_to_rgb(bitmap.as_image()))
}

/// Render a PDF's first page as a small PNG thumbnail (library list/
/// grid icons), from in-memory bytes — independent of any open
/// PdfEngine session, so library browsing never disturbs the reader's
/// single-document worker. Encrypted/password PDFs yield an error and
/// callers fall back to the type badge.
pub fn first_page_thumbnail_png(
    bytes: &[u8],
    max_width_px: u32,
    lib_path: Option<PathBuf>,
) -> CoreResult<Vec<u8>> {
    #[cfg(feature = "pdfium")]
    {
        use pdfium_render::prelude::*;
        let bindings = match &lib_path {
            Some(p) => Pdfium::bind_to_library(p),
            None => Pdfium::bind_to_system_library(),
        }
        .map_err(|e| CoreError::EngineUnavailable(format!("could not load libpdfium ({e})")))?;
        let pdfium = Pdfium::new(bindings);
        let document = pdfium
            .load_pdf_from_byte_slice(bytes, None)
            .map_err(|e| CoreError::Parse(format!("thumbnail open: {e}")))?;
        let idx: PdfPageIndex = 0u16;
        let page = document
            .pages()
            .get(idx)
            .map_err(|e| CoreError::Parse(format!("thumbnail page: {e}")))?;
        let pw = page.width().value;
        let ph = page.height().value;
        if pw <= 0.0 || ph <= 0.0 {
            return Err(CoreError::Parse("thumbnail: zero-size page".into()));
        }
        let swap = matches!(
            page.rotation(),
            Ok(PdfPageRenderRotation::Degrees90) | Ok(PdfPageRenderRotation::Degrees270)
        );
        let (display_w, display_h) = if swap { (ph, pw) } else { (pw, ph) };
        let width = max_width_px.max(1) as i32;
        let height = ((display_h * (width as f32 / display_w)).round() as i32).max(1);
        let bitmap = page
            .render(width, height, None)
            .map_err(|e| CoreError::Parse(format!("thumbnail render: {e}")))?;
        let img = bitmap.as_image();
        let mut png = Vec::new();
        {
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            let cursor = std::io::Cursor::new(&mut png);
            let encoder =
                PngEncoder::new_with_quality(cursor, CompressionType::Fast, FilterType::Sub);
            img.write_with_encoder(encoder)
                .map_err(|e| CoreError::Parse(format!("thumbnail encode: {e}")))?;
        }
        Ok(png)
    }
    #[cfg(not(feature = "pdfium"))]
    {
        let _ = (bytes, max_width_px, lib_path);
        Err(CoreError::EngineUnavailable(
            "built without the `pdfium` feature".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_engine_reports_not_open() {
        let engine = PdfEngine::new();
        assert!(!engine.is_open());
        assert!(matches!(engine.info(), Err(CoreError::NotFound(_))));
    }

    #[cfg(not(feature = "pdfium"))]
    #[test]
    fn stub_engine_explains_how_to_enable_pdfium() {
        let mut engine = PdfEngine::new();
        let err = engine.open(Path::new("missing.pdf"), None).unwrap_err();
        assert!(matches!(err, CoreError::EngineUnavailable(_)));
    }

    /// Regression: `PdfiumInner` used to drop the Pdfium bindings (which
    /// call `FPDF_DestroyLibrary`) before the document (whose drop calls
    /// `FPDF_CloseDocument` through them) — every close/reopen segfaulted
    /// the worker thread. Repeated open/render/close cycles must be clean.
    #[cfg(feature = "pdfium")]
    #[test]
    fn open_close_cycles_do_not_crash() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../third_party/pdfium/libpdfium.so"));
        if !lib.exists() {
            return; // native library not fetched on this machine
        }
        let dir = std::env::temp_dir().join(format!("hippo-pdf-close-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stream = "BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let pdf = format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            stream.len(),
            stream
        );
        let pdf_path = dir.join("one-page.pdf");
        std::fs::write(&pdf_path, pdf).unwrap();
        let mut engine = PdfEngine::new().with_library(lib);
        for _ in 0..5 {
            let info = engine.open(&pdf_path, None).expect("open minimal pdf");
            assert_eq!(info.page_count, 1);
            let png = engine.render_page_png(0, 1.0, 0).expect("render");
            assert!(png.starts_with(b"\x89PNG"));
            let _ = engine.page_text(0);
            engine.close();
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Raw-RGB rendering (PDF→JPG pipeline): dimensions follow
    /// scale/rotation and the buffer is exactly w*h*3 bytes.
    #[cfg(feature = "pdfium")]
    #[test]
    fn render_page_rgb_matches_page_raster() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../third_party/pdfium/libpdfium.so"));
        if !lib.exists() {
            return; // native library not fetched on this machine
        }
        let dir = std::env::temp_dir().join(format!("hippo-pdf-rgb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stream = "BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let pdf = format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            stream.len(),
            stream
        );
        let pdf_path = dir.join("one-page.pdf");
        std::fs::write(&pdf_path, pdf).unwrap();
        let mut engine = PdfEngine::new().with_library(lib);
        engine.open(&pdf_path, None).expect("open minimal pdf");

        let (w, h, rgb) = engine.render_page_rgb(0, 1.0, 0).expect("rgb render");
        assert_eq!((w, h), (612, 792));
        assert_eq!(rgb.len(), 612 * 792 * 3);

        let (w, h, rgb) = engine.render_page_rgb(0, 1.0, 1).expect("rotated rgb");
        assert_eq!((w, h), (792, 612));
        assert_eq!(rgb.len(), 792 * 612 * 3);

        let (w, h, _) = engine.render_page_rgb(0, 2.0, 0).expect("scaled rgb");
        assert_eq!((w, h), (1224, 1584));

        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Tile rendering -------------------------------------------------
    //
    // Fixtures carry a calibration pattern in unrotated user space
    // (coloured rects near every corner plus centred text), so a wrong
    // region, flip, or rotation cannot pass by coincidence.

    #[cfg(feature = "pdfium")]
    fn tile_test_lib() -> Option<PathBuf> {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../third_party/pdfium/libpdfium.so"));
        lib.exists().then_some(lib)
    }

    #[cfg(feature = "pdfium")]
    fn write_tile_fixture(dir: &Path, name: &str, page_extra: &str) -> PathBuf {
        let stream = "1 0 0 rg 50 650 100 80 re f \
                      0 1 0 rg 450 650 100 80 re f \
                      0 0 1 rg 50 50 100 80 re f \
                      1 1 0 rg 450 50 100 80 re f \
                      0 0 0 rg BT /F1 24 Tf 250 380 Td (Hello) Tj ET";
        let pdf = format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {page_extra} /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            stream.len()
        );
        let path = dir.join(name);
        std::fs::write(&path, pdf).unwrap();
        path
    }

    /// (name, page dict extra, crop_w, crop_h, intrinsic quarter-turns)
    #[cfg(feature = "pdfium")]
    const TILE_FIXTURES: &[(&str, &str, f32, f32, u8)] = &[
        ("plain", "", 612.0, 792.0, 0),
        ("rot90", "/Rotate 90", 612.0, 792.0, 1),
        ("crop", "/CropBox [100 100 500 700]", 400.0, 600.0, 0),
    ];

    #[cfg(feature = "pdfium")]
    fn identical_fraction(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let total = a.len() / 3;
        let same = (0..total)
            .filter(|&i| a[i * 3..i * 3 + 3] == b[i * 3..i * 3 + 3])
            .count();
        same as f64 / total as f64
    }

    /// A device-aligned tile must match a *correct* full-page render
    /// for every intrinsic/user rotation combination and for cropped
    /// pages. The reference is the legacy path at rotation 0 (which is
    /// undistorted) mathematically rotated — the legacy path at odd
    /// user rotations is NOT used as ground truth because
    /// `FPDF_RenderPageBitmap` stretches it anisotropically (see
    /// `render_page_image`). At rotation 0 the tile must be
    /// pixel-identical; at other quarters PDFium hints rotated glyphs
    /// differently than image-rotating hinted glyphs, so a small
    /// fraction of glyph-edge pixels differ (measured ≥98.4% identical).
    #[cfg(feature = "pdfium")]
    #[test]
    fn render_tile_matches_full_render() {
        let Some(lib) = tile_test_lib() else { return };
        let dir = std::env::temp_dir().join(format!("hippo-tile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, extra, crop_w, crop_h, iq) in TILE_FIXTURES {
            let path = write_tile_fixture(&dir, &format!("{name}.pdf"), extra);
            let mut engine = PdfEngine::new().with_library(lib.clone());
            engine.open(&path, None).expect("open fixture");
            let (wi, hi) = if iq % 2 == 1 {
                (*crop_h, *crop_w)
            } else {
                (*crop_w, *crop_h)
            };
            let (rw0, rh0, ref0_rgb) = engine.render_page_rgb(0, 2.0, 0).expect("reference render");
            let ref0 = image::RgbImage::from_raw(rw0, rh0, ref0_rgb).expect("reference image");
            assert_eq!(
                (ref0.width() as f32, ref0.height() as f32),
                (wi * 2.0, hi * 2.0)
            );
            for user_q in 0..4u8 {
                let (wf, hf) = if user_q % 2 == 1 { (hi, wi) } else { (wi, hi) };
                let ref_img = match user_q {
                    0 => ref0.clone(),
                    1 => image::imageops::rotate90(&ref0),
                    2 => image::imageops::rotate180(&ref0),
                    _ => image::imageops::rotate270(&ref0),
                };
                assert_eq!(
                    (ref_img.width() as f32, ref_img.height() as f32),
                    (wf * 2.0, hf * 2.0),
                    "{name} q{user_q} reference dims"
                );
                // Integer-point rect -> whole device pixels at scale 2.
                let rect = TileRect {
                    x: (wf * 0.25).round(),
                    y: (hf * 0.25).round(),
                    width: (wf * 0.3).round(),
                    height: (hf * 0.3).round(),
                };
                let (tw, th, tile) = engine
                    .render_tile_rgb(0, rect, 2.0, user_q)
                    .expect("tile render");
                assert_eq!(
                    (tw as f32, th as f32),
                    (rect.width * 2.0, rect.height * 2.0),
                    "{name} q{user_q} tile dims"
                );
                let expected = image::imageops::crop_imm(
                    &ref_img,
                    (rect.x * 2.0) as u32,
                    (rect.y * 2.0) as u32,
                    tw,
                    th,
                )
                .to_image()
                .into_raw();
                if user_q == 0 {
                    assert_eq!(tile, expected, "{name} q{user_q}: tile != reference crop");
                } else {
                    let frac = identical_fraction(&tile, &expected);
                    assert!(
                        frac >= 0.98,
                        "{name} q{user_q}: tile {frac:.4} identical to rotated reference crop"
                    );
                }
            }
            engine.close();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tiles stitched together must reproduce a single whole-page tile
    /// render — the seam property compositing relies on. This uses only
    /// the tile path, so it must hold even at 180°. One measured
    /// exception: glyphs clipped by a tile edge can AA differently than
    /// in the whole-page render (crop fixture, bottom-right tile:
    /// 99.96% identical, diffs confined to the clipped glyph sliver) —
    /// the reason callers should overlap tiles by a pixel or two.
    #[cfg(feature = "pdfium")]
    #[test]
    fn render_tile_stitch_matches_whole_page() {
        let Some(lib) = tile_test_lib() else { return };
        let dir = std::env::temp_dir().join(format!("hippo-tile-stitch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, extra, crop_w, crop_h, iq) in TILE_FIXTURES {
            let path = write_tile_fixture(&dir, &format!("{name}.pdf"), extra);
            let mut engine = PdfEngine::new().with_library(lib.clone());
            engine.open(&path, None).expect("open fixture");
            let (wi, hi) = if iq % 2 == 1 {
                (*crop_h, *crop_w)
            } else {
                (*crop_w, *crop_h)
            };
            for user_q in 0..4u8 {
                let (wf, hf) = if user_q % 2 == 1 { (hi, wi) } else { (wi, hi) };
                let whole = TileRect {
                    x: 0.0,
                    y: 0.0,
                    width: wf,
                    height: hf,
                };
                let mut tile_report = String::new();
                let (ww, wh, whole_rgb) = engine
                    .render_tile_rgb(0, whole, 2.0, user_q)
                    .expect("whole tile");
                let mut stitched = vec![0u8; whole_rgb.len()];
                let xs = [0.0, (wf / 2.0).round(), wf];
                let ys = [0.0, (hf / 2.0).round(), hf];
                for cy in 0..2 {
                    for cx in 0..2 {
                        let rect = TileRect {
                            x: xs[cx],
                            y: ys[cy],
                            width: xs[cx + 1] - xs[cx],
                            height: ys[cy + 1] - ys[cy],
                        };
                        let (tw, th, tile) = engine
                            .render_tile_rgb(0, rect, 2.0, user_q)
                            .expect("grid tile");
                        let (ox, oy) = ((rect.x * 2.0) as usize, (rect.y * 2.0) as usize);
                        for row in 0..th as usize {
                            let dst = ((oy + row) * ww as usize + ox) * 3;
                            let src = row * tw as usize * 3;
                            stitched[dst..dst + tw as usize * 3]
                                .copy_from_slice(&tile[src..src + tw as usize * 3]);
                        }
                        // Diagnostic: this tile vs the same region of the whole-page tile.
                        let mut crop = vec![0u8; tile.len()];
                        for row in 0..th as usize {
                            let src = ((oy + row) * ww as usize + ox) * 3;
                            let dst = row * tw as usize * 3;
                            crop[dst..dst + tw as usize * 3]
                                .copy_from_slice(&whole_rgb[src..src + tw as usize * 3]);
                        }
                        tile_report.push_str(&format!(
                            " ({cx},{cy})={:.4}",
                            identical_fraction(&tile, &crop)
                        ));
                    }
                }
                let frac = identical_fraction(&stitched, &whole_rgb);
                assert!(
                    frac >= 0.999,
                    "{name} q{user_q}: stitched only {frac:.4} vs whole tile; per-tile:{tile_report}"
                );
                let _ = (ww, wh);
            }
            engine.close();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Odd user rotations must not come out anisotropically stretched
    /// (the old `PdfPage::render` path measured ~71% identical to a
    /// correctly rotated render). The full-page render at odd quarters
    /// now shares the tile matrix path, so it must also be byte-equal
    /// to a whole-page tile.
    #[cfg(feature = "pdfium")]
    #[test]
    fn odd_rotation_full_render_is_not_distorted() {
        let Some(lib) = tile_test_lib() else { return };
        let dir = std::env::temp_dir().join(format!("hippo-tile-oddrot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_tile_fixture(&dir, "plain.pdf", "");
        let mut engine = PdfEngine::new().with_library(lib);
        engine.open(&path, None).expect("open fixture");
        let (rw0, rh0, ref0_rgb) = engine.render_page_rgb(0, 2.0, 0).expect("q0 render");
        let ref0 = image::RgbImage::from_raw(rw0, rh0, ref0_rgb).expect("q0 image");
        for user_q in [1u8, 3] {
            let (w, h, rgb) = engine.render_page_rgb(0, 2.0, user_q).expect("odd render");
            let img = image::RgbImage::from_raw(w, h, rgb.clone()).expect("odd image");
            let reference = if user_q == 1 {
                image::imageops::rotate90(&ref0)
            } else {
                image::imageops::rotate270(&ref0)
            };
            let frac = identical_fraction(img.as_raw(), reference.as_raw());
            assert!(
                frac >= 0.98,
                "q{user_q}: full render {frac:.4} identical to rotated q0 reference (distorted?)"
            );
            // Same matrix path as tiles: whole-page tile must match exactly.
            let (tw, th, tile) = engine
                .render_tile_rgb(
                    0,
                    TileRect {
                        x: 0.0,
                        y: 0.0,
                        width: 792.0,
                        height: 612.0,
                    },
                    2.0,
                    user_q,
                )
                .expect("whole tile");
            assert_eq!((tw, th), (w, h));
            assert_eq!(rgb, tile, "q{user_q}: full render != whole-page tile");
        }
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Argument validation runs in every build (before the pdfium
    /// feature split); bounds/budget validation needs an open document.
    #[test]
    fn render_tile_validates_arguments() {
        let ok = TileRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let engine = PdfEngine::new();
        for (rect, scale) in [
            (TileRect { width: 0.0, ..ok }, 2.0),
            (TileRect { height: -1.0, ..ok }, 2.0),
            (TileRect { x: f32::NAN, ..ok }, 2.0),
            (ok, 0.0),
            (ok, f32::NAN),
            (ok, -2.0),
        ] {
            let err = engine.render_tile_rgb(0, rect, scale, 0).unwrap_err();
            assert!(
                matches!(err, CoreError::Parse(_)),
                "rect={rect:?} scale={scale}: {err:?}"
            );
        }
        #[cfg(feature = "pdfium")]
        {
            // Valid args but nothing open.
            let err = engine.render_tile_rgb(0, ok, 2.0, 0).unwrap_err();
            assert!(matches!(err, CoreError::NotFound(_)), "{err:?}");
        }
    }

    #[cfg(feature = "pdfium")]
    #[test]
    fn render_tile_rejects_outside_and_oversized() {
        let Some(lib) = tile_test_lib() else { return };
        let dir = std::env::temp_dir().join(format!("hippo-tile-bounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_tile_fixture(&dir, "plain.pdf", "");
        let mut engine = PdfEngine::new().with_library(lib);
        engine.open(&path, None).expect("open fixture");
        let outside = TileRect {
            x: 10_000.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        assert!(matches!(
            engine.render_tile_rgb(0, outside, 2.0, 0),
            Err(CoreError::Parse(_))
        ));
        let oversized = TileRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        assert!(matches!(
            engine.render_tile_rgb(0, oversized, 1000.0, 0),
            Err(CoreError::Parse(_))
        ));
        assert!(matches!(
            engine.render_tile_rgb(99, oversized, 2.0, 0),
            Err(CoreError::InvalidPage(99))
        ));
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// End-to-end OCR over a scanned (image-only) PDF. Ignored by
    /// default: needs a libpdfium (as above) plus a scanned fixture
    /// and tessdata:
    ///   HIPPO_TEST_SCANNED_PDF=/path/scan.pdf \
    ///   HIPPO_TESSDATA_DIR=third_party/tessdata \
    ///   cargo test -p hippo-document --features pdfium,ocr -- --ignored ocr
    #[cfg(all(feature = "ocr", feature = "pdfium"))]
    #[test]
    #[ignore = "needs HIPPO_TEST_SCANNED_PDF fixture + HIPPO_TESSDATA_DIR"]
    fn ocr_scanned_pdf_end_to_end() {
        use hippo_core::DocumentRenderer;
        let Ok(pdf) = std::env::var("HIPPO_TEST_SCANNED_PDF") else {
            return;
        };
        let Ok(tessdata) = std::env::var("HIPPO_TESSDATA_DIR") else {
            return;
        };
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest_dir.join("../../third_party/pdfium/libpdfium.so"));
        if !lib.exists() {
            return;
        }
        let mut engine = PdfEngine::new()
            .with_library(lib)
            .with_tessdata(PathBuf::from(tessdata));
        engine
            .open(Path::new(&pdf), None)
            .expect("open scanned pdf");
        let lines = engine.page_text_lines(0).expect("ocr lines");
        assert!(!lines.is_empty(), "expected OCR lines on a scanned page");
        assert!(engine.page_was_ocrd(0), "fallback provenance flag set");
        let text = engine.page_text(0).expect("ocr text");
        assert!(
            text.to_lowercase().contains("quick"),
            "expected recognized text, got: {text:?}"
        );
        engine.close();
    }
}
