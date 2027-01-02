//! Notes workspace: searchable note list beside the selected editor.
use super::*;
use crate::notes_view::NotesView;
use crate::tooltip::TipExt;

struct NoteRow {
    id: i64,
    title: String,
}

const NOTES_LIST_MIN_WIDTH: f32 = 220.0;
const NOTES_LIST_MAX_WIDTH: f32 = 520.0;
const NOTES_EDITOR_MIN_WIDTH: f32 = 320.0;
const NOTES_LIST_DEFAULT_WIDTH: f32 = 340.0;

pub(super) struct NotesWorkspace {
    store: Arc<Mutex<Store>>,
    pub(super) focus: FocusHandle,
    /// The search field's own focus handle. Sharing `focus` with the
    /// workspace shell/resizer breaks GPUI's focus path: keydown then
    /// dispatches to the shell element, so the search div's
    /// on_key_down (backspace/delete/arrows) never fires while IME
    /// typing still works.
    pub(super) search_focus: FocusHandle,
    list_scroll: ScrollHandle,
    list_width: f32,
    list_visible: bool,
    resize_drag: Option<(f32, f32)>,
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
        let (list_width, list_visible) = store
            .lock()
            .ok()
            .map(|store| {
                let width = store
                    .get_setting("notes.list_width")
                    .ok()
                    .flatten()
                    .and_then(|value| value.parse::<f32>().ok())
                    .filter(|width| width.is_finite())
                    .unwrap_or(NOTES_LIST_DEFAULT_WIDTH)
                    .clamp(NOTES_LIST_MIN_WIDTH, NOTES_LIST_MAX_WIDTH);
                let visible = store
                    .get_setting("notes.list_visible")
                    .ok()
                    .flatten()
                    .and_then(|value| value.parse::<bool>().ok())
                    .unwrap_or(true);
                (width, visible)
            })
            .unwrap_or((NOTES_LIST_DEFAULT_WIDTH, true));
        Self {
            store,
            focus: cx.focus_handle(),
            search_focus: cx.focus_handle(),
            list_scroll: ScrollHandle::new(),
            list_width,
            list_visible,
            resize_drag: None,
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

    /// The embedded editor entity, if a note is open.
    pub(super) fn editor_entity(&self) -> Option<gpui::Entity<NotesView>> {
        self.editor.clone()
    }

    /// Whether the embedded editor is in focus mode (list pane hidden).
    pub(super) fn focus_mode(&self, cx: &gpui::App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|e| e.read(cx).focus_mode())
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
            let hits = store
                .search_notes(query, 100)
                .map_err(|error| error.to_string());
            return hits?
                .into_iter()
                .map(|hit| {
                    let note = store
                        .get_note(hit.note_id)
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| format!("note {} not found", hit.note_id))?;
                    Ok(NoteRow {
                        id: note.id,
                        title: crate::notes_view::title_from_json(
                            &note.body_json,
                            note.title.as_deref().or(Some(hit.title.as_str())),
                        )
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or_else(|| "Untitled".into()),
                    })
                })
                .collect();
        }
        store
            .list_all_notes()
            .map_err(|error| error.to_string())
            .and_then(|notes| {
                notes
                    .into_iter()
                    .map(|note| {
                        Ok(NoteRow {
                            id: note.id,
                            title: crate::notes_view::title_from_json(
                                &note.body_json,
                                note.title.as_deref(),
                            )
                            .filter(|title| !title.trim().is_empty())
                            .unwrap_or_else(|| "Untitled".into()),
                        })
                    })
                    .collect()
            })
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
            Ok(note) => {
                self.query.clear();
                self.query_cursor = 0;
                self.query_anchor = None;
                self.query_marked_range = None;
                self.select_note(note.id, cx);
            }
            Err(error) => {
                self.status = Some(format!("Could not create note: {error}"));
                cx.notify();
            }
        }
    }

    fn persist_list_layout(&mut self) {
        let result = self
            .store
            .lock()
            .map_err(|error| error.to_string())
            .and_then(|mut store| {
                store
                    .set_setting("notes.list_width", &self.list_width.to_string())
                    .map_err(|error| error.to_string())?;
                store
                    .set_setting(
                        "notes.list_visible",
                        if self.list_visible { "true" } else { "false" },
                    )
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = result {
            self.status = Some(format!("Could not save Notes layout: {error}"));
        }
    }

    fn clamp_list_width(width: f32, window: &Window) -> f32 {
        let available = (f32::from(window.bounds().size.width) - NOTES_EDITOR_MIN_WIDTH)
            .clamp(NOTES_LIST_MIN_WIDTH, NOTES_LIST_MAX_WIDTH);
        width.clamp(NOTES_LIST_MIN_WIDTH, available)
    }

    fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.list_visible = !self.list_visible;
        self.persist_list_layout();
        cx.notify();
    }
}

