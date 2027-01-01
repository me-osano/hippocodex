//! Linear position space (NOTESEDITOR §5): every text char counts 1,
//! every leaf counts 1, containers count 2 (open+close tokens).
//! Internal unit is Unicode scalar count (ProseMirror counts UTF-16
//! code units in JS; being self-consistent matters, JS parity does not).

use crate::doc::{Document, Node, NodeKind};
use crate::step::Step;

/// Size of a node in the linear space.
pub fn size(node: &Node) -> usize {
    if let Some(t) = &node.text {
        return t.chars().count();
    }
    if node.kind.is_leaf() {
        return 1;
    }
    2 + node.content.iter().map(size).sum::<usize>()
}

pub fn doc_size(doc: &Document) -> usize {
    size(&doc.root)
}

/// A resolved position: path of child indexes from the doc root to the
/// innermost node, plus char offset when inside a text node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub path: Vec<usize>,
    pub text_offset: Option<usize>,
}

impl Resolved {
    /// Path of the enclosing textblock (parent of the text node), if any.
    pub fn block_path(&self) -> Option<Vec<usize>> {
        if self.text_offset.is_some() && self.path.len() >= 2 {
            Some(self.path[..self.path.len() - 1].to_vec())
        } else if self.path.is_empty() {
            None
        } else {
            Some(self.path.clone())
        }
    }
}

pub fn resolve(doc: &Document, pos: usize) -> Option<Resolved> {
    let mut path = Vec::new();
    resolve_at(&doc.root, pos, &mut path).map(|text_offset| Resolved { path, text_offset })
}

fn resolve_at(node: &Node, pos: usize, path: &mut Vec<usize>) -> Option<Option<usize>> {
    if let Some(t) = &node.text {
        let len = t.chars().count();
        return Some(Some(pos.min(len)));
    }
    if node.kind.is_leaf() {
        return Some(None);
    }
    // Container: pos is relative to node start; pos==0 is before its open token.
    let mut remaining = pos.checked_sub(1)?;
    for (i, child) in node.content.iter().enumerate() {
        let child_size = size(child);
        if remaining <= child_size {
            path.push(i);
            return resolve_at(child, remaining, path);
        }
        remaining -= child_size;
    }
    // Past the last child: clamp to this container (its close token area).
    Some(None)
}

/// Node at a child-index path from the doc root (`[]` = root).
pub fn node_at<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Node> {
    let mut cur = &doc.root;
    for &i in path {
        cur = cur.content.get(i)?;
    }
    Some(cur)
}

pub fn node_at_mut<'a>(doc: &'a mut Document, path: &[usize]) -> Option<&'a mut Node> {
    let mut cur = &mut doc.root;
    for &i in path {
        cur = cur.content.get_mut(i)?;
    }
    Some(cur)
}

/// Map a position through a step (for selections after transactions).
/// `after` = assoc bias: positions exactly at a replacement boundary
/// stick to the inserted content when true.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assoc {
    Before,
    After,
}

/// Position of the open token of the node at `path` (root opens at 0).
pub fn path_open_pos(doc: &Document, path: &[usize]) -> Option<usize> {
    let mut pos = 0usize;
    let mut node = &doc.root;
    for &idx in path {
        pos += 1; // open token of current node
        let mut found = false;
        for (i, child) in node.content.iter().enumerate() {
            if i == idx {
                node = child;
                found = true;
                break;
            }
            pos += size(child);
        }
        if !found {
            return None;
        }
    }
    Some(pos)
}

pub fn map_pos(doc: &Document, pos: usize, step: &Step, assoc: Assoc) -> usize {
    match step {
        Step::Replace { from, to, slice } => {
            let inserted: usize =
                slice.content.iter().map(size).sum::<usize>() + slice_open_adjust(slice);
            map_range(pos, *from, *to, inserted, assoc)
        }
        Step::ReplaceChildren {
            parent_path,
            index,
            old,
            new,
        } => {
            let Some(parent) = node_at(doc, parent_path) else {
                return pos;
            };
            let Some(parent_open) = path_open_pos(doc, parent_path) else {
                return pos;
            };
            let start = parent_open + 1 + parent.content[..*index].iter().map(size).sum::<usize>();
            let old_size: usize = old.iter().map(size).sum::<usize>();
            let new_size: usize = new.iter().map(size).sum::<usize>();
            map_range(pos, start, start + old_size, new_size, assoc)
        }
        // Mark/attr steps do not move positions.
        Step::AddMark { .. }
        | Step::RemoveMark { .. }
        | Step::RestoreMarks { .. }
        | Step::SetAttrs { .. }
        | Step::SetNodeAttrs { .. } => pos,
    }
}

fn slice_open_adjust(slice: &crate::step::Slice) -> usize {
    // Opened edge nodes contribute no open/close tokens of their own in
    // the linear space of the result; approximate by their inner sizes
    // already counted — adjustment is 0 for our same-block slices.
    let _ = slice;
    0
}

fn map_range(pos: usize, from: usize, to: usize, inserted: usize, assoc: Assoc) -> usize {
    if pos < from || (pos == from && assoc == Assoc::Before) {
        pos
    } else if pos > to || (pos == to && assoc == Assoc::After) {
        pos - (to - from) + inserted
    } else if assoc == Assoc::After {
        from + inserted
    } else {
        from
    }
}

pub fn kind_at(doc: &Document, path: &[usize]) -> Option<NodeKind> {
    node_at(doc, path).map(|n| n.kind.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Node;

    fn sample() -> Document {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("hello"), Node::paragraph("world")];
        doc
    }

    #[test]
    fn sizes_are_pm_like() {
        let doc = sample();
        // doc(2) + para(2+5) + para(2+5) = 16
        assert_eq!(doc_size(&doc), 16);
        let r = resolve(&doc, 3).unwrap();
        assert_eq!(r.path, vec![0, 0]);
        assert_eq!(r.text_offset, Some(1)); // doc1 + para-open1 -> text starts at 2
        let r = resolve(&doc, 14).unwrap(); // end of second paragraph's text
        assert_eq!(r.path, vec![1, 0]);
        assert_eq!(r.text_offset, Some(5));
    }

    #[test]
    fn map_through_replace() {
        use crate::step::Slice;
        let doc = sample();
        let step = Step::Replace {
            from: 2,
            to: 4,
            slice: Slice {
                content: vec![Node::text_node("XYZ")],
                open_start: 0,
                open_end: 0,
            },
        };
        assert_eq!(map_pos(&doc, 0, &step, Assoc::Before), 0);
        assert_eq!(map_pos(&doc, 10, &step, Assoc::After), 11); // -2 +3
        assert_eq!(map_pos(&doc, 4, &step, Assoc::After), 5);
        assert_eq!(map_pos(&doc, 4, &step, Assoc::Before), 2);
    }
}
