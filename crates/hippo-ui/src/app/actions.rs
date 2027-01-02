//! App actions: importing/opening documents and notes, tab and
//! workspace management, navigation, and instance polling.
use super::util::*;
use super::*;

impl AppView {
    pub(super) fn report_activity(&mut self, message: impl Into<String>, is_error: bool) {
        let message = message.into();
        self.status = Some(message.clone());
        self.next_notification_id = self.next_notification_id.wrapping_add(1).max(1);
        self.notifications.insert(
            0,
            AppNotification {
                id: self.next_notification_id,
                message,
                is_error,
                created_at: std::time::Instant::now(),
            },
        );
        self.notifications.truncate(MAX_RECENT_NOTIFICATIONS);
    }

    pub(super) fn refresh_docs(&mut self, cx: &mut Context<Self>) {
        if let Ok(store) = self.store.lock() {
            self.docs = store.list_documents(false).unwrap_or_default();
            self.notes_list = store
                .list_all_notes()
                .unwrap_or_default()
                .into_iter()
                .map(|note| hippo_store::NoteSummary {
                    id: note.id,
                    doc_id: note.doc_id,
                    title: crate::notes_view::title_from_json(
                        &note.body_json,
                        note.title.as_deref(),
                    ),
                    excerpt: String::new(),
                    revision: note.revision,
                })
                .collect();
        }
        self.schedule_search(cx);
    }

    pub(super) fn schedule_search(&mut self, cx: &mut Context<Self>) {
        let generation = self
            .search_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            self.hits.clear();
            self.note_hits.clear();
            if self
                .status
                .as_deref()
                .is_some_and(|status| status.starts_with("Search failed:"))
            {
                self.status = None;
            }
            cx.notify();
            return;
        }

