//! Hayro engine (Phase 0 spike, behind the `hayro` feature): pure-Rust
//! rendering + glyph geometry extraction as a second implementation of
//! [`DocumentRenderer`], alongside the PDFium-backed [`super::PdfEngine`].
//!
//! Scope of the spike (see `docs/research/HAYRO-SPIKE.md`):
//! - full-page renders (PNG/RGB) and user rotation via pixmap rotation;
//! - text lines via a custom `hayro_interpret::Device` feeding the same
//!   `layout` reconstruction the PDFium path uses;
//! - metadata/encryption detection via the already-cached lopdf parse;
//! - outline/embedded-annotations keep the trait defaults (empty) —
//!   lopdf-based implementations are Phase 3 of the migration plan;
//! - tiled rendering is *not* implemented here; the spike example
//!   measures full-render+crop as the candidate strategy.
//!
//! Passwords: Hayro 0.10 decrypts the standard security handler
//! (`Pdf::new_with_password`), including AES-256 and empty-user-password
//! (owner-protected) files. A missing/wrong password surfaces as
//! [`CoreError::PasswordProtected`] when lopdf agrees the file is
//! encrypted.

use super::layout::{
    CharBox, display_dims, layout_segments, rotate_charbox, rotate_segment, segment_to_line,
    tightened_x_range,
};
use hayro::RenderCache;
use hayro::hayro_interpret::font::{FallbackFontQuery, FontData, FontQuery, Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::CidFamily;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, FontResolverFn, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, RectExt, RenderContent, SoftMask,
    TransformExt,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Rotation;
use hayro::kurbo::{Point, Shape};
use hippo_core::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Font directories searched for system-font substitution (non-embedded
/// fonts). `HIPPO_FONT_DIRS` (OS path-list) overrides for tests/custom
/// installs; `/system/fonts` covers Android (Phase 10).
fn system_font_dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("HIPPO_FONT_DIRS") {
        let dirs: Vec<PathBuf> = std::env::split_paths(&v).collect();
        if !dirs.is_empty() {
            return dirs;
        }
    }
    let mut dirs = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        PathBuf::from("/system/fonts"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(&home).join(".fonts"));
        dirs.push(PathBuf::from(&home).join(".local/share/fonts"));
    }
    dirs
}

fn collect_font_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        if depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, depth - 1, out);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("ttf")
                    || e.eq_ignore_ascii_case("otf")
                    || e.eq_ignore_ascii_case("ttc")
            }) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(d, 3, &mut out);
    }
    out
}

/// Pick a system font file for a fallback query: exact PostScript-name
/// match wins, then script/collection keywords (crucially CJK families,
/// which Hayro's embedded standard fonts cannot cover), then
/// weight/style keywords. Pure function over `dirs` for testability.
fn pick_system_font(dirs: &[PathBuf], q: &FallbackFontQuery) -> Option<PathBuf> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let want_ps = q.post_script_name.as_deref().map(norm);
    let want_name = q.font_name.as_deref().map(norm);
    let script_words: &[&str] = match q.character_collection.as_ref().map(|c| &c.family) {
        Some(CidFamily::AdobeJapan1) => &["jp", "japan", "japanese", "jis"],
        Some(CidFamily::AdobeGB1) => &["sc", "gb", "simplified", "chinese", "song", "hei"],
        Some(CidFamily::AdobeCNS1) => &["tc", "traditional", "big5", "chinese"],
        Some(CidFamily::AdobeKorea1) => &["kr", "korea", "korean", "ks"],
        Some(CidFamily::AdobeIdentity) | Some(CidFamily::Custom { .. }) => {
            &["cjk", "sc", "tc", "jp", "kr", "han"]
        }
        None => &[],
    };
    let is_cid = q.character_collection.is_some();
    let mut best: Option<(i32, PathBuf)> = None;
    for path in collect_font_files(dirs) {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut score = 0i32;
        let mut signal = false;
        if let Some(ps) = &want_ps
            && !ps.is_empty()
            && stem.contains(ps)
        {
            score += 100;
            signal = true;
        }
        if let Some(nm) = &want_name
            && !nm.is_empty()
            && stem.contains(nm)
        {
            score += 80;
            signal = true;
        }
        for w in script_words {
            if stem.contains(w) {
                score += 50;
                signal = true;
                break;
            }
        }
        if is_cid && (stem.contains("cjk") || stem.contains("han")) {
            score += 10;
        }
        let file_bold = stem.contains("bold") || stem.contains("black") || stem.contains("heavy");
        if q.is_bold || q.font_weight >= 600 {
            if file_bold {
                score += 15;
            }
        } else if file_bold {
            score -= 5;
        }
        let file_italic = stem.contains("italic") || stem.contains("oblique");
        if q.is_italic == file_italic {
            score += 2;
        }
        // Without any positive signal a random Latin font is no better
        // than Hayro's embedded standard font; require script/name hit
        // for CID queries, any hit otherwise.
        let threshold = if is_cid { 50 } else { 1 };
        if signal && score >= threshold && best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, path));
        }
    }
    best.map(|(_, p)| p)
}

