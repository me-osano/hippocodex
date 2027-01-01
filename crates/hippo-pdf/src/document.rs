//! `PdfDocument`: Hayro-backed parsing, rendering, text, links, and
//! lazy outline computation.

use std::sync::Arc;

use hippo_core::{NormRect, PageIndex};

use crate::error::{MAX_PIXELS, PdfError, map_load_error};
use crate::types::*;

/// A parsed PDF: page geometry is measured at open; the outline is
/// computed lazily (it walks the page tree — deferring it keeps the
/// first-paint path short on large documents).
pub struct PdfDocument {
    inner: Arc<gpui_pdf::Document>,
    dims: Vec<(f32, f32)>,
    outline_cache: std::sync::Mutex<Option<Vec<OutlineEntry>>>,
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

    /// Character-cluster geometry for selection and mark anchoring.
    pub fn text_chars(&self, page: PageIndex) -> Vec<TextChar> {
        gpui_pdf::extract_page_text(&self.inner, page as usize)
            .map(|text| {
                text.chars()
                    .into_iter()
                    .map(|ch| TextChar {
                        text: ch.text,
                        rect: to_core_rect(ch.rect),
                        line: ch.line,
                    })
                    .collect()
            })
            .unwrap_or_default()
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
pub(crate) fn pixmap_to_bgra(pixmap: hayro::vello_cpu::Pixmap) -> RawBitmap {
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

pub(crate) fn to_core_rect(r: gpui_pdf::NormRect) -> NormRect {
    NormRect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}
