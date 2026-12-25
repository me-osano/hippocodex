//! Engine selection: PDFium by default, Hayro when
//! `HIPPO_PDF_ENGINE=hayro` (requires the `hayro` feature), with
//! automatic fallback to PDFium for documents containing AcroForm
//! widgets without appearance streams (Hayro draws `/AP` only; see
//! `docs/research/HAYRO-SPIKE.md`).
//!
//! `AnyEngine` is the concrete type the desktop worker owns. It keeps
//! the same single-document, serialized-access discipline as
//! [`super::PdfEngine`]: `Send`, accessed behind a mutex/worker.

#[cfg(feature = "hayro")]
use super::HayroEngine;
use super::{PdfEngine, TileRect};
use hippo_core::*;
use std::path::{Path, PathBuf};

// One engine is owned for the app's lifetime; variant size is irrelevant.
#[allow(clippy::large_enum_variant)]
enum EngineInner {
    Pdfium(PdfEngine),
    #[cfg(feature = "hayro")]
    Hayro(HayroEngine),
}

/// Whether the environment asks for Hayro (`HIPPO_PDF_ENGINE=hayro`).
/// False when the `hayro` feature is not compiled in.
pub fn hayro_preferred() -> bool {
    #[cfg(feature = "hayro")]
    {
        std::env::var("HIPPO_PDF_ENGINE").is_ok_and(|v| v == "hayro")
    }
    #[cfg(not(feature = "hayro"))]
    {
        false
    }
}

/// Name of the engine `open()` will pick *before* per-document hybrid
/// routing (`"hayro"` only when preferred and compiled in).
pub fn selected_engine_name() -> &'static str {
    if hayro_preferred() { "hayro" } else { "pdfium" }
}

pub struct AnyEngine {
    inner: EngineInner,
    lib_path: Option<PathBuf>,
    #[cfg_attr(not(feature = "hayro"), allow(dead_code))]
    prefer_hayro: bool,
    #[cfg(feature = "ocr")]
    tessdata_dir: Option<PathBuf>,
}

impl Default for AnyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AnyEngine {
    /// PDFium engine (stub reporting `EngineUnavailable` when the
    /// `pdfium` feature is off, exactly like [`PdfEngine::new`]).
    pub fn new() -> Self {
        Self {
            inner: EngineInner::Pdfium(PdfEngine::new()),
            lib_path: None,
            prefer_hayro: false,
            #[cfg(feature = "ocr")]
            tessdata_dir: None,
        }
    }

    /// PDFium engine bound to an explicit libpdfium path.
    pub fn pdfium_with_library(lib: PathBuf) -> Self {
        Self {
            inner: EngineInner::Pdfium(PdfEngine::new().with_library(lib.clone())),
            lib_path: Some(lib),
            prefer_hayro: false,
            #[cfg(feature = "ocr")]
            tessdata_dir: None,
        }
    }

    /// Engine chosen by `HIPPO_PDF_ENGINE` (`hayro` when set and the
    /// feature is compiled in, else PDFium), with the libpdfium path
    /// applied to the PDFium variant / fallback.
    pub fn from_env(lib_path: Option<PathBuf>) -> Self {
        Self::with_preference(hayro_preferred(), lib_path)
    }

    fn with_preference(prefer_hayro: bool, lib_path: Option<PathBuf>) -> Self {
        #[cfg(feature = "hayro")]
        if prefer_hayro {
            return Self {
                inner: EngineInner::Hayro(HayroEngine::new()),
                lib_path,
                prefer_hayro: true,
                #[cfg(feature = "ocr")]
                tessdata_dir: None,
            };
        }
        let _ = prefer_hayro;
        let mut engine = PdfEngine::new();
        if let Some(lib) = &lib_path {
            engine = engine.with_library(lib.clone());
        }
        Self {
            inner: EngineInner::Pdfium(engine),
            lib_path,
            prefer_hayro: false,
            #[cfg(feature = "ocr")]
            tessdata_dir: None,
        }
    }

    /// Point the PDFium variant at a specific libpdfium (call before
    /// `open`, mirroring `PdfEngine::with_library` usage).
    pub fn with_library(mut self, lib: PathBuf) -> Self {
        self.lib_path = Some(lib.clone());
        match &mut self.inner {
            EngineInner::Pdfium(p) => {
                *p = PdfEngine::new().with_library(lib);
            }
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(_) => {}
        }
        self
    }

    /// Point OCR at a tessdata directory (PDFium variant; Hayro OCR
    /// routing is a later phase — see module docs).
    #[cfg_attr(not(feature = "ocr"), allow(unused_mut))]
    pub fn with_tessdata(mut self, dir: PathBuf) -> Self {
        #[cfg(feature = "ocr")]
        {
            self.tessdata_dir = Some(dir.clone());
            if let EngineInner::Pdfium(p) = &mut self.inner {
                let taken = std::mem::replace(p, PdfEngine::new());
                *p = taken.with_tessdata(dir);
            }
        }
        #[cfg(not(feature = "ocr"))]
        {
            let _ = dir;
        }
        self
    }