fn load_font_cached(path: &Path) -> Option<FontData> {
    use std::sync::Mutex;
    static CACHE: std::sync::OnceLock<Mutex<std::collections::HashMap<PathBuf, FontData>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(data) = map.get(path)
    {
        return Some(data.clone());
    }
    let bytes = std::fs::read(path).ok()?;
    let data: FontData = Arc::new(bytes);
    if let Ok(mut map) = cache.lock() {
        map.insert(path.to_path_buf(), data.clone());
    }
    Some(data)
}

/// Resolver: embedded standard fonts first for `Standard` queries;
/// system fonts for `Fallback` queries when a script/name match exists
/// (CJK!), otherwise Hayro's metric-compatible standard-font pick.
fn hayro_font_resolver() -> FontResolverFn {
    Arc::new(|query: &FontQuery| match query {
        FontQuery::Standard(s) => Some(s.get_font_data()),
        FontQuery::Fallback(f) => {
            let dirs = system_font_dirs();
            pick_system_font(&dirs, f)
                .and_then(|p| load_font_cached(&p).map(|d| (d, 0)))
                .or_else(|| Some(f.pick_standard_font().get_font_data()))
        }
    })
}

fn hayro_interpreter_settings() -> InterpreterSettings {
    InterpreterSettings {
        font_resolver: hayro_font_resolver(),
        ..Default::default()
    }
}

/// Byte budget for the tile bucket cache (full-page RGB at one zoom
/// bucket; see `render_tile_rgb`).
const TILE_CACHE_BUDGET_BYTES: usize = 96 * 1024 * 1024;

struct TileCacheEntry {
    key: (u32, u32, u32, u8), // page, target_w, target_h, rotation
    w: u32,
    h: u32,
    rgb: Arc<Vec<u8>>,
}

pub struct HayroEngine {
    path: Option<PathBuf>,
    pdf: Option<Pdf>,
    tile_cache: std::sync::Mutex<Vec<TileCacheEntry>>,
}

impl Default for HayroEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl HayroEngine {
    pub fn new() -> Self {
        Self {
            path: None,
            pdf: None,
            tile_cache: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn page(&self, page: PageIndex) -> CoreResult<&hayro::hayro_syntax::page::Page<'_>> {
        let pdf = self
            .pdf
            .as_ref()
            .ok_or_else(|| CoreError::NotFound("no document open".into()))?;
        pdf.pages()
            .get(page as usize)
            .ok_or(CoreError::InvalidPage(page))
    }

    /// Encryption check via lopdf (mirrors `PdfEngine::is_encrypted`).
    fn lopdf_is_encrypted(path: &Path) -> bool {
        lopdf::Document::load(path)
            .map(|d| d.is_encrypted())
            .unwrap_or(false)
    }

    /// Title/author via lopdf trailer /Info (spike scope: lopdf stays the
    /// metadata source under either rendering engine).
    fn lopdf_metadata(path: &Path) -> (Option<String>, Option<String>) {
        fn info_string(
            doc: &lopdf::Document,
            dict: &lopdf::Dictionary,
            key: &[u8],
        ) -> Option<String> {
            let obj = dict.get(key).ok()?;
            let resolved = match obj {
                lopdf::Object::Reference(id) => doc.get_object(*id).ok()?,
                other => other,
            };
            let lopdf::Object::String(bytes, _) = resolved else {
                return None;
            };
            if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
                let u16s: Vec<u16> = bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                let s = String::from_utf16_lossy(&u16s).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            } else {
                let s = String::from_utf8_lossy(bytes).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            }
        }
        let Ok(doc) = lopdf::Document::load(path) else {
            return (None, None);
        };
        let Some(dict) = doc
            .trailer
            .get(b"Info")
            .ok()
            .and_then(|o| o.as_reference().ok())
            .and_then(|id| doc.get_object(id).ok())
            .and_then(|o| o.as_dict().ok())
        else {
            return (None, None);
        };
        (
            info_string(&doc, dict, b"Title"),
            info_string(&doc, dict, b"Author"),
        )
    }

