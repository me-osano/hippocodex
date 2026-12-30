//! Own PDF viewport (ADR-0001 amendment): GPUI `list` virtualisation over
//! `hippo-pdf` raw bitmaps. Deliberately not gpui-pdf's ready-made
//! `PdfView` — this shell owns scroll, chrome, and texture lifecycle.
//!
//! Lessons baked in from the spike (G9): the list is always height-
//! constrained by its window (never content-sized), evicted bitmaps go
//! through `Window::drop_image`, and raster jobs run off-thread with
//! stale-scale results discarded on zoom/width change.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, ListAlignment, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, RenderImage, ScrollHandle, Window, div,
    img, list, px,
};
use hippo_core::NormRect;
use hippo_pdf::{PdfDocument, PdfError, RawBitmap, SelectionInfo};
use image::{Frame, RgbaImage};

const COLUMN_MARGIN: f32 = 48.0;
const KEEP_ABOVE: usize = 3;
const KEEP_BELOW: usize = 12;
const THUMB_WIDTH: f32 = 160.0;
const SIDEBAR_WIDTH: f32 = 260.0;
/// Target tile edge in rendered pixels for the large-format tile grid.
const TILE_PX: f32 = 512.0;
/// Render-scale multiplier over exact display pixels. At exactly 1.0 the
/// bitmap is resampled by the GPU whenever layout/scroll lands on a
/// fractional pixel, which reads as slight blur on scanned pages;
/// 1.5x lets the GPU bilinear-downscale, which is markedly crisper.
/// Override with HIPPO_PDF_SUPERSAMPLE (clamped 1.0..=2.0).
const DEFAULT_SUPERSAMPLE: f32 = 1.5;

fn supersample() -> f32 {
    std::env::var("HIPPO_PDF_SUPERSAMPLE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(DEFAULT_SUPERSAMPLE, |v| v.clamp(1.0, 2.0))
}

/// Grid covering a page at `scale` (pixels per point) with ~`TILE_PX`
/// square tiles. Returns (cols, rows, tile_pt_width, tile_pt_height);
/// the last column/row may be narrower (clamped to the page).
fn tile_grid(pt_w: f32, pt_h: f32, scale: f32) -> (usize, usize, f32, f32) {
    let tile_pt = TILE_PX / scale.max(0.001);
    let cols = (pt_w / tile_pt).ceil().max(1.0) as usize;
    let rows = (pt_h / tile_pt).ceil().max(1.0) as usize;
    (cols, rows, tile_pt, tile_pt)
}

/// Everything ensure_tiles needs to know about one visible tile window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TilePlan {
    scale: f32,
    tile_pt: f32,
    range: (usize, usize, usize, usize), // tx0, tx1, ty0, ty1 inclusive
}

enum LoadState {
    Loading,
    Ready(Arc<PdfDocument>),
    Locked,
    Failed(String),
}

pub struct ReaderView {
    state: LoadState,
    focus: FocusHandle,
    /// Multiplier on the fit-width column width (1.0 = fit).
    zoom: f32,
    list: ListState,
    /// Rasterized pages by index (GPU textures freed on eviction).
    pages: HashMap<usize, Arc<RenderImage>>,
    in_flight: HashSet<usize>,
    failed: HashSet<usize>,
    /// Column width used for the currently cached bitmaps.
    page_width: f32,
    sidebar_scroll: ScrollHandle,
    thumbs: HashMap<usize, Arc<RenderImage>>,
    thumbs_in_flight: HashSet<usize>,
    thumbs_failed: HashSet<usize>,
    // Find-in-document (text is captured by the view's key handler while the
    // bar is open — a full GPUI text input is M3 editor work).
    find_open: bool,
    find_query: String,
    find_hits: Vec<FindHit>,
    find_index: usize,
    find_searching: bool,
    find_gen: Arc<AtomicU64>,
    // Text selection (drag on a page; normalized page coordinates).
    sel_page: Option<usize>,
    sel_anchor: Option<(f32, f32)>,
    sel_current: Option<(f32, f32)>,
    sel_info: Option<SelectionInfo>,
    // Tile grid cache for pages whose whole-page raster exceeds the cap.
    tiles: HashMap<(usize, usize, usize), Arc<RenderImage>>,
    tiles_in_flight: HashSet<(usize, usize, usize)>,
    tiles_failed: HashSet<(usize, usize, usize)>,
    // Reading-state persistence (library mode; None for direct file opens).
    persist: Option<(
        Arc<std::sync::Mutex<hippo_store::Store>>,
        hippo_core::DocumentId,
    )>,
    last_saved_page: Option<usize>,
    // Persisted marks with their resolved page rects (for overlay paint).
    marks: Vec<(hippo_store::MarkRecord, Vec<NormRect>)>,
    mark_status: Option<String>,
    /// Column pixel width each cached bitmap was rendered at (stale
    /// bitmaps stay on screen, stretched, until sharp replacements land).
    sharp_widths: HashMap<usize, f32>,
    tiles_sharp_widths: HashMap<(usize, usize, usize), f32>,
    avail_width: Option<f32>,
    outline_entries: Vec<hippo_pdf::OutlineEntry>,
    /// Render-scale multiplier over display pixels (see `supersample()`).
    supersample: f32,
}

