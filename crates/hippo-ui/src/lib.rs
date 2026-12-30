//! Hippocodex v2 GPUI views: application shell (library ⇄ reader) and the
//! PDF reader viewport.

pub mod app;
pub mod fonts;
pub mod icons;
pub mod notes_view;
pub mod reader;
pub mod single_instance;

pub use app::{AppView, workspace_dir};
pub use fonts::{UI_FONT_FAMILY, register_fonts};
pub use icons::{Assets, DocIconStyle, doc_icon_for_filename, icon};
pub use notes_view::NotesView;
pub use reader::ReaderView;
