//! PDF rendering: the only module that knows how PDFs are rendered.
//!
//! With the `pdfium` feature, pages are rendered by PDFium through
//! `pdfium-render` and text/metadata parsed with `lopdf`. Without it the
//! engine reports [`CoreError::EngineUnavailable`] with setup instructions,
//! so the rest of the workspace (storage, scheduler, UI) builds and tests
//! on machines without the native PDFium library.
//!
//! PDFium objects are not thread-safe for concurrent use, so a single
//! engine instance owns at most one open document and callers must
//! serialise access (the desktop app holds it behind a Mutex).

use hippo_core::*;
use std::path::{Path, PathBuf};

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
        let bitmap = pdf_page
            .render(width, height, rot)
            .map_err(|e| Self::render_err("render failed", e))?;
        Ok(bitmap.as_image())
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
                crate::ocr::TesseractOcr::new(&dir, &language)?,
            ));
        }
        let lines = guard.as_mut().expect("just initialized").1.recognize(
            rgb.width(),
            rgb.height(),
            rgb.as_raw(),
        )?;
        drop(guard);
        self.ocr_cache.lock().unwrap().insert(page, lines.clone());
        self.ocrd_pages.lock().unwrap().insert(page);
        Ok(lines)
    }
}

impl DocumentRenderer for PdfEngine {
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
            let _ = path;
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

/// One glyph with its loose bounds, in PDF points (y-up: top > bottom).
/// `tight_left/right` carry the glyph-ink x-extent used only for
/// selection rects; layout always works in the loose advance box.
#[derive(Clone)]
struct CharBox {
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    tight_left: f32,
    tight_right: f32,
    ch: char,
}

/// X-range for a glyph: the tight (ink) extent when it is finite,
/// non-degenerate, and no wider than the loose extent; otherwise the
/// loose extent. Heights always stay loose (uniform line boxes).
fn tightened_x_range(loose_l: f32, loose_r: f32, tight: Option<(f32, f32)>) -> (f32, f32) {
    match tight
        .filter(|&(l, r)| l.is_finite() && r.is_finite() && r > l && r - l <= loose_r - loose_l)
    {
        Some((l, r)) => (l, r),
        None => (loose_l, loose_r),
    }
}

impl CharBox {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    fn height(&self) -> f32 {
        (self.top - self.bottom).max(0.1)
    }
}

/// A run of characters on one visual row, split at large horizontal gaps
/// (column gutters) so columns never merge into a single line.
#[derive(Clone)]
struct Segment {
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    text: String,
    /// Glyphs (plus synthesized space boxes) in reading order;
    /// concatenating their chars yields `text`.
    chars: Vec<CharBox>,
}

impl Segment {
    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
    fn center_x(&self) -> f32 {
        (self.left + self.right) / 2.0
    }
    fn height(&self) -> f32 {
        (self.top - self.bottom).max(0.1)
    }
}

/// Reconstruct selectable lines from PDFium char boxes in reading order.
///
/// Approach (the geometry-based layout analysis used by MuPDF's `stext`
/// and similar extractors, rather than PDF.js's content-stream order):
/// group chars into rows by vertical overlap, split rows into segments
/// at gaps wider than a word space (column gutters), detect column
/// channels from the segments' x-projection, then emit column-major
/// order with full-width ("spanning") segments — titles, abstracts,
/// footers — placed at their vertical position. The frontend renders
/// each line as its own block-level span in this order, so dragging a
/// selection inside one column only ever selects that column, and copy
/// comes out column-by-column instead of interleaved row-by-row.
fn layout_segments(mut chars: Vec<CharBox>, pw: f32, _ph: f32) -> Vec<Segment> {
    chars.sort_by(|a, b| {
        b.center_y()
            .partial_cmp(&a.center_y())
            .unwrap()
            .then(a.left.partial_cmp(&b.left).unwrap())
    });

    // Rows: a char joins the current row when its vertical span overlaps
    // the row band by more than half the smaller height (tolerates
    // superscripts/subscripts and slight baseline drift, unlike strict
    // containment).
    let mut rows: Vec<Vec<CharBox>> = Vec::new();
    let mut row_band: Option<(f32, f32)> = None; // (top, bottom)
    for c in chars {
        let joins = match row_band {
            Some((rt, rb)) => {
                let overlap = c.top.min(rt) - c.bottom.max(rb);
                overlap > 0.5 * c.height().min(rt - rb)
            }
            None => false,
        };
        if joins {
            let (rt, rb) = row_band.as_mut().unwrap();
            *rt = rt.max(c.top);
            *rb = rb.min(c.bottom);
            rows.last_mut().unwrap().push(c);
        } else {
            row_band = Some((c.top, c.bottom));
            rows.push(vec![c]);
        }
    }

    // Segments: within a row (left-to-right), split where the horizontal
    // gap is far wider than a word space — that is a column gutter.
    let mut segments: Vec<Segment> = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap());
        let row_height = row
            .iter()
            .map(|c| c.height())
            .fold(0.0f32, f32::max)
            .max(1.0);
        let split_gap = (row_height * 1.05).max(5.0);
        let mut cur: Option<Segment> = None;
        for c in row {
            let split = match &cur {
                Some(s) => c.left - s.right > split_gap && c.ch != ' ',
                None => false,
            };
            if split {
                segments.push(cur.take().unwrap());
            }
            match &mut cur {
                None => {
                    cur = Some(Segment {
                        top: c.top,
                        bottom: c.bottom,
                        left: c.left,
                        right: c.right,
                        text: c.ch.to_string(),
                        chars: vec![c.clone()],
                    });
                }
                Some(s) => {
                    let gap = c.left - s.right;
                    if gap > row_height * 0.28 && !s.text.ends_with(' ') && c.ch != ' ' {
                        s.text.push(' ');
                        // Synthesized word-space char spanning the gap.
                        s.chars.push(CharBox {
                            left: s.right,
                            right: c.left,
                            tight_left: s.right,
                            tight_right: c.left,
                            top: c.top,
                            bottom: c.bottom,
                            ch: ' ',
                        });
                    }
                    s.text.push(c.ch);
                    s.chars.push(c.clone());
                    s.top = s.top.max(c.top);
                    s.bottom = s.bottom.min(c.bottom);
                    s.left = s.left.min(c.left);
                    s.right = s.right.max(c.right);
                }
            }
        }
        if let Some(s) = cur {
            segments.push(s);
        }
    }
    segments.retain(|s| !s.text.trim().is_empty());
    if segments.is_empty() {
        return Vec::new();
    }

    let median_h = {
        let mut hs: Vec<f32> = segments.iter().map(|s| s.height()).collect();
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        hs[hs.len() / 2].max(0.1)
    };

    // Reading order via recursive XY-cut (see `order_segments`).
    order_segments(segments, pw, median_h)
}