    /// Currently active backend (`"pdfium"` or `"hayro"`), after any
    /// hybrid routing performed by the last `open`.
    pub fn active_engine(&self) -> &'static str {
        match &self.inner {
            EngineInner::Pdfium(_) => "pdfium",
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(_) => "hayro",
        }
    }

    /// Render one tile (see `PdfEngine::render_tile_rgb` for the
    /// coordinate contract; Hayro serves tiles from its bucket cache).
    pub fn render_tile_rgb(
        &self,
        page: PageIndex,
        rect: TileRect,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.render_tile_rgb(page, rect, scale, rotation),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.render_tile_rgb(page, rect, scale, rotation),
        }
    }

    pub fn page_was_ocrd(&self, page: PageIndex) -> bool {
        match &self.inner {
            EngineInner::Pdfium(e) => e.page_was_ocrd(page),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(_) => false,
        }
    }

    #[cfg(all(feature = "ocr", feature = "pdfium"))]
    pub fn cached_ocr_lines(&self, page: PageIndex) -> Option<Vec<OcrLine>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.cached_ocr_lines(page),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(_) => None,
        }
    }

    #[cfg(all(feature = "ocr", feature = "pdfium"))]
    pub fn set_ocr_language(&self, language: &str) {
        if let EngineInner::Pdfium(e) = &self.inner {
            e.set_ocr_language(language);
        }
    }

    #[cfg(feature = "ocr")]
    pub fn recognize_raster(
        &self,
        width: u32,
        height: u32,
        rgb: &[u8],
    ) -> CoreResult<Vec<OcrLine>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.recognize_raster(width, height, rgb),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(_) => Err(CoreError::EngineUnavailable(
                "OCR raster recognition requires the PDFium engine".into(),
            )),
        }
    }
}

impl DocumentRenderer for AnyEngine {
    fn open(&mut self, path: &Path, password: Option<&str>) -> CoreResult<DocumentInfo> {
        #[cfg(feature = "hayro")]
        if self.prefer_hayro {
            // A previous hybrid-routed document may have left a PDFium
            // inner installed (open without an intervening close).
            if matches!(self.inner, EngineInner::Pdfium(_)) {
                if let EngineInner::Pdfium(e) = &mut self.inner {
                    e.close();
                }
                self.inner = EngineInner::Hayro(HayroEngine::new());
            }
            let EngineInner::Hayro(hayro) = &mut self.inner else {
                return Err(CoreError::EngineUnavailable("hayro variant missing".into()));
            };
            let info = hayro.open(path, password)?;
            // Hybrid routing: pages with appearance-less form widgets
            // render filled values only under PDFium. Fall back to the
            // Hayro result if PDFium cannot open (e.g. lib missing) —
            // a readable document without form values beats no document.
            #[cfg(feature = "pdfium")]
            if !hayro.pages_with_bare_widgets().is_empty() {
                let mut engine = PdfEngine::new();
                if let Some(lib) = &self.lib_path {
                    engine = engine.with_library(lib.clone());
                }
                #[cfg(feature = "ocr")]
                if let Some(dir) = &self.tessdata_dir {
                    engine = engine.with_tessdata(dir.clone());
                }
                match engine.open(path, password) {
                    Ok(info) => {
                        eprintln!(
                            "[engine] hayro->pdfium hybrid routing for {} (bare form widgets)",
                            path.display()
                        );
                        self.inner = EngineInner::Pdfium(engine);
                        return Ok(info);
                    }
                    Err(e) => {
                        eprintln!(
                            "[engine] hybrid PDFium fallback failed for {} ({e}); keeping Hayro",
                            path.display()
                        );
                    }
                }
            }
            return Ok(info);
        }
        match &mut self.inner {
            EngineInner::Pdfium(e) => e.open(path, password),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.open(path, password),
        }
    }

    fn close(&mut self) {
        match &mut self.inner {
            EngineInner::Pdfium(e) => e.close(),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.close(),
        }
        // Rebuild a PDFium-typed inner on close when Hayro was routed so
        // the next open() preference logic starts from a clean variant?
        // No: keep the variant; open() preference only applies to a
        // fresh engine. Swap back to the preferred backend on close.
        #[cfg(feature = "hayro")]
        if self.prefer_hayro
            && let EngineInner::Pdfium(_) = &self.inner
        {
            self.inner = EngineInner::Hayro(HayroEngine::new());
        }
    }

    fn is_open(&self) -> bool {
        match &self.inner {
            EngineInner::Pdfium(e) => e.is_open(),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.is_open(),
        }
    }

