//! Custom titlebar: brand toggle, tab strip, search trigger,
//! window controls.
use super::util::*;
use super::*;
use crate::tooltip::TipExt;

struct TabMenuItem {
    id: &'static str,
    label: &'static str,
    hint: Option<&'static str>,
    icon: Option<&'static str>,
    disabled: bool,
}

impl AppView {
    /// One tab in the strip: icon, truncated label, close button where
    /// closable. Pinned tabs are narrow with a pin glyph (Kitab pattern);
    /// right-click opens the tab menu, middle-click closes.
    fn tab_element(&self, idx: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[idx];
        let active = idx == self.tabs.active;
        let permanent = idx < PERMANENT_TABS;
        let pinned = tab.pinned;
        let tip = if pinned {
            format!("Pinned · {}", tab.label)
        } else {
            tab.label.clone()
        };
        let icon: AnyElement = if pinned {
            icon_el("pin", 13.0)
        } else {
            match &tab.kind {
                TabKind::Home => icon_el("home", 14.0),
                TabKind::Library => icon_el("book", 14.0),
                TabKind::NotesWorkspace => icon_el("note", 14.0),
                TabKind::Note(_) => icon_el("note", 14.0),
                TabKind::Document(_) | TabKind::Direct(_) => doc_icon_img(
                    crate::icons::doc_icon_for_filename(
                        &tab.label,
                        crate::icons::DocIconStyle::Classic,
                        16,
                    ),
                    14.0,
                ),
            }
        };
        let label_el = if pinned {
            div()
                .flex_1()
                .min_w_0()
                .h(px(18.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(tab.label.clone())
                .into_any()
        } else {
            div()
                .w(px(TAB_LABEL_W))
                .h(px(18.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(tab.label.clone())
                .into_any()
        };
        let mut tab_el = div()
            .id(format!("tab-{}", tab.id))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .flex_none()
            .h(px(28.0))
            .overflow_hidden()
            .px_2()
            .py_1()
            .rounded_md()
            .text_sm()
            .bg(if active {
                theme().overlay(0.14)
            } else {
                theme().overlay(0.0)
            })
            .hover(|s| s.bg(theme().overlay(0.10)))
            .tip(tip.as_str())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_tab(idx, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if idx >= PERMANENT_TABS {
                        this.tab_menu = Some(TabMenu {
                            tab_id: this.tabs[idx].id,
                            x: f32::from(event.position.x),
                            y: f32::from(event.position.y),
                        });
                        cx.notify();
                    }
                }),
            )
            .child(icon)
            .child(label_el);
        if pinned {
            tab_el = tab_el.w(px(PIN_TAB_W));
        }
        if !permanent {
            let close_id = format!("tab-close-{}", tab.id);
            tab_el = tab_el
                .on_mouse_up(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.close_tab(idx, window, cx);
                    }),
                )
                .child(
                    div()
                        .id(close_id)
                        .cursor_pointer()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .hover(|s| s.bg(theme().overlay(0.18)))
                        .tip("Close tab")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(idx, window, cx);
                        }))
                        .child("×"),
                );
        }
        tab_el.into_any()
    }

    fn tab_menu_item(
        &self,
        item: TabMenuItem,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let mut row = div()
            .id(item.id)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_sm()
            .text_sm()
            .text_color(if item.disabled {
                theme().muted
            } else {
                theme().text
            });
        if !item.disabled {
            row = row
                .cursor_pointer()
                .hover(|s| s.bg(theme().overlay(0.12)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    action(this, window, cx);
                }));
        }
        if let Some(icon) = item.icon {
            row = row.child(icon_el(icon, 14.0));
        }
        row = row.child(div().flex_1().child(item.label));
        if let Some(hint) = item.hint {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(theme().muted)
                    .child(hint.to_string()),
            );
        }
        row.into_any()
    }

    /// Right-click tab menu (Kitab contents minus document tools):
    /// Pin/Unpin, Close, Close others/right, Reopen closed. Rendered as
    /// an overlay with an outside-click catcher.
    pub(super) fn render_tab_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(menu) = &self.tab_menu else {
            return div().into_any();
        };
        let Some(idx) = self.tabs.iter().position(|t| t.id == menu.tab_id) else {
            return div().into_any();
        };
        let pinned = self.tabs[idx].pinned;
        let pinned_n = self.pinned_count();
        let others_closable = self
            .tabs
            .iter()
            .enumerate()
            .any(|(i, t)| i >= PERMANENT_TABS && !t.pinned && i != idx);
        let right_closable = self
            .tabs
            .iter()
            .enumerate()
            .any(|(i, t)| i > idx && i >= PERMANENT_TABS && !t.pinned);
        let win_w = f32::from(window.bounds().size.width);
        let x = menu.x.min((win_w - 256.0).max(0.0));
        let y = menu.y;
        let make_sep = || div().h(px(1.0)).mx_1().my_1().bg(theme().overlay(0.12));
        let pin_item = if pinned {
            self.tab_menu_item(
                TabMenuItem {
                    id: "tab-menu-pin",
                    label: "Unpin tab",
                    hint: None,
                    icon: Some("pin"),
                    disabled: false,
                },
                cx,
                move |this, _, cx| this.unpin_tab(idx, cx),
            )
        } else {
            self.tab_menu_item(
                TabMenuItem {
                    id: "tab-menu-pin",
                    label: if pinned_n >= MAX_PINNED {
                        "Pin tab (up to 3 can be pinned)"
                    } else {
                        "Pin tab"
                    },
                    hint: None,
                    icon: Some("pin"),
                    disabled: pinned_n >= MAX_PINNED,
                },
                cx,
                move |this, _, cx| this.pin_tab(idx, cx),
            )
        };
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tab_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("tab-menu")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(248.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.14))
                    .bg(theme().surface)
                    .shadow_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _, _, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(pin_item)
                    .child(make_sep())
                    .child(self.tab_menu_item(
                        TabMenuItem {
                            id: "tab-menu-close",
                            label: "Close",
                            hint: Some("Ctrl+W"),
                            icon: Some("close"),
                            disabled: false,
                        },
                        cx,
                        move |this, window, cx| this.close_tab(idx, window, cx),
                    ))
                    .child(self.tab_menu_item(
                        TabMenuItem {
                            id: "tab-menu-close-others",
                            label: "Close other tabs",
                            hint: None,
                            icon: Some("close-others"),
                            disabled: !others_closable,
                        },
                        cx,
                        move |this, window, cx| {
                            this.close_tabs_where(window, cx, |i, _| i != idx);
                        },
                    ))
                    .child(self.tab_menu_item(
                        TabMenuItem {
                            id: "tab-menu-close-right",
                            label: "Close tabs to the right",
                            hint: None,
                            icon: Some("close-right"),
                            disabled: !right_closable,
                        },
                        cx,
                        move |this, window, cx| {
                            this.close_tabs_where(window, cx, |i, _| i > idx);
                        },
                    ))
                    .child(make_sep())
                    .child(self.tab_menu_item(
                        TabMenuItem {
                            id: "tab-menu-reopen",
                            label: "Reopen closed tab",
                            hint: Some("Ctrl+Shift+T"),
                            icon: Some("history"),
                            disabled: self.closed_tabs.is_empty(),
                        },
                        cx,
                        move |this, window, cx| this.reopen_closed_tab(window, cx),
                    )),
            )
            .into_any()
    }

    pub(super) fn render_titlebar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Pinned tabs stay fixed; regular tabs consume the flexible middle
        // area. Home and Library remain available from the sidebar.
        let mut fixed = div().flex().items_center().gap_1().flex_none();
        let mut scroll_strip = div()
            .id("tab-strip")
            .flex()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        for idx in PERMANENT_TABS..self.tabs.len() {
            let el = self.tab_element(idx, cx);
            if self.tabs[idx].pinned {
                fixed = fixed.child(el);
            } else {
                scroll_strip = scroll_strip.child(el);
            }
        }
        let new_tab = div()
            .id("tab-new")
            .cursor_pointer()
            .flex_none()
            .px_2()
            .py_1()
            .rounded_md()
            .hover(|s| s.bg(theme().overlay(0.10)))
            .tip("Open a document in a new tab")
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_document_action(window, cx);
            }))
            .child("+");
        let strip = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(fixed)
            .child(scroll_strip)
            .child(new_tab);

        // Ephemeral previews are not in the library yet: offer the
        // explicit import (v1 external-preview parity).
        let add_to_library: AnyElement =
            if matches!(self.tabs[self.tabs.active].kind, TabKind::Direct(_)) {
                div()
                    .id("tab-add-to-library")
                    .cursor_pointer()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().overlay(0.35))
                    .hover(|s| s.bg(theme().overlay(0.10)))
                    .tip("Copy this preview into your library")
                    .text_sm()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_active_to_library(window, cx);
                    }))
                    .child("Add to library")
                    .into_any()
            } else {
                div().into_any()
            };

        let search = div()
            .id("title-search")
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme().overlay(0.08))
            .hover(|s| s.bg(theme().overlay(0.16)))
            .tip_with_hint("Search or run a command", "Ctrl+K")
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
                    .bg(theme().overlay(0.15))
                    .child("Ctrl K"),
            );

        let window_controls = div()
            .id("window-controls")
            .flex()
            .items_center()
            .gap_1()
            .flex_none()
            .child(
                div()
                    .id("window-minimize")
                    .cursor_pointer()
                    .w(px(42.0))
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .hover(|s| s.bg(theme().overlay(0.12)))
                    .tip("Minimize")
                    .on_click(cx.listener(|_this, _, window, _cx| {
                        window.minimize_window();
                    }))
                    .child(icon_el("win-min", 14.0)),
            )
            .child(
                div()
                    .id("window-maximize")
                    .cursor_pointer()
                    .w(px(42.0))
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .hover(|s| s.bg(theme().overlay(0.12)))
                    .tip(if window.is_maximized() {
                        "Restore"
                    } else {
                        "Maximize"
                    })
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
                    .w(px(42.0))
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .hover(|s| s.bg(theme().caption_close))
                    .tip("Close")
                    .on_click(cx.listener(|_this, _, window, _cx| {
                        window.remove_window();
                    }))
                    .child(icon_el("close", 14.0)),
            );

        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .flex_none()
            .border_b_1()
            .border_color(theme().overlay(0.08))
            .bg(theme().overlay(0.03))
            .text_color(theme().text)
            .child(
                div()
                    .id("brand-toggle")
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .border_1()
                    .rounded_md()
                    .hover(|s| s.bg(theme().overlay(0.10)))
                    .tip("Toggle sidebar")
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
                    .id("titlebar-actions")
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap_2()
                    .child(add_to_library)
                    .child(search)
                    .child(window_controls),
            )
            .into_any()
    }

    // ---- render: sidebar ----

    pub(super) fn nav_row(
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
                theme().overlay(0.14)
            } else {
                theme().overlay(0.0)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                action(this, window, cx);
            }))
            .child(label.to_string())
            .into_any()
    }
}
