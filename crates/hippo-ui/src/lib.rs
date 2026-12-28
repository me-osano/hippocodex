//! Hippocodex v2 GPUI views: application shell (library ⇄ reader) and the
//! PDF reader viewport.

pub mod app;
pub mod notes_view;
pub mod reader;
pub mod single_instance;

pub use app::{AppView, workspace_dir};
pub use notes_view::NotesView;
pub use reader::ReaderView;
