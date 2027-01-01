//! Hippocodex v2 GPUI views: application shell (library ⇄ reader) and the
//! PDF reader viewport.

pub mod app;
pub mod icons;
pub mod notes_view;
pub mod reader;
pub mod single_instance;
mod tooltip;

pub use app::{AppView, workspace_dir};
pub use fonts::{UI_FONT_FAMILY, register_fonts};
/// Bundled fonts live in `hippo-theme` (registration + options); this
/// alias keeps `crate::fonts::…` paths working inside the UI crate.
pub(crate) use hippo_theme::fonts;
pub use icons::{Assets, DocIconStyle, doc_icon_for_filename, icon};
pub use notes_view::NotesView;
pub use reader::ReaderView;

/// Active colour tokens (paint-time read; the built-in dark theme today).
/// Colour literals belong in `hippo-theme` — `scripts/check_source.py`
/// rejects them anywhere else.
pub(crate) fn theme() -> hippo_theme::Theme {
    hippo_theme::Theme::dark()
}
