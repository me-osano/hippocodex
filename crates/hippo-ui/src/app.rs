//! Application shell (Hippocodex v1 pattern, fresh GPUI code): custom
//! titlebar (brand sidebar-toggle, tab strip, search trigger), collapsible
//! sidebar (icon rail when closed, resizable panel when open, persisted
//! open/width), and tabbed library/reader/notes views. The store is opened
//! once (`Arc<Mutex<Store>>`, shared with `ReaderView` for reading-state
//! persistence). Single-instance forwarding lives in `single_instance`;
//! Windows named pipes are owed at packaging time.

use std::path::PathBuf;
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

/// Inline SVG icon element (currentColor inherits the div's text color).
fn icon_el(name: &str, size: f32) -> AnyElement {
    svg()
        .path(crate::icons::icon(name))
        .w(px(size))
        .h(px(size))
        .text_color(gpui::white())
        .into_any()
}

/// PNG doc-icon element via embedded asset resource (Kitab's proven form).
fn doc_icon_img(path: gpui::SharedString, size: f32) -> AnyElement {
    img(ImageSource::Resource(Resource::Embedded(path)))
        .size(px(size))
        .into_any()
}

pub fn workspace_dir() -> PathBuf {
    if let Ok(w) = std::env::var("HIPPO_WORKSPACE")
        && !w.is_empty()
    {
        return PathBuf::from(w);
    }
    PathBuf::from(".hippo-workspace")
}

#[derive(Clone, PartialEq)]
enum TabKind {
    Home,
    Library,
    Document(DocumentId),
    Note(i64),
    Direct(PathBuf),
}

#[derive(Clone)]
enum TabView {
    Home,
    Reader(gpui::Entity<ReaderView>),
    Notes(gpui::Entity<crate::notes_view::NotesView>),
}

struct Tab {
    id: u64,
    label: String,
    kind: TabKind,
    view: TabView,
}

#[derive(Clone, Debug)]
enum PaletteAction {
    GoLibrary,
    GoTrash,
    ToggleSidebar,
    ImportFiles,
    NewNote,
    OpenDocument(DocumentId),
    OpenNote(i64),
    ActivateTab(usize),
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
    _instance: Option<crate::single_instance::InstanceHandle>,
    tabs: Vec<Tab>,
    active: usize,
    next_tab_id: u64,
    sidebar_open: bool,
    sidebar_width: f32,
    resize_drag: Option<(f32, f32)>, // (start_x, start_width)
    library_trash: bool,
    docs: Vec<DocumentRecord>,
    notes_list: Vec<hippo_store::NoteRecord>,
    query: String,
    search_active: bool,
    hits: Vec<SearchHit>,
    list_scroll: ScrollHandle,
    home_scroll: ScrollHandle,
    focus: FocusHandle,
    status: Option<String>,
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
        let (sidebar_open, sidebar_width) = {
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
            (open, width)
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
            _instance: instance,
            tabs: vec![
                Tab {
                    id: 0,
                    label: "Home".into(),
                    kind: TabKind::Home,
                    view: TabView::Home,
                },
                Tab {
                    id: 1,
                    label: "Library".into(),
                    kind: TabKind::Library,
                    view: TabView::Home,
                },
            ],
            active: 0,
            next_tab_id: 2,
            sidebar_open,
            sidebar_width,
            resize_drag: None,
            library_trash: false,
            docs: Vec::new(),
            notes_list: Vec::new(),
            query: String::new(),
            search_active: false,
            hits: Vec::new(),
            list_scroll: ScrollHandle::new(),
            home_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            status: None,
        };
        view.refresh_docs();
        if let Some(path) = initial_file {
            let avail = window_width.map(|w| w - if sidebar_open { sidebar_width } else { 52.0 });
            let label = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Document".into());
            let tab_view = Self::direct_tab_view(&path, avail, cx);
            let id = view.next_tab_id;
            view.next_tab_id += 1;
            view.tabs.push(Tab {
                id,
                label,
                kind: TabKind::Direct(path),
                view: tab_view,
            });
            view.active = view.tabs.len() - 1;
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

    fn refresh_docs(&mut self) {
        if let Ok(store) = self.store.lock() {
            self.docs = store.list_documents(false).unwrap_or_default();
            self.notes_list = store.list_notes(None).unwrap_or_default();
        }
        if !self.query.is_empty() {
            self.run_search();
        }
    }

    fn run_search(&mut self) {
        if self.query.trim().is_empty() {
            self.hits.clear();
            return;
        }
        if let Ok(store) = self.store.lock() {
            match store.search(&self.query, 20) {
                Ok(hits) => self.hits = hits,
                Err(e) => {
                    self.hits.clear();
                    self.status = Some(format!("Search failed: {e}"));
                }
            }
        }
    }

    fn import_paths(
        &mut self,
        paths: Vec<PathBuf>,
        open_after: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (messages, ids) = cx
                .background_executor()
                .spawn(async move {
                    let mut msgs = Vec::new();
                    let mut ids = Vec::new();
                    for path in paths {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "document".into());
                        match import_one(&store, &path, name) {
                            Ok(rec) => {
                                msgs.push(format!("Imported {}", path.display()));
                                ids.push(rec.id);
                            }
                            Err(e) => msgs.push(format!("Failed {}: {e}", path.display())),
                        }
                    }
                    (msgs, ids)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.refresh_docs();
                this.status = Some(messages.join(" · "));
                if open_after {
                    for id in ids {
                        this.open_document(id, None, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prompt_import(&mut self, open_after: bool, window: &Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(if open_after {
                "Open documents".into()
            } else {
                "Import documents".into()
            }),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.import_paths(paths, open_after, window, cx);
                });
            }
        })
        .detach();
    }

    fn import_via_dialog(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.prompt_import(false, window, cx);
    }

    // ---- tabs ----

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.tabs[self.active].view {
            TabView::Home => window.focus(&self.focus, cx),
            TabView::Reader(v) => {
                let f = v.read(cx).focus_handle();
                window.focus(&f, cx);
            }
            TabView::Notes(v) => {
                let f = v.read(cx).focus_handle();
                window.focus(&f, cx);
            }
        }
    }

