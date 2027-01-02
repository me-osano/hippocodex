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
    img, list, px, svg,
};
use hippo_core::NormRect;
use hippo_pdf::{PdfDocument, PdfError, RawBitmap, SelectionInfo};

use crate::theme;
use crate::tooltip::TipExt;
use image::{Frame, RgbaImage};

const COLUMN_MARGIN: f32 = 48.0;
/// Horizontal gap between the two pages of a spread.
const SPREAD_GAP: f32 = 12.0;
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

mod find;
mod page;
mod rendering;
mod sidebar;

enum LoadState {
    Loading,
    Ready(Arc<PdfDocument>),
    Locked,
    Failed(String),
}

pub struct ReaderView {
    /// File this view was opened from (blob path in library mode, the
    /// original path for direct opens) — the print path's input.
    source_path: PathBuf,
    state: LoadState,
    focus: FocusHandle,
    /// Multiplier on the fit-width column width (1.0 = fit).
    zoom: f32,
    /// Two-page spread: list items are page pairs instead of single pages.
    spread: bool,
    /// Focus mode: the app shell hides titlebar/sidebar while set (the
    /// shell mirrors this flag, Tauri parity).
    focus_mode: bool,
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
        Self::new_with_persistence(path, None, None, None, None, cx)
    }

    pub fn new_with_persistence(
        path: PathBuf,
        persist: Option<(
            Arc<std::sync::Mutex<hippo_store::Store>>,
            hippo_core::DocumentId,
        )>,
        initial_page: Option<usize>,
        avail_width: Option<f32>,
        // Supersample override from app settings; `None` = env/default.
        supersample_override: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Self {
        let source_path = path.clone();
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
                    this.list.reset(this.item_count(count));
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
                            this.list.scroll_to_reveal_item(this.to_item(p));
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
            source_path,
            state: LoadState::Loading,
            focus: cx.focus_handle(),
            zoom: 1.0,
            spread: false,
            focus_mode: false,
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
            supersample: supersample_override.unwrap_or_else(supersample),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn focus_mode(&self) -> bool {
        self.focus_mode
    }

    pub fn set_focus_mode(&mut self, on: bool) {
        self.focus_mode = on;
    }

    /// Print the whole document via the OS spooler (`hippo-print`); the
    /// job runs off-thread and the outcome lands in `mark_status`.
    pub(super) fn print_document(&mut self, cx: &mut Context<Self>) {
        let path = self.source_path.clone();
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        self.mark_status = Some(format!("Printing {title}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { hippo_print::print_pdf(&path, &title, None) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mark_status = Some(match result {
                    Ok(()) => "Sent to printer".into(),
                    Err(e) => format!("Print failed: {e}"),
                });
                cx.notify();
            });
        })
        .detach();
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
            self.persist_state(self.top_page());
            cx.notify();
        }
    }

    /// List items for a document: one per page, or one per spread pair.
    fn item_count(&self, pages: usize) -> usize {
        if self.spread {
            pages.div_ceil(2)
        } else {
            pages
        }
    }

    /// Page index -> list item index (spread-aware).
    fn to_item(&self, page: usize) -> usize {
        if self.spread { page / 2 } else { page }
    }

    /// First visible page (page space, regardless of spread mode).
    fn top_page(&self) -> usize {
        let ix = self.list.logical_scroll_top().item_ix;
        if self.spread { ix * 2 } else { ix }
    }

    fn set_spread(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.spread == on {
            return;
        }
        let top = self.top_page();
        self.spread = on;
        if let LoadState::Ready(doc) = &self.state {
            self.list.reset(self.item_count(doc.page_count()));
            self.list.scroll_to_reveal_item(self.to_item(top));
        }
        // Force fresh rasters at the new per-page width (render loop also
        // remeasures on width change; zeroing makes the intent explicit).
        self.page_width = 0.0;
        self.in_flight.clear();
        cx.notify();
    }

    fn column_width(&self, window: &Window) -> f32 {
        let avail = self
            .avail_width
            .unwrap_or(f32::from(window.bounds().size.width));
        // Fill the available main width (minus our own sidebar + margins).
        // In spread mode this is the pair width; page_width is per page.
        let total = (avail - SIDEBAR_WIDTH - COLUMN_MARGIN).max(200.0) * self.zoom;
        if self.spread {
            ((total - SPREAD_GAP) / 2.0).max(80.0)
        } else {
            total
        }
    }

    pub fn set_avail_width(&mut self, w: f32, cx: &mut Context<Self>) {
        if self.avail_width.is_none_or(|old| (old - w).abs() > 1.0) {
            self.avail_width = Some(w);
            cx.notify();
        }
    }
}

