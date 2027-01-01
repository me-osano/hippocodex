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

#[derive(Clone, Debug, PartialEq)]
pub struct EditOutcome {
    /// Inverse steps in undo-application order.
    pub inverse: Vec<Step>,
    /// Selection after the command has completed.
    pub selection: Selection,
}

fn apply_seq(doc: &mut Document, steps: Vec<Step>) -> Result<Vec<Step>, String> {
    let snapshot = doc.clone();
    let mut inverses = Vec::new();
    for step in steps {
        match apply_step(doc, &step) {
            Ok(inverse) => inverses.push(inverse),
            Err(error) => {
                *doc = snapshot;
                return Err(error);
            }
        }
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

pub fn insert_text(doc: &mut Document, sel: &Selection, text: &str) -> Result<EditOutcome, String> {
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
    if steps.is_empty() {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
    }
    let inverse = apply_seq(doc, steps)?;
    Ok(EditOutcome {
        inverse,
        selection: Selection::cursor(from + text.chars().count()),
    })
}

pub fn delete_selection(doc: &mut Document, sel: &Selection) -> Result<EditOutcome, String> {
    let (from, to) = sel.range(doc);
    if from == to {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
    }
    let inverse = apply_seq(
        doc,
        vec![Step::Replace {
            from,
            to,
            slice: Slice::empty(),
        }],
    )?;
    Ok(EditOutcome {
        inverse,
        selection: Selection::cursor(from),
    })
}

pub fn delete_backward(doc: &mut Document, sel: &Selection) -> Result<EditOutcome, String> {
    if !sel.is_empty(doc) {
        return delete_selection(doc, sel);
    }
    let (from, _) = sel.range(doc);
    let (path, u, _) = locate_range(doc, from, from)?;
    if u > 0 {
        let inverse = apply_seq(
            doc,
            vec![Step::Replace {
                from: from - 1,
                to: from,
                slice: Slice::empty(),
            }],
        )?;
        return Ok(EditOutcome {
            inverse,
            selection: Selection::cursor(from - 1),
        });
    }
    // At block start: merge with previous textblock sibling when possible.
    let Some((&index, parent_path)) = path.split_last() else {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
    };
    if index == 0 {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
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
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
    }
    let mut units = flatten_inline(&prev);
    units.extend(flatten_inline(&cur));
    let mut merged = prev.clone();
    merged.content = units_to_nodes(&units);
    let inverse = apply_seq(
        doc,
        vec![Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index: index - 1,
            old: vec![prev, cur],
            new: vec![merged],
        }],
    )?;
    let merged_path = [parent_path, &[index - 1]].concat();
    let merged_len = node_at(doc, &merged_path)
        .map(flatten_inline)
        .map(|units| units.len())
        .unwrap_or(0);
    let cursor = path_open_pos(doc, &merged_path).unwrap_or(0) + 1 + merged_len;
    Ok(EditOutcome {
        inverse,
        selection: Selection::cursor(cursor),
    })
}

pub fn toggle_mark(
    doc: &mut Document,
    sel: &Selection,
    mark: &Mark,
) -> Result<EditOutcome, String> {
    let (from, to) = sel.range(doc);
    if from == to {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *sel,
        });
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
    Ok(EditOutcome {
        inverse: apply_seq(doc, vec![step])?,
        selection: *sel,
    })
}

pub fn set_attrs(doc: &mut Document, pos: usize, attrs: Attrs) -> Result<EditOutcome, String> {
    Ok(EditOutcome {
        inverse: apply_seq(doc, vec![Step::SetAttrs { pos, attrs }])?,
        selection: Selection::cursor(pos),
    })
}

/// Toggle `checked` on the task item enclosing `pos`.
pub fn toggle_task(doc: &mut Document, pos: usize) -> Result<EditOutcome, String> {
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
            return Ok(EditOutcome {
                inverse: apply_seq(
                    doc,
                    vec![Step::SetNodeAttrs {
                        path: path.to_vec(),
                        attrs,
                    }],
                )?,
                selection: Selection::cursor(pos),
            });
        }
    }
    Err("no task item at pos".into())
}