    fn info(&self) -> CoreResult<DocumentInfo> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.info(),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.info(),
        }
    }

    fn render_page_png(&self, page: PageIndex, scale: f32, rotation: u8) -> CoreResult<Vec<u8>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.render_page_png(page, scale, rotation),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.render_page_png(page, scale, rotation),
        }
    }

    fn render_page_rgb(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.render_page_rgb(page, scale, rotation),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.render_page_rgb(page, scale, rotation),
        }
    }

    fn outline(&self) -> CoreResult<Vec<OutlineItem>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.outline(),
            #[cfg(feature = "hayro")]
            // Hayro outline via lopdf is Phase 2 work; empty for now.
            EngineInner::Hayro(e) => e.outline(),
        }
    }

    fn page_text(&self, page: PageIndex) -> CoreResult<String> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.page_text(page),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.page_text(page),
        }
    }

    fn page_text_lines(&self, page: PageIndex) -> CoreResult<Vec<TextLine>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.page_text_lines(page),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.page_text_lines(page),
        }
    }

    fn embedded_annotations(&self) -> CoreResult<Vec<EmbeddedAnnotation>> {
        match &self.inner {
            EngineInner::Pdfium(e) => e.embedded_annotations(),
            #[cfg(feature = "hayro")]
            EngineInner::Hayro(e) => e.embedded_annotations(),
        }
    }
}

#[cfg(all(test, feature = "pdfium", feature = "hayro"))]
mod tests {
    use super::*;
    use hippo_core::DocumentRenderer;
    use std::io::Write;

    fn lib_path() -> Option<PathBuf> {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let lib = std::env::var_os("PDFIUM_LIB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../third_party/pdfium/libpdfium.so"));
        lib.exists().then_some(lib)
    }

    fn write_minimal(dir: &Path) -> PathBuf {
        let stream = "BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = "%PDF-1.4\n".to_string();
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{obj}\nendobj\n", i + 1));
        }
        let xref = out.len();
        out.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for off in &offsets {
            out.push_str(&format!("{off:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        let path = dir.join("minimal.pdf");
        std::fs::File::create(&path)
            .unwrap()
            .write_all(out.as_bytes())
            .unwrap();
        path
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hippo-any-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hayro_preference_opens_and_renders() {
        let dir = test_dir("pref");
        let path = write_minimal(&dir);
        let mut engine = AnyEngine::with_preference(true, None);
        assert_eq!(engine.active_engine(), "hayro");
        let info = engine.open(&path, None).expect("open");
        assert_eq!(info.page_count, 1);
        let text = engine.page_text(0).expect("text");
        assert!(text.contains("Hello"), "{text}");
        engine.close();
        // close() restores the preferred (Hayro) backend
        assert_eq!(engine.active_engine(), "hayro");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bare_widget_document_routes_to_pdfium() {
        let Some(lib) = lib_path() else { return };
        let dir = test_dir("hybrid");
        // Bare-widget form fixture (same construction as hayro_engine tests).
        use lopdf::{Dictionary, Document, Object};
        let mut doc = Document::new();
        let catalog_id = doc.new_object_id();
        let pages_id = doc.new_object_id();
        let page_id = doc.new_object_id();
        let content_id = doc.new_object_id();
        let widget_id = doc.new_object_id();
        let name = |s: &str| Object::Name(s.as_bytes().to_vec());
        let mut catalog = Dictionary::new();
        catalog.set("Type", name("Catalog"));
        catalog.set("Pages", Object::Reference(pages_id));
        doc.set_object(catalog_id, Object::Dictionary(catalog));
        let mut pages = Dictionary::new();
        pages.set("Type", name("Pages"));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        doc.set_object(pages_id, Object::Dictionary(pages));
        let mut page = Dictionary::new();
        page.set("Type", name("Page"));
        page.set("Parent", Object::Reference(pages_id));
        page.set(
            "MediaBox",
            Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
        );
        page.set("Contents", Object::Reference(content_id));
        page.set("Annots", Object::Array(vec![Object::Reference(widget_id)]));
        doc.set_object(page_id, Object::Dictionary(page));
        let stream = "BT /F1 12 Tf 100 700 Td (Form) Tj ET";
        doc.set_object(
            content_id,
            Object::Stream(lopdf::Stream::new(
                Dictionary::new(),
                stream.as_bytes().to_vec(),
            )),
        );
        let mut widget = Dictionary::new();
        widget.set("Type", name("Annot"));
        widget.set("Subtype", name("Widget"));
        widget.set("FT", name("Tx"));
        widget.set("T", Object::string_literal("full_name"));
        widget.set("V", Object::string_literal("Ada Lovelace"));
        widget.set(
            "Rect",
            Object::Array(vec![100.into(), 600.into(), 300.into(), 630.into()]),
        );
        doc.set_object(widget_id, Object::Dictionary(widget));
        doc.trailer.set("Root", Object::Reference(catalog_id));
        let path = dir.join("form-no-ap.pdf");
        let mut f = std::fs::File::create(&path).unwrap();
        doc.save_to(&mut f).unwrap();
        drop(f);

        let mut engine = AnyEngine::with_preference(true, Some(lib));
        assert_eq!(engine.active_engine(), "hayro");
        engine.open(&path, None).expect("open form");
        assert_eq!(
            engine.active_engine(),
            "pdfium",
            "bare widgets must route to PDFium"
        );
        engine.close();
        assert_eq!(
            engine.active_engine(),
            "hayro",
            "close restores preferred backend"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
