//! Application shell (Hippocodex v1 pattern, fresh GPUI code): custom
//! titlebar (brand sidebar-toggle, tab strip, search trigger), collapsible
//! sidebar (icon rail when closed, resizable panel when open, persisted
//! open/width), and tabbed library/reader/notes views. The store is opened
//! once (`Arc<Mutex<Store>>`, shared with `ReaderView` for reading-state
//! persistence). Single-instance forwarding lives in `single_instance`;
//! Windows named pipes are owed at packaging time.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ExternalPaths, FocusHandle, ImageSource, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Render, Resource,
    ScrollHandle, Window, div, img, px, svg,
};
use hippo_core::{DocumentId, SearchHit};
use hippo_store::{DocumentRecord, Store, WorkspaceRegistry};

use crate::reader::ReaderView;
use crate::theme;

/// Inline SVG icon element (currentColor inherits the div's text color).
mod actions;
mod home;
mod library;
mod notes;
mod palette;
mod search_input;
mod settings;
mod sidebar;
mod titlebar;
mod util;

pub use util::workspace_dir;

#[derive(Clone, Debug, PartialEq)]
enum TabKind {
    Home,
    Library,
    NotesWorkspace,
    Document(DocumentId),
    Note(i64),
    Direct(PathBuf),
}

struct TabManager {
    entries: Vec<Tab>,
    active: usize,
    next_id: u64,
}

impl TabManager {
    fn new() -> Self {
        Self {
            entries: vec![
                Tab {
                    id: 0,
                    label: "Home".into(),
                    kind: TabKind::Home,
                    view: TabView::Home,
                    pinned: false,
                },
                Tab {
                    id: 1,
                    label: "Library".into(),
                    kind: TabKind::Library,
                    view: TabView::Home,
                    pinned: false,
                },
            ],
            active: 0,
            next_id: 2,
        }
    }

    fn pinned_count(&self) -> usize {
        self.entries
            .iter()
            .skip(PERMANENT_TABS)
            .take_while(|tab| tab.pinned)
            .count()
    }

    fn move_entry(&mut self, from: usize, to: usize) {
        if from == to || from >= self.entries.len() || to >= self.entries.len() {
            return;
        }
        let active_id = self.entries[self.active].id;
        let tab = self.entries.remove(from);
        self.entries.insert(to, tab);
        self.active = self
            .entries
            .iter()
            .position(|tab| tab.id == active_id)
            .unwrap_or(0);
    }

    fn pin(&mut self, idx: usize) -> bool {
        if idx < PERMANENT_TABS
            || idx >= self.entries.len()
            || self.entries[idx].pinned
            || self.pinned_count() >= MAX_PINNED
        {
            return false;
        }
        let to = PERMANENT_TABS + self.pinned_count();
        self.move_entry(idx, to);
        self.entries[to].pinned = true;
        true
    }

    fn unpin(&mut self, idx: usize) -> bool {
        if idx < PERMANENT_TABS || idx >= self.entries.len() || !self.entries[idx].pinned {
            return false;
        }
        let to = PERMANENT_TABS + self.pinned_count() - 1;
        self.move_entry(idx, to);
        self.entries[to].pinned = false;
        true
    }

    fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

impl std::ops::Deref for TabManager {
    type Target = Vec<Tab>;

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl std::ops::DerefMut for TabManager {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

#[derive(Clone)]
enum TabView {
    Home,
    Reader(gpui::Entity<ReaderView>),
    Notes(gpui::Entity<crate::notes_view::NotesView>),
    NotesWorkspace(gpui::Entity<notes::NotesWorkspace>),
}

struct Tab {
    id: u64,
    label: String,
    kind: TabKind,
    view: TabView,
    /// Pinned tabs sit in a fixed segment right after Home/Library,
    /// narrow and always in view (Kitab pattern).
    pinned: bool,
}

/// A closed tab remembered for Ctrl+Shift+T reopen.
#[derive(Clone)]
struct ClosedTab {
    kind: TabKind,
    pinned: bool,
}

/// The open tab context menu: anchored at a window-space point, keyed by
/// tab id (indices shift as tabs move).
struct TabMenu {
    tab_id: u64,
    x: f32,
    y: f32,
}

#[derive(Clone)]
struct AppNotification {
    id: u64,
    message: String,
    is_error: bool,
    created_at: std::time::Instant,
}

/// Most tabs that can be pinned at once (Kitab's MAX_PINNED).
const MAX_PINNED: usize = 3;
const MAX_RECENT_NOTIFICATIONS: usize = 8;
/// How many closed tabs Ctrl+Shift+T can walk back through.
const CLOSED_MAX: usize = 20;
/// Fixed width of a pinned tab.
const PIN_TAB_W: f32 = 120.0;
/// Label width of a regular tab in the scrolling strip.
const TAB_LABEL_W: f32 = 170.0;
/// Home/Library occupy the first two slots and are permanent.
const PERMANENT_TABS: usize = 2;

#[derive(Clone, Debug)]
enum PaletteAction {
    GoLibrary,
    GoTrash,
    GoNotes,
    ToggleSidebar,
    ImportFiles,
    NewNote,
    OpenSettings,
    OpenDocument(DocumentId),
    OpenNote(i64),
    ActivateTab(usize),
    TogglePinActive,
    ReopenClosedTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibrarySort {
    Recent,
    Title,
    Pages,
    Size,
}

enum LibraryConfirm {
    Trash(Vec<DocumentId>),
    DeleteForever(Vec<DocumentId>),
    EmptyTrash(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Reading,
    Workspaces,
    Shortcuts,
    App,
    About,
}

struct PaletteItem {
    label: String,
    section: &'static str,
    action: PaletteAction,
}

pub struct AppView {
    store: Arc<Mutex<Store>>,
    workspace: PathBuf,
    registry: WorkspaceRegistry,
    ws_menu_open: bool,
    ws_creating: bool,
    ws_name_input: String,
    palette_open: bool,
    palette_query: String,
    palette_index: usize,
    settings_open: bool,
    notifications_open: bool,
    notifications: Vec<AppNotification>,
    next_notification_id: u64,
    settings_tab: SettingsTab,
    settings_scroll: ScrollHandle,
    ui_font: String,
    pdf_supersample: f32,
    _instance: Option<crate::single_instance::InstanceHandle>,
    tabs: TabManager,
    sidebar_open: bool,
    sidebar_width: f32,
    resize_drag: Option<(f32, f32)>, // (start_x, start_width)
    library_trash: bool,
    library_sort: LibrarySort,
    library_grid: bool,
    library_selected: Option<DocumentId>,
    library_checked: std::collections::HashSet<DocumentId>,
    library_rename: Option<DocumentId>,
    library_rename_draft: String,
    library_confirm: Option<LibraryConfirm>,
    docs: Vec<DocumentRecord>,
    notes_list: Vec<hippo_store::NoteSummary>,
    query: String,
    query_cursor: usize,
    query_anchor: Option<usize>,
    query_marked_range: Option<std::ops::Range<usize>>,
    query_geometry: Rc<RefCell<Option<search_input::SearchGeometry>>>,
    search_mouse_selecting: bool,
    search_generation: Arc<AtomicU64>,
    hits: Vec<SearchHit>,
    note_hits: Vec<hippo_store::NoteHit>,
    list_scroll: ScrollHandle,
    home_scroll: ScrollHandle,
    focus: FocusHandle,
    /// Library search field's own focus handle (see NotesWorkspace:
    /// sharing `focus` with the app root breaks keydown dispatch to
    /// the search field's on_key_down).
    pub(super) query_focus: FocusHandle,
    status: Option<String>,
    /// Last watched-folder poll (60 s cadence, driven from render).
    last_watch_poll: Option<std::time::Instant>,
    /// Horizontal scroll state of the unpinned tab strip.
    tab_scroll: ScrollHandle,
    /// Closed tabs available for Ctrl+Shift+T (last closed last).
    closed_tabs: Vec<ClosedTab>,
    /// Open tab context menu, if any.
    tab_menu: Option<TabMenu>,
    /// Notes focus mode: shell chrome (titlebar/sidebar) hidden. The
    /// editor entity owns the flag; this mirrors it for layout, and
    /// switching/closing the tab exits (Tauri parity).
    focus_mode: bool,
    focus_tab_id: Option<u64>,
    /// True while restoring the previous session's tabs (session saves
    /// are suppressed so a half-restored list never overwrites the
    /// stored one).
    restoring_session: bool,
    /// A saved session exists and should be restored on the first frame
    /// (AppView::new has no window yet).
    pending_session_restore: bool,
}

const SIDEBAR_MIN: f32 = 180.0;
const SIDEBAR_MAX: f32 = 420.0;
const SIDEBAR_DEFAULT: f32 = 260.0;

impl AppView {
    pub fn new(
        workspace: PathBuf,
        initial_file: Option<PathBuf>,
        instance: Option<crate::single_instance::InstanceHandle>,
        window_width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Self {
        let registry = WorkspaceRegistry::load(&workspace).expect("load workspace registry");
        let store = Arc::new(Mutex::new(
            registry
                .open_active_store()
                .expect("open active workspace store"),
        ));
        let (sidebar_open, sidebar_width, ui_font, pdf_supersample) = {
            let guard = store.lock().expect("store poisoned");
            let open = guard
                .get_setting("ui.sidebar_open")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<bool>().ok())
                .unwrap_or(true);
            let width = guard
                .get_setting("ui.sidebar_width")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(SIDEBAR_DEFAULT)
                .clamp(SIDEBAR_MIN, SIDEBAR_MAX);
            let (ui_font, pdf_supersample) = settings::load_preferences(&guard);
            (open, width, ui_font, pdf_supersample)
        };
        let mut view = Self {
            store,
            workspace,
            registry,
            ws_menu_open: false,
            ws_creating: false,
            ws_name_input: String::new(),
            palette_open: false,
            palette_query: String::new(),
            palette_index: 0,
            settings_open: false,
            notifications_open: false,
            notifications: Vec::new(),
            next_notification_id: 0,
            settings_tab: SettingsTab::Appearance,
            settings_scroll: ScrollHandle::new(),
            ui_font,
            pdf_supersample,
            _instance: instance,
            tabs: TabManager::new(),
            sidebar_open,
            sidebar_width,
            resize_drag: None,
            library_trash: false,
            library_sort: LibrarySort::Recent,
            library_grid: false,
            library_selected: None,
            library_checked: std::collections::HashSet::new(),
            library_rename: None,
            library_rename_draft: String::new(),
            library_confirm: None,
            docs: Vec::new(),
            notes_list: Vec::new(),
            query: String::new(),
            query_cursor: 0,
            query_anchor: None,
            query_marked_range: None,
            query_geometry: Rc::new(RefCell::new(None)),
            search_mouse_selecting: false,
            search_generation: Arc::new(AtomicU64::new(0)),
            hits: Vec::new(),
            note_hits: Vec::new(),
            list_scroll: ScrollHandle::new(),
            home_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            query_focus: cx.focus_handle(),
            status: None,
            last_watch_poll: None,
            tab_scroll: ScrollHandle::new(),
            closed_tabs: Vec::new(),
            tab_menu: None,
            focus_mode: false,
            focus_tab_id: None,
            restoring_session: false,
            pending_session_restore: false,
        };
        view.refresh_docs(cx);
        view.pending_session_restore = view
            .store
            .lock()
            .ok()
            .and_then(|s| s.get_setting("session.tabs").ok().flatten())
            .is_some_and(|v| !v.is_empty());
        if let Some(path) = initial_file {
            let avail = window_width.map(|w| w - if sidebar_open { sidebar_width } else { 52.0 });
            // Managed-if-present (same semantics as `open_paths`): a file
            // already in the library opens its managed copy; otherwise an
            // ephemeral preview tab — never an implicit import.
            let managed: Option<(DocumentId, TabView, String)> = {
                let found = {
                    let store = view.store.lock().expect("store poisoned");
                    let blobs = hippo_store::BlobStore::new(store.blobs().root());
                    blobs
                        .hash_file(&path)
                        .ok()
                        .and_then(|h| store.document_by_hash(h).ok())
                        .flatten()
                };
                found.and_then(|rec| {
                    let store = view.store.lock().ok()?;
                    if util::is_pdf_name(&rec.display_name) {
                        let blob_path = store.blobs().path_for(rec.blob);
                        drop(store);
                        let reader = cx.new(|cx| {
                            ReaderView::new_with_persistence(
                                blob_path,
                                Some((view.store.clone(), rec.id)),
                                None,
                                avail,
                                Some(view.effective_supersample()),
                                cx,
                            )
                        });
                        Some((rec.id, TabView::Reader(reader), rec.display_name.clone()))
                    } else {
                        let bytes = store.blobs().read(rec.blob).ok()?;
                        drop(store);
                        let epdoc = util::ephemeral_document(&bytes, &rec.display_name)?;
                        let entity = cx.new(|cx| {
                            crate::notes_view::NotesView::new(
                                epdoc,
                                Some(rec.display_name.clone()),
                                None,
                                None,
                                0,
                                cx,
                            )
                        });
                        Some((rec.id, TabView::Notes(entity), rec.display_name.clone()))
                    }
                })
            };
            let (kind, label, tab_view) = match managed {
                Some((doc_id, tab_view, label)) => (TabKind::Document(doc_id), label, tab_view),
                None => {
                    let label = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Document".into());
                    let tab_view =
                        Self::direct_tab_view(&path, avail, Some(view.effective_supersample()), cx);
                    (TabKind::Direct(path), label, tab_view)
                }
            };
            let id = view.tabs.allocate_id();
            view.tabs.push(Tab {
                id,
                label,
                kind,
                view: tab_view,
                pinned: false,
            });
            view.tabs.active = view.tabs.len() - 1;
        }
        view
    }

    pub fn workspace(&self) -> &PathBuf {
        &self.workspace
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn persist_sidebar_settings(&self) {
        if let Ok(mut store) = self.store.lock() {
            let _ = store.set_setting(
                "ui.sidebar_open",
                if self.sidebar_open { "true" } else { "false" },
            );
            let _ = store.set_setting("ui.sidebar_width", &self.sidebar_width.to_string());
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_watched_folders(window, cx);
        if self.pending_session_restore {
            self.pending_session_restore = false;
            self.restore_session(window, cx);
        }
        // Focus-mode sync: the notes editor owns the flag, the shell
        // mirrors it to hide titlebar/sidebar.
        {
            let active_id = self.tabs[self.tabs.active].id;
            let surface_focus = match &self.tabs[self.tabs.active].view {
                TabView::Reader(e) => e.read(cx).focus_mode(),
                TabView::Notes(e) => e.read(cx).focus_mode(),
                TabView::NotesWorkspace(w) => w.read(cx).focus_mode(cx),
                _ => false,
            };
            if surface_focus && !self.focus_mode {
                self.focus_mode = true;
                self.focus_tab_id = Some(active_id);
            } else if self.focus_mode && self.focus_tab_id == Some(active_id) && !surface_focus {
                self.focus_mode = false;
                self.focus_tab_id = None;
            }
        }
        let weak = cx.weak_entity();
        let titlebar = if self.focus_mode {
            div().into_any()
        } else {
            self.render_titlebar(window, cx)
        };
        let sidebar = if self.focus_mode {
            div().into_any()
        } else {
            self.render_sidebar(cx)
        };
        let active_view = self.tabs[self.tabs.active].view.clone();
        let is_library_tab = self.tabs[self.tabs.active].kind == TabKind::Library;
        let body: AnyElement = match active_view {
            TabView::Home => {
                if is_library_tab {
                    self.render_library(cx)
                } else {
                    self.render_home(cx)
                }
            }

            TabView::Reader(view) => {
                let sidebar_w = if self.sidebar_open {
                    self.sidebar_width
                } else {
                    52.0
                };
                let avail = (f32::from(window.bounds().size.width) - sidebar_w).max(200.0);
                view.update(cx, |v, cx| v.set_avail_width(avail, cx));
                div().flex_1().min_w_0().child(view).into_any()
            }
            TabView::Notes(view) => div().flex_1().min_w_0().child(view).into_any(),
            TabView::NotesWorkspace(view) => div().flex_1().min_w_0().child(view).into_any(),
        };

        let palette_overlay: AnyElement = if self.palette_open {
            let items = self.filtered_palette_items();
            let sel = if items.is_empty() {
                0
            } else {
                self.palette_index.min(items.len() - 1)
            };
            let win_w = f32::from(window.bounds().size.width);
            let left = ((win_w - 560.0) / 2.0).max(8.0);
            let mut panel = div()
                .absolute()
                .top(px(64.0))
                .left(px(left))
                .w(px(560.0))
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(theme().overlay(0.12))
                .bg(theme().surface)
                .text_color(theme().text)
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme().overlay(0.10))
                        .child(if self.palette_query.is_empty() {
                            "Type a command or search…".to_string()
                        } else {
                            self.palette_query.clone()
                        }),
                );
            if items.is_empty() {
                panel = panel.child(div().px_2().py_1().child("No matching commands"));
            } else {
                let start = if sel < 8 { 0 } else { sel - 7 };
                for (gi, item) in items.iter().enumerate().skip(start).take(8) {
                    let action = item.action.clone();
                    let selected = gi == sel;
                    panel = panel.child(
                        div()
                            .id(format!("palette-item-{gi}"))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if selected {
                                theme().overlay(0.14)
                            } else {
                                theme().overlay(0.0)
                            })
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.palette_index != gi {
                                    this.palette_index = gi;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.execute_palette_action(action.clone(), window, cx);
                            }))
                            .child(div().flex_1().child(item.label.clone()))
                            .child(
                                div()
                                    .text_color(theme().muted)
                                    .child(item.section.to_string()),
                            ),
                    );
                }
            }
            panel.into_any()
        } else {
            div().into_any()
        };

        let settings_overlay = self.render_settings_overlay(window, cx);
        let tab_menu_overlay = self.render_tab_menu(window, cx);
        let notifications_overlay = self.render_notifications_overlay(window, cx);

        div()
            .id("app-root")
            .relative()
            .size_full()
            .font_family(self.ui_font.clone())
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if modified && ks.key == "k" {
                    if this.palette_open {
                        this.close_palette(cx);
                    } else {
                        this.open_palette(cx);
                        let f = this.focus.clone();
                        window.focus(&f, cx);
                    }
                    return;
                }
                if this.tab_menu.is_some() && ks.key == "escape" {
                    this.tab_menu = None;
                    cx.notify();
                    return;
                }
                if this.notifications_open {
                    if ks.key == "escape" {
                        this.notifications_open = false;
                        cx.notify();
                    }
                    return;
                }
                if this.palette_open {
                    match ks.key.as_str() {
                        "escape" => this.close_palette(cx),
                        "enter" => {
                            let items = this.filtered_palette_items();
                            if let Some(item) = items.get(this.palette_index) {
                                let action = item.action.clone();
                                this.execute_palette_action(action, window, cx);
                            }
                        }
                        "up" => {
                            let n = this.filtered_palette_items().len();
                            if n > 0 {
                                this.palette_index = (this.palette_index + n - 1) % n;
                            }
                            cx.notify();
                        }
                        "down" => {
                            let n = this.filtered_palette_items().len();
                            if n > 0 {
                                this.palette_index = (this.palette_index + 1) % n;
                            }
                            cx.notify();
                        }
                        "backspace" => {
                            if this.palette_query.pop().is_some() {
                                this.palette_index = 0;
                                cx.notify();
                            }
                        }
                        _ => {
                            if !modified && let Some(chars) = &ks.key_char {
                                this.palette_query.push_str(chars);
                                this.palette_index = 0;
                                cx.notify();
                            }
                        }
                    }
                    return;
                }
                if modified && ks.key == "," {
                    this.toggle_settings(window, cx);
                    return;
                }
                if this.settings_open && !this.ws_creating {
                    // Panel is modal-ish: swallow keys (Esc closes) so
                    // typing does not leak into library search behind it.
                    if ks.key == "escape" {
                        this.settings_open = false;
                        cx.notify();
                    }
                    return;
                }
                if modified && ks.key == "o" && !this.ws_creating {
                    this.open_document_action(window, cx);
                    return;
                }
                // Tab keys (Kitab bindings): Ctrl+W close, Ctrl+Tab /
                // Ctrl+PageDown cycle, Ctrl+Shift+T reopen closed.
                if modified && ks.key == "w" {
                    let idx = this.tabs.active;
                    if idx >= PERMANENT_TABS {
                        this.close_tab(idx, window, cx);
                    }
                    return;
                }
                if modified && ks.key == "tab" {
                    let delta = if ks.modifiers.shift { -1 } else { 1 };
                    this.cycle_tab(delta, window, cx);
                    return;
                }
                if modified && ks.key == "pagedown" {
                    this.cycle_tab(1, window, cx);
                    return;
                }
                if modified && ks.key == "pageup" {
                    this.cycle_tab(-1, window, cx);
                    return;
                }
                if modified && ks.key == "t" && ks.modifiers.shift {
                    this.reopen_closed_tab(window, cx);
                    return;
                }
                if modified && ks.key == "f" && ks.modifiers.shift {
                    this.toggle_focus_mode(window, cx);
                    return;
                }
                if this.ws_creating {
                    match ks.key.as_str() {
                        "escape" => {
                            this.ws_creating = false;
                            this.ws_name_input.clear();
                        }
                        "backspace" => {
                            this.ws_name_input.pop();
                        }
                        "enter" => {
                            let name = std::mem::take(&mut this.ws_name_input);
                            this.ws_creating = false;
                            this.create_workspace(name, window, cx);
                            return;
                        }
                        _ => {
                            if !modified && let Some(chars) = &ks.key_char {
                                this.ws_name_input.push_str(chars);
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                if let Some(doc_id) = this.library_rename {
                    match ks.key.as_str() {
                        "escape" => {
                            this.library_rename = None;
                            this.library_rename_draft.clear();
                        }
                        "backspace" => {
                            this.library_rename_draft.pop();
                        }
                        "enter" => {
                            let draft = std::mem::take(&mut this.library_rename_draft);
                            this.library_rename = None;
                            this.commit_library_rename(doc_id, &draft, cx);
                        }
                        _ => {
                            if !modified && let Some(chars) = &ks.key_char {
                                this.library_rename_draft.push_str(chars);
                            }
                        }
                    }
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.resize_drag {
                    let w = start_w + (f32::from(event.position.x) - start_x);
                    this.sidebar_width = w.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.resize_drag.take().is_some() {
                        this.persist_sidebar_settings();
                        cx.notify();
                    }
                }),
            )
            .on_drop({
                let weak = weak.clone();
                move |paths: &ExternalPaths, _, cx| {
                    let paths = paths.paths().to_vec();
                    let _ = weak.update_in(cx, |this, window, cx| {
                        // v1 semantics: drop one file to open it (no
                        // import); drop several to import them.
                        if paths.len() <= 1 {
                            this.open_paths(paths, window, cx);
                        } else {
                            this.import_paths(paths, window, cx);
                        }
                    });
                }
            })
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(sidebar)
                    .child(body),
            )
            .child(palette_overlay)
            .child(settings_overlay)
            .child(tab_menu_overlay)
            .child(notifications_overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, point, px};

    fn document_tab(id: u64, label: &str) -> Tab {
        Tab {
            id,
            label: label.into(),
            kind: TabKind::Direct(std::path::PathBuf::from(label)),
            view: TabView::Home,
            pinned: false,
        }
    }

    #[test]
    fn tab_manager_pins_and_unpins_without_changing_active_tab() {
        let mut manager = TabManager::new();
        manager.entries.push(document_tab(2, "one.pdf"));
        manager.entries.push(document_tab(3, "two.pdf"));
        manager.active = 3;

        assert!(manager.pin(3));
        assert_eq!(manager.pinned_count(), 1);
        assert_eq!(manager[manager.active].id, 3);
        assert_eq!(manager.entries[PERMANENT_TABS].id, 3);

        assert!(manager.unpin(PERMANENT_TABS));
        assert_eq!(manager.pinned_count(), 0);
        assert_eq!(manager[manager.active].id, 3);
    }

    #[test]
    fn tab_manager_enforces_pinned_limit() {
        let mut manager = TabManager::new();
        for (id, name) in [
            (2, "one.pdf"),
            (3, "two.pdf"),
            (4, "three.pdf"),
            (5, "four.pdf"),
        ] {
            manager.entries.push(document_tab(id, name));
        }

        assert!(manager.pin(2));
        assert!(manager.pin(3));
        assert!(manager.pin(4));
        assert_eq!(manager.pinned_count(), MAX_PINNED);
        assert!(!manager.pin(5));
    }

    #[test]
    fn tab_manager_keeps_permanent_tabs_fixed() {
        let mut manager = TabManager::new();
        manager.entries.push(document_tab(2, "one.pdf"));

        assert!(!manager.pin(0));
        assert!(!manager.pin(1));
        assert_eq!(manager.entries[0].kind, TabKind::Home);
        assert_eq!(manager.entries[1].kind, TabKind::Library);
    }

    #[gpui::test]
    fn library_search_accepts_input_on_permanent_library_tab(cx: &mut gpui::TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let workspace = std::env::temp_dir().join(format!(
            "hippo-library-search-ui-{}-{stamp}",
            std::process::id()
        ));
        let root = workspace.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let mut view = AppView::new(root, None, None, None, cx);
            view.tabs.active = 1;
            view.pending_session_restore = false;
            view
        });
        let matching_note_id = view.update(cx, |view, cx| {
            let matching_note_id = {
                let mut store = view.store.lock().unwrap();
                store
                    .import_bytes(
                        b"library-search-ui",
                        hippo_store::ImportMeta {
                            display_name: "needle-file.pdf".into(),
                            page_texts: vec![(0, "body contains needle".into())],
                            ..Default::default()
                        },
                    )
                    .unwrap();
                let matching = store
                    .create_note(None, Some("Matching note"), "{}", "needle note body")
                    .unwrap();
                store
                    .create_note(None, Some("Unrelated note"), "{}", "unrelated note body")
                    .unwrap();
                matching.id
            };
            view.refresh_docs(cx);
            matching_note_id
        });

        let bounds = cx
            .debug_bounds("library-search-input")
            .expect("search field is rendered");
        cx.simulate_click(
            point(bounds.left() + px(12.0), bounds.top() + px(12.0)),
            Modifiers::default(),
        );
        cx.simulate_input("needle");

        view.read_with(cx, |view, _| assert_eq!(view.query, "needle"));
        cx.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.hits.iter().any(|hit| hit.page == Some(0)));
            assert!(view.hits.iter().any(|hit| hit.page.is_none()));
            assert_eq!(view.note_hits.len(), 1);
            assert_eq!(view.note_hits[0].note_id, matching_note_id);
            assert_eq!(view.notes_list.len(), 2);
        });