        let counter = self.search_generation.clone();
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            if counter.load(std::sync::atomic::Ordering::SeqCst) != generation {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = store.lock().map_err(|error| error.to_string())?;
                    let documents = store.search(&query, 20).map_err(|e| e.to_string())?;
                    let notes = store.search_notes(&query, 20).map_err(|e| e.to_string())?;
                    Ok::<_, String>((documents, notes))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .search_generation
                    .load(std::sync::atomic::Ordering::SeqCst)
                    == generation
                {
                    match result {
                        Ok((hits, note_hits)) => {
                            this.hits = hits;
                            this.note_hits = note_hits;
                            if this
                                .status
                                .as_deref()
                                .is_some_and(|status| status.starts_with("Search failed:"))
                            {
                                this.status = None;
                            }
                        }
                        Err(error) => {
                            this.hits.clear();
                            this.note_hits.clear();
                            this.status = Some(format!("Search failed: {error}"));
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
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
                this.refresh_docs(cx);
                let is_error = messages
                    .iter()
                    .any(|message| message.starts_with("Failed "));
                this.report_activity(messages.join(" · "), is_error);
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
                    this.report_activity(format!("Unsupported: {}", skipped.join(", ")), true);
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
            let result = self
                .store
                .lock()
                .map_err(|error| error.to_string())
                .and_then(|mut store| {
                    store
                        .set_setting("watched_folders", &raw)
                        .map_err(|error| error.to_string())
                });
            if let Err(e) = result {
                self.report_activity(format!("Could not register folder: {e}"), true);
                return;
            }
        }
        self.report_activity(
            format!(
                "Watching {} — new documents import automatically while Hippocodex runs",
                folder.display()
            ),
            false,
        );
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
                    this.refresh_docs(cx);
                    this.report_activity(
                        format!("Watched folders: imported {} new document(s)", imported.0),
                        false,
                    );
                }
                if !imported.1.is_empty() {
                    this.report_activity(
                        format!("Watched folders had failures: {}", imported.1.join(" · ")),
                        true,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Copy the currently previewed external (Direct) document into the
    /// library and continue reading the managed copy (v1 parity).
    pub(super) fn add_active_to_library(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(TabKind::Direct(path)) = self.tabs.get(self.tabs.active).map(|t| t.kind.clone())
        else {
            return;
        };
        let old_tab_id = self.tabs[self.tabs.active].id;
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
                        this.refresh_docs(cx);
                        if let Some(idx) = this.tabs.iter().position(|t| t.id == old_tab_id) {
                            this.close_tab(idx, window, cx);
                        }
                        this.open_document(id, None, window, cx);
                        this.report_activity("Added to library.", false);
                    }
                    Err(e) => {
                        this.report_activity(format!("Could not add to library: {e}"), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- tabs ----

    pub(super) fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.tabs[self.tabs.active].view {
            TabView::Home => window.focus(&self.focus, cx),
            TabView::Reader(v) => {
                let f = v.read(cx).focus_handle();
                window.focus(&f, cx);
            }
            TabView::Notes(v) => {
                let f = v.read(cx).focus_handle();
                window.focus(&f, cx);
            }
            TabView::NotesWorkspace(v) => {
                let f = v.read(cx).focus_handle();
                window.focus(&f, cx);
            }
        }
    }

    // ---- tab management (Kitab pattern, own implementation) ----

    /// Number of pinned tabs (they form the segment right after the
    /// permanent Home/Library tabs).
    pub(super) fn pinned_count(&self) -> usize {
        self.tabs.pinned_count()
    }

    pub(super) fn pin_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() || idx < PERMANENT_TABS || self.tabs[idx].pinned {
            return;
        }
        if self.pinned_count() >= MAX_PINNED {
            self.report_activity(
                format!("Up to {MAX_PINNED} tabs can be pinned. Unpin one first."),
                true,
            );
            cx.notify();
            return;
        }
        if !self.tabs.pin(idx) {
            return;
        }
        self.save_session();
        cx.notify();
    }

    pub(super) fn unpin_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() || !self.tabs[idx].pinned {
            return;
        }
        if !self.tabs.unpin(idx) {
            return;
        }
        self.save_session();
        cx.notify();
    }

    /// Pin/unpin the showing tab (command palette).
    pub(super) fn toggle_pin_active(&mut self, cx: &mut Context<Self>) {
        let idx = self.tabs.active;
        if idx < PERMANENT_TABS || idx >= self.tabs.len() {
            return;
        }
        if self.tabs[idx].pinned {
            self.unpin_tab(idx, cx);
        } else {
            self.pin_tab(idx, cx);
        }
    }

    fn remember_closed(&mut self, closed: ClosedTab) {
        if matches!(closed.kind, TabKind::Home | TabKind::Library) {
            return;
        }
        self.closed_tabs.retain(|c| c.kind != closed.kind);
        self.closed_tabs.push(closed);
        if self.closed_tabs.len() > CLOSED_MAX {
            self.closed_tabs.remove(0);
        }
    }

    pub(super) fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closed) = self.closed_tabs.pop() else {
            return;
        };
        match &closed.kind {
            TabKind::Document(id) => self.open_document(*id, None, window, cx),
            TabKind::Note(id) => self.open_note(*id, window, cx),
            TabKind::Direct(p) => self.open_direct_path(p.clone(), window, cx),
            TabKind::Home | TabKind::Library => {}
            TabKind::NotesWorkspace => self.goto_notes(window, cx),
        }
        if closed.pinned
            && self.pinned_count() < MAX_PINNED
            && let Some(idx) = self.tabs.iter().position(|t| t.kind == closed.kind)
        {
            self.pin_tab(idx, cx);
        }
    }

    /// Close every tab matching `close`. Pinned and permanent tabs stay;
    /// only a direct Close (or Ctrl+W) closes a pinned tab.
    pub(super) fn close_tabs_where(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        close: impl Fn(usize, &Tab) -> bool,
    ) {
        let targets: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i >= PERMANENT_TABS && !t.pinned && close(*i, t))
            .map(|(i, _)| i)
            .collect();
        for idx in targets.into_iter().rev() {
            self.close_tab(idx, window, cx);
        }
    }

    pub(super) fn cycle_tab(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let n = self.tabs.len() as i32;
        let next = (self.tabs.active as i32 + delta).rem_euclid(n) as usize;
        self.activate_tab(next, window, cx);
    }

    fn tab_key(kind: &TabKind) -> Option<String> {
        match kind {
            TabKind::Document(id) => Some(format!("doc:{id}")),
            TabKind::Note(id) => Some(format!("note:{id}")),
            TabKind::Direct(p) => Some(format!("direct:{}", p.display())),
            TabKind::NotesWorkspace => Some("notes-workspace".into()),
            TabKind::Home | TabKind::Library => None,
        }
    }

    /// Persist closable tabs (order, pinned flags, active) for session
    /// restore. Called on every tab mutation; suppressed while restoring.
    pub(super) fn save_session(&self) {
        if self.restoring_session {
            return;
        }
        let tabs: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .skip(PERMANENT_TABS)
            .filter_map(|t| {
                Self::tab_key(&t.kind)
                    .map(|key| serde_json::json!({"key": key, "pinned": t.pinned}))
            })
            .collect();
        let active = self
            .tabs
            .get(self.tabs.active)
            .and_then(|t| Self::tab_key(&t.kind));
        let raw = serde_json::json!({"tabs": tabs, "active": active}).to_string();
        if let Ok(mut store) = self.store.lock() {
            let _ = store.set_setting("session.tabs", &raw);
        }
    }

