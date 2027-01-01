//! Notes workspace: searchable note list beside the selected editor.
use super::*;
use crate::notes_view::NotesView;

struct NoteRow {
    id: i64,
    title: String,
    excerpt: String,
}

pub(super) struct NotesWorkspace {
    store: Arc<Mutex<Store>>,
    pub(super) focus: FocusHandle,
    list_scroll: ScrollHandle,
    pub(super) query: String,
    pub(super) query_cursor: usize,
    pub(super) query_anchor: Option<usize>,
    pub(super) query_marked_range: Option<std::ops::Range<usize>>,
    pub(super) query_geometry: Rc<RefCell<Option<search_input::SearchGeometry>>>,
    pub(super) mouse_selecting: bool,
    editor: Option<gpui::Entity<NotesView>>,
    selected_id: Option<i64>,
    status: Option<String>,
}

impl NotesWorkspace {
    pub(super) fn new(store: Arc<Mutex<Store>>, cx: &mut Context<Self>) -> Self {
        Self {
            store,
            focus: cx.focus_handle(),
            list_scroll: ScrollHandle::new(),
            query: String::new(),
            query_cursor: 0,
            query_anchor: None,
            query_marked_range: None,
            query_geometry: Rc::new(RefCell::new(None)),
            mouse_selecting: false,
            editor: None,
            selected_id: None,
            status: None,
        }
    }