        // Backspace/delete edit at the cursor (dedicated query focus
        // handle: sharing the app-root handle breaks keydown dispatch).
        cx.simulate_keystrokes("backspace");
        cx.simulate_keystrokes("left");
        cx.simulate_keystrokes("left");
        cx.simulate_keystrokes("delete");
        view.read_with(cx, |view, _| {
            assert_eq!(view.query, "neel");
            assert_eq!(view.query_cursor, 3);
        });

        drop(view);
        std::fs::remove_dir_all(workspace).unwrap();
    }

    #[gpui::test]
    fn library_lists_notes_and_opens_them_from_the_list(cx: &mut gpui::TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let workspace = std::env::temp_dir().join(format!(
            "hippo-library-notes-ui-{}-{stamp}",
            std::process::id()
        ));
        let root = workspace.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let mut view = AppView::new(root, None, None, None, cx);
            view.tabs.active = 1;
            view.pending_session_restore = false;
            view
        });
        let note_id = view.update(cx, |view, cx| {
            let mut doc = hippo_notes::Document::empty();
            doc.root.content = vec![hippo_notes::Node::paragraph("First line title")];
            doc.normalize_ids().unwrap();
            let body = serde_json::to_string(&doc.to_json()).unwrap();
            let note = view
                .store
                .lock()
                .unwrap()
                .create_note(None, Some("Old stored title"), &body, "Note excerpt")
                .unwrap();
            view.refresh_docs(cx);
            assert_eq!(
                view.notes_list[0].title.as_deref(),
                Some("First line title")
            );
            note.id
        });
        cx.run_until_parked();

        let bounds = cx
            .debug_bounds("library-note-row")
            .expect("note row is present in the library list");
        cx.simulate_click(
            point(bounds.left() + px(16.0), bounds.top() + px(16.0)),
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| {
            assert!(
                view.tabs
                    .iter()
                    .any(|tab| tab.kind == TabKind::Note(note_id))
            );
        });

        drop(view);
        std::fs::remove_dir_all(workspace).unwrap();
    }

    #[gpui::test]
    fn titlebar_search_and_window_controls_use_compact_widths(cx: &mut gpui::TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let workspace = std::env::temp_dir().join(format!(
            "hippo-titlebar-widths-{}-{stamp}",
            std::process::id()
        ));
        let root = workspace.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| AppView::new(root, None, None, None, cx));
        cx.run_until_parked();

        let search = cx
            .debug_bounds("title-search")
            .expect("search command toggle is rendered");
        let controls = cx
            .debug_bounds("window-controls")
            .expect("window actions are rendered");
        assert!(
            f32::from(search.size.width) < 130.0,
            "search width was {}",
            f32::from(search.size.width)
        );
        assert!(f32::from(controls.size.width) <= 126.0);

        drop(view);
        std::fs::remove_dir_all(workspace).unwrap();
    }
}
