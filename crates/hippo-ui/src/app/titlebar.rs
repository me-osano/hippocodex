//! Custom titlebar: brand toggle, tab strip, search trigger,
//! window controls.
use super::util::*;
use super::*;
use crate::tooltip::TipExt;

impl AppView {
    pub(super) fn render_titlebar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                    theme().overlay(0.14)
                } else {
                    theme().overlay(0.0)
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
            strip = strip.child(tab_el);
        }
        strip = strip.child(
            div()
                .id("tab-new")
                .cursor_pointer()
                .px_2()
                .py_1()
                .rounded_md()
                .hover(|s| s.bg(theme().overlay(0.10)))
                .tip("New tab")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.activate_tab(0, window, cx);
                }))
                .child("+"),
        );

        // Ephemeral previews are not in the library yet: offer the
        // explicit import (v1 external-preview parity).
        let add_to_library: AnyElement =
            if matches!(self.tabs[self.active].kind, TabKind::Direct(_)) {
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
            .child(add_to_library)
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
                    ),
            )
            .child(
                div()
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
                    ),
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