impl Render for ReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            LoadState::Loading => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme().text)
                .child("Loading PDF...")
                .into_any(),
            LoadState::Locked => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme().text)
                .child("Password required")
                .into_any(),
            LoadState::Failed(msg) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme().text)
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
                let top = self.top_page();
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
                        if !modified
                            && ks.key == "escape"
                            && this.focus_mode
                            && this.sel_info.is_none()
                        {
                            this.focus_mode = false;
                            cx.notify();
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
                                "f" if !ks.modifiers.shift => {
                                    this.find_open = true;
                                    cx.notify();
                                }
                                "p" => this.print_document(cx),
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
                                    .text_color(theme().text)
                                    .child(
                                        div()
                                            .id("zoom-out")
                                            .cursor_pointer()
                                            .px_2()
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Zoom out", "Ctrl+-")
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
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Zoom in", "Ctrl+=")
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
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Reset zoom to 100%", "Ctrl+0")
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
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Find in document", "Ctrl+F")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.find_open = true;
                                                cx.notify();
                                            }))
                                            .child("Find"),
                                    )
                                    .child(
                                        div()
                                            .id("spread-toggle")
                                            .cursor_pointer()
                                            .px_2()
                                            .rounded_md()
                                            .bg(if self.spread {
                                                theme().overlay(0.18)
                                            } else {
                                                theme().overlay(0.0)
                                            })
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip("Two-page spread")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let on = !this.spread;
                                                this.set_spread(on, cx);
                                            }))
                                            .child(if self.spread { "1-page" } else { "2-page" }),
                                    )
                                    .child(
                                        div()
                                            .id("reader-focus")
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(if self.focus_mode {
                                                theme().overlay(0.18)
                                            } else {
                                                theme().overlay(0.0)
                                            })
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint(
                                                if self.focus_mode {
                                                    "Exit focus mode"
                                                } else {
                                                    "Enter focus mode"
                                                },
                                                "Ctrl+Shift+F",
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.focus_mode = !this.focus_mode;
                                                cx.notify();
                                            }))
                                            .child(
                                                svg()
                                                    .path(crate::icons::icon("focus"))
                                                    .w(px(16.0))
                                                    .h(px(16.0))
                                                    .text_color(theme().text),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("print-doc")
                                            .cursor_pointer()
                                            .px_2()
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip_with_hint("Print whole document", "Ctrl+P")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.print_document(cx);
                                            }))
                                            .child("Print"),
                                    )
                                    .child(
                                        div()
                                            .id("mark-highlight")
                                            .cursor_pointer()
                                            .px_2()
                                            .rounded_md()
                                            .hover(|s| s.bg(theme().overlay(0.10)))
                                            .tip("Highlight selection")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.create_highlight(cx);
                                            }))
                                            .child("Highlight"),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme().muted)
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
                                    .text_color(theme().text)
                                    .child("Find:")
                                    .child(
                                        div()
                                            .min_w(px(200.0))
                                            .px_2()
                                            .bg(theme().overlay(0.12))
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
                                    weak.update(cx, |this, cx| {
                                        if this.spread {
                                            this.spread_element(ix, window, cx)
                                        } else {
                                            this.page_element(ix, window, cx)
                                        }
                                    })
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