/// Try the empty-list-item exit: an empty paragraph that is the only
/// child of the only item of its list becomes a paragraph outside the list.
fn try_exit_list(doc: &mut Document, path: &[usize]) -> Result<Option<EditOutcome>, String> {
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
    let empty_paragraph = item.content[0].clone();
    let step = Step::ReplaceChildren {
        parent_path: list_parent_path.to_vec(),
        index: list_ix,
        old: vec![list.clone()],
        new: vec![empty_paragraph],
    };
    let inverse = apply_seq(doc, vec![step])?;
    let paragraph_path = [list_parent_path, &[list_ix]].concat();
    let cursor = path_open_pos(doc, &paragraph_path).unwrap_or(0) + 1;
    Ok(Some(EditOutcome {
        inverse,
        selection: Selection::cursor(cursor),
    }))
}

pub fn split_block(doc: &mut Document, sel: &Selection) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    match split_block_inner(doc, sel) {
        Ok(inverse) => Ok(inverse),
        Err(error) => {
            *doc = snapshot;
            Err(error)
        }
    }
}

fn split_block_inner(doc: &mut Document, sel: &Selection) -> Result<EditOutcome, String> {
    let mut inverses: Vec<Step> = Vec::new();
    let mut split_pos = sel.range(doc).0;
    if !sel.is_empty(doc) {
        let deleted = delete_selection(doc, sel)?;
        split_pos = deleted.selection.range(doc).0;
        inverses = deleted.inverse;
    }
    let from = split_pos;
    let (path, u, _) = locate_range(doc, from, from)?;
    let block = node_at(doc, &path).ok_or("block not found")?.clone();

    if block.kind == NodeKind::CodeBlock {
        let edit = insert_text(doc, &Selection::cursor(from), "\n")?;
        let inverse = edit.inverse.into_iter().chain(inverses).collect();
        return Ok(EditOutcome {
            inverse,
            selection: edit.selection,
        });
    }

    let units = flatten_inline(&block);
    if units.is_empty()
        && let Some(mut exit) = try_exit_list(doc, &path)?
    {
        exit.inverse.extend(inverses);
        return Ok(exit);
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
    let inv = apply_seq(doc, vec![step])?;
    let right_path = [parent_path, &[index + 1]].concat();
    let cursor = path_open_pos(doc, &right_path).unwrap_or(0) + 1;
    Ok(EditOutcome {
        inverse: inv.into_iter().chain(inverses).collect(),
        selection: Selection::cursor(cursor),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::NodeKind;

    fn para_doc(text: &str) -> Document {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph(text)];
        doc.normalize_ids().unwrap();
        doc
    }

    #[test]
    fn typing_and_delete_backward() {
        let mut doc = para_doc("hello");
        let end = 2 + 5;
        let inv = insert_text(&mut doc, &Selection::cursor(end), " world")
            .unwrap()
            .inverse;
        assert_eq!(doc.root.content[0].plain_text(), "hello world");
        let inv2 = delete_backward(&mut doc, &Selection::cursor(end + 6))
            .unwrap()
            .inverse;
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
        let inv = split_block(&mut doc, &Selection::cursor(7))
            .unwrap()
            .inverse;
        assert_eq!(doc.root.content.len(), 2);
        assert_eq!(doc.root.content[0].plain_text(), "hello");
        assert_eq!(doc.root.content[1].plain_text(), "world");
        // Merge back with delete_backward at start of second paragraph (pos: doc1+para(2+5)+para-open1=9)
        let merge_inv = delete_backward(&mut doc, &Selection::cursor(9))
            .unwrap()
            .inverse;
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
    fn edit_outcomes_map_insert_replace_split_and_merge_cursors() {
        let mut doc = para_doc("hello");
        let inserted = insert_text(&mut doc, &Selection::cursor(7), "!").unwrap();
        assert_eq!(inserted.selection, Selection::cursor(8));

        let replaced = insert_text(&mut doc, &Selection::Text { anchor: 3, head: 6 }, "i").unwrap();
        assert_eq!(doc.root.content[0].plain_text(), "hio!");
        assert_eq!(replaced.selection, Selection::cursor(4));

        let split = split_block(&mut doc, &Selection::cursor(4)).unwrap();
        assert_eq!(doc.root.content[0].plain_text(), "hi");
        assert_eq!(doc.root.content[1].plain_text(), "o!");
        assert_eq!(split.selection, Selection::cursor(6));

        let merged = delete_backward(&mut doc, &Selection::cursor(6)).unwrap();
        assert_eq!(doc.root.content.len(), 1);
        assert_eq!(merged.selection, Selection::cursor(6));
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