#[allow(dead_code)] // exercised by layout unit tests; engine path uses layout_segments
fn layout_text_lines(chars: Vec<CharBox>, pw: f32, ph: f32) -> Vec<TextLine> {
    layout_segments(chars, pw, ph)
        .into_iter()
        .map(|s| segment_to_line(pw, ph, s))
        .collect()
}

/// Rotate a segment box by clockwise quarter-turns into display space
/// (`w`/`h` are the unrotated crop dimensions, y-up coordinates).
/// Rotate one crop-space point (x from left, y from bottom) by the
/// page's quarter-turns, mirroring `rotate_segment`'s mapping.
fn rotate_point(x: f32, y: f32, quarters: u8, w: f32, h: f32) -> (f32, f32) {
    match quarters {
        1 => (y, w - x),
        2 => (w - x, h - y),
        3 => (h - y, x),
        _ => (x, y),
    }
}

fn rotate_charbox(cb: &mut CharBox, quarters: u8, w: f32, h: f32) {
    let (l, r, b, t) = (cb.left, cb.right, cb.bottom, cb.top);
    match quarters {
        1 => {
            cb.left = b;
            cb.right = t;
            cb.bottom = w - r;
            cb.top = w - l;
        }
        2 => {
            cb.left = w - r;
            cb.right = w - l;
            cb.bottom = h - t;
            cb.top = h - b;
        }
        3 => {
            cb.left = h - t;
            cb.right = h - b;
            cb.bottom = l;
            cb.top = r;
        }
        _ => {}
    }
}

