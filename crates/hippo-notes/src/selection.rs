//! Selection (NOTESEDITOR §5): text selections first; node/all stubs.

use crate::doc::Document;
use crate::position::doc_size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Text { anchor: usize, head: usize },
    Node { pos: usize },
    All,
}

impl Selection {
    pub fn cursor(pos: usize) -> Self {
        Selection::Text {
            anchor: pos,
            head: pos,
        }
    }

    pub fn range(&self, doc: &Document) -> (usize, usize) {
        match *self {
            Selection::Text { anchor, head } => (anchor.min(head), anchor.max(head)),
            Selection::Node { pos } => (pos, pos),
            Selection::All => (0, doc_size(doc)),
        }
    }

    pub fn is_empty(&self, doc: &Document) -> bool {
        let (a, b) = self.range(doc);
        a == b
    }
}
