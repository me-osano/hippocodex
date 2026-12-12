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

    #[cfg(feature = "pdfium")]
    fn render_err(context: &str, e: impl std::fmt::Display) -> CoreError {
        CoreError::Parse(format!("{context}: {e}"))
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
            let width = ((rw * scale).round() as i32).max(1);
            let height = ((rh * scale).round() as i32).max(1);
            let rot = match rotation % 4 {
                1 => Some(PdfPageRenderRotation::Degrees90),
                2 => Some(PdfPageRenderRotation::Degrees180),
                3 => Some(PdfPageRenderRotation::Degrees270),
                _ => None,
            };
            let t0 = std::time::Instant::now();
            let bitmap = pdf_page
                .render(width, height, rot)
                .map_err(|e| Self::render_err("render failed", e))?;
            let img = bitmap.as_image();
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
                    width,
                    height,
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
            let pw = pdf_page.width().value.max(1.0);
            let ph = pdf_page.height().value.max(1.0);
            let text = pdf_page
                .text()
                .map_err(|e| Self::render_err("text extraction failed", e))?;
            // (top, bottom, left, right, char) in PDF points, y-up.
            let mut chars: Vec<(f32, f32, f32, f32, char)> = Vec::new();
            for ch in text.chars().iter() {
                let Some(c) = ch.unicode_char() else { continue };
                let Ok(b) = ch.loose_bounds() else { continue };
                chars.push((
                    b.top().value,
                    b.bottom().value,
                    b.left().value,
                    b.right().value,
                    c,
                ));
            }
            chars.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap()
                    .then(a.2.partial_cmp(&b.2).unwrap())
            });
            let mut lines: Vec<TextLine> = Vec::new();
            let mut cur: Option<(f32, f32, f32, f32, String)> = None; // top,bottom,left,right,text
            for (top, bottom, left, right, c) in chars {
                let same_line = match &cur {
                    Some((lt, lb, _, _, _)) => top > *lb && bottom < *lt,
                    None => false,
                };
                if same_line {
                    let cur = cur.as_mut().unwrap();
                    let gap = left - cur.3;
                    let height = (cur.0 - cur.1).max(1.0);
                    if gap > height * 0.3 && !cur.4.ends_with(' ') && c != ' ' {
                        cur.4.push(' ');
                    }
                    cur.4.push(c);
                    cur.0 = cur.0.max(top);
                    cur.1 = cur.1.min(bottom);
                    cur.2 = cur.2.min(left);
                    cur.3 = cur.3.max(right);
                } else {
                    if let Some((t, b, l, r, txt)) = cur.take() {
                        lines.push(line_from(pw, ph, t, b, l, r, txt));
                    }
                    cur = Some((top, bottom, left, right, c.to_string()));
                }
            }
            if let Some((t, b, l, r, txt)) = cur.take() {
                lines.push(line_from(pw, ph, t, b, l, r, txt));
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
            let path = self
                .path
                .clone()
                .ok_or(CoreError::NotFound("no document open".into()))?;
            // Load lopdf once and cache it on the engine; extraction from
            // the cached parse is per-page cheap. Encrypted/unparseable
            // documents fall back to PDFium's own text layer.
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
            if let Some(text) = lopdf_text {
                return Ok(text);
            }
            let lines = self.page_text_lines(page)?;
            return Ok(lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" "));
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

#[cfg(feature = "pdfium")]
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
}
