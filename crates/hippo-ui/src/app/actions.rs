//! App actions: importing/opening documents and notes, tab and
//! workspace management, navigation, and instance polling.
use super::util::*;
use super::*;

impl AppView {
    pub(super) fn refresh_docs(&mut self) {
        if let Ok(store) = self.store.lock() {
            self.docs = store.list_documents(false).unwrap_or_default();
            self.notes_list = store.list_notes(None).unwrap_or_default();
        }
        if !self.query.is_empty() {
            self.run_search();
        }
    }

    pub(super) fn run_search(&mut self) {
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

    /// Import files into the library (no tabs opened). Duplicates are
    /// deduped by content hash inside `import_one`.
    pub(super) fn import_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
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
                            Ok(_rec) => msgs.push(format!("Imported {}", path.display())),
                            Err(e) => msgs.push(format!("Failed {}: {e}", path.display())),
                        }
                    }
                    msgs
                })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.refresh_docs();
                this.status = Some(messages.join(" · "));
                cx.notify();
            });
        })
        .detach();
    }

    /// Open files WITHOUT importing (v1 external-preview semantics): a
    /// file whose content is already in the library opens the managed
    /// copy (reading state/marks persist); anything else opens an
    /// ephemeral tab that can be added to the library explicitly.
    pub(super) fn open_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (resolved, skipped) = cx
                .background_executor()
                .spawn(async move {
                    let blobs_root = store
                        .lock()
                        .map(|s| s.blobs().root().to_path_buf())
                        .unwrap_or_default();
                    let blobs = hippo_store::BlobStore::new(&blobs_root);
                    let mut resolved = Vec::new();
                    let mut skipped = Vec::new();
                    for path in paths {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "document".into());
                        if !is_pdf_name(&name) && !hippo_formats::is_supported(&name) {
                            skipped.push(name);
                            continue;
                        }
                        let found = blobs
                            .hash_file(&path)
                            .ok()
                            .and_then(|h| {
                                store.lock().ok().and_then(|s| s.document_by_hash(h).ok())
                            })
                            .flatten()
                            .map(|d| d.id);
                        resolved.push((path, found));
                    }
                    (resolved, skipped)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                for (path, found) in resolved {
                    match found {
                        Some(id) => this.open_document(id, None, window, cx),
                        None => this.open_direct_path(path, window, cx),
                    }
                }
                if !skipped.is_empty() {
                    this.status = Some(format!("Unsupported: {}", skipped.join(", ")));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prompt_paths(&mut self, title: &str, import: bool, window: &Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(title.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    if import {
                        this.import_paths(paths, window, cx);
                    } else {
                        this.open_paths(paths, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn import_via_dialog(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.prompt_paths("Import documents", true, window, cx);
    }

    // ---- watched folders (poll-import while running; no daemon) ----

    /// Folders registered via "Watch folder…", persisted as a JSON string
    /// array in the `watched_folders` setting (no schema change).
    pub(super) fn watched_folders(&self) -> Vec<PathBuf> {
        let raw = self
            .store
            .lock()
            .ok()
            .and_then(|s| s.get_setting("watched_folders").ok().flatten())
            .unwrap_or_default();
        serde_json::from_str::<Vec<String>>(&raw)
            .map(|v| v.into_iter().map(PathBuf::from).collect())
            .unwrap_or_default()
    }

    pub(super) fn prompt_watch_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Watch folder for new documents".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(folder) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.add_watched_folder(folder, window, cx);
                });
            }
        })
        .detach();
    }

    fn add_watched_folder(&mut self, folder: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let mut folders = self.watched_folders();
        if !folders.contains(&folder) {
            folders.push(folder.clone());
            let raw = serde_json::to_string(
                &folders
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".into());
            if let Ok(mut s) = self.store.lock()
                && let Err(e) = s.set_setting("watched_folders", &raw)
            {
                self.status = Some(format!("Could not register folder: {e}"));
                return;
            }
        }
        self.status = Some(format!(
            "Watching {} — new documents import automatically while Hippocodex runs",
            folder.display()
        ));
        self.last_watch_poll = None;
        self.poll_watched_folders(window, cx);
    }

    /// Every 60 s (called from render, guarded by `last_watch_poll`):
    /// scan each watched folder's top level and import supported files
    /// whose content hash is not already in the library. Files removed
    /// from a folder stay in the library (no sync-delete in v1 of this).
    pub(super) fn poll_watched_folders(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self
            .last_watch_poll
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60))
        {
            return;
        }
        self.last_watch_poll = Some(std::time::Instant::now());
        let folders = self.watched_folders();
        if folders.is_empty() {
            return;
        }
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let imported = cx
                .background_executor()
                .spawn(async move {
                    let blobs_root = store
                        .lock()
                        .map(|s| s.blobs().root().to_path_buf())
                        .unwrap_or_default();
                    let blobs = hippo_store::BlobStore::new(&blobs_root);
                    let mut count = 0usize;
                    let mut failures: Vec<String> = Vec::new();
                    for folder in &folders {
                        let Ok(rd) = std::fs::read_dir(folder) else {
                            continue;
                        };
                        let mut entries: Vec<PathBuf> = rd
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| p.is_file())
                            .collect();
                        entries.sort();
                        for path in entries {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            if !is_pdf_name(&name) && !hippo_formats::is_supported(&name) {
                                continue;
                            }
                            let known = blobs.hash_file(&path).ok().and_then(|h| {
                                store.lock().ok().and_then(|s| s.document_by_hash(h).ok())
                            });
                            if known.is_some() {
                                continue;
                            }
                            match import_one(&store, &path, name) {
                                Ok(_) => count += 1,
                                Err(e) => failures.push(format!("{}: {e}", path.display())),
                            }
                        }
                    }
                    (count, failures)
                })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                if imported.0 > 0 {
                    this.refresh_docs();
                    this.status = Some(format!(
                        "Watched folders: imported {} new document(s)",
                        imported.0
                    ));
                }
                if !imported.1.is_empty() {
                    this.status = Some(format!(
                        "Watched folders had failures: {}",
                        imported.1.join(" · ")
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Copy the currently previewed external (Direct) document into the
    /// library and continue reading the managed copy (v1 parity).
    pub(super) fn add_active_to_library(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(TabKind::Direct(path)) = self.tabs.get(self.active).map(|t| t.kind.clone()) else {
            return;
        };
        let old_tab_id = self.tabs[self.active].id;
        let store = self.store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let imported = cx
                .background_executor()
                .spawn(async move {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "document".into());
                    import_one(&store, &path, name).map(|rec| rec.id)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match imported {
                    Ok(id) => {
                        this.refresh_docs();
                        if let Some(idx) = this.tabs.iter().position(|t| t.id == old_tab_id) {
                            this.close_tab(idx, window, cx);
                        }
                        this.open_document(id, None, window, cx);
                        this.status = Some("Added to library.".into());
                    }
                    Err(e) => {
                        this.status = Some(format!("Could not add to library: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- tabs ----

    pub(super) fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn activate_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active = idx;
        self.focus_active(window, cx);
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn open_document(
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
            let supersample = self.effective_supersample();
            let reader = cx.new(|cx| {
                ReaderView::new_with_persistence(
                    blob_path,
                    Some((self.store.clone(), doc_id)),
                    initial_page,
                    Some(avail),
                    Some(supersample),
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

    pub(super) fn open_note(&mut self, note_id: i64, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn create_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn open_direct_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            Some(self.effective_supersample()),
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
    /// files open (managed copy if in library, else ephemeral) here.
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
                        this.open_paths(paths, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn direct_tab_view(
        path: &PathBuf,
        avail: Option<f32>,
        supersample: Option<f32>,
        cx: &mut Context<Self>,
    ) -> TabView {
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
        TabView::Reader(cx.new(|cx| {
            ReaderView::new_with_persistence(path.clone(), None, None, avail, supersample, cx)
        }))
    }

    pub(super) fn doc_name(&self, id: DocumentId) -> String {
        self.docs
            .iter()
            .find(|d| d.id == id)
            .map(doc_primary_name)
            .unwrap_or_else(|| format!("Document {id}"))
    }

    // ---- sidebar actions ----

    pub(super) fn library_tab_index(&self) -> usize {
        self.tabs
            .iter()
            .position(|t| t.kind == TabKind::Library)
            .unwrap_or(0)
    }

    pub(super) fn goto_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tab(0, window, cx);
    }

    pub(super) fn goto_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_trash = false;
        self.library_checked.clear();
        self.library_confirm = None;
        self.library_rename = None;
        let idx = self.library_tab_index();
        self.activate_tab(idx, window, cx);
    }

    pub(super) fn goto_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_trash = true;
        self.library_checked.clear();
        self.library_confirm = None;
        self.library_rename = None;
        let idx = self.library_tab_index();
        self.activate_tab(idx, window, cx);
    }

    pub(super) fn open_document_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_paths("Open documents", false, window, cx);
    }

    pub(super) fn switch_workspace(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn create_workspace(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        self.persist_sidebar_settings();
        cx.notify();
    }

    // ---- render: titlebar ----
}
