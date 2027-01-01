//! Collapsible sidebar: icon rail / resizable panel with nav,
//! recents, and the workspace switcher.
use super::util::*;
use super::*;
use crate::tooltip::TipExt;

impl AppView {
    pub(super) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let on_home = self.tabs.active == 0;
        let on_library =
            self.tabs[self.tabs.active].kind == TabKind::Library && !self.library_trash;
        let on_notes = matches!(
            &self.tabs[self.tabs.active].kind,
            TabKind::NotesWorkspace | TabKind::Note(_)
        );
        let on_trash = self.tabs[self.tabs.active].kind == TabKind::Library && self.library_trash;
        if !self.sidebar_open {
            // Rail mode (v1): icon buttons only.
            let rail_item =
                |id: &str,
                 glyph: &str,
                 tip: &str,
                 hint: Option<&str>,
                 active: bool,
                 cx: &mut Context<Self>,
                 action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let base = div()
                        .id(id.to_string())
                        .cursor_pointer()
                        .size(px(40.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .bg(if active {
                            theme().overlay(0.14)
                        } else {
                            theme().overlay(0.0)
                        })
                        .hover(move |s| {
                            s.bg(if active {
                                theme().overlay(0.20)
                            } else {
                                theme().overlay(0.10)
                            })
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            action(this, window, cx);
                        }))
                        .child(icon_el(glyph, 18.0));
                    match hint {
                        Some(hint) => base.tip_with_hint(tip, hint).into_any(),
                        None => base.tip(tip).into_any(),
                    }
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
                .border_color(theme().overlay(0.08))
                .text_color(theme().text)
                .child(rail_item(
                    "rail-open",
                    "↥",
                    "Open Document…",
                    Some("Ctrl+O"),
                    false,
                    cx,
                    Self::open_document_action,
                ))
                .child(rail_item(
                    "rail-home",
                    "⌂",
                    "Home",
                    None,
                    on_home,
                    cx,
                    Self::goto_home,
                ))
                .child(rail_item(
                    "rail-library",
                    "book",
                    "Library",
                    None,
                    on_library,
                    cx,
                    Self::goto_library,
                ))
                .child(rail_item(
                    "rail-notes",
                    "note",
                    "Notes",
                    None,
                    on_notes,
                    cx,
                    Self::goto_notes,
                ))
                .child(rail_item(
                    "rail-import",
                    "plus",
                    "Import…",
                    None,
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
                    "Trash",
                    None,
                    on_trash,
                    cx,
                    Self::goto_trash,
                ))
                .child(rail_item(
                    "rail-workspace",
                    "user-circle",
                    "Workspaces",
                    None,
                    false,
                    cx,
                    |this, window, cx| {
                        this.sidebar_open = true;
                        this.ws_menu_open = true;
                        this.persist_sidebar_settings();
                        this.activate_tab(0, window, cx);
                    },
                ))
                .child(div().flex_1())
                .child(rail_item(
                    "rail-settings",
                    "settings",
                    "Settings",
                    Some("Ctrl+,"),
                    self.settings_open,
                    cx,
                    Self::toggle_settings,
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
            .border_color(theme().overlay(0.08))
            .text_color(theme().text)
            .child(self.nav_row("nav-home".into(), "Home", on_home, cx, Self::goto_home))
            .child(self.nav_row(
                "nav-library".into(),
                "Library",
                on_library,
                cx,
                Self::goto_library,
            ))
            .child(self.nav_row("nav-notes".into(), "Notes", on_notes, cx, Self::goto_notes))
            .child(self.nav_row("nav-trash".into(), "Trash", on_trash, cx, Self::goto_trash))
            .child(self.nav_row(
                "nav-open".into(),
                "Open Document…",
                false,
                cx,
                Self::open_document_action,
            ))
            .child(div().py_1().child("Recent"))
            .child(div().px_2().text_color(theme().muted).child("Documents"));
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
                    .child(doc_primary_name(doc)),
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
            col = col.child(div().px_2().text_color(theme().muted).child("Workspaces"));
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
                            theme().overlay(0.14)
                        } else {
                            theme().overlay(0.0)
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
                        .bg(theme().overlay(0.12))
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
        col = col.child(self.nav_row(
            "nav-settings".into(),
            "Settings",
            self.settings_open,
            cx,
            Self::toggle_settings,
        ));
        let active_name = self.registry.active().name.clone();
        col = col.child(
            div()
                .id("workspace-switcher")
                .cursor_pointer()
                .tip("Switch workspace")
                .px_2()
                .py_1()
                .text_color(theme().muted)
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
}
