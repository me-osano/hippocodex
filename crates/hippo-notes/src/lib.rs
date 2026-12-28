//! Hippocodex v2 structured notes engine (headless; NOTESEDITOR.md).
//! No GPUI/SQLite deps: `hippo-ui` renders, `hippo-store` persists.
//! Phase 1: model + JSON (PM-compatible document level), schema
//! validation, linear positions, steps/transactions/history, and the
//! core commands (insert/delete/toggle-mark/task/split/merge).

pub mod commands;
pub mod doc;
pub mod extract;
pub mod history;
pub mod json;
pub mod markdown;
pub mod position;
pub mod schema;
pub mod selection;
pub mod step;

pub use doc::{AttrValue, Attrs, DocMeta, Document, Mark, Node, NodeKind};
pub use history::History;
pub use json::{node_from_json, node_to_json};
pub use position::{Assoc, Resolved, doc_size, map_pos, resolve, size};
pub use schema::validate;
pub use selection::Selection;
pub use step::{Slice, Step, Transaction, apply_step, apply_transaction};