fn charbox_to_textchar(cb: &CharBox, pw: f32, ph: f32) -> TextChar {
    TextChar {
        rect: NormalizedRect {
            // Tight x-extent for selection precision; loose height
            // keeps per-line selection boxes uniform.
            x: (cb.tight_left / pw).clamp(0.0, 1.0),
            y: ((ph - cb.top) / ph).clamp(0.0, 1.0),
            width: ((cb.tight_right - cb.tight_left) / pw).clamp(0.0, 1.0),
            height: ((cb.top - cb.bottom) / ph).clamp(0.0, 1.0),
        },
        text: cb.ch.to_string(),
    }
}

fn segment_to_line(pw: f32, ph: f32, s: Segment) -> TextLine {
    let chars = s
        .chars
        .iter()
        .map(|c| charbox_to_textchar(c, pw, ph))
        .collect();
    let mut line = line_from(pw, ph, s.top, s.bottom, s.left, s.right, s.text);
    line.chars = chars;
    line
}

/// Character boxes for an OCR line: words subdivided evenly across
/// their boxes, with gap rects for inter-word spaces. Falls back to
/// subdividing the whole line when word boxes are unavailable.
pub fn ocr_line_chars(line: &OcrLine) -> Vec<TextChar> {
    let mut out = Vec::new();
    if line.words.is_empty() {
        let n = line.text.chars().count();
        if n == 0 {
            return out;
        }
        let w = line.rect.width / n as f32;
        for (i, ch) in line.text.chars().enumerate() {
            out.push(TextChar {
                rect: NormalizedRect {
                    x: line.rect.x + w * i as f32,
                    y: line.rect.y,
                    width: w,
                    height: line.rect.height,
                },
                text: ch.to_string(),
            });
        }
        return out;
    }
    for (i, word) in line.words.iter().enumerate() {
        if i > 0 {
            let prev = &line.words[i - 1];
            let gap_x = prev.rect.x + prev.rect.width;
            out.push(TextChar {
                rect: NormalizedRect {
                    x: gap_x,
                    y: line.rect.y,
                    width: (word.rect.x - gap_x).max(0.0),
                    height: line.rect.height,
                },
                text: " ".to_string(),
            });
        }
        let n = word.text.chars().count();
        if n == 0 {
            continue;
        }
        let w = word.rect.width / n as f32;
        for (ci, ch) in word.text.chars().enumerate() {
            out.push(TextChar {
                rect: NormalizedRect {
                    x: word.rect.x + w * ci as f32,
                    y: word.rect.y,
                    width: w,
                    height: word.rect.height,
                },
                text: ch.to_string(),
            });
        }
    }
    out
}

fn rotate_segment(seg: &mut Segment, quarters: u8, w: f32, h: f32) {
    let (l, r, b, t) = (seg.left, seg.right, seg.bottom, seg.top);
    match quarters {
        1 => {
            seg.left = b;
            seg.right = t;
            seg.bottom = w - r;
            seg.top = w - l;
        }
        2 => {
            seg.left = w - r;
            seg.right = w - l;
            seg.bottom = h - t;
            seg.top = h - b;
        }
        3 => {
            seg.left = h - t;
            seg.right = h - b;
            seg.bottom = l;
            seg.top = r;
        }
        _ => {}
    }
}

fn display_dims(w: f32, h: f32, quarters: u8) -> (f32, f32) {
    if quarters % 2 == 1 { (h, w) } else { (w, h) }
}