    /// Reopen the previous session's tabs once, on the first frame (the
    /// window exists by then). Pinned tabs re-pin through `pin_tab`, so
    /// segment order holds whatever else was opened first.
    pub(super) fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self
            .store
            .lock()
            .ok()
            .and_then(|s| s.get_setting("session.tabs").ok().flatten())
            .unwrap_or_default();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return;
        };
        let Some(entries) = value["tabs"].as_array() else {
            return;
        };
        self.restoring_session = true;
        for entry in entries.clone() {
            let Some(key) = entry["key"].as_str() else {
                continue;
            };
            let pinned = entry["pinned"].as_bool().unwrap_or(false);
            let kind =
                if let Some(id) = key.strip_prefix("doc:").and_then(|s| s.parse::<u64>().ok()) {
                    self.open_document(id, None, window, cx);
                    TabKind::Document(id)
                } else if let Some(id) = key
                    .strip_prefix("note:")
                    .and_then(|s| s.parse::<i64>().ok())
                {
                    self.open_note(id, window, cx);
                    TabKind::Note(id)
                } else if key == "notes-workspace" {
                    self.goto_notes(window, cx);
                    TabKind::NotesWorkspace
                } else if let Some(path) = key.strip_prefix("direct:") {
                    let path = PathBuf::from(path);
                    if !path.exists() {
                        continue;
                    }
                    let kind = TabKind::Direct(path.clone());
                    self.open_direct_path(path, window, cx);
                    kind
                } else {
                    continue;
                };
            if pinned && let Some(idx) = self.tabs.iter().position(|t| t.kind == kind) {
                self.pin_tab(idx, cx);
            }
        }
        if let Some(active_key) = value["active"].as_str()
            && let Some(idx) = self
                .tabs
                .iter()
                .position(|t| Self::tab_key(&t.kind).as_deref() == Some(active_key))
        {
            self.activate_tab(idx, window, cx);
        }
        self.restoring_session = false;
        self.save_session();
        cx.notify();
    }

    /// Leave notes focus mode, clearing the editor's own flag so
    /// returning to that tab later does not re-enter focus (Tauri
    /// exits focus mode whenever the surface changes).
    fn exit_focus_mode(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode
            && let Some(id) = self.focus_tab_id
            && let Some(tab) = self.tabs.iter().find(|t| t.id == id)
        {
            match &tab.view {
                TabView::Reader(e) => e.update(cx, |v, _| v.set_focus_mode(false)),
                TabView::Notes(e) => e.update(cx, |v, _| v.set_focus_mode(false)),
                TabView::NotesWorkspace(w) => {
                    if let Some(ed) = w.read(cx).editor_entity() {
                        ed.update(cx, |v, _| v.set_focus_mode(false));
                    }
                }
                _ => {}
            }
        }
        self.focus_mode = false;
        self.focus_tab_id = None;
    }

    /// Ctrl+Shift+F: toggle focus mode on the active document surface
    /// (notes editor/workspace or PDF reader — Tauri eligibility).
    pub(super) fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode {
            self.exit_focus_mode(cx);
            cx.notify();
            return;
        }
        let flipped = match &self.tabs[self.tabs.active].view {
            TabView::Reader(e) => {
                let on = !e.read(cx).focus_mode();
                e.update(cx, |v, cx| {
                    v.set_focus_mode(on);
                    cx.notify();
                });
                true
            }
            TabView::Notes(e) => {
                let on = !e.read(cx).focus_mode();
                e.update(cx, |v, cx| {
                    v.set_focus_mode(on);
                    cx.notify();
                });
                true
            }
            TabView::NotesWorkspace(w) => match w.read(cx).editor_entity() {
                Some(ed) => {
                    let on = !ed.read(cx).focus_mode();
                    ed.update(cx, |v, cx| {
                        v.set_focus_mode(on);
                        cx.notify();
                    });
                    true
                }
                None => false,
            },
            _ => false,
        };
        if flipped {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    pub(super) fn activate_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.focus_mode && idx != self.tabs.active {
            self.exit_focus_mode(cx);
        }
        if idx == 1 {
            self.refresh_docs(cx);
        }
        self.tabs.active = idx;
        if idx >= PERMANENT_TABS && !self.tabs[idx].pinned {
            let strip_ix = idx - PERMANENT_TABS - self.pinned_count();
            self.tab_scroll.scroll_to_item(strip_ix);
        }
        self.tab_menu = None;
        self.focus_active(window, cx);
        self.save_session();
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() || matches!(self.tabs[idx].kind, TabKind::Home | TabKind::Library)
        {
            return; // Home/Library tabs are permanent
        }
        let tab = self.tabs.remove(idx);
        if self.focus_tab_id == Some(tab.id) {
            self.focus_mode = false;
            self.focus_tab_id = None;
        }
        self.remember_closed(ClosedTab {
            kind: tab.kind.clone(),
            pinned: tab.pinned,
        });
        match &tab.view {
            TabView::Reader(v) => {
                let v = v.clone();
                v.update(cx, |view, _cx| view.release_all(window));
            }
            TabView::Notes(v) => {
                let v = v.clone();
                v.update(cx, |view, _cx| view.save_now());
            }
            TabView::NotesWorkspace(v) => {
                let v = v.clone();
                v.update(cx, |view, cx| view.save_now(cx));
            }
            TabView::Home => {}
        }
        if self.tabs.active >= self.tabs.len() {
            self.tabs.active = self.tabs.len() - 1;
        } else if idx < self.tabs.active {
            self.tabs.active -= 1;
        }
        self.focus_active(window, cx);
        self.save_session();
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
            let read_result = {
                let store = self.store.lock().expect("store poisoned");
                store.blobs().read(doc.blob)
            };
            let bytes = match read_result {
                Ok(bytes) => bytes,
                Err(e) => {
                    self.report_activity(format!("Could not read document: {e}"), true);
                    cx.notify();
                    return;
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
                    self.report_activity(format!("Unsupported format: {}", doc.display_name), true);
                    cx.notify();
                    return;
                }
            }
        };
        let id = self.tabs.allocate_id();
        self.tabs.push(Tab {
            id,
            label: doc.display_name.clone(),
            kind: TabKind::Document(doc_id),
            view,
            pinned: false,
        });
        self.tabs.active = self.tabs.len() - 1;
        self.focus_active(window, cx);
        self.save_session();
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
                let id = self.tabs.allocate_id();
                self.tabs.push(Tab {
                    id,
                    label: title.unwrap_or_else(|| "Untitled".into()),
                    kind: TabKind::Note(note_id),
                    view: TabView::Notes(entity),
                    pinned: false,
                });
                self.tabs.active = self.tabs.len() - 1;
                self.focus_active(window, cx);
                self.save_session();
            }
            Err(e) => self.report_activity(format!("Could not open note: {e}"), true),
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
                self.refresh_docs(cx);
                self.open_note(rec.id, window, cx);
            }
            Err(e) => {
                self.report_activity(format!("Could not create note: {e}"), true);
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
        let id = self.tabs.allocate_id();
        self.tabs.push(Tab {
            id,
            label,
            kind: TabKind::Direct(path),
            view: tab_view,
            pinned: false,
        });
        self.tabs.active = self.tabs.len() - 1;
        self.focus_active(window, cx);
        self.save_session();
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

    pub(super) fn goto_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.kind == TabKind::NotesWorkspace)
        {
            self.activate_tab(index, window, cx);
            return;
        }
        let store = self.store.clone();
        let view = cx.new(|cx| notes::NotesWorkspace::new(store, cx));
        let id = self.tabs.allocate_id();
        self.tabs.push(Tab {
            id,
            label: "Notes".into(),
            kind: TabKind::NotesWorkspace,
            view: TabView::NotesWorkspace(view),
            pinned: false,
        });
        self.tabs.active = self.tabs.len() - 1;
        self.focus_active(window, cx);
        self.save_session();
        cx.notify();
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
                self.report_activity(format!("Could not open workspace: {e}"), true);
                cx.notify();
                return;
            }
        };
        // Close every non-home tab against the *old* store (saves/releases).
        for idx in (1..self.tabs.len()).rev() {
            self.close_tab(idx, window, cx);
        }
        if let Err(e) = self.registry.switch(id) {
            self.report_activity(format!("Could not switch workspace: {e}"), true);
            cx.notify();
            return;
        }
        *self.store.lock().expect("store poisoned") = new_store;
        self.ws_menu_open = false;
        self.ws_creating = false;
        self.ws_name_input.clear();
        self.query.clear();
        self.query_cursor = 0;
        self.query_anchor = None;
        self.query_marked_range = None;
        self.hits.clear();
        self.library_trash = false;
        self.refresh_docs(cx);
        self.report_activity(format!("Workspace: {}", self.registry.active().name), false);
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
                self.report_activity(format!("Could not create workspace: {e}"), true);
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
