//! Commands (NOTESEDITOR §5): plain functions over (doc, selection) that
//! apply steps immediately and return inverse steps in undo order for
//! `History::push`. Phase 1 covers the v1 parity behaviours: typing,
//! delete-backward (incl. block merge), mark toggles, task toggle, and
//! Enter splitting (heading→paragraph, empty-list-item exit for
//! single-item lists, code-block newline).

use crate::doc::{AttrValue, Attrs, Document, Mark, Node, NodeKind};
use crate::position::{node_at, path_open_pos, resolve};
use crate::selection::Selection;
use crate::step::{Slice, Step, Unit, apply_step, flatten_inline, locate_range, units_to_nodes};

fn apply_seq(doc: &mut Document, steps: Vec<Step>) -> Result<Vec<Step>, String> {
    let mut inverses = Vec::new();
    for step in steps {
        inverses.push(apply_step(doc, &step)?);
    }
    inverses.reverse();
    Ok(inverses)
}

fn inherit_marks(doc: &Document, pos: usize) -> Vec<Mark> {
    let Ok((path, u, _)) = locate_range(doc, pos, pos) else {
        return Vec::new();
    };
    let Some(block) = node_at(doc, &path) else {
        return Vec::new();
    };
    let units = flatten_inline(block);
    for cand in [units.get(u), u.checked_sub(1).and_then(|i| units.get(i))] {
        if let Some(Unit::Ch(_, marks)) = cand {
            return marks.clone();
        }
    }
    Vec::new()
}

pub fn insert_text(doc: &mut Document, sel: &Selection, text: &str) -> Result<Vec<Step>, String> {
    let (from, to) = sel.range(doc);
    let marks = inherit_marks(doc, from);
    let mut steps = Vec::new();
    if from < to {
        steps.push(Step::Replace {
            from,
            to,
            slice: Slice::empty(),
        });
    }
    if !text.is_empty() {
        let mut node = Node::text_node(text);
        node.marks = marks;
        steps.push(Step::Replace {
            from,
            to: from,
            slice: Slice {
                content: vec![node],
                open_start: 0,
                open_end: 0,
            },
        });
    }
    apply_seq(doc, steps)
}

pub fn delete_selection(doc: &mut Document, sel: &Selection) -> Result<Vec<Step>, String> {
    let (from, to) = sel.range(doc);
    if from == to {
        return Ok(Vec::new());
    }
    apply_seq(
        doc,
        vec![Step::Replace {
            from,
            to,
            slice: Slice::empty(),
        }],
    )
}

pub fn delete_backward(doc: &mut Document, sel: &Selection) -> Result<Vec<Step>, String> {
    if !sel.is_empty(doc) {
        return delete_selection(doc, sel);
    }
    let (from, _) = sel.range(doc);
    let (path, u, _) = locate_range(doc, from, from)?;
    if u > 0 {
        return apply_seq(
            doc,
            vec![Step::Replace {
                from: from - 1,
                to: from,
                slice: Slice::empty(),
            }],
        );
    }
    // At block start: merge with previous textblock sibling when possible.
    let Some((&index, parent_path)) = path.split_last() else {
        return Ok(Vec::new());
    };
    if index == 0 {
        return Ok(Vec::new());
    }
    let parent = node_at(doc, parent_path).ok_or("parent not found")?;
    let prev = parent
        .content
        .get(index - 1)
        .ok_or("prev not found")?
        .clone();
    let cur = parent.content.get(index).ok_or("cur not found")?.clone();
    let mergeable = |k: &NodeKind| {
        matches!(
            k,
            NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
        )
    };
    if !mergeable(&prev.kind) || !mergeable(&cur.kind) {
        return Ok(Vec::new());
    }
    let mut units = flatten_inline(&prev);
    units.extend(flatten_inline(&cur));
    let mut merged = prev.clone();
    merged.content = units_to_nodes(&units);
    apply_seq(
        doc,
        vec![Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index: index - 1,
            old: vec![prev, cur],
            new: vec![merged],
        }],
    )
}

