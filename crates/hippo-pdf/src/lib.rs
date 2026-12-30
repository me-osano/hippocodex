//! Hippocodex v2 PDF engine boundary.
//!
//! Read path: Hayro (via the vendored gpui-pdf low-level layer for parse,
//! text extraction, outline/links, and form normalisation). Write path:
//! lopdf-backed form/annotation writing lives here too, always producing
//! new bytes — callers re-open results through [`PdfDocument::open`] before
//! display (the Hayro re-parse gate, `docs/ARCHITECTURE.md`).
//!
//! This crate intentionally exposes no GPUI types: rendering returns raw
//! BGRA bitmaps and the UI crate owns texture upload/lifecycle.
//!
//! Known owed work (tracked in `docs/SPIKE_GPUI_PDF.md` G8): per-char glyph
//! boxes and char offsets for FTS provenance require extending the fork's
//! text Device; today text is exposed as reconstructed page text plus
//! quote-anchored rects.

use std::sync::Arc;

pub mod tools;

use hippo_core::{NormRect, PageIndex};

/// Hard cap on pixels in a single whole-page raster. Large-format pages at
/// deep zoom must go through tiled rendering (viewport piece), not this.
pub const MAX_PIXELS: u64 = 67_108_864; // 8192 * 8192

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("document is locked (password required or incorrect)")]
    Locked,
    #[error("invalid or unsupported PDF: {0}")]
    Invalid(String),
    #[error("render failed: {0}")]
    Render(String),
    #[error("page {page} at scale {scale} would be {pixels} pixels (cap {MAX_PIXELS})")]
    TooLarge {
        page: PageIndex,
        scale: f32,
        pixels: u64,
    },
}

fn map_load_error(e: gpui_pdf::LoadError) -> PdfError {
    match e {
        gpui_pdf::LoadError::Locked => PdfError::Locked,
        gpui_pdf::LoadError::Other(s) => PdfError::Invalid(s),
    }
}