/// Recursive XY-cut reading order over strict whitespace channels
/// (projection gaps no segment crosses): peel a small horizontal slice
/// (title/abstract/footer band) when a wide y-gap isolates one, else cut
/// the widest qualifying vertical gutter (column-major), else the
/// widest y-gap; leaves sort top-to-bottom, left-to-right. Any strict
/// cut preserves order, so the result is stable for single-column pages
/// while multi-column bodies come out column-by-column.
fn order_segments(segs: Vec<Segment>, pw: f32, median_h: f32) -> Vec<Segment> {
    if segs.len() <= 1 {
        return segs;
    }
    /// Whitespace gaps in the merged projection of `intervals`.
    fn gaps(mut intervals: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
        intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (l, r) in intervals {
            match merged.last_mut() {
                Some((_, mr)) if l <= *mr => *mr = mr.max(r),
                _ => merged.push((l, r)),
            }
        }
        merged
            .windows(2)
            .filter_map(|w| (w[1].0 > w[0].1).then_some((w[0].1, w[1].0)))
            .collect()
    }
    let total = segs.len();
    fn widest(gs: &[(f32, f32)]) -> Option<&(f32, f32)> {
        gs.iter()
            .max_by(|a, b| (a.1 - a.0).partial_cmp(&(b.1 - b.0)).unwrap())
    }
    // A vertical gutter is a persistent channel, not just a wide gap:
    // wide enough relative to type size AND with segments distributed
    // along both sides (each spanning a good share of the pool's
    // height). Tight textbook gutters can be ~9pt against ~11pt loose
    // glyph heights — an absolute-width threshold alone misses them
    // and the leaf falls back to row-major interleaving — while
    // localized side content (page numbers, captions) fails the
    // coverage rule instead of forming a false column.
    let gutter_ok = |pool: &[Segment], gl: f32, gr: f32| -> bool {
        if gr - gl < (median_h * 0.55).max(4.0) || gl < pw * 0.05 || gr > pw * 0.95 {
            return false;
        }
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for s in pool {
            lo = lo.min(s.bottom);
            hi = hi.max(s.top);
        }
        if hi <= lo {
            return false;
        }
        let total_span = hi - lo;
        let side = |left_side: bool| -> (usize, f32) {
            let (mut n, mut slo, mut shi) = (0usize, f32::MAX, f32::MIN);
            for s in pool {
                if (left_side && s.right <= gl) || (!left_side && s.left >= gr) {
                    n += 1;
                    slo = slo.min(s.bottom);
                    shi = shi.max(s.top);
                }
            }
            (n, if n > 0 { shi - slo } else { 0.0 })
        };
        let min_side = if pool.len() >= 4 { 2 } else { 1 };
        let (ln, ls) = side(true);
        let (rn, rs) = side(false);
        ln >= min_side && rn >= min_side && ls >= total_span * 0.4 && rs >= total_span * 0.4
    };
    let y_gaps = gaps(segs.iter().map(|s| (s.bottom, s.top)).collect());

    // 1. Peel a horizontal slice (title/footer band) at a wide y-gap
    //    when one side holds at most a third of the segments.
    let peel_min = (median_h * 2.2).max(14.0);
    if let Some(&(lo, hi)) = widest(&y_gaps).filter(|&&(lo, hi)| {
        hi - lo >= peel_min && {
            let mid = (lo + hi) / 2.0;
            let above = segs.iter().filter(|s| s.center_y() > mid).count();
            let small = above.min(total - above) as f32 / total as f32;
            small <= 0.34 && above > 0 && above < total
        }
    }) {
        let mid = (lo + hi) / 2.0;
        let (mut above, mut below) = (Vec::new(), Vec::new());
        for s in segs {
            if s.center_y() > mid {
                above.push(s);
            } else {
                below.push(s);
            }
        }
        let mut out = order_segments(above, pw, median_h);
        out.extend(order_segments(below, pw, median_h));
        return out;
    }

    // 1b. Gutter bridged by spanning segments: a full-width title or
    //     abstract sitting closer than a peel-gap above two columns
    //     bridges the gutter in the all-segments x-projection, hiding
    //     the column split (the leaf fallback would then interleave
    //     columns row-by-row). Detect the gutter in the projection of
    //     non-wide segments only, pull out the wide segments that
    //     bridge it, and order the rest band-by-band between them —
    //     recursive calls find the column split inside each band.
    let mut segs = segs;
    {
        let (wide, rest): (Vec<Segment>, Vec<Segment>) = std::mem::take(&mut segs)
            .into_iter()
            .partition(|s| s.right - s.left >= pw * 0.55);
        let gutter = if wide.is_empty() || rest.len() < 2 {
            None
        } else {
            let rest_gaps = gaps(rest.iter().map(|s| (s.left, s.right)).collect());
            widest(&rest_gaps)
                .filter(|&&(gl, gr)| gutter_ok(&rest, gl, gr))
                .copied()
                .filter(|&(gl, gr)| wide.iter().any(|s| s.left < gr && s.right > gl))
        };
        match gutter {
            Some((gl, gr)) => {
                let (mut bridges, others): (Vec<Segment>, Vec<Segment>) =
                    wide.into_iter().partition(|s| s.left < gr && s.right > gl);
                bridges.sort_by(|a, b| b.center_y().partial_cmp(&a.center_y()).unwrap());
                let mut pool: Vec<Segment> = rest;
                pool.extend(others);
                let mut out: Vec<Segment> = Vec::new();
                for bridge in bridges {
                    let cy = bridge.center_y();
                    let (above, remaining): (Vec<Segment>, Vec<Segment>) =
                        pool.into_iter().partition(|s| s.center_y() > cy);
                    pool = remaining;
                    out.extend(order_segments(above, pw, median_h));
                    out.push(bridge);
                }
                out.extend(order_segments(pool, pw, median_h));
                return out;
            }
            None => {
                segs = rest;
                segs.extend(wide);
            }
        }
    }

    // 1c. Centre-crossing bridges (running heads/titles too narrow
    //     for 1b's wide test but spanning the gutter, e.g. a centred
    //     "SECTION 2 · Immunology" header): their intervals merge the
    //     columns in the x-projection so no gutter exists at all.
    //     Remove the few segments crossing the page centre, detect
    //     the gutter in the remainder, and re-insert bridges
    //     band-by-band like 1b. The small-count guard keeps this off
    //     unbalanced layouts whose centre falls inside a column
    //     (many genuine segments cross it there).
    {
        let centre = pw / 2.0;
        let (crossers, rest): (Vec<Segment>, Vec<Segment>) = std::mem::take(&mut segs)
            .into_iter()
            .partition(|s| s.left < centre && s.right > centre);
        let small_crossing =
            !crossers.is_empty() && crossers.len() * 8 <= total.max(8) && rest.len() >= 2;
        let gutter = if small_crossing {
            let rest_gaps = gaps(rest.iter().map(|s| (s.left, s.right)).collect());
            widest(&rest_gaps)
                .filter(|&&(gl, gr)| gutter_ok(&rest, gl, gr))
                .copied()
                .filter(|&(gl, gr)| crossers.iter().any(|s| s.left < gr && s.right > gl))
        } else {
            None
        };
        match gutter {
            Some((gl, gr)) => {
                let (mut bridges, others): (Vec<Segment>, Vec<Segment>) = crossers
                    .into_iter()
                    .partition(|s| s.left < gr && s.right > gl);
                bridges.sort_by(|a, b| b.center_y().partial_cmp(&a.center_y()).unwrap());
                let mut pool: Vec<Segment> = rest;
                pool.extend(others);
                let mut out: Vec<Segment> = Vec::new();
                for bridge in bridges {
                    let cy = bridge.center_y();
                    let (above, remaining): (Vec<Segment>, Vec<Segment>) =
                        pool.into_iter().partition(|s| s.center_y() > cy);
                    pool = remaining;
                    out.extend(order_segments(above, pw, median_h));
                    out.push(bridge);
                }
                out.extend(order_segments(pool, pw, median_h));
                return out;
            }
            None => {
                segs = rest;
                segs.extend(crossers);
            }
        }
    }

    // 2. Vertical gutter: widest x-gap in the central page area with
    //    substantial segments on both sides.
    let x_gaps = gaps(segs.iter().map(|s| (s.left, s.right)).collect());
    if let Some(&(gl, gr)) = widest(&x_gaps).filter(|&&(gl, gr)| gutter_ok(&segs, gl, gr)) {
        let mid = (gl + gr) / 2.0;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for s in segs {
            if s.center_x() < mid {
                left.push(s);
            } else {
                right.push(s);
            }
        }
        let mut out = order_segments(left, pw, median_h);
        out.extend(order_segments(right, pw, median_h));
        return out;
    }

    // 3. Any remaining wide y-gap (spanning subheadings and the like).
    if let Some(&(lo, hi)) =
        widest(&y_gaps).filter(|&&(lo, hi)| hi - lo >= (median_h * 1.6).max(10.0))
    {
        let mid = (lo + hi) / 2.0;
        let above_count = segs.iter().filter(|s| s.center_y() > mid).count();
        if above_count > 0 && above_count < total {
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for s in segs {
                if s.center_y() > mid {
                    above.push(s);
                } else {
                    below.push(s);
                }
            }
            let mut out = order_segments(above, pw, median_h);
            out.extend(order_segments(below, pw, median_h));
            return out;
        }
    }

    // Leaf: top-to-bottom, left-to-right.
    segs.sort_by(|a, b| {
        b.center_y()
            .partial_cmp(&a.center_y())
            .unwrap()
            .then(a.left.partial_cmp(&b.left).unwrap())
    });
    segs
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

fn line_from(
    pw: f32,
    ph: f32,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    text: String,
) -> TextLine {
    TextLine {
        rect: NormalizedRect {
            x: (left / pw).clamp(0.0, 1.0),
            y: ((ph - top) / ph).clamp(0.0, 1.0),
            width: ((right - left) / pw).clamp(0.0, 1.0),
            height: ((top - bottom) / ph).clamp(0.0, 1.0),
        },
        text,
        chars: Vec::new(),
    }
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

    /// Build glyphs for `text` on one row: 6pt advance, 10pt tall.
    fn glyphs(text: &str, top: f32, left: f32) -> Vec<CharBox> {
        text.chars()
            .enumerate()
            .map(|(i, c)| CharBox {
                top,
                bottom: top - 10.0,
                left: left + i as f32 * 6.0,
                right: left + (i as f32 + 1.0) * 6.0,
                tight_left: left + i as f32 * 6.0,
                tight_right: left + (i as f32 + 1.0) * 6.0,
                ch: c,
            })
            .collect()
    }

    fn texts(lines: &[TextLine]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn tightened_x_range_prefers_valid_tight_extent() {
        // Narrower finite tight range wins.
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((12.0, 18.0))),
            (12.0, 18.0)
        );
        // Equal width tight range wins (same extents).
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((10.0, 20.0))),
            (10.0, 20.0)
        );
    }

    #[test]
    fn tightened_x_range_falls_back_to_loose() {
        // Missing, wider-than-loose, degenerate, and non-finite tight
        // ranges all keep the loose extent (spaces often report
        // zero-width tight boxes in PDFium).
        assert_eq!(tightened_x_range(10.0, 20.0, None), (10.0, 20.0));
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((9.0, 21.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((15.0, 15.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((18.0, 12.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((f32::NAN, 18.0))),
            (10.0, 20.0)
        );
        assert_eq!(
            tightened_x_range(10.0, 20.0, Some((12.0, f32::INFINITY))),
            (10.0, 20.0)
        );
    }

    #[test]
    fn layout_chars_concatenate_to_line_text() {
        // Char geometry must stay parallel to line text (selection
        // hit-testing indexes chars directly), incl. synthesized spaces.
        let mut chars = glyphs("HELLO", 700.0, 60.0);
        chars.extend(glyphs("WORLD", 700.0, 60.0 + 6.0 * 6.0));
        let lines = layout_text_lines(chars, 700.0, 800.0);
        assert_eq!(texts(&lines), ["HELLO WORLD"]);
        let joined: String = lines[0].chars.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(joined, "HELLO WORLD");
        assert_eq!(lines[0].chars.len(), 11);
        // Space char spans the word gap.
        let space = &lines[0].chars[5];
        assert_eq!(space.text, " ");
        assert!(space.rect.width > 0.0);
    }

    #[test]
    fn two_columns_read_column_by_column() {
        // Rows interleave the columns (same tops); input order is shuffled
        // like a real content stream. Output must be all of the left
        // column, then all of the right — never merged across the gutter.
        let mut chars = Vec::new();
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["L1", "L2", "L3", "R1", "R2", "R3"]);
    }

    #[test]
    fn narrow_gutter_still_splits_columns() {
        // Tight textbook gutter: the x-projection gap is only 9pt
        // (one right-column segment starts closer than the rest),
        // below the old absolute threshold — ordering must still be
        // column-major, not row-major interleaving.
        let mut chars = Vec::new();
        chars.extend(glyphs("CR", 720.0, 81.0));
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 84.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["L1", "L2", "L3", "CR", "R1", "R2", "R3"]);
    }

    #[test]
    fn header_bridging_gutter_orders_column_major() {
        // A centred running head spans the gutter (and page centre),
        // merging the x-projection into one interval; columns must
        // still come out column-major after the head.
        let head = "RUNNINGHEADXXXXXX"; // 17 chars * 6pt = [10,112]
        let mut chars = glyphs(head, 720.0, 10.0);
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 34.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 10.0));
        }
        let lines = layout_text_lines(chars, 200.0, 792.0);
        assert_eq!(texts(&lines), [head, "L1", "L2", "L3", "R1", "R2", "R3"]);
    }

    #[test]
    fn localized_right_segments_do_not_form_column() {
        // Two short segments at the top-right (running head/page
        // number) must not become a "column" that reorders after
        // the body; coverage along the side is too small.
        let mut chars = Vec::new();
        chars.extend(glyphs("PG", 720.0, 500.0));
        chars.extend(glyphs("RH", 700.0, 480.0));
        for (i, top) in [680.0, 660.0, 640.0, 620.0].iter().enumerate() {
            chars.extend(glyphs(&format!("B{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["PG", "RH", "B1", "B2", "B3", "B4"]);
    }

    #[test]
    fn spanning_title_and_footer_wrap_columns() {
        let mut chars = Vec::new();
        chars.extend(glyphs("FULL WIDTH TITLE", 760.0, 80.0));
        for (i, top) in [700.0, 680.0].iter().enumerate() {
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
        }
        chars.extend(glyphs("PAGE FOOTER", 40.0, 80.0));
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(
            texts(&lines),
            ["FULL WIDTH TITLE", "L1", "L2", "R1", "R2", "PAGE FOOTER"]
        );
    }

    #[test]
    fn close_spanning_title_does_not_interleave_columns() {
        // A full-width title closer than a peel-gap to the columns
        // bridges the gutter in the all-segments x-projection; the
        // split must still be found (in non-wide segments) so columns
        // stay independent instead of interleaving row-by-row.
        let title = "FULL WIDTH TITLE ".repeat(4); // 408pt wide, spans gutter
        let mut chars = glyphs(&title, 722.0, 80.0);
        for (i, top) in [700.0, 680.0, 660.0].iter().enumerate() {
            chars.extend(glyphs(&format!("R{}", i + 1), *top, 320.0));
            chars.extend(glyphs(&format!("L{}", i + 1), *top, 60.0));
        }
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(
            texts(&lines),
            [title.as_str(), "L1", "L2", "L3", "R1", "R2", "R3"]
        );
    }

    #[test]
    fn rotate_segment_quarter_turns() {
        // Crop frame 612x792; a box near the top-left of the unrotated
        // page (left=72, right=200, bottom=700, top=714).
        let base = Segment {
            left: 72.0,
            right: 200.0,
            bottom: 700.0,
            top: 714.0,
            text: String::new(),
            chars: Vec::new(),
        };
        let mut s = Segment { ..base.clone() };
        rotate_segment(&mut s, 1, 612.0, 792.0);
        // 90 CW: left'=bottom=700, right'=top=714, bottom'=612-200=412, top'=612-72=540.
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (700.0, 714.0, 412.0, 540.0)
        );
        assert_eq!(display_dims(612.0, 792.0, 1), (792.0, 612.0));

        let mut s = Segment { ..base.clone() };
        rotate_segment(&mut s, 2, 612.0, 792.0);
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (412.0, 540.0, 78.0, 92.0)
        );

        let mut s = base;
        rotate_segment(&mut s, 3, 612.0, 792.0);
        assert_eq!(
            (s.left, s.right, s.bottom, s.top),
            (78.0, 92.0, 72.0, 200.0)
        );
        assert_eq!(display_dims(612.0, 792.0, 0), (612.0, 792.0));
    }

    #[test]
    fn single_column_lines_stay_intact_and_ordered() {
        // Word gaps without space glyphs get a space inserted, but
        // justified gaps must not split the line.
        let mut chars = glyphs("AA", 700.0, 60.0);
        chars.extend(glyphs("BB", 700.0, 60.0 + 14.0)); // 2pt gap after AA(12 wide)+... left edge 74, AA right 72 → gap 2... widen below
        let lines = layout_text_lines(chars, 612.0, 792.0);
        // Gap 2 <= 2.8 (0.28*10) → no space inserted, single segment.
        assert_eq!(texts(&lines), ["AABB"]);

        let mut chars = glyphs("AA", 700.0, 60.0);
        chars.extend(glyphs("BB", 700.0, 60.0 + 16.0)); // gap 4 → space, no split
        chars.extend(glyphs("CC", 680.0, 60.0));
        let lines = layout_text_lines(chars, 612.0, 792.0);
        assert_eq!(texts(&lines), ["AA BB", "CC"]);
    }
}