pub fn toggle_mark(doc: &mut Document, sel: &Selection, mark: &Mark) -> Result<Vec<Step>, String> {
    let (from, to) = sel.range(doc);
    if from == to {
        return Ok(Vec::new());
    }
    let (path, u0, u1) = locate_range(doc, from, to)?;
    let block = node_at(doc, &path).ok_or("block not found")?;
    let units = flatten_inline(block);
    let all_have = units[u0..u1]
        .iter()
        .all(|u| matches!(u, Unit::Ch(_, m) if m.contains(mark)));
    let step = if all_have {
        Step::RemoveMark {
            from,
            to,
            kind: mark.kind.clone(),
        }
    } else {
        Step::AddMark {
            from,
            to,
            mark: mark.clone(),
        }
    };
    apply_seq(doc, vec![step])
}

pub fn set_attrs(doc: &mut Document, pos: usize, attrs: Attrs) -> Result<Vec<Step>, String> {
    apply_seq(doc, vec![Step::SetAttrs { pos, attrs }])
}

/// Toggle `checked` on the task item enclosing `pos`.
pub fn toggle_task(doc: &mut Document, pos: usize) -> Result<Vec<Step>, String> {
    let resolved = resolve(doc, pos).ok_or("pos out of range")?;
    let block_path = resolved.block_path().ok_or("no block at pos")?;
    // Walk up: block itself, then ancestors, looking for a TaskItem.
    for take in (1..=block_path.len()).rev() {
        let path = &block_path[..take];
        let Some(node) = node_at(doc, path) else {
            continue;
        };
        if node.kind == NodeKind::TaskItem {
            let checked = matches!(node.attrs.get("checked"), Some(AttrValue::Bool(true)));
            let mut attrs = Attrs::new();
            attrs.insert("checked".into(), AttrValue::Bool(!checked));
            let open = path_open_pos(doc, path).ok_or("bad path")?;
            return set_attrs(doc, open, attrs);
        }
    }
    Err("no task item at pos".into())
}

/// Try the empty-list-item exit: an empty paragraph that is the only
/// child of the only item of its list becomes a paragraph outside the list.
fn try_exit_list(doc: &mut Document, path: &[usize]) -> Result<Option<Vec<Step>>, String> {
    if path.len() < 3 {
        return Ok(None);
    }
    let list_ix = path[path.len() - 3];
    let list_parent_path = &path[..path.len() - 3];
    let list = node_at(doc, list_parent_path)
        .and_then(|parent| parent.content.get(list_ix))
        .ok_or("list not found")?;
    if !matches!(
        list.kind,
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList
    ) || list.content.len() != 1
    {
        return Ok(None);
    }
    let item = &list.content[0];
    if item.content.len() != 1 {
        return Ok(None);
    }
    let step = Step::ReplaceChildren {
        parent_path: list_parent_path.to_vec(),
        index: list_ix,
        old: vec![list.clone()],
        new: vec![Node::paragraph("")],
    };
    Ok(Some(apply_seq(doc, vec![step])?))
}