/// A parsed PDF: page geometry is measured at open; the outline is
/// computed lazily (it walks the page tree — deferring it keeps the
/// first-paint path short on large documents).
pub struct PdfDocument {
    inner: Arc<gpui_pdf::Document>,
    dims: Vec<(f32, f32)>,
    outline_cache: std::sync::Mutex<Option<Vec<OutlineEntry>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    pub title: String,
    pub level: usize,
    pub page: Option<PageIndex>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    Page(PageIndex),
    Uri(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PdfLinkInfo {
    pub rect: NormRect,
    pub target: LinkTarget,
}

/// Rectangle in rendered-page points (top-left origin, rotation applied).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Raw BGRA bitmap, row-major, fully opaque (composited onto white).
#[derive(Clone, Debug, PartialEq)]
pub struct RawBitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectionInfo {
    /// Single-line joined quote (storage/matching form).
    pub quote: String,
    /// Selected text with line breaks kept (clipboard form).
    pub text: String,
    pub occurrence: u32,
    pub rects: Vec<NormRect>,
}

impl PdfDocument {
    /// Parse with no password (empty-password retry, as upstream).
    pub fn open(bytes: Arc<Vec<u8>>) -> Result<Self, PdfError> {
        Self::open_with_password(bytes, "")
    }

    pub fn open_with_password(bytes: Arc<Vec<u8>>, password: &str) -> Result<Self, PdfError> {
        let inner = gpui_pdf::parse_with_password(bytes, password).map_err(map_load_error)?;
        let dims = gpui_pdf::page_dims(&inner);
        Ok(Self {
            inner,
            dims,
            outline_cache: std::sync::Mutex::new(None),
        })
    }

    pub fn page_count(&self) -> usize {
        self.dims.len()
    }

    /// `(width, height)` in PDF points per page, rotation applied.
    pub fn page_dims(&self) -> &[(f32, f32)] {
        &self.dims
    }

    /// Compute (and cache) the outline now; call from a background thread
    /// when deferring it past first paint.
    pub fn compute_outline(&self) -> Vec<OutlineEntry> {
        let mut guard = self.outline_cache.lock().expect("outline cache poisoned");
        if let Some(cached) = &*guard {
            return cached.clone();
        }
        let computed: Vec<OutlineEntry> = gpui_pdf::outline(&self.inner)
            .into_iter()
            .map(|o| OutlineEntry {
                title: o.title,
                level: o.level,
                page: o.page.map(|p| p as PageIndex),
            })
            .collect();
        *guard = Some(computed.clone());
        computed
    }

    /// Cached outline if computed, else computed synchronously.
    /// Prefer `outline_cached` + background `compute_outline` on UI paths.
    pub fn outline(&self) -> Vec<OutlineEntry> {
        if let Some(cached) = self.outline_cached() {
            return cached;
        }
        self.compute_outline()
    }

    pub fn outline_cached(&self) -> Option<Vec<OutlineEntry>> {
        self.outline_cache.lock().ok().and_then(|g| g.clone())
    }

    pub fn links(&self, page: PageIndex) -> Vec<PdfLinkInfo> {
        let all = gpui_pdf::page_links(&self.inner);
        let Some(links) = all.get(page as usize) else {
            return Vec::new();
        };
        links
            .iter()
            .map(|l| PdfLinkInfo {
                rect: NormRect {
                    x: l.x,
                    y: l.y,
                    w: l.w,
                    h: l.h,
                },
                target: match &l.target {
                    gpui_pdf::LinkTarget::Page(p) => LinkTarget::Page(*p as PageIndex),
                    gpui_pdf::LinkTarget::Uri(u) => LinkTarget::Uri(u.clone()),
                },
            })
            .collect()
    }

    /// Rasterize one page to raw BGRA pixels. `scale` is pixels per point.
    /// Fails with [`PdfError::TooLarge`] above the pixel cap instead of
    /// allocating unbounded memory for huge pages at deep zoom.
    pub fn render_page(&self, page: PageIndex, scale: f32) -> Result<RawBitmap, PdfError> {
        self.render_page_with(page, scale, false)
    }

    /// As [`Self::render_page`], optionally forcing bilinear interpolation
    /// for all embedded images (scan-quality A/B knob; default follows each
    /// image's own `/Interpolate` flag).
    pub fn render_page_with(
        &self,
        page: PageIndex,
        scale: f32,
        force_image_interpolation: bool,
    ) -> Result<RawBitmap, PdfError> {
        let Some((wpt, hpt)) = self.dims.get(page as usize).copied() else {
            return Err(PdfError::Invalid(format!("page {page} out of range")));
        };
        let pixels = (wpt * scale) as u64 * (hpt * scale) as u64;
        if pixels > MAX_PIXELS {
            return Err(PdfError::TooLarge {
                page,
                scale,
                pixels,
            });
        }
        let settings = hayro::hayro_interpret::InterpreterSettings::default();
        let render_settings = hayro::RenderSettings {
            force_image_interpolation,
            ..Default::default()
        };
        let pixmaps = hayro::render_pdf(
            &self.inner,
            scale,
            settings,
            &render_settings,
            Some(page as usize..=page as usize),
        )
        .ok_or_else(|| PdfError::Render(format!("page {page}")))?;
        let pixmap = pixmaps
            .into_iter()
            .next()
            .ok_or_else(|| PdfError::Render("empty render".into()))?;
        Ok(pixmap_to_bgra(pixmap))
    }

    /// Rasterize only a tile of a page: `rect` is in rendered-page points
    /// (top-left origin of the rotated page, as in `page_dims`), `scale` is
    /// pixels per point. Correct for rotated pages (the offset is applied
    /// in device space, after the page's initial transform).
    ///
    /// This is the deep-zoom path for large-format pages whose whole-page
    /// raster would exceed [`MAX_PIXELS`].
    pub fn render_tile(
        &self,
        page: PageIndex,
        rect: TileRect,
        scale: f32,
    ) -> Result<RawBitmap, PdfError> {
        self.render_tile_with(page, rect, scale, false)
    }

    pub fn render_tile_with(
        &self,
        page: PageIndex,
        rect: TileRect,
        scale: f32,
        force_image_interpolation: bool,
    ) -> Result<RawBitmap, PdfError> {
        use hayro::hayro_interpret::util::TransformExt;

        let Some((page_w, page_h)) = self.dims.get(page as usize).copied() else {
            return Err(PdfError::Invalid(format!("page {page} out of range")));
        };
        if rect.width <= 0.0 || rect.height <= 0.0 || rect.x < 0.0 || rect.y < 0.0 {
            return Err(PdfError::Invalid("tile rect must be positive".into()));
        }
        if rect.x + rect.width > page_w || rect.y + rect.height > page_h {
            return Err(PdfError::Invalid(format!(
                "tile rect {rect:?} outside page {page_w}x{page_h}"
            )));
        }
        let out_w = (rect.width * scale).round() as u64;
        let out_h = (rect.height * scale).round() as u64;
        if out_w == 0
            || out_h == 0
            || out_w * out_h > MAX_PIXELS
            || out_w > u64::from(u16::MAX)
            || out_h > u64::from(u16::MAX)
        {
            return Err(PdfError::TooLarge {
                page,
                scale,
                pixels: out_w * out_h,
            });
        }

        let page_obj = self
            .inner
            .pages()
            .get(page as usize)
            .ok_or_else(|| PdfError::Invalid(format!("page {page} out of range")))?;

        let cache = hayro::RenderCache::new();
        let mut ctx = hayro::vello_cpu::RenderContext::new(out_w as u16, out_h as u16);
        let base = hayro::kurbo::Affine::scale_non_uniform(f64::from(scale), f64::from(scale))
            * page_obj.initial_transform(true).to_kurbo();
        let transform = hayro::kurbo::Affine::translate((
            -(f64::from(rect.x * scale)),
            -(f64::from(rect.y * scale)),
        )) * base;
        hayro::render_into(
            page_obj,
            &cache,
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings {
                force_image_interpolation,
                ..Default::default()
            },
            &mut ctx,
            transform,
        );
        ctx.flush();
        let mut pixmap = hayro::vello_cpu::Pixmap::new(ctx.width(), ctx.height());
        let mut resources = hayro::vello_cpu::Resources::default();
        ctx.render_with(
            &mut pixmap,
            &mut resources,
            hayro::vello_cpu::RasterizerSettings {
                target_init: hayro::vello_cpu::TargetInit::Clear(
                    hayro::vello_cpu::color::palette::css::WHITE,
                ),
                ..Default::default()
            },
        );
        Ok(pixmap_to_bgra(pixmap))
    }

    /// Extracted text layer for one page (reconstructed reading text).
    pub fn page_text(&self, page: PageIndex) -> Option<PageTextInfo> {
        gpui_pdf::extract_page_text(&self.inner, page as usize).map(|t| PageTextInfo {
            text: t.text(),
            is_empty: t.is_empty(),
        })
    }

    /// All occurrences of `needle` on a page, as line-rect groups.
    pub fn find(&self, page: PageIndex, needle: &str) -> Vec<Vec<NormRect>> {
        let Some(t) = gpui_pdf::extract_page_text(&self.inner, page as usize) else {
            return Vec::new();
        };
        t.find_matches(needle)
            .into_iter()
            .map(|rects| rects.into_iter().map(to_core_rect).collect())
            .collect()
    }

    /// Resolve a normalized drag (page coords 0..1) to a quote selection.
    pub fn select(
        &self,
        page: PageIndex,
        from: (f32, f32),
        to: (f32, f32),
    ) -> Option<SelectionInfo> {
        let t = gpui_pdf::extract_page_text(&self.inner, page as usize)?;
        let p_from = gpui_pdf::NormPoint {
            x: from.0,
            y: from.1,
        };
        let p_to = gpui_pdf::NormPoint { x: to.0, y: to.1 };
        let text = t.selected_text(p_from, p_to);
        let sel = t.select(p_from, p_to)?;
        let text = text.unwrap_or_else(|| sel.quote.clone());
        Some(SelectionInfo {
            quote: sel.quote,
            text,
            occurrence: sel.occurrence as u32,
            rects: sel.rects.into_iter().map(to_core_rect).collect(),
        })
    }
}

/// Convert a Hayro pixmap (premultiplied RGBA8) to opaque BGRA over white.
fn pixmap_to_bgra(pixmap: hayro::vello_cpu::Pixmap) -> RawBitmap {
    let width = u32::from(pixmap.width());
    let height = u32::from(pixmap.height());
    let src = pixmap.data_as_u8_slice();
    let mut bgra = vec![0u8; src.len()];
    for (out, p) in bgra
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let add = 255 - p[3];
        out[0] = p[2].saturating_add(add);
        out[1] = p[1].saturating_add(add);
        out[2] = p[0].saturating_add(add);
        out[3] = 255;
    }
    RawBitmap {
        width,
        height,
        bgra,
    }
}

fn to_core_rect(r: gpui_pdf::NormRect) -> NormRect {
    NormRect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageTextInfo {
    pub text: String,
    pub is_empty: bool,
}

// ---- Forms (lopdf-backed, in the vendored layer) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Checkbox,
    Radio,
    Choice,
    Signature,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormFieldInfo {
    pub name: String,
    pub kind: FieldKind,
    pub page: PageIndex,
    /// Widget rect in PDF points, bottom-left origin, corners ordered.
    pub rect: [f32; 4],
    pub value: String,
    pub read_only: bool,
    pub options: Vec<String>,
}

/// Every form widget in the document (bytes are the *original*, un-normalized).
pub fn form_fields(bytes: &[u8]) -> Vec<FormFieldInfo> {
    gpui_pdf::form_fields(bytes)
        .into_iter()
        .map(|f| FormFieldInfo {
            name: f.name,
            kind: match f.kind {
                gpui_pdf::FieldKind::Text => FieldKind::Text,
                gpui_pdf::FieldKind::Checkbox => FieldKind::Checkbox,
                gpui_pdf::FieldKind::Radio => FieldKind::Radio,
                gpui_pdf::FieldKind::Choice => FieldKind::Choice,
                gpui_pdf::FieldKind::Signature => FieldKind::Signature,
            },
            page: f.page as PageIndex,
            rect: f.rect.into(),
            value: f.value,
            read_only: f.read_only,
            options: f.options,
        })
        .collect()
}

/// Rewrite bytes so every widget has a renderable appearance stream.
/// `None` = unchanged (no widgets, nothing to fix, encrypted/unparseable).
pub fn normalize_form_appearances(bytes: &[u8]) -> Option<Vec<u8>> {
    gpui_pdf::normalize_form_appearances(bytes)
}

/// Set a field's value and regenerate its appearance. Caller persists the
/// returned bytes as a *new* blob and re-opens through [`PdfDocument::open`].
pub fn set_form_value(bytes: &[u8], name: &str, value: &str) -> Option<Vec<u8>> {
    gpui_pdf::set_form_value(bytes, name, value)
}
