//! Hippocodex colour tokens: the single source of paint colours for the
//! GPUI shell. Views read tokens from the active [`Theme`] at paint time;
//! colour literals anywhere else are rejected by `scripts/check_source.py`.
//!
//! Only the built-in dark theme exists today (the app's original hard-coded
//! palette); a light theme would swap these values with no call-site change.

pub mod fonts;

use gpui::{Hsla, Rgba, hsla, rgb};

/// Colour tokens for one appearance. Opaque tokens are `Rgba`; tokens with
/// alpha are `Hsla`. Helpers [`Theme::overlay`]/[`Theme::scrim`] derive
/// alpha variants of the theme's neutral foreground/background.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Primary text/icon colour.
    pub text: Rgba,
    /// Secondary text (captions, placeholders, inactive labels).
    pub muted: Rgba,
    /// Dimmer secondary text.
    pub subtle_text: Rgba,
    /// Near-primary secondary text (settings values).
    pub soft_text: Rgba,
    /// Raised modal surface.
    pub surface: Rgba,
    /// Stronghair line / border.
    pub line: Rgba,
    /// Faint line / border.
    pub faint_line: Rgba,
    /// Tooltip card background.
    pub tooltip_bg: Rgba,
    /// Tooltip card foreground.
    pub tooltip_fg: Rgba,
    /// Tooltip hint line (shortcuts).
    pub tooltip_hint: Rgba,
    /// Destructive text.
    pub danger_text: Rgba,
    /// Destructive action background.
    pub danger_bg: Rgba,
    /// Destructive action border.
    pub danger_border: Hsla,
    /// Window-close caption hover (Windows convention).
    pub caption_close: Rgba,
    /// Rendered-page placeholder background.
    pub page_bg: Rgba,
    /// Rendered-page placeholder foreground.
    pub page_fg: Rgba,
    /// Checked-checkbox fill.
    pub check_on: Hsla,
    /// Checked-checkbox border.
    pub check_on_border: Hsla,
    /// In-document find: current hit / other hits.
    pub find_current: Hsla,
    pub find_other: Hsla,
    /// Text-selection overlay while dragging / once resolved.
    pub sel_drag: Hsla,
    pub sel_done: Hsla,
    /// Named mark colours (also matched by name in `reader/page.rs`).
    pub mark_red: Hsla,
    pub mark_green: Hsla,
    pub mark_blue: Hsla,
    pub mark_yellow: Hsla,
}

impl Theme {
    /// The built-in dark theme: the palette the shell shipped with before
    /// tokens were extracted.
    pub fn dark() -> Theme {
        Theme {
            text: rgb(0xffffff),
            muted: rgb(0x888888),
            subtle_text: rgb(0xaaaaaa),
            soft_text: rgb(0xcccccc),
            surface: rgb(0x1e1e1e),
            line: rgb(0x444444),
            faint_line: rgb(0x666666),
            tooltip_bg: rgb(0x262626),
            tooltip_fg: rgb(0xffffff),
            tooltip_hint: rgb(0x9a9a9a),
            danger_text: rgb(0xfca5a5),
            danger_bg: rgb(0xb91c1c),
            danger_border: hsla(0.0, 0.7, 0.6, 0.45),
            caption_close: rgb(0xe81123),
            page_bg: rgb(0xffffff),
            page_fg: rgb(0x000000),
            check_on: hsla(0.58, 0.7, 0.5, 0.85),
            check_on_border: hsla(0.58, 0.7, 0.55, 0.9),
            find_current: hsla(0.12, 1.0, 0.55, 0.55),
            find_other: hsla(0.16, 1.0, 0.65, 0.35),
            sel_drag: hsla(0.58, 0.8, 0.6, 0.25),
            sel_done: hsla(0.58, 0.8, 0.6, 0.35),
            mark_red: hsla(0.0, 1.0, 0.6, 0.35),
            mark_green: hsla(0.33, 1.0, 0.6, 0.35),
            mark_blue: hsla(0.58, 0.9, 0.65, 0.35),
            mark_yellow: hsla(0.16, 1.0, 0.6, 0.35),
        }
    }

    /// White at the given alpha — the shell's standard overlay (hover washes,
    /// borders, selection fills on the dark theme).
    pub fn overlay(&self, alpha: f32) -> Hsla {
        hsla(0.0, 0.0, 1.0, alpha)
    }

    /// Black at the given alpha — scrims behind modal sheets.
    pub fn scrim(&self, alpha: f32) -> Hsla {
        hsla(0.0, 0.0, 0.0, alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_tokens_are_the_shipped_palette() {
        let t = Theme::dark();
        assert_eq!(t.muted, rgb(0x888888));
        assert_eq!(t.tooltip_bg, rgb(0x262626));
        assert_eq!(t.caption_close, rgb(0xe81123));
        assert_eq!(t.overlay(0.10), hsla(0.0, 0.0, 1.0, 0.10));
        assert_eq!(t.scrim(0.55), hsla(0.0, 0.0, 0.0, 0.55));
        assert_eq!(t.text, t.page_bg);
        assert_ne!(t.check_on, t.check_on_border);
    }
}
