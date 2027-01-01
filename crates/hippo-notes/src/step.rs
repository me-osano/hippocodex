//! Steps (NOTESEDITOR §5): Replace (same-textblock in phase 1),
//! AddMark/RemoveMark (with RestoreMarks inverses), SetAttrs, and
//! ReplaceChildren for block-level surgery (split/merge commands).
//! Every apply validates the whole document and is all-or-nothing.

use crate::doc::{AttrValue, Document, Mark, Node, NodeKind};
use crate::position::{node_at_mut, resolve};
use crate::schema;

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub content: Vec<Node>,
    pub open_start: usize,
    pub open_end: usize,
}

impl Slice {
    pub fn text(text: &str) -> Self {
        Self {
            content: if text.is_empty() {
                vec![]
            } else {
                vec![Node::text_node(text)]
            },
            open_start: 0,
            open_end: 0,
        }
    }

    pub fn empty() -> Self {
        Self {
            content: vec![],
            open_start: 0,
            open_end: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Replace {
        from: usize,
        to: usize,
        slice: Slice,
    },
    AddMark {
        from: usize,
        to: usize,
        mark: Mark,
    },
    RemoveMark {
        from: usize,
        to: usize,
        kind: String,
    },
    /// Internal inverse carrier: set exact marks per segment.
    RestoreMarks {
        segments: Vec<(usize, usize, Vec<Mark>)>,
    },
    /// Set/delete attrs at the node containing `pos`
    /// (`AttrValue::Null` deletes the key).
    SetAttrs {
        pos: usize,
        attrs: crate::doc::Attrs,
    },
    /// Set/delete attrs on the node at an exact structural path.
    SetNodeAttrs {
        path: Vec<usize>,
        attrs: crate::doc::Attrs,
    },
    /// Replace children of the node at `parent_path` starting at `index`.
    ReplaceChildren {
        parent_path: Vec<usize>,
        index: usize,
        old: Vec<Node>,
        new: Vec<Node>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub steps: Vec<Step>,
}

/// One flattenable unit of a textblock's inline content.
#[derive(Clone, Debug, PartialEq)]
pub enum Unit {
    Ch(char, Vec<Mark>),
    Leaf(Node),
}

pub fn flatten_inline(block: &Node) -> Vec<Unit> {
    let mut out = Vec::new();
    for child in &block.content {
        flatten_node(child, &mut out);
    }
    out
}

fn flatten_node(node: &Node, out: &mut Vec<Unit>) {
    if let Some(text) = &node.text {
        for ch in text.chars() {
            out.push(Unit::Ch(ch, node.marks.clone()));
        }
    } else if node.kind.is_leaf() {
        out.push(Unit::Leaf(node.clone()));
    } else {
        for child in &node.content {
            flatten_node(child, out);
        }
    }
}

pub fn units_to_nodes(units: &[Unit]) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    for unit in units {
        match unit {
            Unit::Leaf(node) => nodes.push(node.clone()),
            Unit::Ch(ch, marks) => {
                if let Some(last) = nodes.last_mut()
                    && last.kind == NodeKind::Text
                    && last.marks == *marks
                    && let Some(t) = &mut last.text
                {
                    t.push(*ch);
                    continue;
                }
                let mut n = Node::text_node(&ch.to_string());
                n.marks = marks.clone();
                nodes.push(n);
            }
        }
    }
    nodes
}

pub fn units_to_string(units: &[Unit]) -> String {
    units
        .iter()
        .map(|u| match u {
            Unit::Ch(c, _) => c.to_string(),
            Unit::Leaf(n) => n.plain_text(),
        })
        .collect()
}

/// Resolve both endpoints to (block_path, unit_index) in the same textblock.
pub(crate) fn locate_range(
    doc: &Document,
    from: usize,
    to: usize,
) -> Result<(Vec<usize>, usize, usize), String> {
    let r_from = resolve(doc, from).ok_or("from out of range")?;
    let r_to = resolve(doc, to).ok_or("to out of range")?;
    let block_from = r_from.block_path().ok_or("from has no block")?;
    let block_to = r_to.block_path().ok_or("to has no block")?;
    if block_from != block_to {
        return Err("cross-block ranges unsupported in phase 1".into());
    }
    let block = crate::position::node_at(doc, &block_from).ok_or("block not found")?;
    let units = flatten_inline(block);
    let unit_index = |r: &crate::position::Resolved| -> Result<usize, String> {
        // Walk the block measuring inline sizes until the resolved node.
        let mut acc = 0usize;
        for (ci, child) in block.content.iter().enumerate() {
            let rel_last = r.path.last().copied();
            if rel_last == Some(ci) {
                if let Some(off) = r.text_offset {
                    return Ok(acc + off);
                }
                return Ok(acc); // leaf: position before/at it
            }
            acc += crate::position::size(child);
        }
        // Position at block close (or in a nested container): clamp to end.
        let _ = units;
        Ok(units_len(block))
    };
    let u_from = unit_index(&r_from)?;
    let u_to = unit_index(&r_to)?;
    if u_from > u_to {
        return Err("range start after end".into());
    }
    Ok((block_from, u_from, u_to))
}

fn units_len(block: &Node) -> usize {
    flatten_inline(block).len()
}

/// Apply one step; returns its inverse.
pub fn apply_step(doc: &mut Document, step: &Step) -> Result<Step, String> {
    let snapshot = doc.clone();
    match apply_step_inner(doc, step) {
        Ok(inverse) => {
            if let Err(e) = schema::validate(doc) {
                *doc = snapshot;
                return Err(format!("invalid result rejected: {e}"));
            }
            Ok(inverse)
        }
        Err(e) => {
            *doc = snapshot;
            Err(e)
        }
    }
}

fn apply_step_inner(doc: &mut Document, step: &Step) -> Result<Step, String> {
    match step {
        Step::Replace { from, to, slice } => apply_replace(doc, *from, *to, slice),
        Step::AddMark { from, to, mark } => {
            let (block_path, u_from, u_to) = locate_range(doc, *from, *to)?;
            // Positions for the inverse are computed from the immutable doc
            // in a first pass below (unit_pos takes &Document), so flatten
            // units from an immutable borrow before mutating.
            let base_units = {
                let block = crate::position::node_at(doc, &block_path).ok_or("block not found")?;
                flatten_inline(block)
            };
            let mut units = base_units.clone();
            // Segments that lacked the mark (for the inverse).
            let mut segments: Vec<(usize, usize, Vec<Mark>)> = Vec::new();
            let mut i = u_from;
            while i < u_to {
                let (has, marks) = match &units[i] {
                    Unit::Ch(_, m) => (m.contains(mark), m.clone()),
                    Unit::Leaf(_) => (false, Vec::new()),
                };
                if !has {
                    let start = i;
                    while i < u_to {
                        let m_has = match &units[i] {
                            Unit::Ch(_, m) => m.contains(mark),
                            Unit::Leaf(_) => false,
                        };
                        if m_has {
                            break;
                        }
                        if let Unit::Ch(_, m) = &mut units[i]
                            && !m.contains(mark)
                        {
                            m.push(mark.clone());
                        }
                        i += 1;
                    }
                    segments.push((
                        unit_pos(doc, &block_path, start)?,
                        unit_pos(doc, &block_path, i)?,
                        marks,
                    ));
                } else {
                    i += 1;
                }
            }
            let block = node_at_mut(doc, &block_path).ok_or("block not found")?;
            block.content = units_to_nodes(&units);
            Ok(Step::RestoreMarks { segments })
        }
        Step::RemoveMark { from, to, kind } => {
            let (block_path, u_from, u_to) = locate_range(doc, *from, *to)?;
            let before: Vec<Vec<Mark>> = {
                let block = crate::position::node_at(doc, &block_path).ok_or("block not found")?;
                flatten_inline(block)[u_from..u_to]
                    .iter()
                    .map(|u| match u {
                        Unit::Ch(_, m) => m.clone(),
                        Unit::Leaf(_) => Vec::new(),
                    })
                    .collect()
            };
            let block = node_at_mut(doc, &block_path).ok_or("block not found")?;
            let mut units = flatten_inline(block);
            for unit in &mut units[u_from..u_to] {
                if let Unit::Ch(_, m) = unit {
                    m.retain(|mk| &mk.kind != kind);
                }
            }
            block.content = units_to_nodes(&units);
            // Inverse: restore original marks per contiguous equal segment.
            let mut segments: Vec<(usize, usize, Vec<Mark>)> = Vec::new();
            let mut i = 0;
            while i < before.len() {
                let start = i;
                while i < before.len() && before[i] == before[start] {
                    i += 1;
                }
                segments.push((from + start, from + i, before[start].clone()));
            }
            Ok(Step::RestoreMarks { segments })
        }
        Step::RestoreMarks { segments } => {
            // Applying restore: capture current marks as the inverse.
            let mut inverse_segments: Vec<(usize, usize, Vec<Mark>)> = Vec::new();
            for (from, to, marks) in segments {
                let (block_path, u_from, u_to) = locate_range(doc, *from, *to)?;
                let current: Vec<Vec<Mark>> = {
                    let block =
                        crate::position::node_at(doc, &block_path).ok_or("block not found")?;
                    flatten_inline(block)[u_from..u_to]
                        .iter()
                        .map(|u| match u {
                            Unit::Ch(_, m) => m.clone(),
                            Unit::Leaf(_) => Vec::new(),
                        })
                        .collect()
                };
                let mut i = 0;
                while i < current.len() {
                    let start = i;
                    while i < current.len() && current[i] == current[start] {
                        i += 1;
                    }
                    inverse_segments.push((from + start, from + i, current[start].clone()));
                }
                let block = node_at_mut(doc, &block_path).ok_or("block not found")?;
                let mut units = flatten_inline(block);
                for (j, unit) in units[u_from..u_to].iter_mut().enumerate() {
                    if let Unit::Ch(_, m) = unit {
                        *m = marks.clone();
                        let _ = j;
                    }
                }
                block.content = units_to_nodes(&units);
            }
            Ok(Step::RestoreMarks {
                segments: inverse_segments,
            })
        }
        Step::SetAttrs { pos, attrs } => {
            let resolved = resolve(doc, *pos).ok_or("pos out of range")?;
            // Target the innermost node at pos (path may point at a text
            // node; attrs belong to its parent block in that case).
            let mut path = resolved.path.clone();
            if resolved.text_offset.is_some() && !path.is_empty() {
                path.pop();
            }
            let inverse_attrs = set_node_attrs(doc, &path, attrs)?;
            Ok(Step::SetAttrs {
                pos: *pos,
                attrs: inverse_attrs,
            })
        }
        Step::SetNodeAttrs { path, attrs } => {
            let inverse_attrs = set_node_attrs(doc, path, attrs)?;
            Ok(Step::SetNodeAttrs {
                path: path.clone(),
                attrs: inverse_attrs,
            })
        }
        Step::ReplaceChildren {
            parent_path,
            index,
            old,
            new,
        } => {
            let parent = node_at_mut(doc, parent_path).ok_or("parent not found")?;
            let end = index + old.len();
            if end > parent.content.len() || parent.content[*index..end] != old[..] {
                return Err("ReplaceChildren old mismatch".into());
            }
            parent.content.splice(*index..end, new.iter().cloned());
            Ok(Step::ReplaceChildren {
                parent_path: parent_path.clone(),
                index: *index,
                old: new.clone(),
                new: old.clone(),
            })
        }
    }
}

fn apply_replace(
    doc: &mut Document,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Result<Step, String> {
    if slice.open_start != 0 || slice.open_end != 0 {
        return Err("open-depth slices unsupported in phase 1".into());
    }
    let (block_path, u_from, u_to) = locate_range(doc, from, to)?;
    let removed_units: Vec<Unit> = {
        let block = crate::position::node_at(doc, &block_path).ok_or("block not found")?;
        flatten_inline(block)[u_from..u_to].to_vec()
    };
    let removed_nodes = units_to_nodes(&removed_units);
    let mut inserted_units: Vec<Unit> = Vec::new();
    for node in &slice.content {
        flatten_node(node, &mut inserted_units);
    }
    let inserted_len = inserted_units.len();
    let block = node_at_mut(doc, &block_path).ok_or("block not found")?;
    let mut units = flatten_inline(block);
    let tail = units.split_off(u_to);
    units.truncate(u_from);
    units.extend(inserted_units);
    units.extend(tail);
    block.content = units_to_nodes(&units);
    Ok(Step::Replace {
        from,
        to: from + inserted_len,
        slice: Slice {
            content: removed_nodes,
            open_start: 0,
            open_end: 0,
        },
    })
}

/// Linear doc position of unit `u` inside the block at `block_path`.
fn unit_pos(doc: &Document, block_path: &[usize], u: usize) -> Result<usize, String> {
    fn walk(node: &Node, path: &[usize], open_pos: usize, u: usize) -> Result<usize, String> {
        let Some((&idx, rest)) = path.split_first() else {
            return Ok(open_pos + 1 + u);
        };
        let mut acc = open_pos + 1;
        for (i, child) in node.content.iter().enumerate() {
            if i == idx {
                return walk(child, rest, acc, u);
            }
            acc += crate::position::size(child);
        }
        Err("bad path".into())
    }
    walk(&doc.root, block_path, 0, u)
}

fn set_node_attrs(
    doc: &mut Document,
    path: &[usize],
    attrs: &crate::doc::Attrs,
) -> Result<crate::doc::Attrs, String> {
    let node = node_at_mut(doc, path).ok_or("node not found")?;
    let mut inverse_attrs = crate::doc::Attrs::new();
    for (key, value) in attrs {
        inverse_attrs.insert(
            key.clone(),
            node.attrs.get(key).cloned().unwrap_or(AttrValue::Null),
        );
        if matches!(value, AttrValue::Null) {
            node.attrs.remove(key);
        } else {
            node.attrs.insert(key.clone(), value.clone());
        }
    }
    Ok(inverse_attrs)
}

/// Apply a transaction; returns inverse steps in undo-application order.
pub fn apply_transaction(doc: &mut Document, tx: &Transaction) -> Result<Vec<Step>, String> {
    let snapshot = doc.clone();
    let mut inverses = Vec::new();
    for step in &tx.steps {
        match apply_step(doc, step) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::NodeKind;

    fn sample() -> Document {
        let mut doc = Document::empty();
        let mut p = Node::paragraph("hello ");
        let mut strong = Node::text_node("bold");
        strong.marks.push(Mark::new("strong"));
        p.content.push(strong);
        doc.root.content = vec![p];
        doc.normalize_ids().unwrap();
        doc
    }

    #[test]
    fn replace_preserves_marks_outside_range() {
        let mut doc = sample();
        // "hello " is chars 0..6 (pos 8..14 incl. marks none), replace "b" at char6 -> pos8
        let step = Step::Replace {
            from: 8,
            to: 9,
            slice: Slice::text("B"),
        };
        apply_step(&mut doc, &step).unwrap();
        let block = &doc.root.content[0];
        assert_eq!(block.plain_text(), "hello Bold");
        // 'B' inherits nothing (prev char space has no marks); "old" keeps strong.
        let units = flatten_inline(block);
        assert_eq!(units[6], Unit::Ch('B', vec![]));
        assert_eq!(units[7].clone(), Unit::Ch('o', vec![Mark::new("strong")]));
    }

    #[test]
    fn add_and_remove_mark_roundtrip() {
        let mut doc = sample();
        let mark = Mark::new("em");
        let inv = apply_step(
            &mut doc,
            &Step::AddMark {
                from: 2,
                to: 7,
                mark: mark.clone(),
            },
        )
        .unwrap();
        let units = flatten_inline(&doc.root.content[0]);
        assert!(
            units[0..5]
                .iter()
                .all(|u| matches!(u, Unit::Ch(_, m) if m.contains(&mark)))
        );
        apply_step(&mut doc, &inv).unwrap();
        let units = flatten_inline(&doc.root.content[0]);
        assert!(
            units[0..5]
                .iter()
                .all(|u| matches!(u, Unit::Ch(_, m) if m.is_empty()))
        );
    }

    #[test]
    fn set_attrs_inverts() {
        let mut doc = sample();
        let mut attrs = crate::doc::Attrs::new();
        attrs.insert("level".into(), AttrValue::Int(2));
        let inv = apply_step(&mut doc, &Step::SetAttrs { pos: 3, attrs }).unwrap();
        assert_eq!(
            doc.root.content[0].attrs.get("level"),
            Some(&AttrValue::Int(2))
        );
        apply_step(&mut doc, &inv).unwrap();
        assert!(!doc.root.content[0].attrs.contains_key("level"));
        assert_eq!(doc.root.content[0].kind, NodeKind::Paragraph);
    }

    #[test]
    fn failed_multi_step_transaction_restores_the_original_document() {
        let mut doc = sample();
        let original = doc.clone();
        let transaction = Transaction {
            steps: vec![
                Step::Replace {
                    from: 2,
                    to: 2,
                    slice: Slice::text("prefix "),
                },
                Step::Replace {
                    from: usize::MAX,
                    to: usize::MAX,
                    slice: Slice::text("invalid"),
                },
            ],
        };
        assert!(apply_transaction(&mut doc, &transaction).is_err());
        assert_eq!(doc, original);
    }

    #[test]
    fn replacement_steps_invert_to_the_original_document() {
        let original = sample();
        for pos in 2..=2 + original.root.content[0].plain_text().chars().count() {
            let mut doc = original.clone();
            let inverse = apply_step(
                &mut doc,
                &Step::Replace {
                    from: pos,
                    to: pos,
                    slice: Slice::text("é"),
                },
            )
            .unwrap();
            apply_transaction(
                &mut doc,
                &Transaction {
                    steps: vec![inverse],
                },
            )
            .unwrap();
            assert_eq!(doc, original, "position {pos}");
        }
    }
}
