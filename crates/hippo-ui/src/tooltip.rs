//! Styled tooltips for icon-only controls (v1 `Tooltip` parity): a
//! small dark, bordered, shadowed card with an optional grey hint line
//! (usually a keyboard shortcut). GPUI tooltip builders must return a
//! view entity, hence the tiny `TooltipView` below.
//!
//! Usage: `div().id("x").tip("Label")` / `.tip_with_hint("Label", "Ctrl+K")`
//! (the element needs an `.id()` so it is stateful).

use gpui::prelude::*;
use gpui::{AnyView, App, Context, Div, Render, SharedString, Stateful, Window, div};

use crate::theme;

struct TooltipView {
    text: SharedString,
    hint: Option<SharedString>,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_0()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme().overlay(0.14))
            .bg(theme().tooltip_bg)
            .shadow_md()
            .text_color(theme().tooltip_fg);
        col = col.child(div().text_sm().child(self.text.clone()));
        if let Some(hint) = &self.hint {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(theme().tooltip_hint)
                    .child(hint.clone()),
            );
        }
        col
    }
}

fn styled_tooltip(
    text: String,
    hint: Option<String>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_window, cx| {
        cx.new(|_| TooltipView {
            text: text.clone().into(),
            hint: hint.clone().map(Into::into),
        })
        .into()
    }
}

/// Fluent tooltip attachment for stateful divs, with a short show delay
/// so tooltips feel responsive without flashing on quick mouse sweeps.
pub trait TipExt: Sized {
    fn tip(self, text: &str) -> Self;
    fn tip_with_hint(self, text: &str, hint: &str) -> Self;
}

impl TipExt for Stateful<Div> {
    fn tip(self, text: &str) -> Self {
        self.tooltip(styled_tooltip(text.to_string(), None))
            .tooltip_show_delay(std::time::Duration::from_millis(350))
    }

    fn tip_with_hint(self, text: &str, hint: &str) -> Self {
        self.tooltip(styled_tooltip(text.to_string(), Some(hint.to_string())))
            .tooltip_show_delay(std::time::Duration::from_millis(350))
    }
}