    pub(super) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn save_now(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, _cx| editor.save_now());
        }
    }

    pub(super) fn set_font_family(&mut self, family: Option<String>, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.set_font_family(family);
                cx.notify();
            });
        }
    }

    fn rows(&self) -> Result<Vec<NoteRow>, String> {
        let query = self.query.trim();
        let store = self
            .store
            .lock()
            .map_err(|_| "note store lock poisoned".to_string())?;
        if !query.is_empty() {
            return store
                .search_notes(query, 100)
                .map(|hits| {
                    hits.into_iter()
                        .map(|hit| NoteRow {
                            id: hit.note_id,
                            title: if hit.title.trim().is_empty() {
                                "Untitled".into()
                            } else {
                                hit.title
                            },
                            excerpt: hit.snippet,
                        })
                        .collect()
                })
                .map_err(|error| error.to_string());
        }
        store
            .list_note_summaries()
            .map(|notes| {
                notes
                    .into_iter()
                    .map(|note| NoteRow {
                        id: note.id,
                        title: note
                            .title
                            .filter(|title| !title.trim().is_empty())
                            .unwrap_or_else(|| "Untitled".into()),
                        excerpt: note.excerpt,
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())
    }

    fn select_note(&mut self, note_id: i64, cx: &mut Context<Self>) {
        if self.selected_id == Some(note_id) {
            return;
        }
        match NotesView::load_record(&self.store, note_id) {
            Ok((doc, title, revision)) => {
                let store = self.store.clone();
                self.editor = Some(cx.new(|cx| {
                    NotesView::new(doc, title, Some(store), Some(note_id), revision, cx)
                }));
                self.selected_id = Some(note_id);
                self.status = None;
            }
            Err(error) => self.status = Some(format!("Could not open note: {error}")),
        }
        cx.notify();
    }

    fn create_note(&mut self, cx: &mut Context<Self>) {
        let doc = hippo_notes::Document::empty();
        let result = hippo_notes::schema::validate(&doc).and_then(|()| {
            serde_json::to_string(&doc.to_json())
                .map_err(|error| format!("note serialization failed: {error}"))
        });
        let created = match result {
            Ok(json) => self
                .store
                .lock()
                .map_err(|_| "note store lock poisoned".to_string())
                .and_then(|mut store| {
                    store
                        .create_note(None, Some("Untitled"), &json, "")
                        .map_err(|error| error.to_string())
                }),
            Err(error) => Err(error),
        };
        match created {
            Ok(note) => self.select_note(note.id, cx),
            Err(error) => {
                self.status = Some(format!("Could not create note: {error}"));
                cx.notify();
            }
        }
    }
}

impl Render for NotesWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let mut list = div()
            .id("notes-list-panel")
            .w(px(288.0))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_r_1()
            .border_color(theme().overlay(0.08))
            .text_color(theme().text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_lg().child("Notes"))
                    .child(
                        div()
                            .id("notes-create")
                            .cursor_pointer()
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .bg(theme().overlay(0.10))
                            .hover(|style| style.bg(theme().overlay(0.16)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_note(cx);
                                if let Some(editor) = &this.editor {
                                    let focus = editor.read(cx).focus_handle();
                                    window.focus(&focus, cx);
                                }
                            }))
                            .child("+ New"),
                    ),
            )
            .child(
                div()
                    .id("notes-search")
                    .h(px(32.0))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.12))
                    .bg(theme().overlay(0.04))
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        search_input::handle_key_down(this, event, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            search_input::mouse_down(this, event.position, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        search_input::mouse_move(this, event.position, window, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _cx| search_input::mouse_up(this)),
                    )
                    .child(search_input::SearchInputElement::new(
                        cx.entity(),
                        "Search notes…",
                    )),
            );

        list = match rows {
            Ok(rows) if rows.is_empty() => list.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme().muted)
                    .child(if self.query.is_empty() {
                        "No notes yet. Create one to get started."
                    } else {
                        "No notes match your search."
                    }),
            ),
            Ok(rows) => {
                let mut scroller = div()
                    .id("notes-list")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll);
                for row in rows {
                    let active = self.selected_id == Some(row.id);
                    let id = row.id;
                    scroller = scroller.child(
                        div()
                            .id(format!("notes-row-{id}"))
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_2()
                            .py_2()
                            .rounded_md()
                            .bg(if active {
                                theme().overlay(0.14)
                            } else {
                                theme().overlay(0.0)
                            })
                            .hover(|style| style.bg(theme().overlay(0.10)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_note(id, cx);
                                if let Some(editor) = &this.editor {
                                    let focus = editor.read(cx).focus_handle();
                                    window.focus(&focus, cx);
                                }
                            }))
                            .child(div().text_sm().child(row.title))
                            .child(div().text_xs().text_color(theme().muted).child(
                                if row.excerpt.is_empty() {
                                    "Empty note".to_string()
                                } else {
                                    row.excerpt
                                },
                            )),
                    );
                }
                list.child(scroller)
            }
            Err(error) => list.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme().danger_text)
                    .child(format!("Could not load notes: {error}")),
            ),
        };
        if let Some(status) = &self.status {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(theme().danger_text)
                    .child(status.clone()),
            );
        }

        let editor: AnyElement = match self.editor.clone() {
            Some(editor) => div().flex_1().min_w_0().h_full().child(editor).into_any(),
            None => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme().muted)
                .child(
                    self.status
                        .clone()
                        .unwrap_or_else(|| "Select a note or create a new one.".into()),
                )
                .into_any(),
        };

        div()
            .size_full()
            .flex()
            .track_focus(&self.focus)
            .child(list)
            .child(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn notes_workspace_searches_and_opens_notes(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("hippo-notes-list-{}-{stamp}", std::process::id()));
        let store = Arc::new(Mutex::new(Store::open(&root).unwrap()));
        let doc = hippo_notes::Document::empty();
        let body = serde_json::to_string(&doc.to_json()).unwrap();
        let note = store
            .lock()
            .unwrap()
            .create_note(None, Some("Search target"), &body, "needle excerpt")
            .unwrap();
        let workspace = cx.new(|cx| NotesWorkspace::new(store.clone(), cx));

        let first = workspace.read_with(cx, |view, _| view.rows().unwrap());
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "Search target");

        workspace.update(cx, |view, cx| {
            view.query = "needle".into();
            view.select_note(note.id, cx);
        });
        let (filtered, selected, has_editor) = workspace.read_with(cx, |view, _| {
            (
                view.rows().unwrap(),
                view.selected_id,
                view.editor.is_some(),
            )
        });
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].excerpt, "needle excerpt");
        assert_eq!(selected, Some(note.id));
        assert!(has_editor);

        drop(workspace);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}