    fn activate_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active = idx;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() || matches!(self.tabs[idx].kind, TabKind::Home | TabKind::Library)
        {
            return; // Home/Library tabs are permanent
        }
        let tab = self.tabs.remove(idx);
        match &tab.view {
            TabView::Reader(v) => {
                let v = v.clone();
                v.update(cx, |view, _cx| view.release_all(window));
            }
            TabView::Notes(v) => {
                let v = v.clone();
                v.update(cx, |view, _cx| view.save_now());
            }
            TabView::Home => {}
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    fn open_document(
        &mut self,
        doc_id: DocumentId,
        initial_page: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| t.kind == TabKind::Document(doc_id))
        {
            self.activate_tab(idx, window, cx);
            return;
        }
        let Some(doc) = self.docs.iter().find(|d| d.id == doc_id).cloned() else {
            return;
        };
        if let Ok(mut store) = self.store.lock() {
            let _ = store.touch_opened(doc_id);
        }
        let view = if is_pdf_name(&doc.display_name) {
            let blob_path = {
                let store = self.store.lock().expect("store poisoned");
                store.blobs().path_for(doc.blob)
            };
            let avail = f32::from(window.bounds().size.width)
                - if self.sidebar_open {
                    self.sidebar_width
                } else {
                    52.0
                };
            let reader = cx.new(|cx| {
                ReaderView::new_with_persistence(
                    blob_path,
                    Some((self.store.clone(), doc_id)),
                    initial_page,
                    Some(avail),
                    cx,
                )
            });
            TabView::Reader(reader)
        } else {
            let bytes = {
                let store = self.store.lock().expect("store poisoned");
                match store.blobs().read(doc.blob) {
                    Ok(b) => b,
                    Err(e) => {
                        self.status = Some(format!("Could not read document: {e}"));
                        cx.notify();
                        return;
                    }
                }
            };
            match ephemeral_document(&bytes, &doc.display_name) {
                Some(epdoc) => {
                    let entity = cx.new(|cx| {
                        crate::notes_view::NotesView::new(
                            epdoc,
                            Some(doc.display_name.clone()),
                            None,
                            None,
                            0,
                            cx,
                        )
                    });
                    TabView::Notes(entity)
                }
                None => {
                    self.status = Some(format!("Unsupported format: {}", doc.display_name));
                    cx.notify();
                    return;
                }
            }
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            label: doc.display_name.clone(),
            kind: TabKind::Document(doc_id),
            view,
        });
        self.active = self.tabs.len() - 1;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn open_note(&mut self, note_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| t.kind == TabKind::Note(note_id))
        {
            self.activate_tab(idx, window, cx);
            return;
        }
        match crate::notes_view::NotesView::load_record(&self.store, note_id) {
            Ok((doc, title, revision)) => {
                let store = self.store.clone();
                let entity = cx.new(|cx| {
                    crate::notes_view::NotesView::new(
                        doc,
                        title.clone(),
                        Some(store),
                        Some(note_id),
                        revision,
                        cx,
                    )
                });
                let id = self.next_tab_id;
                self.next_tab_id += 1;
                self.tabs.push(Tab {
                    id,
                    label: title.unwrap_or_else(|| "Untitled".into()),
                    kind: TabKind::Note(note_id),
                    view: TabView::Notes(entity),
                });
                self.active = self.tabs.len() - 1;
                self.focus_active(window, cx);
            }
            Err(e) => self.status = Some(format!("Could not open note: {e}")),
        }
        cx.notify();
    }

    fn create_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = hippo_notes::Document::empty().to_json().to_string();
        let created = {
            let mut store = self.store.lock().expect("store poisoned");
            store.create_note(None, Some("Untitled"), &body, "")
        };
        match created {
            Ok(rec) => {
                self.refresh_docs();
                self.open_note(rec.id, window, cx);
            }
            Err(e) => {
                self.status = Some(format!("Could not create note: {e}"));
                cx.notify();
            }
        }
    }

    fn open_direct_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| t.kind == TabKind::Direct(path.clone()))
        {
            self.activate_tab(idx, window, cx);
            return;
        }
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Document".into());
        let tab_view = Self::direct_tab_view(
            &path,
            Some(
                f32::from(window.bounds().size.width)
                    - if self.sidebar_open {
                        self.sidebar_width
                    } else {
                        52.0
                    },
            ),
            cx,
        );
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            label,
            kind: TabKind::Direct(path),
            view: tab_view,
        });
        self.active = self.tabs.len() - 1;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Poll the single-instance queue forever (detached task): forwarded
    /// files open as (or activate) direct tabs in this window.
    pub fn start_instance_poller(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(instance) = &self._instance else {
            return;
        };
        let queue = instance.queue();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let paths: Vec<PathBuf> = {
                    let mut q = queue.lock().expect("instance queue poisoned");
                    std::mem::take(&mut *q)
                };
                if !paths.is_empty() {
                    let _ = this.update_in(cx, |this, window, cx| {
                        for p in paths {
                            this.open_direct_path(p, window, cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn direct_tab_view(path: &PathBuf, avail: Option<f32>, cx: &mut Context<Self>) -> TabView {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !is_pdf_name(&filename)
            && let Ok(bytes) = std::fs::read(path)
            && let Some(doc) = ephemeral_document(&bytes, &filename)
        {
            let entity = cx.new(|cx| {
                crate::notes_view::NotesView::new(doc, Some(filename.clone()), None, None, 0, cx)
            });
            return TabView::Notes(entity);
        }
        TabView::Reader(
            cx.new(|cx| ReaderView::new_with_persistence(path.clone(), None, None, avail, cx)),
        )
    }

    fn palette_items(&self) -> Vec<PaletteItem> {
        let mut items = vec![
            PaletteItem {
                label: "Go to Library".into(),
                section: "Navigation",
                action: PaletteAction::GoLibrary,
            },
            PaletteItem {
                label: "Toggle sidebar".into(),
                section: "Navigation",
                action: PaletteAction::ToggleSidebar,
            },
            PaletteItem {
                label: "Import files…".into(),
                section: "Actions",
                action: PaletteAction::ImportFiles,
            },
            PaletteItem {
                label: "New note".into(),
                section: "Actions",
                action: PaletteAction::NewNote,
            },
        ];
        if !self.library_trash {
            items.push(PaletteItem {
                label: "Go to Trash".into(),
                section: "Navigation",
                action: PaletteAction::GoTrash,
            });
        }
        for (idx, tab) in self.tabs.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            items.push(PaletteItem {
                label: format!("Switch to tab: {}", tab.label),
                section: "Tabs",
                action: PaletteAction::ActivateTab(idx),
            });
        }
        for doc in &self.docs {
            items.push(PaletteItem {
                label: format!("Open: {}", doc.display_name),
                section: "Documents",
                action: PaletteAction::OpenDocument(doc.id),
            });
        }
        for note in &self.notes_list {
            items.push(PaletteItem {
                label: format!(
                    "Open note: {}",
                    note.title.clone().unwrap_or_else(|| "Untitled".into())
                ),
                section: "Notes",
                action: PaletteAction::OpenNote(note.id),
            });
        }
        items
    }

    fn filtered_palette_items(&self) -> Vec<PaletteItem> {
        let tokens: Vec<String> = self
            .palette_query
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        self.palette_items()
            .into_iter()
            .filter(|item| {
                let label = item.label.to_lowercase();
                tokens.iter().all(|t| label.contains(t))
            })
            .collect()
    }

    fn open_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = true;
        self.palette_query.clear();
        self.palette_index = 0;
        self.search_active = false;
        cx.notify();
    }

    fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_open = false;
        cx.notify();
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_index = 0;
        match action {
            PaletteAction::GoLibrary => self.goto_library(window, cx),
            PaletteAction::GoTrash => self.goto_trash(window, cx),
            PaletteAction::ToggleSidebar => self.toggle_sidebar(cx),
            PaletteAction::ImportFiles => {
                self.activate_tab(0, window, cx);
                self.import_via_dialog(window, cx);
            }
            PaletteAction::NewNote => self.create_note(window, cx),
            PaletteAction::OpenDocument(id) => self.open_document(id, None, window, cx),
            PaletteAction::OpenNote(id) => self.open_note(id, window, cx),
            PaletteAction::ActivateTab(idx) => self.activate_tab(idx, window, cx),
        }
    }

    fn doc_name(&self, id: DocumentId) -> String {
        self.docs
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| format!("Document {id}"))
    }

    // ---- sidebar actions ----

    fn library_tab_index(&self) -> usize {
        self.tabs
            .iter()
            .position(|t| t.kind == TabKind::Library)
            .unwrap_or(0)
    }

    fn goto_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(0, window, cx);
    }

    fn goto_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_trash = false;
        let idx = self.library_tab_index();
        self.activate_tab(idx, window, cx);
    }

    fn goto_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_trash = true;
        let idx = self.library_tab_index();
        self.activate_tab(idx, window, cx);
    }

    fn open_document_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_import(true, window, cx);
    }

    fn switch_workspace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.registry.active_id() {
            self.ws_menu_open = false;
            cx.notify();
            return;
        }
        // Open the target store first so a failure leaves state untouched.
        let new_store = match self.registry.open_store(id) {
            Ok(s) => s,
            Err(e) => {
                self.status = Some(format!("Could not open workspace: {e}"));
                cx.notify();
                return;
            }
        };
        // Close every non-home tab against the *old* store (saves/releases).
        for idx in (1..self.tabs.len()).rev() {
            self.close_tab(idx, window, cx);
        }
        if let Err(e) = self.registry.switch(id) {
            self.status = Some(format!("Could not switch workspace: {e}"));
            cx.notify();
            return;
        }
        *self.store.lock().expect("store poisoned") = new_store;
        self.ws_menu_open = false;
        self.ws_creating = false;
        self.ws_name_input.clear();
        self.query.clear();
        self.hits.clear();
        self.search_active = false;
        self.library_trash = false;
        self.refresh_docs();
        self.status = Some(format!("Workspace: {}", self.registry.active().name));
        self.activate_tab(0, window, cx);
    }

    fn create_workspace(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.registry.create(&name) {
            Ok(info) => {
                let id = info.id.clone();
                self.switch_workspace(&id, window, cx);
            }
            Err(e) => {
                self.status = Some(format!("Could not create workspace: {e}"));
                cx.notify();
            }
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        self.persist_sidebar_settings();
        cx.notify();
    }

    // ---- render: titlebar ----

    fn render_titlebar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let mut strip = div()
            .flex()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .overflow_hidden();
        for (idx, tab) in self.tabs.iter().enumerate() {
            let active = idx == self.active;
            let mut tab_el = div()
                .id(format!("tab-{}", tab.id))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .bg(if active {
                    gpui::hsla(0.0, 0.0, 1.0, 0.14)
                } else {
                    gpui::hsla(0.0, 0.0, 1.0, 0.0)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_tab(idx, window, cx);
                }))
                .child(
                    div()
                        .w(px(170.0))
                        .overflow_hidden()
                        .child(tab.label.clone()),
                );
            if !matches!(tab.kind, TabKind::Home | TabKind::Library) {
                let close_id = format!("tab-close-{}", tab.id);
                tab_el = tab_el.child(
                    div()
                        .id(close_id)
                        .cursor_pointer()
                        .px_1()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(idx, window, cx);
                        }))
                        .child("×"),
                );
            }
            strip = strip.child(tab_el);
        }
        strip = strip.child(
            div()
                .id("tab-new")
                .cursor_pointer()
                .px_2()
                .py_1()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.activate_tab(0, window, cx);
                }))
                .child("+"),
        );

        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .flex_none()
            .border_b_1()
            .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.08))
            .bg(gpui::hsla(0.0, 0.0, 1.0, 0.03))
            .text_color(gpui::white())
            .child(
                div()
                    .id("brand-toggle")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .border_1()
                    .rounded_md()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_sidebar(cx);
                    }))
                    .child(icon_el("sidebar", 16.0)),
            )
            .child(
                div()
                    .id("brand-name")
                    .font_weight(gpui::FontWeight::BOLD)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _: &MouseDownEvent, window, _cx| {
                            window.start_window_move();
                        }),
                    )
                    .child("Hippocodex"),
            )
            .child(strip)
            .child(
                div()
                    .id("title-search")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(gpui::hsla(0.0, 0.0, 1.0, 0.08))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette(cx);
                        let f = this.focus.clone();
                        window.focus(&f, cx);
                    }))
                    .child(icon_el("search", 14.0))
                    .child("Search or run a command")
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(gpui::hsla(0.0, 0.0, 1.0, 0.15))
                            .child("Ctrl K"),
                    ),
            )
            .child(
                div()
                    .id("window-controls")
                    .flex()
                    .items_center()
                    .flex_none()
                    .child(
                        div()
                            .id("window-minimize")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .hover(|s| s.bg(gpui::hsla(0.0, 0.0, 1.0, 0.12)))
                            .on_click(cx.listener(|_this, _, window, _cx| {
                                window.minimize_window();
                            }))
                            .child(icon_el("win-min", 14.0)),
                    )
                    .child(
                        div()
                            .id("window-maximize")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .hover(|s| s.bg(gpui::hsla(0.0, 0.0, 1.0, 0.12)))
                            .on_click(cx.listener(|_this, _, window, _cx| {
                                window.zoom_window();
                            }))
                            .child(icon_el(
                                if window.is_maximized() {
                                    "win-restore"
                                } else {
                                    "win-max"
                                },
                                14.0,
                            )),
                    )
                    .child(
                        div()
                            .id("window-close")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .hover(|s| s.bg(gpui::rgb(0xe81123)))
                            .on_click(cx.listener(|_this, _, window, _cx| {
                                window.remove_window();
                            }))
                            .child(icon_el("close", 14.0)),
                    ),
            )
            .into_any()
    }

    // ---- render: sidebar ----

    fn nav_row(
        &self,
        id: String,
        label: &str,
        active: bool,
        cx: &mut Context<Self>,
        action: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> AnyElement {
        div()
            .id(id)
            .cursor_pointer()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(if active {
                gpui::hsla(0.0, 0.0, 1.0, 0.14)
            } else {
                gpui::hsla(0.0, 0.0, 1.0, 0.0)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                action(this, window, cx);
            }))
            .child(label.to_string())
            .into_any()
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let on_home = self.active == 0;
        let on_library = self.tabs[self.active].kind == TabKind::Library && !self.library_trash;
        let on_trash = self.tabs[self.active].kind == TabKind::Library && self.library_trash;
        if !self.sidebar_open {
            // Rail mode (v1): icon buttons only.
            let rail_item =
                |id: &str,
                 glyph: &str,
                 active: bool,
                 cx: &mut Context<Self>,
                 action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    div()
                        .id(id.to_string())
                        .cursor_pointer()
                        .size(px(40.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .bg(if active {
                            gpui::hsla(0.0, 0.0, 1.0, 0.14)
                        } else {
                            gpui::hsla(0.0, 0.0, 1.0, 0.0)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            action(this, window, cx);
                        }))
                        .child(icon_el(glyph, 18.0))
                        .into_any()
                };
            return div()
                .id("sidebar-rail")
                .w(px(52.0))
                .flex_none()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .py_2()
                .border_r_1()
                .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.08))
                .text_color(gpui::white())
                .child(rail_item(
                    "rail-open",
                    "↥",
                    false,
                    cx,
                    Self::open_document_action,
                ))
                .child(rail_item("rail-home", "⌂", on_home, cx, Self::goto_home))
                .child(rail_item(
                    "rail-library",
                    "book",
                    on_library,
                    cx,
                    Self::goto_library,
                ))
                .child(rail_item(
                    "rail-import",
                    "plus",
                    false,
                    cx,
                    |this, window, cx| {
                        this.activate_tab(0, window, cx);
                        this.import_via_dialog(window, cx);
                    },
                ))
                .child(rail_item(
                    "rail-trash",
                    "trash",
                    on_trash,
                    cx,
                    Self::goto_trash,
                ))
                .child(rail_item(
                    "rail-workspace",
                    "user-circle",
                    false,
                    cx,
                    |this, window, cx| {
                        this.sidebar_open = true;
                        this.ws_menu_open = true;
                        this.persist_sidebar_settings();
                        this.activate_tab(0, window, cx);
                    },
                ))
                .into_any();
        }

        let mut col = div()
            .w(px(self.sidebar_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_r_1()
            .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.08))
            .text_color(gpui::white())
            .child(self.nav_row("nav-home".into(), "Home", on_home, cx, Self::goto_home))
            .child(self.nav_row(
                "nav-library".into(),
                "Library",
                on_library,
                cx,
                Self::goto_library,
            ))
            .child(self.nav_row("nav-trash".into(), "Trash", on_trash, cx, Self::goto_trash))
            .child(self.nav_row(
                "nav-open".into(),
                "Open Document…",
                false,
                cx,
                Self::open_document_action,
            ))
            .child(div().py_1().child("Recent"))
            .child(
                div()
                    .px_2()
                    .text_color(gpui::rgb(0x888888))
                    .child("Documents"),
            );
        for doc in self.docs.iter().take(8) {
            let doc_id = doc.id;
            col = col.child(
                div()
                    .id(format!("recent-{}", doc.id))
                    .cursor_pointer()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_document(doc_id, None, window, cx);
                    }))
                    .child(doc.display_name.clone()),
            );
        }
        col = col.child(div().py_1().child("Notes"));
        for note in self.notes_list.iter().take(8) {
            let note_id = note.id;
            col = col.child(
                div()
                    .id(format!("sidebar-note-{note_id}"))
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_note(note_id, window, cx);
                    }))
                    .child(note.title.clone().unwrap_or_else(|| "Untitled".into())),
            );
        }
        col = col.child(div().flex_1());
        if self.ws_menu_open {
            col = col.child(
                div()
                    .px_2()
                    .text_color(gpui::rgb(0x888888))
                    .child("Workspaces"),
            );
            for info in self.registry.list().to_vec() {
                let wid = info.id.clone();
                let is_active = info.id == self.registry.active_id();
                col = col.child(
                    div()
                        .id(format!("ws-row-{}", info.id))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(if is_active {
                            gpui::hsla(0.0, 0.0, 1.0, 0.14)
                        } else {
                            gpui::hsla(0.0, 0.0, 1.0, 0.0)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_workspace(&wid, window, cx);
                        }))
                        .child(format!(
                            "{} {}",
                            if is_active { "•" } else { " " },
                            info.name
                        )),
                );
            }
            if self.ws_creating {
                col = col.child(
                    div()
                        .id("ws-name-input")
                        .px_2()
                        .py_1()
                        .bg(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                        .child(if self.ws_name_input.is_empty() {
                            "Workspace name…".to_string()
                        } else {
                            self.ws_name_input.clone()
                        }),
                );
            } else {
                col = col.child(
                    div()
                        .id("ws-new")
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ws_creating = true;
                            this.search_active = false;
                            cx.notify();
                        }))
                        .child("+ New workspace"),
                );
            }
        }
        let active_name = self.registry.active().name.clone();
        col = col.child(
            div()
                .id("workspace-switcher")
                .cursor_pointer()
                .px_2()
                .py_1()
                .text_color(gpui::rgb(0x888888))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ws_menu_open = !this.ws_menu_open;
                    if !this.ws_menu_open {
                        this.ws_creating = false;
                    }
                    cx.notify();
                }))
                .child(format!("Workspace: {active_name} ▾")),
        );

        // Resize handle on the right edge (drag tracked at the root level).
        div()
            .relative()
            .child(col)
            .child(
                div()
                    .id("sidebar-resize")
                    .absolute()
                    .right_0()
                    .top_0()
                    .w(px(6.0))
                    .h_full()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _cx| {
                            this.resize_drag =
                                Some((f32::from(event.position.x), this.sidebar_width));
                        }),
                    ),
            )
            .into_any()
    }

    // ---- render: home (v1 welcome layout) ----

    fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let recents = self
            .store
            .lock()
            .map(|g| g.list_recent(6).unwrap_or_default())
            .unwrap_or_default();
        let mut col = div()
            .id("home-scroll")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .text_color(gpui::white())
            .overflow_y_scroll()
            .track_scroll(&self.home_scroll)
            .child(div().text_color(gpui::rgb(0x888888)).child("Welcome"))
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("A quieter place\nto read."),
            )
            .child(
                div()
                    .w(px(560.0))
                    .text_color(gpui::rgb(0xaaaaaa))
                    .child("Open a paper, a chapter, or a page of notes. Hippocodex renders it here, on this device, without uploading a word."),
            )
            .child(
                div()
                    .id("home-open")
                    .cursor_pointer()
                    .border_1()
                    .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.18))
                    .rounded_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_document_action(window, cx);
                    }))
                    .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).child("Open a document"))
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Choose a file, or drop one anywhere in this window"),
                    )
                    .child({
                        let mut chips = div().flex().gap_1();
                        for label in ["PDF", "EPUB", "DOCX", "XLSX", "Markdown", "TXT"] {
                            chips = chips.child(
                                div()
                                    .border_1()
                                    .rounded_md()
                                    .px_1()
                                    .text_sm()
                                    .child(label),
                            );
                        }
                        chips
                    }),
            )
            .child(
                div()
                    .id("home-import")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.import_via_dialog(window, cx);
                    }))
                    .child("+ Import into your library")
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Keep an immutable copy on this device"),
                    ),
            );

        if !recents.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Recently opened"),
                    )
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child("Pick up where you left off"),
                    ),
            );
            let mut grid = div().flex().flex_wrap().gap_2();
            for doc in &recents {
                let doc_id = doc.id;
                let kind_label = ext_of(&doc.display_name).to_uppercase();
                grid = grid.child(
                    div()
                        .id(format!("recent-card-{}", doc.id))
                        .cursor_pointer()
                        .w(px(220.0))
                        .p_2()
                        .border_1()
                        .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                        .rounded_lg()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_document(doc_id, None, window, cx);
                        }))
                        .child(doc_icon_img(
                            crate::icons::doc_icon_for_filename(
                                &doc.display_name,
                                crate::icons::DocIconStyle::Classic,
                                24,
                            ),
                            24.0,
                        ))
                        .child(div().overflow_hidden().child(doc.display_name.clone()))
                        .child(
                            div()
                                .text_color(gpui::rgb(0x888888))
                                .text_sm()
                                .child(format!(
                                    "{kind_label} · {} page(s)",
                                    doc.page_count.unwrap_or(0)
                                )),
                        )
                        .child(
                            div()
                                .text_color(gpui::rgb(0x888888))
                                .text_sm()
                                .child("In your library"),
                        ),
                );
            }
            col = col.child(grid);
        }

        col.child(
            div()
                .text_color(gpui::rgb(0x888888))
                .text_sm()
                .child("Local identity only. No uploads. No telemetry."),
        )
        .into_any()
    }

    // ---- render: library ----

    fn render_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .text_color(gpui::white())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_xl().child(if self.library_trash {
                        "Trash"
                    } else {
                        "Hippocodex Library"
                    }))
                    .child(
                        div()
                            .id("import-files")
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_via_dialog(window, cx);
                            }))
                            .child("Import…"),
                    )
                    .child(
                        div()
                            .id("library-open")
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_document_action(window, cx);
                            }))
                            .child("Open Document…"),
                    ),
            )
            .child(
                div()
                    .id("library-search")
                    .cursor_pointer()
                    .min_w(px(280.0))
                    .px_2()
                    .py_1()
                    .bg(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_active = true;
                        cx.notify();
                    }))
                    .child(if self.query.is_empty() {
                        "Search library…".to_string()
                    } else {
                        self.query.clone()
                    }),
            );

        if let Some(status) = &self.status {
            col = col.child(status.clone());
        }

        let mut list_col = div()
            .id("library-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll);

        if !self.query.is_empty() {
            if self.hits.is_empty() {
                list_col = list_col.child("No results");
            }
            for (i, hit) in self.hits.clone().iter().enumerate() {
                let doc_id = hit.document;
                let page = hit.page;
                let label = format!(
                    "{} · p{} — {}",
                    self.doc_name(doc_id),
                    page.map(|p| (p + 1).to_string())
                        .unwrap_or_else(|| "?".into()),
                    hit.snippet
                );
                list_col = list_col.child(
                    div()
                        .id(format!("hit-{i}"))
                        .cursor_pointer()
                        .px_2()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_document(doc_id, page.map(|p| p as usize), window, cx);
                        }))
                        .child(label),
                );
            }
        } else {
            let doc_rows: Vec<DocumentRecord> = if self.library_trash {
                self.store
                    .lock()
                    .ok()
                    .and_then(|s| s.list_documents(true).ok())
                    .map(|v| v.into_iter().filter(|d| d.trashed).collect())
                    .unwrap_or_default()
            } else {
                self.docs.clone()
            };
            if doc_rows.is_empty() {
                list_col = list_col.child(if self.library_trash {
                    "Trash is empty."
                } else {
                    "No documents yet — use Import… or drag files onto the window."
                });
            }
            for doc in doc_rows {
                let row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .child(doc_icon_img(
                        crate::icons::doc_icon_for_filename(
                            &doc.display_name,
                            crate::icons::DocIconStyle::Classic,
                            16,
                        ),
                        16.0,
                    ))
                    .child(
                        div()
                            .id(format!("doc-{}", doc.id))
                            .cursor_pointer()
                            .flex_1()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_document(doc.id, None, window, cx);
                            }))
                            .child(format!(
                                "{} — {} page(s)",
                                doc.display_name,
                                doc.page_count.unwrap_or(0)
                            )),
                    )
                    .child(
                        div()
                            .id(format!("trash-{}", doc.id))
                            .cursor_pointer()
                            .px_2()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Ok(mut store) = this.store.lock() {
                                    if this.library_trash {
                                        let _ = store.restore_document(doc.id);
                                    } else {
                                        let _ = store.trash_document(doc.id);
                                    }
                                }
                                this.refresh_docs();
                                cx.notify();
                            }))
                            .child(if self.library_trash {
                                "Restore"
                            } else {
                                "Trash"
                            }),
                    );
                list_col = list_col.child(row);
            }
        }

        let mut notes_col = div().flex().flex_col().gap_1().child(
            div().flex().items_center().gap_3().child("Notes").child(
                div()
                    .id("note-new")
                    .cursor_pointer()
                    .px_2()
                    .border_1()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.create_note(window, cx);
                    }))
                    .child("New note"),
            ),
        );
        for note in self.notes_list.clone() {
            notes_col = notes_col.child(
                div()
                    .id(format!("note-{}", note.id))
                    .cursor_pointer()
                    .px_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_note(note.id, window, cx);
                    }))
                    .child(format!(
                        "{} (rev {})",
                        note.title.clone().unwrap_or_else(|| "Untitled".into()),
                        note.revision
                    )),
            );
        }
        col.child(list_col).child(notes_col).into_any()
    }
}