fn compute_mark_rects(
    doc: &PdfDocument,
    marks: &[hippo_store::MarkRecord],
) -> Vec<(hippo_store::MarkRecord, Vec<NormRect>)> {
    use std::collections::HashMap;
    let mut cache: HashMap<(u32, String), Vec<Vec<NormRect>>> = HashMap::new();
    marks
        .iter()
        .map(|m| {
            let groups = cache
                .entry((m.page, m.quote.clone()))
                .or_insert_with(|| doc.find(m.page, &m.quote));
            let rects = groups
                .get(m.occurrence as usize)
                .cloned()
                .unwrap_or_default();
            (m.clone(), rects)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct FindHit {
    page: usize,
    rects: Vec<NormRect>,
}

impl ReaderView {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        Self::new_with_persistence(path, None, None, None, cx)
    }

    pub fn new_with_persistence(
        path: PathBuf,
        persist: Option<(
            Arc<std::sync::Mutex<hippo_store::Store>>,
            hippo_core::DocumentId,
        )>,
        initial_page: Option<usize>,
        avail_width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let bytes = Arc::new(std::fs::read(&path).map_err(|e| e.to_string())?);
                    let password = std::env::var("HIPPO_PDF_PASSWORD")
                        .or_else(|_| std::env::var("SPIKE_PDF_PASSWORD"))
                        .unwrap_or_default();
                    PdfDocument::open_with_password(bytes, &password).map_err(|e| match e {
                        PdfError::Locked => "locked".to_string(),
                        other => other.to_string(),
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| match loaded {
                Ok(doc) => {
                    let count = doc.page_count();
                    this.list.reset(count);
                    let arc = Arc::new(doc);
                    this.state = LoadState::Ready(arc.clone());
                    // Restore reading position (explicit initial page wins,
                    // e.g. a search hit; otherwise the saved state).
                    let mut start_page = initial_page;
                    if let Some((store, doc_id)) = &this.persist
                        && let Ok(guard) = store.lock()
                        && let Ok(Some(saved)) = guard.reading_state(*doc_id)
                    {
                        this.zoom = saved.zoom;
                        if start_page.is_none() {
                            start_page = Some(saved.page as usize);
                        }
                    }
                    if let Some(p) = start_page {
                        this.last_saved_page = Some(p);
                        if p > 0 {
                            this.list.scroll_to_reveal_item(p);
                        }
                    }
                    // Load persisted marks + resolve their rects for overlay.
                    if let Some((store, doc_id)) = &this.persist
                        && let Ok(guard) = store.lock()
                        && let Ok(records) = guard.list_marks(*doc_id)
                    {
                        this.marks = compute_mark_rects(&arc, &records);
                    }
                    // Deferred outline: computed off-thread after first paint
                    // state is ready, then published into the sidebar.
                    let arc2 = arc.clone();
                    cx.spawn(async move |this, cx| {
                        let entries = cx
                            .background_executor()
                            .spawn(async move { arc2.compute_outline() })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.outline_entries = entries;
                            cx.notify();
                        });
                    })
                    .detach();
                }
                Err(e) if e == "locked" => this.state = LoadState::Locked,
                Err(e) => this.state = LoadState::Failed(e),
                // std::fs read errors arrive as Err(String) via map_err above;
                // the "locked" sentinel distinguishes PdfError::Locked.
            });
        })
        .detach();

        Self {
            state: LoadState::Loading,
            focus: cx.focus_handle(),
            zoom: 1.0,
            list: ListState::new(0, ListAlignment::Top, px(600.0)),
            pages: HashMap::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            page_width: 0.0,
            sidebar_scroll: ScrollHandle::new(),
            thumbs: HashMap::new(),
            thumbs_in_flight: HashSet::new(),
            thumbs_failed: HashSet::new(),
            find_open: false,
            find_query: String::new(),
            find_hits: Vec::new(),
            find_index: 0,
            find_searching: false,
            find_gen: Arc::new(AtomicU64::new(0)),
            sel_page: None,
            sel_anchor: None,
            sel_current: None,
            sel_info: None,
            tiles: HashMap::new(),
            tiles_in_flight: HashSet::new(),
            tiles_failed: HashSet::new(),
            persist,
            last_saved_page: None,
            marks: Vec::new(),
            mark_status: None,
            sharp_widths: HashMap::new(),
            tiles_sharp_widths: HashMap::new(),
            avail_width,
            outline_entries: Vec::new(),
            supersample: supersample(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    fn persist_state(&self, top: usize) {
        if let Some((store, doc)) = &self.persist
            && let Ok(mut guard) = store.lock()
        {
            let _ = guard.set_reading_state(
                &hippo_store::ReadingState {
                    page: top as u32,
                    zoom: self.zoom,
                    rotation: 0,
                    layout: "single".into(),
                    scroll_px: 0.0,
                },
                *doc,
            );
        }
    }

    /// Free every GPU texture before this view is dropped (tab close).
    pub fn release_all(&mut self, window: &mut Window) {
        for (_, img) in self.pages.drain() {
            let _ = window.drop_image(img);
        }
        for (_, img) in self.thumbs.drain() {
            let _ = window.drop_image(img);
        }
        for (_, img) in self.tiles.drain() {
            let _ = window.drop_image(img);
        }
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(0.25, 4.0);
        if (zoom - self.zoom).abs() > f32::EPSILON {
            self.zoom = zoom;
            self.persist_state(self.list.logical_scroll_top().item_ix);
            cx.notify();
        }
    }

    fn column_width(&self, window: &Window) -> f32 {
        let avail = self
            .avail_width
            .unwrap_or(f32::from(window.bounds().size.width));
        // Fill the available main width (minus our own sidebar + margins).
        (avail - SIDEBAR_WIDTH - COLUMN_MARGIN).max(200.0) * self.zoom
    }

    pub fn set_avail_width(&mut self, w: f32, cx: &mut Context<Self>) {
        if self.avail_width.is_none_or(|old| (old - w).abs() > 1.0) {
            self.avail_width = Some(w);
            cx.notify();
        }
    }

    fn ensure_render(&mut self, ix: usize, window: &Window, cx: &mut Context<Self>) {
        let sharp = self
            .sharp_widths
            .get(&ix)
            .is_some_and(|w| (w - self.page_width).abs() <= 1.0);
        if sharp || self.in_flight.contains(&ix) || self.failed.contains(&ix) {
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
            return;
        };
        // Bitmap pixels across the column at display pixel ratio, times
        // the supersample factor (GPU downscales; see DEFAULT_SUPERSAMPLE),
        // capped so huge pages stay under hippo-pdf's MAX_PIXELS limit.
        // Capped results are soft previews (stretched on paint); sharp
        // deep-zoom comes from the tile grid.
        let want_scale = (self.page_width * window.scale_factor()) / pt_w.max(1.0);
        let cap_scale = (hippo_pdf::MAX_PIXELS as f32 / (pt_w.max(1.0) * pt_h.max(1.0))).sqrt();
        let scale = (want_scale * self.supersample)
            .min(cap_scale)
            .max(want_scale.min(cap_scale));
        let job_width = self.page_width;
        let doc = doc.clone();
        self.in_flight.insert(ix);
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move { doc.render_page(ix as u32, scale) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.in_flight.remove(&ix);
                if (job_width - this.page_width).abs() > 1.0 {
                    return; // stale width; a fresh job will be issued on paint
                }
                match rendered {
                    Ok(bmp) => {
                        if let Some(image) = to_render_image(bmp) {
                            this.pages.insert(ix, image);
                            this.sharp_widths.insert(ix, job_width);
                        } else {
                            this.failed.insert(ix);
                        }
                    }
                    Err(_) => {
                        this.failed.insert(ix);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn schedule_find(&mut self, cx: &mut Context<Self>) {
        let generation = self.find_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if self.find_query.is_empty() {
            self.find_hits.clear();
            self.find_index = 0;
            self.find_searching = false;
            cx.notify();
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let doc = doc.clone();
        let query = self.find_query.clone();
        let counter = self.find_gen.clone();
        self.find_searching = true;
        cx.spawn(async move |this, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move {
                    let mut hits = Vec::new();
                    for page in 0..doc.page_count() {
                        if counter.load(Ordering::SeqCst) != generation {
                            return hits; // superseded by a newer query
                        }
                        for rects in doc.find(page as u32, &query) {
                            hits.push(FindHit { page, rects });
                        }
                    }
                    hits
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.find_gen.load(Ordering::SeqCst) == generation {
                    this.find_hits = hits;
                    this.find_index = 0;
                    this.find_searching = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn find_step(&mut self, delta: i32, cx: &mut Context<Self>) {
        if self.find_hits.is_empty() {
            return;
        }
        let len = self.find_hits.len() as i32;
        let next = (self.find_index as i32 + delta).rem_euclid(len);
        self.find_index = next as usize;
        let page = self.find_hits[self.find_index].page;
        self.list.scroll_to_reveal_item(page);
        cx.notify();
    }

    fn scroll_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.list.scroll_to_reveal_item(page);
        cx.notify();
    }

    fn ensure_thumb(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.thumbs.contains_key(&ix)
            || self.thumbs_in_flight.contains(&ix)
            || self.thumbs_failed.contains(&ix)
        {
            return;
        }
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let Some((pt_w, _pt_h)) = doc.page_dims().get(ix).copied() else {
            return;
        };
        let scale = THUMB_WIDTH / pt_w.max(1.0);
        let doc = doc.clone();
        self.thumbs_in_flight.insert(ix);
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move { doc.render_page(ix as u32, scale) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.thumbs_in_flight.remove(&ix);
                match rendered {
                    Ok(bmp) => match to_render_image(bmp) {
                        Some(image) => {
                            this.thumbs.insert(ix, image);
                        }
                        None => {
                            this.thumbs_failed.insert(ix);
                        }
                    },
                    Err(_) => {
                        this.thumbs_failed.insert(ix);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Sidebar: outline (click-to-page) + thumbnails for pages around the
    /// current read position. Thumbnail jobs are only issued for that window,
    /// so an 800-page document does not rasterize every thumbnail up front.
    fn sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let LoadState::Ready(doc) = &self.state else {
            return div().into_any();
        };
        let doc = doc.clone();
        let top = self.list.logical_scroll_top().item_ix;

        let mut col = div()
            .id("reader-sidebar")
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .text_color(gpui::white())
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll);

        if self.outline_entries.is_empty() {
            col = col.child("No contents");
        } else {
            col = col.child("Contents");
            for (i, entry) in self.outline_entries.iter().enumerate() {
                let indent = 8.0 + entry.level as f32 * 16.0;
                let row = div()
                    .id(format!("outline-{i}"))
                    .pl(px(indent))
                    .child(entry.title.clone());
                col = if let Some(page) = entry.page {
                    let row = row
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.scroll_to_page(page as usize, cx);
                        }));
                    col.child(row)
                } else {
                    col.child(row.text_color(gpui::rgb(0x888888)))
                };
            }
        }

        col = col.child("Pages");
        let count = doc.page_count();
        if count > 0 {
            let start = top.saturating_sub(2);
            let end = (top + 10).min(count - 1);
            for ix in start..=end {
                // Defer thumbnail rasterization until the current page's
                // main bitmap has landed (first-paint contention).
                let top_ready =
                    self.pages.contains_key(&top) || self.tiles.keys().any(|(p, _, _)| *p == top);
                if top_ready {
                    self.ensure_thumb(ix, cx);
                }
                let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
                    continue;
                };
                let thumb_h = THUMB_WIDTH * (pt_h / pt_w.max(1.0));
                let thumb: AnyElement = match self.thumbs.get(&ix) {
                    Some(image) => img(image.clone())
                        .w(px(THUMB_WIDTH))
                        .h(px(thumb_h))
                        .into_any(),
                    None => div()
                        .w(px(THUMB_WIDTH))
                        .h(px(thumb_h))
                        .bg(gpui::white())
                        .text_color(gpui::black())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(format!("{}", ix + 1))
                        .into_any(),
                };
                let row = div()
                    .id(format!("thumb-{ix}"))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(thumb)
                    .child(format!("Page {}", ix + 1));
                col = col.child(row.on_click(cx.listener(move |this, _, _, cx| {
                    this.scroll_to_page(ix, cx);
                })));
            }
        }
        col.into_any()
    }

    /// (want_scale, cap_scale, needs_tiles) for a page at the current width.
    fn scale_plan(&self, pt_w: f32, pt_h: f32, window: &Window) -> (f32, f32, bool) {
        let want = (self.page_width * window.scale_factor()) / pt_w.max(1.0);
        let cap = (hippo_pdf::MAX_PIXELS as f32 / (pt_w.max(1.0) * pt_h.max(1.0))).sqrt();
        (want, cap, want > cap)
    }

    /// Inclusive tile-index range intersecting the window (plus 1 tile of
    /// margin). `None` when the item has no laid-out bounds yet.
    fn visible_tile_plan(
        &self,
        ix: usize,
        pt_w: f32,
        pt_h: f32,
        scale: f32,
        window: &Window,
    ) -> Option<TilePlan> {
        let (cols, rows, tile_pt, _) = tile_grid(pt_w, pt_h, scale);
        let bounds = self.list.bounds_for_item(ix)?;
        let win = window.bounds();
        let x0 = f32::from(bounds.origin.x).max(f32::from(win.origin.x));
        let y0 = f32::from(bounds.origin.y).max(f32::from(win.origin.y));
        let x1 = (f32::from(bounds.origin.x) + f32::from(bounds.size.width))
            .min(f32::from(win.origin.x) + f32::from(win.size.width));
        let y1 = (f32::from(bounds.origin.y) + f32::from(bounds.size.height))
            .min(f32::from(win.origin.y) + f32::from(win.size.height));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let page_w = self.page_width;
        let disp = page_w / pt_w.max(1.0);
        let ox = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - page_w) / 2.0;
        let oy = f32::from(bounds.origin.y) + 16.0;
        let pt_x0 = ((x0 - ox) / disp).clamp(0.0, pt_w);
        let pt_y0 = ((y0 - oy) / disp).clamp(0.0, pt_h);
        let pt_x1 = ((x1 - ox) / disp).clamp(0.0, pt_w);
        let pt_y1 = ((y1 - oy) / disp).clamp(0.0, pt_h);
        let tx0 = ((pt_x0 / tile_pt).floor() as usize).saturating_sub(1);
        let ty0 = ((pt_y0 / tile_pt).floor() as usize).saturating_sub(1);
        let tx1 = (((pt_x1 / tile_pt).ceil() as usize).saturating_sub(1) + 1).min(cols - 1);
        let ty1 = (((pt_y1 / tile_pt).ceil() as usize).saturating_sub(1) + 1).min(rows - 1);
        Some(TilePlan {
            scale,
            tile_pt,
            range: (tx0, tx1.max(tx0), ty0, ty1.max(ty0)),
        })
    }

    fn ensure_tiles(
        &mut self,
        ix: usize,
        plan: &TilePlan,
        pt_w: f32,
        pt_h: f32,
        cx: &mut Context<Self>,
    ) {
        // Tiles render supersampled too; display slots stay at display
        // scale and the GPU downscales (see DEFAULT_SUPERSAMPLE).
        let scale = plan.scale * self.supersample;
        let tile_pt = plan.tile_pt;
        let LoadState::Ready(doc) = &self.state else {
            return;
        };
        let doc = doc.clone();
        let job_width = self.page_width;
        let (tx0, tx1, ty0, ty1) = plan.range;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let key = (ix, tx, ty);
                let sharp = self
                    .tiles_sharp_widths
                    .get(&key)
                    .is_some_and(|w| (w - job_width).abs() <= 1.0);
                if sharp || self.tiles_in_flight.contains(&key) || self.tiles_failed.contains(&key)
                {
                    continue;
                }
                let rect = hippo_pdf::TileRect {
                    x: tx as f32 * tile_pt,
                    y: ty as f32 * tile_pt,
                    width: tile_pt.min(pt_w - tx as f32 * tile_pt),
                    height: tile_pt.min(pt_h - ty as f32 * tile_pt),
                };
                self.tiles_in_flight.insert(key);
                let doc = doc.clone();
                cx.spawn(async move |this, cx| {
                    let rendered = cx
                        .background_executor()
                        .spawn(async move { doc.render_tile(ix as u32, rect, scale) })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.tiles_in_flight.remove(&key);
                        if (job_width - this.page_width).abs() > 1.0 {
                            return;
                        }
                        match rendered {
                            Ok(bmp) => match to_render_image(bmp) {
                                Some(image) => {
                                    this.tiles.insert(key, image);
                                    this.tiles_sharp_widths.insert(key, job_width);
                                }
                                None => {
                                    this.tiles_failed.insert(key);
                                }
                            },
                            Err(_) => {
                                this.tiles_failed.insert(key);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// Convert a window-space point to normalized page coords for `ix`,
    /// using the list item bounds (item is centered, py_4 = 16px top pad).
    fn norm_point(&self, ix: usize, pos: gpui::Point<gpui::Pixels>) -> Option<(f32, f32)> {
        let LoadState::Ready(doc) = &self.state else {
            return None;
        };
        let (pt_w, pt_h) = doc.page_dims().get(ix).copied()?;
        let bounds = self.list.bounds_for_item(ix)?;
        let page_w = self.page_width;
        let page_h = page_w * (pt_h / pt_w.max(1.0));
        let origin_x = f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - page_w) / 2.0;
        let origin_y = f32::from(bounds.origin.y) + 16.0;
        Some((
            ((f32::from(pos.x) - origin_x) / page_w).clamp(0.0, 1.0),
            ((f32::from(pos.y) - origin_y) / page_h).clamp(0.0, 1.0),
        ))
    }

    fn create_highlight(&mut self, cx: &mut Context<Self>) {
        let (Some(sel), Some(page)) = (self.sel_info.clone(), self.sel_page) else {
            self.mark_status = Some("Select text first".into());
            cx.notify();
            return;
        };
        let Some((store, doc_id)) = self.persist.clone() else {
            self.mark_status = Some("Open from the library to save marks".into());
            cx.notify();
            return;
        };
        let loc = hippo_core::TextLocator {
            document: doc_id,
            page: page as u32,
            quote: sel.quote.clone(),
            occurrence: sel.occurrence,
            char_range: None,
        };
        let result = store
            .lock()
            .map_err(|_| "store locked".to_string())
            .and_then(|mut g| {
                g.add_mark(&loc, hippo_core::MarkKind::Highlight, "yellow", 1.0, None)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(rec) => {
                self.marks.push((rec, sel.rects.clone()));
                self.mark_status = Some("Highlighted".into());
            }
            Err(e) => self.mark_status = Some(format!("Mark failed: {e}")),
        }
        cx.notify();
    }

    fn page_element(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let LoadState::Ready(doc) = &self.state else {
            return div().into_any();
        };
        let Some((pt_w, pt_h)) = doc.page_dims().get(ix).copied() else {
            return div().into_any();
        };
        let page_w = self.page_width;
        let page_h = page_w * (pt_h / pt_w.max(1.0));
        let (want_scale, _cap_scale, needs_tiles) = self.scale_plan(pt_w, pt_h, window);
        let mut stack = div().relative().w(px(page_w)).h(px(page_h));
        if needs_tiles {
            let disp = page_w / pt_w.max(1.0);
            match self.visible_tile_plan(ix, pt_w, pt_h, want_scale, window) {
                Some(plan) => {
                    self.ensure_tiles(ix, &plan, pt_w, pt_h, cx);
                    let tile_pt_w = plan.tile_pt;
                    let tile_pt_h = plan.tile_pt;
                    let (tx0, tx1, ty0, ty1) = plan.range;
                    for ty in ty0..=ty1 {
                        for tx in tx0..=tx1 {
                            let tw = tile_pt_w.min(pt_w - tx as f32 * tile_pt_w);
                            let th = tile_pt_h.min(pt_h - ty as f32 * tile_pt_h);
                            let tile_el: AnyElement = match self.tiles.get(&(ix, tx, ty)) {
                                Some(image) => img(image.clone())
                                    .w(px(tw * disp))
                                    .h(px(th * disp))
                                    .into_any(),
                                None => div()
                                    .w(px(tw * disp))
                                    .h(px(th * disp))
                                    .bg(gpui::white())
                                    .into_any(),
                            };
                            stack = stack.child(
                                div()
                                    .absolute()
                                    .left(px(tx as f32 * tile_pt_w * disp))
                                    .top(px(ty as f32 * tile_pt_h * disp))
                                    .child(tile_el),
                            );
                        }
                    }
                }
                None => {
                    stack = stack.child(div().w(px(page_w)).h(px(page_h)).bg(gpui::white()));
                }
            }
        } else {
            self.ensure_render(ix, window, cx);
            let inner: AnyElement = match self.pages.get(&ix) {
                Some(image) => img(image.clone()).w(px(page_w)).h(px(page_h)).into_any(),
                None => div()
                    .w(px(page_w))
                    .h(px(page_h))
                    .bg(gpui::white())
                    .text_color(gpui::black())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if self.failed.contains(&ix) {
                        format!("Page {} could not be rendered", ix + 1)
                    } else {
                        format!("Page {}", ix + 1)
                    })
                    .into_any(),
            };
            stack = stack.child(inner);
        }
        stack = stack
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(p) = this.norm_point(ix, event.position) {
                        this.sel_page = Some(ix);
                        this.sel_anchor = Some(p);
                        this.sel_current = Some(p);
                        this.sel_info = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && this.sel_page == Some(ix)
                    && let Some(p) = this.norm_point(ix, event.position)
                {
                    this.sel_current = Some(p);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _, cx| {
                    if this.sel_page == Some(ix) {
                        if let (Some(a), Some(b)) = (this.sel_anchor, this.sel_current) {
                            let dragged = (a.0 - b.0).abs().max((a.1 - b.1).abs()) > 0.002;
                            this.sel_info = if dragged {
                                match &this.state {
                                    LoadState::Ready(doc) => doc.select(ix as u32, a, b),
                                    _ => None,
                                }
                            } else {
                                None
                            };
                        }
                        this.sel_anchor = None;
                        this.sel_current = None;
                        cx.notify();
                    }
                }),
            );
        for (hit_i, hit) in self.find_hits.iter().enumerate() {
            if hit.page != ix {
                continue;
            }
            let current = hit_i == self.find_index;
            for rect in &hit.rects {
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(rect.x * page_w))
                        .top(px(rect.y * page_h))
                        .w(px(rect.w * page_w))
                        .h(px(rect.h * page_h))
                        .bg(if current {
                            gpui::hsla(0.12, 1.0, 0.55, 0.55)
                        } else {
                            gpui::hsla(0.16, 1.0, 0.65, 0.35)
                        }),
                );
            }
        }
        // Persisted marks overlay (rects resolved at load/add time).
        for (rec, rects) in &self.marks {
            if rec.page != ix as u32 {
                continue;
            }
            let color = match rec.color.as_str() {
                "red" => gpui::hsla(0.0, 1.0, 0.6, 0.35),
                "green" => gpui::hsla(0.33, 1.0, 0.6, 0.35),
                "blue" => gpui::hsla(0.58, 0.9, 0.65, 0.35),
                _ => gpui::hsla(0.16, 1.0, 0.6, 0.35),
            };
            for rect in rects {
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(rect.x * page_w))
                        .top(px(rect.y * page_h))
                        .w(px(rect.w * page_w))
                        .h(px(rect.h * page_h))
                        .bg(color),
                );
            }
        }
        // Selection overlay: live drag bbox, then resolved quote rects.
        if self.sel_page == Some(ix) {
            if let Some(sel) = &self.sel_info {
                for rect in &sel.rects {
                    stack = stack.child(
                        div()
                            .absolute()
                            .left(px(rect.x * page_w))
                            .top(px(rect.y * page_h))
                            .w(px(rect.w * page_w))
                            .h(px(rect.h * page_h))
                            .bg(gpui::hsla(0.58, 0.8, 0.6, 0.35)),
                    );
                }
            } else if let (Some(a), Some(b)) = (self.sel_anchor, self.sel_current) {
                let x = a.0.min(b.0);
                let y = a.1.min(b.1);
                stack = stack.child(
                    div()
                        .absolute()
                        .left(px(x * page_w))
                        .top(px(y * page_h))
                        .w(px((a.0 - b.0).abs() * page_w))
                        .h(px((a.1 - b.1).abs() * page_h))
                        .bg(gpui::hsla(0.58, 0.8, 0.6, 0.25)),
                );
            }
        }
        div()
            .w_full()
            .flex()
            .justify_center()
            .py_4()
            .child(stack)
            .into_any()
    }
}

fn to_render_image(bmp: RawBitmap) -> Option<Arc<RenderImage>> {
    let buf = RgbaImage::from_raw(bmp.width, bmp.height, bmp.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buf)])))
}

impl Render for ReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            LoadState::Loading => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(gpui::white())
                .child("Loading PDF...")
                .into_any(),
            LoadState::Locked => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(gpui::white())
                .child("Password required")
                .into_any(),
            LoadState::Failed(msg) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(gpui::white())
                .child(msg.clone())
                .into_any(),
            LoadState::Ready(_) => {
                let want_w = self.column_width(window);
                if (want_w - self.page_width).abs() > 1.0 {
                    // Width changed: keep stale bitmaps stretched on screen
                    // (stale-while-revalidate); sharp_widths mismatch makes
                    // ensure_render issue fresh jobs at the new width.
                    self.in_flight.clear();
                    self.failed.clear();
                    self.tiles_in_flight.clear();
                    self.tiles_failed.clear();
                    self.page_width = want_w;
                    self.list.remeasure();
                }
                // Evict textures outside the keep range (frees GPU atlas).
                let top = self.list.logical_scroll_top().item_ix;
                let lo = top.saturating_sub(KEEP_ABOVE);
                let hi = top + KEEP_BELOW;
                let evict: Vec<usize> = self
                    .pages
                    .keys()
                    .copied()
                    .filter(|&ix| !(lo..=hi).contains(&ix))
                    .collect();
                for ix in evict {
                    if let Some(img) = self.pages.remove(&ix) {
                        let _ = window.drop_image(img);
                    }
                    self.sharp_widths.remove(&ix);
                }

                // Evict tiles for pages outside the keep range.
                let tile_evict: Vec<(usize, usize, usize)> = self
                    .tiles
                    .keys()
                    .copied()
                    .filter(|&(page, _, _)| !(lo..=hi).contains(&page))
                    .collect();
                for key in tile_evict {
                    if let Some(img) = self.tiles.remove(&key) {
                        let _ = window.drop_image(img);
                    }
                    self.tiles_sharp_widths.remove(&key);
                }

                // Evict thumbnails outside the sidebar window.
                let tlo = top.saturating_sub(2);
                let thi = top + 10;
                let thumb_evict: Vec<usize> = self
                    .thumbs
                    .keys()
                    .copied()
                    .filter(|&ix| !(tlo..=thi).contains(&ix))
                    .collect();
                for ix in thumb_evict {
                    if let Some(img) = self.thumbs.remove(&ix) {
                        let _ = window.drop_image(img);
                    }
                }

                if self.last_saved_page != Some(top) {
                    self.last_saved_page = Some(top);
                    self.persist_state(top);
                }

                let sidebar = self.sidebar(cx);
                let weak = cx.weak_entity();
                let list_state = self.list.clone();
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                        let ks = &event.keystroke;
                        let modified = ks.modifiers.control || ks.modifiers.platform;
                        if this.find_open {
                            match ks.key.as_str() {
                                "escape" => {
                                    this.find_open = false;
                                    this.find_hits.clear();
                                    this.find_index = 0;
                                    this.find_gen.fetch_add(1, Ordering::SeqCst);
                                    this.find_searching = false;
                                    cx.notify();
                                }
                                "enter" => {
                                    let delta = if ks.modifiers.shift { -1 } else { 1 };
                                    this.find_step(delta, cx);
                                }
                                "backspace" => {
                                    if this.find_query.pop().is_some() {
                                        this.schedule_find(cx);
                                    }
                                }
                                _ => {
                                    if !modified && let Some(chars) = &ks.key_char {
                                        this.find_query.push_str(chars);
                                        this.schedule_find(cx);
                                    }
                                }
                            }
                            return;
                        }
                        if !modified && ks.key == "escape" && this.sel_info.is_some() {
                            this.sel_info = None;
                            this.sel_page = None;
                            cx.notify();
                            return;
                        }
                        if modified {
                            match ks.key.as_str() {
                                "=" | "+" => {
                                    let z = this.zoom * 1.25;
                                    this.set_zoom(z, cx);
                                }
                                "-" | "_" => {
                                    let z = this.zoom / 1.25;
                                    this.set_zoom(z, cx);
                                }
                                "0" => this.set_zoom(1.0, cx),
                                "f" => {
                                    this.find_open = true;
                                    cx.notify();
                                }
                                "c" => {
                                    if let Some(sel) = &this.sel_info {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            sel.text.clone(),
                                        ));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }))
                    .child(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .text_color(gpui::white())
                                    .child(
                                        div()
                                            .id("zoom-out")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let z = this.zoom / 1.25;
                                                this.set_zoom(z, cx);
                                            }))
                                            .child("−"),
                                    )
                                    .child(format!("{:.0}%", self.zoom * 100.0))
                                    .child(
                                        div()
                                            .id("zoom-in")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let z = this.zoom * 1.25;
                                                this.set_zoom(z, cx);
                                            }))
                                            .child("+"),
                                    )
                                    .child(
                                        div()
                                            .id("zoom-reset")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_zoom(1.0, cx);
                                            }))
                                            .child("Fit"),
                                    )
                                    .child(
                                        div()
                                            .id("find-open")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.find_open = true;
                                                cx.notify();
                                            }))
                                            .child("Find"),
                                    )
                                    .child(
                                        div()
                                            .id("mark-highlight")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.create_highlight(cx);
                                            }))
                                            .child("Highlight"),
                                    )
                                    .child(
                                        div()
                                            .text_color(gpui::rgb(0x888888))
                                            .child(self.mark_status.clone().unwrap_or_default()),
                                    ),
                            )
                            .child(if self.find_open {
                                let count_text = if self.find_searching {
                                    "Searching…".to_string()
                                } else if self.find_hits.is_empty() {
                                    "No results".to_string()
                                } else {
                                    format!("{} / {}", self.find_index + 1, self.find_hits.len())
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .text_color(gpui::white())
                                    .child("Find:")
                                    .child(
                                        div()
                                            .min_w(px(200.0))
                                            .px_2()
                                            .bg(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                                            .child(self.find_query.clone()),
                                    )
                                    .child(count_text)
                                    .child(
                                        div()
                                            .id("find-prev")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.find_step(-1, cx);
                                            }))
                                            .child("Prev"),
                                    )
                                    .child(
                                        div()
                                            .id("find-next")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.find_step(1, cx);
                                            }))
                                            .child("Next"),
                                    )
                                    .child(
                                        div()
                                            .id("find-close")
                                            .cursor_pointer()
                                            .px_2()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.find_open = false;
                                                this.find_hits.clear();
                                                this.find_index = 0;
                                                this.find_gen.fetch_add(1, Ordering::SeqCst);
                                                this.find_searching = false;
                                                cx.notify();
                                            }))
                                            .child("Close"),
                                    )
                                    .into_any()
                            } else {
                                div().into_any()
                            })
                            .child(
                                list(list_state, move |ix, window, cx| {
                                    weak.update(cx, |this, cx| this.page_element(ix, window, cx))
                                        .unwrap_or_else(|_| div().into_any())
                                })
                                .flex_1(),
                            ),
                    )
                    .into_any()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tile_grid;

    #[test]
    fn grid_covers_page_at_scale() {
        // 2880x2160pt at scale 2.0 -> 256pt tiles -> 12x9 grid (last tile clamps).
        let (cols, rows, tw, th) = tile_grid(2880.0, 2160.0, 2.0);
        assert_eq!((cols, rows), (12, 9));
        assert_eq!((tw, th), (256.0, 256.0));
        assert!((cols as f32 * tw) >= 2880.0);
    }

    #[test]
    fn grid_single_tile_when_page_small() {
        let (cols, rows, _, _) = tile_grid(612.0, 792.0, 1.0);
        assert_eq!((cols, rows), (2, 2)); // 512pt tiles at scale 1
    }
}