pub fn split_block(doc: &mut Document, sel: &Selection) -> Result<Vec<Step>, String> {
    let mut inverses: Vec<Step> = Vec::new();
    if !sel.is_empty(doc) {
        inverses = delete_selection(doc, sel)?;
    }
    let (from, _) = sel.range(doc);
    let (path, u, _) = locate_range(doc, from, from)?;
    let block = node_at(doc, &path).ok_or("block not found")?.clone();

    if block.kind == NodeKind::CodeBlock {
        let mut inv = insert_text(doc, &Selection::cursor(from), "\n")?;
        inverses.append(&mut inv);
        inverses.reverse();
        return Ok(inverses);
    }

    let units = flatten_inline(&block);
    if units.is_empty()
        && let Some(mut exit_inv) = try_exit_list(doc, &path)?
    {
        inverses.append(&mut exit_inv);
        inverses.reverse();
        return Ok(inverses);
    }

    let mut left = block.clone();
    left.content = units_to_nodes(&units[..u]);
    let mut right = block.clone();
    right.content = units_to_nodes(&units[u..]);
    match right.kind {
        NodeKind::Heading => {
            right.kind = NodeKind::Paragraph;
            right.attrs.remove("level");
        }
        NodeKind::TaskItem => {
            right.attrs.insert("checked".into(), AttrValue::Bool(false));
        }
        _ => {}
    }
    right.attrs.remove("id");
    let new_id = doc.alloc_id();
    right.attrs.insert("id".into(), AttrValue::Str(new_id));

    let (&index, parent_path) = path.split_last().ok_or("root split unsupported")?;
    let step = Step::ReplaceChildren {
        parent_path: parent_path.to_vec(),
        index,
        old: vec![block],
        new: vec![left, right],
    };
    let mut inv = apply_seq(doc, vec![step])?;
    inverses.append(&mut inv);
    inverses.reverse();
    Ok(inverses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::NodeKind;

    fn para_doc(text: &str) -> Document {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph(text)];
        doc
    }

    #[test]
    fn typing_and_delete_backward() {
        let mut doc = para_doc("hello");
        let end = 2 + 5;
        let inv = insert_text(&mut doc, &Selection::cursor(end), " world").unwrap();
        assert_eq!(doc.root.content[0].plain_text(), "hello world");
        let inv2 = delete_backward(&mut doc, &Selection::cursor(end + 6)).unwrap();
        assert_eq!(doc.root.content[0].plain_text(), "hello worl");
        // Undo in reverse: inv2 first, then inv.
        for s in inv2.iter().chain(inv.iter()) {
            crate::step::apply_step(&mut doc, s).unwrap();
        }
        assert_eq!(doc.root.content[0].plain_text(), "hello");
    }

    #[test]
    fn split_paragraph_then_merge() {
        let mut doc = para_doc("helloworld");
        // cursor between "hello" and "world": pos = 2 + 5
        let inv = split_block(&mut doc, &Selection::cursor(7)).unwrap();
        assert_eq!(doc.root.content.len(), 2);
        assert_eq!(doc.root.content[0].plain_text(), "hello");
        assert_eq!(doc.root.content[1].plain_text(), "world");
        // Merge back with delete_backward at start of second paragraph (pos: doc1+para(2+5)+para-open1=9)
        let merge_inv = delete_backward(&mut doc, &Selection::cursor(9)).unwrap();
        assert_eq!(doc.root.content.len(), 1);
        assert_eq!(doc.root.content[0].plain_text(), "helloworld");
        for s in merge_inv.iter().chain(inv.iter()) {
            crate::step::apply_step(&mut doc, s).unwrap();
        }
        assert_eq!(doc.root.content[0].plain_text(), "helloworld");
    }

    #[test]
    fn split_heading_gives_paragraph() {
        let mut doc = para_doc("title");
        doc.root.content[0].kind = NodeKind::Heading;
        doc.root.content[0]
            .attrs
            .insert("level".into(), AttrValue::Int(1));
        split_block(&mut doc, &Selection::cursor(4)).unwrap();
        assert_eq!(doc.root.content[1].kind, NodeKind::Paragraph);
    }

    #[test]
    fn toggle_mark_roundtrip_via_history() {
        let mut doc = para_doc("hello");
        let mut history = crate::history::History::default();
        let tx = crate::step::Transaction {
            steps: vec![Step::AddMark {
                from: 2,
                to: 7,
                mark: Mark::new("strong"),
            }],
        };
        history.record(&mut doc, &tx, false).unwrap();
        let units = flatten_inline(&doc.root.content[0]);
        assert!(
            units
                .iter()
                .all(|u| matches!(u, Unit::Ch(_, m) if m.contains(&Mark::new("strong"))))
        );
        history.undo(&mut doc).unwrap();
        let units = flatten_inline(&doc.root.content[0]);
        assert!(
            units
                .iter()
                .all(|u| matches!(u, Unit::Ch(_, m) if m.is_empty()))
        );
    }
}