fn ext_of(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn mime_for(name: &str) -> &'static str {
    match ext_of(name).as_str() {
        "pdf" => "application/pdf",
        "epub" => "application/epub+zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "md" | "markdown" => "text/markdown",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn is_pdf_name(name: &str) -> bool {
    ext_of(name) == "pdf"
}

/// Build an ephemeral notes document for non-PDF formats (session-only
/// view; the blob stays immutable and edits are not persisted as a note).
fn ephemeral_document(bytes: &[u8], filename: &str) -> Option<hippo_notes::Document> {
    match ext_of(filename).as_str() {
        "md" | "markdown" => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            Some(hippo_notes::markdown::import_markdown(
                &hippo_md::parse_markdown(&text),
            ))
        }
        "epub" | "docx" | "xlsx" | "txt" | "text" => {
            let pages = hippo_formats::extract_text(bytes, filename).ok()?;
            let mut doc = hippo_notes::Document::empty();
            doc.root.content.clear();
            for (_page, text) in &pages {
                for para in text.split("\n\n") {
                    let para = para.trim();
                    if para.is_empty() {
                        continue;
                    }
                    let mut node = hippo_notes::Node::paragraph(para);
                    let id = doc.alloc_id();
                    node = node.with_id(&id);
                    doc.root.content.push(node);
                }
            }
            if doc.root.content.is_empty() {
                doc.root.content.push(hippo_notes::Node::paragraph(""));
            }
            Some(doc)
        }
        _ => None,
    }
}