impl Render for NotesWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor_focus = self.focus_mode(cx);
        let rows = self.rows();
        let mut shell = div()
            .size_full()
            .flex()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let key = &event.keystroke;
                let modified = key.modifiers.control || key.modifiers.platform;
                if modified && key.modifiers.shift && key.key.eq_ignore_ascii_case("l") {
                    this.toggle_list(cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let Some((start_x, start_width)) = this.resize_drag else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.resize_drag = None;
                    this.persist_list_layout();
                    cx.notify();
                    return;
                }
                this.list_width = Self::clamp_list_width(
                    start_width + (f32::from(event.position.x) - start_x),
                    window,
                );
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.resize_drag.take().is_some() {
                        this.persist_list_layout();
                        cx.notify();
                    }
                }),
            );

        if self.list_visible && !editor_focus {
            let mut list = div()
                .id("notes-list-panel")
                .debug_selector(|| "notes-list-panel".to_owned())
                .w(px(self.list_width))
                .max_w(px(Self::clamp_list_width(self.list_width, window)))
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
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("notes-hide-list")
                                        .cursor_pointer()
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .hover(|style| style.bg(theme().overlay(0.10)))
                                        .tip("Hide note list (Ctrl/Cmd+Shift+L)")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_list(cx);
                                        }))
                                        .child("Hide"),
                                )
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
                        ),
                )
                .child(
                    div()
                        .id("notes-search")
                        .debug_selector(|| "notes-search".to_owned())
                        .h(px(32.0))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme().overlay(0.12))
                        .bg(theme().overlay(0.04))
                        .track_focus(&self.search_focus)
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
                        .child(if self.query.trim().is_empty() {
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
                                .child(div().text_sm().child(row.title)),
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
            shell = shell.child(list).child(
                div()
                    .id("notes-list-resizer")
                    .debug_selector(|| "notes-list-resizer".to_owned())
                    .w(px(6.0))
                    .flex_none()
                    .h_full()
                    .relative()
                    .cursor(gpui::CursorStyle::ResizeColumn)
                    .track_focus(&self.focus)
                    .child(
                        div()
                            .mx_auto()
                            .w(px(2.0))
                            .h_full()
                            .when(self.resize_drag.is_some(), |div| {
                                div.bg(theme().overlay(0.35))
                            })
                            .when(self.resize_drag.is_none(), |div| {
                                div.hover(|div| div.bg(theme().overlay(0.25)))
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            if event.click_count > 1 {
                                this.list_width =
                                    Self::clamp_list_width(NOTES_LIST_DEFAULT_WIDTH, window);
                                this.persist_list_layout();
                            } else {
                                this.resize_drag =
                                    Some((f32::from(event.position.x), this.list_width));
                            }
                            window.focus(&this.focus, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        let direction = match event.keystroke.key.as_str() {
                            "left" => -16.0,
                            "right" => 16.0,
                            _ => return,
                        };
                        this.list_width =
                            Self::clamp_list_width(this.list_width + direction, window);
                        this.persist_list_layout();
                        cx.stop_propagation();
                        cx.notify();
                    })),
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

        if self.list_visible || editor_focus {
            shell.child(editor)
        } else {
            shell.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(36.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .px_3()
                            .child(
                                div()
                                    .id("notes-show-list")
                                    .debug_selector(|| "notes-show-list".to_owned())
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .hover(|style| style.bg(theme().overlay(0.10)))
                                    .tip("Show note list (Ctrl/Cmd+Shift+L)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_list(cx);
                                    }))
                                    .child("Show notes"),
                            ),
                    )
                    .child(editor),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, MouseButton, TestAppContext, point, px};

    #[gpui::test]
    fn notes_workspace_searches_and_opens_notes(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("hippo-notes-list-{}-{stamp}", std::process::id()));
        let store = Arc::new(Mutex::new(Store::open(&root).unwrap()));
        let mut doc = hippo_notes::Document::empty();
        doc.root.content = vec![hippo_notes::Node::paragraph("First line title")];
        doc.normalize_ids().unwrap();
        let body = serde_json::to_string(&doc.to_json()).unwrap();
        let note = store
            .lock()
            .unwrap()
            .create_note(None, Some("Search target"), &body, "needle excerpt")
            .unwrap();
        let workspace = cx.new(|cx| NotesWorkspace::new(store.clone(), cx));

        let first = workspace.read_with(cx, |view, _| view.rows().unwrap());
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "First line title");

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
        assert_eq!(filtered[0].title, "First line title");
        assert_eq!(selected, Some(note.id));
        assert!(has_editor);

        drop(workspace);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[gpui::test]
    fn notes_search_backspace_and_delete_edit_at_cursor(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "hippo-notes-search-keys-{}-{stamp}",
            std::process::id()
        ));
        let store = Arc::new(Mutex::new(Store::open(&root).unwrap()));
        let store_for_view = store.clone();
        let (workspace, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesWorkspace::new(store_for_view, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        let bounds = cx
            .debug_bounds("notes-search")
            .expect("search field is rendered");
        cx.simulate_click(
            point(bounds.left() + px(12.0), bounds.top() + px(10.0)),
            Modifiers::default(),
        );
        cx.simulate_input("needle");
        workspace.read_with(cx, |view, _| {
            assert_eq!(view.query, "needle");
            assert_eq!(view.query_cursor, 6);
        });

        cx.simulate_keystrokes("backspace");
        workspace.read_with(cx, |view, _| {
            assert_eq!(view.query, "needl");
            assert_eq!(view.query_cursor, 5);
        });

        cx.simulate_keystrokes("left");
        cx.simulate_keystrokes("left");
        cx.simulate_keystrokes("delete");
        workspace.read_with(cx, |view, _| {
            assert_eq!(view.query, "neel", "delete removes the char at the cursor");
            assert_eq!(view.query_cursor, 3);
        });

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("backspace");
        workspace.read_with(cx, |view, _| {
            assert_eq!(view.query, "", "backspace deletes the selection");
            assert_eq!(view.query_cursor, 0);
        });

        drop(workspace);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[gpui::test]
    fn notes_list_resizes_persists_and_toggles_with_shortcut(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("hippo-notes-layout-{}-{stamp}", std::process::id()));
        let store = Arc::new(Mutex::new(Store::open(&root).unwrap()));
        let store_for_view = store.clone();
        let (workspace, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesWorkspace::new(store_for_view, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        let initial_width = workspace.read_with(cx, |view, _| view.list_width);
        let bounds = cx
            .debug_bounds("notes-list-resizer")
            .expect("list resizer is rendered");
        let start = point(bounds.left() + px(2.0), bounds.top() + px(40.0));
        let end = point(start.x + px(64.0), start.y);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());

        workspace.read_with(cx, |view, _| {
            assert!((view.list_width - (initial_width + 64.0)).abs() < 1.0);
            assert!(view.resize_drag.is_none());
        });
        assert_eq!(
            store
                .lock()
                .unwrap()
                .get_setting("notes.list_width")
                .unwrap()
                .unwrap(),
            (initial_width + 64.0).to_string()
        );

        cx.simulate_keystrokes("ctrl-shift-l");
        workspace.read_with(cx, |view, _| assert!(!view.list_visible));
        assert!(cx.debug_bounds("notes-list-panel").is_none());
        assert!(cx.debug_bounds("notes-show-list").is_some());
        assert_eq!(
            store
                .lock()
                .unwrap()
                .get_setting("notes.list_visible")
                .unwrap()
                .as_deref(),
            Some("false")
        );

        cx.simulate_keystrokes("ctrl-shift-l");
        workspace.read_with(cx, |view, _| assert!(view.list_visible));
        assert!(cx.debug_bounds("notes-list-panel").is_some());

        workspace.update(cx, |view, cx| {
            view.query = "no matching note".into();
            view.create_note(cx);
        });
        workspace.read_with(cx, |view, _| {
            assert!(view.query.is_empty());
            assert!(
                view.rows()
                    .unwrap()
                    .iter()
                    .any(|row| row.title == "Untitled")
            );
        });
        drop(workspace);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}
