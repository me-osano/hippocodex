//! Application shell: library home (list/search/import) ⇄ reader.
//! The store is opened once (`Arc<Mutex<Store>>`, shared with `ReaderView`
//! for reading-state persistence). Direct file paths (dev launch) open the
//! reader without a store document. Single-instance: a second launch
//! forwards its file arg over a Unix socket to this window (see
//! `single_instance`); Windows named pipes are owed at packaging time.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ExternalPaths, FocusHandle, KeyDownEvent, PathPromptOptions, Render,
    ScrollHandle, Window, div, px,
};
use hippo_core::{DocumentId, SearchHit};
use hippo_store::{DocumentRecord, Store};

use crate::reader::ReaderView;

pub fn workspace_dir() -> PathBuf {
    if let Ok(w) = std::env::var("HIPPO_WORKSPACE")
        && !w.is_empty()
    {
        return PathBuf::from(w);
    }
    PathBuf::from(".hippo-workspace")
}

enum Mode {
    Library,
    Reader {
        doc_id: Option<DocumentId>,
        view: gpui::Entity<ReaderView>,
    },
    Notes {
        view: gpui::Entity<crate::notes_view::NotesView>,
    },
}

pub struct AppView {
    store: Arc<Mutex<Store>>,
    workspace: PathBuf,
    _instance: Option<crate::single_instance::InstanceHandle>,
    mode: Mode,
    docs: Vec<DocumentRecord>,
    notes_list: Vec<hippo_store::NoteRecord>,
    query: String,
    search_active: bool,
    hits: Vec<SearchHit>,
    list_scroll: ScrollHandle,
    focus: FocusHandle,
    status: Option<String>,
}

impl AppView {
    pub fn new(
        workspace: PathBuf,
        initial_file: Option<PathBuf>,
        instance: Option<crate::single_instance::InstanceHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Arc::new(Mutex::new(
            Store::open(&workspace).expect("open workspace store"),
        ));
        let mut view = Self {
            store,
            workspace,
            _instance: instance,
            mode: Mode::Library,
            docs: Vec::new(),
            notes_list: Vec::new(),
            query: String::new(),
            search_active: false,
            hits: Vec::new(),
            list_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            status: None,
        };
        view.refresh_docs();
        if let Some(path) = initial_file {
            let reader = cx.new(|cx| ReaderView::new(path, cx));
            view.mode = Mode::Reader {
                doc_id: None,
                view: reader,
            };
        }
        view
    }