fn import_one(
    store: &Arc<Mutex<Store>>,
    path: &PathBuf,
    display_name: String,
) -> Result<DocumentRecord, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (page_count, page_texts) = match hippo_pdf::PdfDocument::open_with_password(
        Arc::new(bytes.clone()),
        &std::env::var("HIPPO_PDF_PASSWORD").unwrap_or_default(),
    ) {
        Ok(doc) => {
            let texts = (0..doc.page_count() as u32)
                .map(|p| (p, doc.page_text(p).map(|t| t.text).unwrap_or_default()))
                .collect();
            (Some(doc.page_count() as u32), texts)
        }
        Err(_) => {
            // Non-PDF formats: guarded text extraction for indexing.
            let pages = hippo_formats::extract_for_index(&bytes, &display_name);
            let count = if pages.is_empty() {
                None
            } else {
                Some(pages.len() as u32)
            };
            (count, pages)
        }
    };
    let mime = mime_for(&display_name).to_string();
    let mut guard = store.lock().map_err(|_| "store locked".to_string())?;
    // Dedupe by content: re-dropping/re-opening the same file reuses its
    // existing library document instead of creating a duplicate row.
    let (hash, _size) = guard.blobs().put(&bytes).map_err(|e| e.to_string())?;
    if let Ok(Some(existing)) = guard.document_by_hash(hash) {
        return Ok(existing);
    }
    guard
        .import_bytes(
            &bytes,
            hippo_store::ImportMeta {
                display_name,
                title: None,
                mime: Some(mime),
                page_count,
                page_texts,
            },
        )
        .map_err(|e| e.to_string())
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let titlebar = self.render_titlebar(window, cx);
        let sidebar = self.render_sidebar(cx);
        let active_view = self.tabs[self.active].view.clone();
        let is_library_tab = self.tabs[self.active].kind == TabKind::Library;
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
                .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.12))
                .bg(gpui::rgb(0x1e1e1e))
                .text_color(gpui::white())
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(gpui::hsla(0.0, 0.0, 1.0, 0.10))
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
                                gpui::hsla(0.0, 0.0, 1.0, 0.14)
                            } else {
                                gpui::hsla(0.0, 0.0, 1.0, 0.0)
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
                                    .text_color(gpui::rgb(0x888888))
                                    .child(item.section.to_string()),
                            ),
                    );
                }
            }
            panel.into_any()
        } else {
            div().into_any()
        };

        div()
            .id("app-root")
            .relative()
            .size_full()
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
                if modified && ks.key == "o" && !this.ws_creating {
                    this.open_document_action(window, cx);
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
                if this.active != 0 || !this.search_active {
                    return;
                }
                match ks.key.as_str() {
                    "escape" => {
                        this.search_active = false;
                        cx.notify();
                    }
                    "backspace" => {
                        if this.query.pop().is_some() {
                            this.run_search();
                            cx.notify();
                        }
                    }
                    _ => {
                        if !modified && let Some(chars) = &ks.key_char {
                            this.query.push_str(chars);
                            this.run_search();
                            cx.notify();
                        }
                    }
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
                        this.import_paths(paths, true, window, cx)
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
    }
}