    /// Render one page to an RGB image: Hayro pixmap (premultiplied RGBA)
    /// composited over white, then user rotation applied to the raster.
    fn render_rgb_image(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<image::RgbImage> {
        let pdf_page = self.page(page)?;
        let (rw, rh) = pdf_page.render_dimensions();
        let swap = rotation % 2 == 1;
        let (cw, ch) = if swap { (rh, rw) } else { (rw, rh) };
        let scale = crate::capped_render_scale(cw, ch, scale);
        // Hayro truncates (dims * scale) to u16; derive scales from the
        // rounded target dims (same rounding as PdfEngine) + 0.5px bias
        // so the pixmap lands exactly on the rounded size.
        let target_w = ((cw * scale).round() as i32).max(1);
        let target_h = ((ch * scale).round() as i32).max(1);
        let x_scale = (target_w as f32 + 0.5) / cw.max(1.0);
        let y_scale = (target_h as f32 + 0.5) / ch.max(1.0);
        let cache = RenderCache::new();
        let pixmap = hayro::render(
            pdf_page,
            &cache,
            &hayro_interpreter_settings(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings {
                x_scale,
                y_scale,
                ..Default::default()
            },
        );
        // vello_cpu pixmaps are premultiplied RGBA8; composite over white
        // paper: out = premul + (255 - a), clamped.
        let raw = pixmap.data_as_u8_slice();
        let mut rgb = Vec::with_capacity(raw.len() / 4 * 3);
        for px in raw.as_chunks::<4>().0 {
            let a = px[3] as u32;
            if a == 255 {
                rgb.extend_from_slice(&px[..3]);
            } else if a == 0 {
                rgb.extend_from_slice(&[255, 255, 255]);
            } else {
                let inv = 255 - a;
                rgb.push((px[0] as u32 + inv).min(255) as u8);
                rgb.push((px[1] as u32 + inv).min(255) as u8);
                rgb.push((px[2] as u32 + inv).min(255) as u8);
            }
        }
        let img =
            image::RgbImage::from_raw(u32::from(pixmap.width()), u32::from(pixmap.height()), rgb)
                .ok_or_else(|| CoreError::Parse("hayro pixmap size mismatch".into()))?;
        Ok(match rotation % 4 {
            1 => image::imageops::rotate90(&img),
            2 => image::imageops::rotate180(&img),
            3 => image::imageops::rotate270(&img),
            _ => img,
        })
    }

    /// Render one tile as raw RGB8, Hayro-style: render the full page at
    /// the (capped) tile scale once per zoom bucket, cache the raster,
    /// and crop. Tiles are therefore byte-exact crops of
    /// `render_page_rgb` at the same effective scale once the effective
    /// (capped) scale is accounted for. Effective scale is exposed via
    /// the returned dims: at over-cap zooms the tile comes back smaller
    /// than `rect * scale` (same cap as full-page renders).
    pub fn render_tile_rgb(
        &self,
        page: PageIndex,
        rect: super::TileRect,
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
        let pdf_page = self.page(page)?;
        let (rw, rh) = pdf_page.render_dimensions();
        let user_q = rotation % 4;
        let (wf, hf) = if user_q % 2 == 1 { (rh, rw) } else { (rw, rh) };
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
        let tw_req = ((x1 - x0) * scale).round() as i32;
        let th_req = ((y1 - y0) * scale).round() as i32;
        if tw_req < 1
            || th_req < 1
            || tw_req as f32 > crate::scheduling::MAX_RENDER_DIM
            || th_req as f32 > crate::scheduling::MAX_RENDER_DIM
            || tw_req as f64 * th_req as f64 > crate::scheduling::MAX_RENDER_PIXELS
        {
            return Err(CoreError::Parse(format!(
                "tile size {tw_req}x{th_req}px exceeds render budget"
            )));
        }
        // Effective (capped) scale -> bucket key + crop geometry.
        let eff_scale_capped = crate::capped_render_scale(wf, hf, scale);
        let target_w = ((wf * eff_scale_capped).round() as u32).max(1);
        let target_h = ((hf * eff_scale_capped).round() as u32).max(1);
        let key = (page, target_w, target_h, user_q);
        let (full_w, full_h, full_rgb) = {
            let hit = self.tile_cache.lock().ok().and_then(|cache| {
                cache
                    .iter()
                    .find(|e| e.key == key)
                    .map(|e| (e.w, e.h, e.rgb.clone()))
            });
            match hit {
                Some(v) => v,
                None => {
                    let img = self.render_rgb_image(page, scale, rotation)?;
                    let (w, h) = (img.width(), img.height());
                    let rgb = Arc::new(img.into_raw());
                    if let Ok(mut cache) = self.tile_cache.lock() {
                        cache.push(TileCacheEntry {
                            key,
                            w,
                            h,
                            rgb: rgb.clone(),
                        });
                        let mut total: usize = cache.iter().map(|e| e.rgb.len()).sum();
                        while cache.len() > 1 && total > TILE_CACHE_BUDGET_BYTES {
                            let evicted = cache.remove(0);
                            total -= evicted.rgb.len();
                        }
                    }
                    (w, h, rgb)
                }
            }
        };
        let eff = full_w as f32 / wf.max(1.0);
        let cx0 = ((x0 * eff).round() as i32).clamp(0, full_w as i32) as u32;
        let cy0 = ((y0 * eff).round() as i32).clamp(0, full_h as i32) as u32;
        let cw_px = (((x1 - x0) * eff).round() as u32).max(1).min(full_w - cx0);
        let ch_px = (((y1 - y0) * eff).round() as u32).max(1).min(full_h - cy0);
        let row_stride = full_w as usize * 3;
        let mut out = Vec::with_capacity((cw_px * ch_px * 3) as usize);
        for row in 0..ch_px as usize {
            let start = (cy0 as usize + row) * row_stride + cx0 as usize * 3;
            out.extend_from_slice(&full_rgb[start..start + cw_px as usize * 3]);
        }
        Ok((cw_px, ch_px, out))
    }

    /// Pages containing AcroForm widget annotations WITHOUT an `/AP`
    /// appearance stream. Hayro draws `/AP` only, so filled values on
    /// these pages would be invisible — routing signal for the hybrid
    /// PDFium fallback (Phase 1 decision, see HAYRO-SPIKE.md).
    pub fn pages_with_bare_widgets(&self) -> Vec<PageIndex> {
        let Some(path) = &self.path else {
            return Vec::new();
        };
        Self::bare_widget_pages(path)
    }

    fn bare_widget_pages(path: &Path) -> Vec<PageIndex> {
        let Ok(doc) = lopdf::Document::load(path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (page_no, page_id) in doc.get_pages() {
            let Ok(page_dict) = doc.get_object(page_id).and_then(|o| o.as_dict()) else {
                continue;
            };
            let annots_obj = match page_dict.get(b"Annots") {
                Ok(lopdf::Object::Array(a)) => Some(a.clone()),
                Ok(lopdf::Object::Reference(r)) => doc
                    .get_object(*r)
                    .ok()
                    .and_then(|o| o.as_array().ok())
                    .cloned(),
                _ => None,
            };
            let Some(annots) = annots_obj else { continue };
            for annot in &annots {
                let dict = match annot {
                    lopdf::Object::Reference(r) => {
                        doc.get_object(*r).ok().and_then(|o| o.as_dict().ok())
                    }
                    lopdf::Object::Dictionary(d) => Some(d),
                    _ => None,
                };
                let Some(dict) = dict else { continue };
                let is_widget = dict
                    .get(b"Subtype")
                    .ok()
                    .and_then(|o| o.as_name().ok())
                    .is_some_and(|n| n == b"Widget");
                if is_widget && !dict.has(b"AP") {
                    out.push(page_no - 1);
                    break;
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Glyph-level text geometry for one page, in unrotated user space
    /// (MediaBox origin, y up) — the same space PDFium's `loose_bounds`
    /// uses, so `layout` reconstruction applies unchanged.
    fn glyph_chars(&self, page: PageIndex) -> CoreResult<Vec<CharBox>> {
        let pdf_page = self.page(page)?;
        let crop = pdf_page.intersected_crop_box().to_kurbo();
        let cache = InterpreterCache::new();
        let settings = InterpreterSettings {
            render_content: RenderContent::PAGE,
            ..hayro_interpreter_settings()
        };
        let mut ctx = Context::new(
            pdf_page.initial_transform(false).to_kurbo(),
            crop,
            &cache,
            pdf_page.xref(),
            settings,
        );
        let mut device = TextDevice { chars: Vec::new() };
        hayro::hayro_interpret::interpret_page(pdf_page, &mut ctx, &mut device);
        Ok(device.chars)
    }
}

impl DocumentRenderer for HayroEngine {
    fn open(&mut self, path: &Path, password: Option<&str>) -> CoreResult<DocumentInfo> {
        self.close();
        let bytes = std::fs::read(path).map_err(|e| CoreError::Io(e.to_string()))?;
        let pdf = Pdf::new_with_password(Arc::new(bytes), password.unwrap_or("")).map_err(|e| {
            use hayro::hayro_syntax::LoadPdfError;
            match e {
                LoadPdfError::Decryption(_) if Self::lopdf_is_encrypted(path) => {
                    CoreError::PasswordProtected
                }
                other => CoreError::Parse(format!("failed to open {}: {other}", path.display())),
            }
        })?;
        self.pdf = Some(pdf);
        self.path = Some(path.to_path_buf());
        self.info()
    }

    fn close(&mut self) {
        self.path = None;
        self.pdf = None;
        if let Ok(mut cache) = self.tile_cache.lock() {
            cache.clear();
        }
    }

    fn is_open(&self) -> bool {
        self.pdf.is_some()
    }

    fn info(&self) -> CoreResult<DocumentInfo> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| CoreError::NotFound("no document open".into()))?;
        let pdf = self
            .pdf
            .as_ref()
            .ok_or_else(|| CoreError::NotFound("no document open".into()))?;
        let page_sizes = pdf
            .pages()
            .iter()
            .map(|p| {
                let (w, h) = p.render_dimensions();
                PageSize {
                    width: w,
                    height: h,
                }
            })
            .collect::<Vec<_>>();
        let (title, author) = Self::lopdf_metadata(&path);
        Ok(DocumentInfo {
            id: path.to_string_lossy().into_owned(),
            title,
            author,
            page_count: page_sizes.len() as u32,
            page_sizes,
            needs_password: Self::lopdf_is_encrypted(&path),
            source_path: Some(path),
            kind: DocumentKind::Pdf,
        })
    }

    fn render_page_rgb(
        &self,
        page: PageIndex,
        scale: f32,
        rotation: u8,
    ) -> CoreResult<(u32, u32, Vec<u8>)> {
        let img = self.render_rgb_image(page, scale, rotation)?;
        let (w, h) = (img.width(), img.height());
        Ok((w, h, img.into_raw()))
    }

    fn render_page_png(&self, page: PageIndex, scale: f32, rotation: u8) -> CoreResult<Vec<u8>> {
        let img = self.render_rgb_image(page, scale, rotation)?;
        let mut png = Vec::new();
        {
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            let cursor = std::io::Cursor::new(&mut png);
            let encoder =
                PngEncoder::new_with_quality(cursor, CompressionType::Fast, FilterType::Sub);
            image::DynamicImage::ImageRgb8(img)
                .write_with_encoder(encoder)
                .map_err(|e| CoreError::Parse(format!("png encode: {e}")))?;
        }
        Ok(png)
    }

    fn page_text_lines(&self, page: PageIndex) -> CoreResult<Vec<TextLine>> {
        let pdf_page = self.page(page)?;
        let crop = pdf_page.intersected_crop_box().to_kurbo();
        let (crop_l, crop_b) = (crop.x0 as f32, crop.y0 as f32);
        let (crop_w, crop_h) = (crop.width() as f32, crop.height() as f32);
        let quarters = match pdf_page.rotation() {
            Rotation::None => 0,
            Rotation::Horizontal => 1,
            Rotation::Flipped => 2,
            Rotation::FlippedHorizontal => 3,
        };
        let mut chars: Vec<CharBox> = Vec::new();
        for mut cb in self.glyph_chars(page)? {
            let cx = (cb.left + cb.right) / 2.0;
            let cy = (cb.top + cb.bottom) / 2.0;
            if cx < crop_l || cx > crop_l + crop_w || cy < crop_b || cy > crop_b + crop_h {
                continue;
            }
            cb.left -= crop_l;
            cb.right -= crop_l;
            cb.tight_left -= crop_l;
            cb.tight_right -= crop_l;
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
        Ok(segments
            .into_iter()
            .map(|s| segment_to_line(pw, ph, s))
            .collect())
    }

    fn page_text(&self, page: PageIndex) -> CoreResult<String> {
        let lines = self.page_text_lines(page)?;
        Ok(lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

/// [`Device`] that records positioned glyphs as [`CharBox`]es (loose =
/// advance cell at 0.8em ascent / 0.25em descent along the text's y-axis;
/// tight-x from the transformed outline bbox when available). Glyphs with
/// no unicode mapping are skipped, mirroring the PDFium path's
/// `unicode_char()` filter. Multi-codepoint glyphs (ligatures) emit one
/// box per char over the same cell — Phase 1 refinement candidate.
struct TextDevice {
    chars: Vec<CharBox>,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &hayro::kurbo::BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_transparency_group(&mut self) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        use hayro::hayro_interpret::hayro_cmap::BfString;

        struct GInfo {
            chars: Vec<char>,
            origin: Point,
            adv_end: Point,
            adv_vec: (f64, f64),
            // (a, b, c, d) of the glyph transform
            abcd: (f64, f64, f64, f64),
            loose: (f32, f32, f32, f32), // left, right, top, bottom
            tight: Option<(f32, f32)>,
        }
        let loose_box = |origin: Point, adv_end: Point, c: f64, d: f64| -> (f32, f32, f32, f32) {
            let y_len = (c * c + d * d).sqrt();
            if y_len <= 0.0 {
                return (
                    origin.x as f32,
                    adv_end.x.max(origin.x) as f32,
                    origin.y as f32,
                    origin.y as f32,
                );
            }
            let (yu_x, yu_y) = (c / y_len, d / y_len);
            let em = y_len * 1000.0;
            let pts = [
                origin,
                adv_end,
                Point::new(origin.x + yu_x * 0.8 * em, origin.y + yu_y * 0.8 * em),
                Point::new(adv_end.x + yu_x * 0.8 * em, adv_end.y + yu_y * 0.8 * em),
                Point::new(origin.x - yu_x * 0.25 * em, origin.y - yu_y * 0.25 * em),
                Point::new(adv_end.x - yu_x * 0.25 * em, adv_end.y - yu_y * 0.25 * em),
            ];
            (
                pts.iter().map(|p| p.x as f32).fold(f32::INFINITY, f32::min),
                pts.iter()
                    .map(|p| p.x as f32)
                    .fold(f32::NEG_INFINITY, f32::max),
                pts.iter()
                    .map(|p| p.y as f32)
                    .fold(f32::NEG_INFINITY, f32::max),
                pts.iter().map(|p| p.y as f32).fold(f32::INFINITY, f32::min),
            )
        };
        // Expand Latin ligature codepoints (PDFium's text API reports the
        // component letters; search/copy expects "fi", not U+FB01).
        let expand = |text: Vec<char>| -> Vec<char> {
            let mut out = Vec::with_capacity(text.len());
            for ch in text {
                match ch {
                    '\u{FB00}' => out.extend(['f', 'f']),
                    '\u{FB01}' => out.extend(['f', 'i']),
                    '\u{FB02}' => out.extend(['f', 'l']),
                    '\u{FB03}' => out.extend(['f', 'f', 'i']),
                    '\u{FB04}' => out.extend(['f', 'f', 'l']),
                    '\u{FB05}' | '\u{FB06}' => out.extend(['s', 't']),
                    _ => out.push(ch),
                }
            }
            out
        };

        let mut infos: Vec<GInfo> = Vec::with_capacity(run.glyphs().len());
        for glyph in run.glyphs() {
            let text: Vec<char> = match glyph.as_unicode() {
                Some(BfString::Char(c)) => vec![c],
                Some(BfString::String(s)) => s.chars().collect(),
                None => continue,
            };
            let t = glyph.transform();
            let [a, b, c, d, e, f] = t.as_coeffs();
            let origin = Point::new(e, f);
            let (advance, tight) = match &**glyph {
                Glyph::Outline(o) => {
                    let tight = {
                        let bbox = o.outline().bounding_box();
                        if bbox.width() > 0.0 || bbox.height() > 0.0 {
                            let corners = [
                                Point::new(bbox.x0, bbox.y0),
                                Point::new(bbox.x1, bbox.y0),
                                Point::new(bbox.x0, bbox.y1),
                                Point::new(bbox.x1, bbox.y1),
                            ];
                            let xs: Vec<f32> = corners.iter().map(|p| (t * *p).x as f32).collect();
                            Some((
                                xs.iter().copied().fold(f32::INFINITY, f32::min),
                                xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                            ))
                        } else {
                            None
                        }
                    };
                    (o.advance_width(), tight)
                }
                Glyph::Type3(gt) => (gt.advance_width(), None),
            };
            let advance = advance.unwrap_or(0.0) as f64;
            let adv_vec = (a * advance, b * advance);
            let adv_end = Point::new(origin.x + adv_vec.0, origin.y + adv_vec.1);
            let loose = loose_box(origin, adv_end, c, d);
            infos.push(GInfo {
                chars: expand(text),
                origin,
                adv_end,
                adv_vec,
                abcd: (a, b, c, d),
                loose,
                tight,
            });
        }

        for (i, info) in infos.iter().enumerate() {
            let (loose_l, loose_r, top, bottom) = info.loose;
            let (top, bottom) = if top - bottom < 1.0 {
                (bottom + 1.0, bottom)
            } else {
                (top, bottom)
            };
            let (tight_left, tight_right) = tightened_x_range(loose_l, loose_r, info.tight);
            for &ch in &info.chars {
                self.chars.push(CharBox {
                    top,
                    bottom,
                    left: loose_l,
                    right: loose_r,
                    tight_left,
                    tight_right,
                    ch,
                });
            }
            // Synthesize a word space for positioning gaps with no space
            // glyph (PDFium's FPDFText does the same; without it, justified
            // / TeX-set text glues words together). Threshold 0.2em of the
            // excess over the glyph advance along the baseline.
            if let Some(next) = infos.get(i + 1) {
                let (a, b, c, d) = info.abcd;
                let base_len = (a * a + b * b).sqrt();
                if base_len > 0.0 {
                    let delta = (next.origin.x - info.origin.x, next.origin.y - info.origin.y);
                    let proj = (delta.0 * a + delta.1 * b) / base_len;
                    let adv_len =
                        (info.adv_vec.0 * info.adv_vec.0 + info.adv_vec.1 * info.adv_vec.1).sqrt();
                    let em = base_len * 1000.0;
                    let ends_space = info.chars.last() == Some(&' ');
                    let next_space = next.chars.first() == Some(&' ');
                    if !ends_space && !next_space && proj - adv_len > 0.2 * em {
                        let (sl, sr, st, sb) = loose_box(info.adv_end, next.origin, c, d);
                        let (st, sb) = if st - sb < 1.0 {
                            (sb + 1.0, sb)
                        } else {
                            (st, sb)
                        };
                        self.chars.push(CharBox {
                            top: st,
                            bottom: sb,
                            left: sl,
                            right: sr,
                            tight_left: sl,
                            tight_right: sr,
                            ch: ' ',
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippo_core::DocumentRenderer;
    use std::io::Write;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hippo-hayro-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn minimal_pdf(dir: &Path, extra_page: &str) -> PathBuf {
        let stream = "BT /F1 24 Tf 100 700 Td (Hello) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {extra_page} /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            ),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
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

    /// Encrypted fixtures generated with lopdf 0.48 (AES-256 V5) from a
    /// 2-page sample: `locked.pdf` user/owner password "secret123";
    /// `emptyuser.pdf` user "" / owner "owner". See HAYRO-SPIKE.md.
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn open_render_and_text_minimal() {
        let dir = test_dir("minimal");
        let path = minimal_pdf(&dir, "");
        let mut engine = HayroEngine::new();
        let info = engine.open(&path, None).expect("open");
        assert_eq!(info.page_count, 1);
        assert_eq!(info.page_sizes[0].width, 612.0);
        assert_eq!(info.page_sizes[0].height, 792.0);

        let (w, h, rgb) = engine.render_page_rgb(0, 1.0, 0).expect("render rgb");
        assert_eq!((w, h), (612, 792));
        assert_eq!(rgb.len(), 612 * 792 * 3);

        let png = engine.render_page_png(0, 1.0, 0).expect("render png");
        assert!(png.starts_with(b"\x89PNG"));

        let text = engine.page_text(0).expect("text");
        assert!(text.contains("Hello"), "text was: {text}");
        let lines = engine.page_text_lines(0).expect("lines");
        assert!(!lines.is_empty());
        assert!(lines.iter().any(|l| l.text.contains("Hello")));
        for l in &lines {
            assert!(l.rect.x >= 0.0 && l.rect.x + l.rect.width <= 1.001);
            assert!(l.rect.y >= 0.0 && l.rect.y + l.rect.height <= 1.001);
        }
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_rotation_swaps_dimensions() {
        let dir = test_dir("rotation");
        let path = minimal_pdf(&dir, "");
        let mut engine = HayroEngine::new();
        engine.open(&path, None).expect("open");
        let (w, h, _) = engine.render_page_rgb(0, 1.0, 1).expect("rotated");
        assert_eq!((w, h), (792, 612));
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cropbox_and_intrinsic_rotation() {
        let dir = test_dir("crop");
        let path = minimal_pdf(&dir, "/CropBox [100 100 500 600] /Rotate 90");
        let mut engine = HayroEngine::new();
        let info = engine.open(&path, None).expect("open");
        // Display dims swap under 90-degree intrinsic rotation.
        assert_eq!(
            (info.page_sizes[0].width, info.page_sizes[0].height),
            (500.0, 400.0)
        );
        let (w, h, _) = engine.render_page_rgb(0, 1.0, 0).expect("render");
        assert_eq!((w, h), (500, 400));
        let lines = engine.page_text_lines(0).expect("lines");
        for l in &lines {
            assert!(
                l.rect.x + l.rect.width <= 1.001,
                "line {l:?} overflows width"
            );
            assert!(
                l.rect.y + l.rect.height <= 1.001,
                "line {l:?} overflows height"
            );
        }
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tile_matches_full_render_crop_and_cache() {
        let dir = test_dir("tile");
        let path = minimal_pdf(&dir, "");
        let mut engine = HayroEngine::new();
        engine.open(&path, None).expect("open");
        let rect = super::super::TileRect {
            x: 100.0,
            y: 100.0,
            width: 200.0,
            height: 150.0,
        };
        let scale = 2.0f32;
        let (tw, th, tile) = engine.render_tile_rgb(0, rect, scale, 0).expect("tile");
        assert_eq!((tw, th), (400, 300));
        let (fw, _fh, full) = engine.render_page_rgb(0, scale, 0).expect("full");
        let expected: Vec<u8> = (0..th as usize)
            .flat_map(|row| {
                let start = ((100.0 * scale) as usize + row) * fw as usize * 3
                    + (100.0 * scale) as usize * 3;
                full[start..start + tw as usize * 3].to_vec()
            })
            .collect();
        assert_eq!(
            tile, expected,
            "tile must be an exact crop of the full render"
        );
        // Second tile at the same bucket is served from the bucket cache
        // and must still be exact.
        let rect2 = super::super::TileRect {
            x: 50.0,
            y: 300.0,
            width: 100.0,
            height: 80.0,
        };
        let (tw2, th2, tile2) = engine.render_tile_rgb(0, rect2, scale, 0).expect("tile2");
        assert_eq!((tw2, th2), (200, 160));
        let expected2: Vec<u8> = (0..th2 as usize)
            .flat_map(|row| {
                let start = ((300.0 * scale) as usize + row) * fw as usize * 3
                    + (50.0 * scale) as usize * 3;
                full[start..start + tw2 as usize * 3].to_vec()
            })
            .collect();
        assert_eq!(tile2, expected2);
        // Edge clamp: rect hanging off the page returns a smaller tile.
        let edge = super::super::TileRect {
            x: 600.0,
            y: 700.0,
            width: 200.0,
            height: 200.0,
        };
        let (ew, eh, _) = engine
            .render_tile_rgb(0, edge, scale, 0)
            .expect("edge tile");
        assert_eq!((ew, eh), (24, 184)); // (612-600)*2 x (792-700)*2
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn system_font_picker_prefers_script_match() {
        use hayro::hayro_interpret::font::FallbackFontQuery;
        use hayro::hayro_interpret::hayro_cmap::{CharacterCollection, CidFamily};
        let dir = test_dir("fonts");
        let font_path = dir.join("NotoSansSC-Regular.ttf");
        std::fs::write(&font_path, b"fake-font-bytes").unwrap();
        let gb_query = FallbackFontQuery {
            character_collection: Some(CharacterCollection {
                family: CidFamily::AdobeGB1,
                supplement: 2,
            }),
            ..Default::default()
        };
        assert_eq!(
            pick_system_font(std::slice::from_ref(&dir), &gb_query),
            Some(font_path.clone())
        );
        // Latin query: script-less filename must not match.
        let latin = FallbackFontQuery::default();
        assert_eq!(pick_system_font(std::slice::from_ref(&dir), &latin), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bare_widget_detection() {
        use lopdf::{Dictionary, Document, Object};
        let dir = test_dir("barewidget");
        // Form fixture: combined field+widget without /AP (see spike).
        let mut doc = Document::new();
        let catalog_id = doc.new_object_id();
        let pages_id = doc.new_object_id();
        let page_id = doc.new_object_id();
        let content_id = doc.new_object_id();
        let acro_id = doc.new_object_id();
        let widget_id = doc.new_object_id();
        let name = |s: &str| Object::Name(s.as_bytes().to_vec());
        let mut catalog = Dictionary::new();
        catalog.set("Type", name("Catalog"));
        catalog.set("Pages", Object::Reference(pages_id));
        catalog.set("AcroForm", Object::Reference(acro_id));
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
        let mut acro = Dictionary::new();
        acro.set("Fields", Object::Array(vec![Object::Reference(widget_id)]));
        doc.set_object(acro_id, Object::Dictionary(acro));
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

        let mut engine = HayroEngine::new();
        engine.open(&path, None).expect("open form");
        assert_eq!(engine.pages_with_bare_widgets(), vec![0]);
        engine.close();

        let path2 = minimal_pdf(&dir, "");
        engine.open(&path2, None).expect("open minimal");
        assert!(engine.pages_with_bare_widgets().is_empty());
        engine.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_password_flows() {
        let locked = fixture("locked.pdf");
        let empty_user = fixture("emptyuser.pdf");
        if !locked.exists() || !empty_user.exists() {
            return; // fixtures not present in this checkout
        }
        let mut engine = HayroEngine::new();
        // Missing password -> PasswordProtected.
        let err = engine.open(&locked, None).unwrap_err();
        assert!(
            matches!(err, CoreError::PasswordProtected),
            "missing pw: {err:?}"
        );
        // Wrong password -> PasswordProtected.
        let err = engine.open(&locked, Some("wrong")).unwrap_err();
        assert!(
            matches!(err, CoreError::PasswordProtected),
            "wrong pw: {err:?}"
        );
        // Correct user password -> opens and renders.
        let info = engine
            .open(&locked, Some("secret123"))
            .expect("open locked");
        assert_eq!(info.page_count, 2);
        let (w, h, _) = engine.render_page_rgb(0, 1.0, 0).expect("render locked");
        assert_eq!((w, h), (595, 842));
        engine.close();
        // Empty user password (owner-protected) -> opens with no password.
        let info = engine.open(&empty_user, None).expect("open empty-user");
        assert_eq!(info.page_count, 2);
        engine.close();
    }
}