    pub fn workspace(&self) -> &PathBuf {
        &self.workspace
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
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

    fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let messages = cx
                .background_executor()
                .spawn(async move {
                    let mut msgs = Vec::new();
                    for path in paths {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "document".into());
                        match import_one(&store, &path, name) {
                            Ok(_) => msgs.push(format!("Imported {}", path.display())),
                            Err(e) => msgs.push(format!("Failed {}: {e}", path.display())),
                        }
                    }
                    msgs
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.refresh_docs();
                this.status = Some(messages.join(" · "));
                cx.notify();
            });
        })
        .detach();
    }

    fn open_document(
        &mut self,
        doc_id: DocumentId,
        initial_page: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blob_path = {
            let store = self.store.lock().expect("store poisoned");
            let Some(doc) = self.docs.iter().find(|d| d.id == doc_id) else {
                return;
            };
            store.blobs().path_for(doc.blob)
        };
        let reader = cx.new(|cx| {
            ReaderView::new_with_persistence(
                blob_path,
                Some((self.store.clone(), doc_id)),
                initial_page,
                cx,
            )
        });
        let focus = reader.read(cx).focus_handle();
        self.mode = Mode::Reader {
            doc_id: Some(doc_id),
            view: reader,
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn open_note(&mut self, note_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match crate::notes_view::NotesView::load_record(&self.store, note_id) {
            Ok((doc, title, revision)) => {
                let store = self.store.clone();
                let entity = cx.new(|cx| {
                    crate::notes_view::NotesView::new(
                        doc,
                        title,
                        Some(store),
                        Some(note_id),
                        revision,
                        cx,
                    )
                });
                let focus = entity.read(cx).focus_handle();
                self.mode = Mode::Notes { view: entity };
                window.focus(&focus, cx);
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

    fn back_to_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.mode {
            Mode::Reader { view, .. } => {
                let view = view.clone();
                view.update(cx, |v, _cx| v.release_all(window));
            }
            Mode::Notes { view } => {
                let view = view.clone();
                view.update(cx, |v, _cx| v.save_now());
            }
            Mode::Library => {}
        }
        self.mode = Mode::Library;
        self.refresh_docs();
        cx.notify();
    }

    /// Poll the single-instance queue forever (detached task): forwarded
    /// files open directly in this window.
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

    fn open_direct_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match &self.mode {
            Mode::Reader { view, .. } => {
                let view = view.clone();
                view.update(cx, |v, _cx| v.release_all(window));
            }
            Mode::Notes { view } => {
                let view = view.clone();
                view.update(cx, |v, _cx| v.save_now());
            }
            Mode::Library => {}
        }
        let reader = cx.new(|cx| ReaderView::new(path, cx));
        let focus = reader.read(cx).focus_handle();
        self.mode = Mode::Reader {
            doc_id: None,
            view: reader,
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn doc_name(&self, id: DocumentId) -> String {
        self.docs
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| format!("Document {id}"))
    }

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
                    .child(div().text_xl().child("Hippocodex Library"))
                    .child(
                        div()
                            .id("import-files")
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .on_click(cx.listener(|_this, _, _, cx| {
                                let rx = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: true,
                                    prompt: Some("Import documents".into()),
                                });
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(paths))) = rx.await {
                                        let _ = this.update(cx, |this, cx| {
                                            this.import_paths(paths, cx);
                                        });
                                    }
                                })
                                .detach();
                            }))
                            .child("Import…"),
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
        } else if self.docs.is_empty() {
            list_col =
                list_col.child("No documents yet — use Import… or drag files onto the window.");
        } else {
            for doc in self.docs.clone() {
                let row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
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
                                    let _ = store.trash_document(doc.id);
                                }
                                this.refresh_docs();
                                cx.notify();
                            }))
                            .child("Trash"),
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

fn import_one(
    store: &Arc<Mutex<Store>>,
    path: &PathBuf,
    display_name: String,
) -> Result<(), String> {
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
        Err(_) => (None, Vec::new()),
    };
    let mut guard = store.lock().map_err(|_| "store locked".to_string())?;
    guard
        .import_bytes(
            &bytes,
            hippo_store::ImportMeta {
                display_name,
                title: None,
                mime: Some("application/pdf".into()),
                page_count,
                page_texts,
            },
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let is_library = matches!(self.mode, Mode::Library);
        let body: AnyElement = if is_library {
            self.render_library(cx)
        } else if let Mode::Reader { doc_id, view } = &self.mode {
            {
                let doc_id = *doc_id;
                let view = view.clone();
                let title = doc_id
                    .map(|id| self.doc_name(id))
                    .unwrap_or_else(|| "Document".into());
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .p_2()
                            .text_color(gpui::white())
                            .child(
                                div()
                                    .id("back-library")
                                    .cursor_pointer()
                                    .px_2()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.back_to_library(window, cx);
                                    }))
                                    .child("← Library"),
                            )
                            .child(title),
                    )
                    .child(div().flex_1().min_h_0().child(view.clone()))
                    .into_any()
            }
        } else if let Mode::Notes { view } = &self.mode {
            {
                let view = view.clone();
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .p_2()
                            .text_color(gpui::white())
                            .child(
                                div()
                                    .id("back-library-notes")
                                    .cursor_pointer()
                                    .px_2()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.back_to_library(window, cx);
                                    }))
                                    .child("← Library"),
                            )
                            .child("Note"),
                    )
                    .child(div().flex_1().min_h_0().child(view))
                    .into_any()
            }
        } else {
            div().into_any()
        };

        div()
            .id("app-root")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if !matches!(this.mode, Mode::Library) || !this.search_active {
                    return;
                }
                let ks = &event.keystroke;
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
                        if !ks.modifiers.control
                            && !ks.modifiers.platform
                            && let Some(chars) = &ks.key_char
                        {
                            this.query.push_str(chars);
                            this.run_search();
                            cx.notify();
                        }
                    }
                }
            }))
            .on_drop({
                let weak = weak.clone();
                move |paths: &ExternalPaths, _, cx| {
                    let paths = paths.paths().to_vec();
                    let _ = weak.update(cx, |this, cx| this.import_paths(paths, cx));
                }
            })
            .child(body)
    }
}
