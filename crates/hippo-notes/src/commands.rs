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

fn active_textblock(
    doc: &Document,
    selection: &Selection,
) -> Result<(Vec<usize>, String, Selection), String> {
    let (from, to) = selection.range(doc);
    let (path, _, _) = locate_range(doc, from, to)?;
    let block = node_at(doc, &path).ok_or("block not found")?;
    if !matches!(
        block.kind,
        NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
    ) {
        return Err("toolbar action requires a text block".into());
    }
    let id = block.id().ok_or("text block has no stable id")?.to_owned();
    let start = path_open_pos(doc, &path).ok_or("text block position not found")? + 1;
    let relative = match *selection {
        Selection::Text { anchor, head } => Selection::Text {
            anchor: anchor
                .checked_sub(start)
                .ok_or("selection before text block")?,
            head: head
                .checked_sub(start)
                .ok_or("selection before text block")?,
        },
        _ => return Err("toolbar action requires a text selection".into()),
    };
    Ok((path, id, relative))
}

fn path_for_id(node: &Node, id: &str, path: &mut Vec<usize>) -> Option<Vec<usize>> {
    if node.id() == Some(id) {
        return Some(path.clone());
    }
    for (index, child) in node.content.iter().enumerate() {
        path.push(index);
        if let Some(found) = path_for_id(child, id, path) {
            return Some(found);
        }
        path.pop();
    }
    None
}

fn selection_in_block(doc: &Document, id: &str, relative: Selection) -> Result<Selection, String> {
    let path = path_for_id(&doc.root, id, &mut Vec::new()).ok_or("edited block not found")?;
    let start = path_open_pos(doc, &path).ok_or("edited block position not found")? + 1;
    let len = flatten_inline(node_at(doc, &path).ok_or("edited block not found")?).len();
    let absolute = |pos: usize| {
        if pos > len {
            Err("selection moved outside edited block".to_string())
        } else {
            Ok(start + pos)
        }
    };
    match relative {
        Selection::Text { anchor, head } => Ok(Selection::Text {
            anchor: absolute(anchor)?,
            head: absolute(head)?,
        }),
        _ => Err("toolbar action requires a text selection".into()),
    }
}

fn finish_block_replace(
    doc: &mut Document,
    snapshot: Document,
    step: Step,
    block_id: &str,
    relative_selection: Selection,
) -> Result<EditOutcome, String> {
    let inverse = match apply_seq(doc, vec![step]) {
        Ok(inverse) => inverse,
        Err(error) => {
            *doc = snapshot;
            return Err(error);
        }
    };
    match selection_in_block(doc, block_id, relative_selection) {
        Ok(selection) => Ok(EditOutcome { inverse, selection }),
        Err(error) => {
            *doc = snapshot;
            Err(error)
        }
    }
}

/// Change the active text block to a paragraph, heading, or code block.
pub fn set_block_type(
    doc: &mut Document,
    selection: &Selection,
    kind: NodeKind,
    heading_level: Option<i64>,
) -> Result<EditOutcome, String> {
    if !matches!(
        kind,
        NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
    ) {
        return Err("unsupported text block type".into());
    }
    let (path, _, _) = active_textblock(doc, selection)?;
    let current = node_at(doc, &path).ok_or("block not found")?.clone();
    let mut replacement = current.clone();
    replacement.kind = kind.clone();
    if kind == NodeKind::Heading {
        let level = heading_level.unwrap_or(1).clamp(1, 6);
        replacement
            .attrs
            .insert("level".into(), AttrValue::Int(level));
    } else {
        replacement.attrs.remove("level");
    }
    if replacement == current {
        return Ok(EditOutcome {
            inverse: Vec::new(),
            selection: *selection,
        });
    }
    let (&index, parent_path) = path.split_last().ok_or("cannot format document root")?;
    let inverse = apply_seq(
        doc,
        vec![Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index,
            old: vec![current],
            new: vec![replacement],
        }],
    )?;
    Ok(EditOutcome {
        inverse,
        selection: *selection,
    })
}

/// Turn a paragraph's leading `## ` into a level-two heading when the
/// selection is immediately after the prefix.
pub fn autoformat_heading(
    doc: &mut Document,
    selection: &Selection,
) -> Result<Option<EditOutcome>, String> {
    let (from, to) = selection.range(doc);
    if from != to {
        return Ok(None);
    }
    let (path, offset, _) = locate_range(doc, from, to)?;
    let Some(block) = node_at(doc, &path) else {
        return Ok(None);
    };
    if block.kind != NodeKind::Paragraph || offset != 3 {
        return Ok(None);
    }
    let units = flatten_inline(block);
    let prefix_matches = matches!(units.first(), Some(Unit::Ch('#', marks)) if marks.is_empty())
        && matches!(units.get(1), Some(Unit::Ch('#', marks)) if marks.is_empty())
        && matches!(units.get(2), Some(Unit::Ch(' ', marks)) if marks.is_empty());
    if !prefix_matches {
        return Ok(None);
    }

    let mut heading = block.clone();
    heading.kind = NodeKind::Heading;
    heading.attrs.insert("level".into(), AttrValue::Int(2));
    heading.content = units_to_nodes(&units[3..]);
    let (&index, parent_path) = path.split_last().ok_or("cannot format document root")?;
    let inverse = apply_seq(
        doc,
        vec![Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index,
            old: vec![block.clone()],
            new: vec![heading],
        }],
    )?;
    let cursor = path_open_pos(doc, &path).ok_or("formatted heading not found")? + 1;
    Ok(Some(EditOutcome {
        inverse,
        selection: Selection::cursor(cursor),
    }))
}

/// Toggle a blockquote around the active text block.
pub fn toggle_blockquote(doc: &mut Document, selection: &Selection) -> Result<EditOutcome, String> {
    let (path, block_id, relative_selection) = active_textblock(doc, selection)?;
    let (&index, parent_path) = path.split_last().ok_or("cannot quote document root")?;
    let parent = node_at(doc, parent_path).ok_or("block parent not found")?;
    let snapshot = doc.clone();
    let (replace_path, replace_index, old, new) = if parent.kind == NodeKind::Blockquote {
        let (&quote_index, quote_parent_path) = parent_path
            .split_last()
            .ok_or("cannot unwrap document root")?;
        let quote = node_at(doc, parent_path)
            .ok_or("blockquote not found")?
            .clone();
        (
            quote_parent_path.to_vec(),
            quote_index,
            vec![quote.clone()],
            quote.content,
        )
    } else {
        let block = node_at(doc, &path).ok_or("block not found")?.clone();
        let mut quote = Node::new(NodeKind::Blockquote).with_id(&doc.alloc_id());
        quote.content.push(block.clone());
        (parent_path.to_vec(), index, vec![block], vec![quote])
    };
    let step = Step::ReplaceChildren {
        parent_path: replace_path,
        index: replace_index,
        old,
        new,
    };
    finish_block_replace(doc, snapshot, step, &block_id, relative_selection)
}

/// Toggle a bullet, ordered, or task list around the active text block.
pub fn toggle_list(
    doc: &mut Document,
    selection: &Selection,
    kind: NodeKind,
) -> Result<EditOutcome, String> {
    if !matches!(
        kind,
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList
    ) {
        return Err("unsupported list type".into());
    }
    let (path, block_id, relative_selection) = active_textblock(doc, selection)?;
    let list_path = (1..=path.len()).rev().find_map(|depth| {
        let candidate = &path[..depth];
        node_at(doc, candidate)
            .filter(|node| {
                matches!(
                    node.kind,
                    NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList
                )
            })
            .map(|_| candidate.to_vec())
    });
    let snapshot = doc.clone();
    if let Some(list_path) = list_path {
        let (&list_index, parent_path) = list_path.split_last().ok_or("list has no parent")?;
        let list = node_at(doc, &list_path).ok_or("list not found")?.clone();
        if list.kind == kind {
            let blocks = list
                .content
                .iter()
                .flat_map(|item| item.content.iter().cloned())
                .collect();
            return finish_block_replace(
                doc,
                snapshot,
                Step::ReplaceChildren {
                    parent_path: parent_path.to_vec(),
                    index: list_index,
                    old: vec![list],
                    new: blocks,
                },
                &block_id,
                relative_selection,
            );
        }

        let mut replacement = list.clone();
        replacement.kind = kind.clone();
        if kind == NodeKind::OrderedList {
            replacement
                .attrs
                .entry("start".into())
                .or_insert(AttrValue::Int(1));
        } else {
            replacement.attrs.remove("start");
        }
        for item in &mut replacement.content {
            if kind == NodeKind::TaskList {
                item.kind = NodeKind::TaskItem;
                item.attrs
                    .entry("checked".into())
                    .or_insert(AttrValue::Bool(false));
            } else {
                item.kind = NodeKind::ListItem;
                item.attrs.remove("checked");
            }
        }
        return finish_block_replace(
            doc,
            snapshot,
            Step::ReplaceChildren {
                parent_path: parent_path.to_vec(),
                index: list_index,
                old: vec![list],
                new: vec![replacement],
            },
            &block_id,
            relative_selection,
        );
    }

    let (&index, parent_path) = path.split_last().ok_or("cannot list document root")?;
    let block = node_at(doc, &path).ok_or("block not found")?.clone();
    let item_kind = if kind == NodeKind::TaskList {
        NodeKind::TaskItem
    } else {
        NodeKind::ListItem
    };
    let mut item = Node::new(item_kind).with_id(&doc.alloc_id());
    if kind == NodeKind::TaskList {
        item.attrs.insert("checked".into(), AttrValue::Bool(false));
    }
    item.content.push(block.clone());
    let mut list = Node::new(kind.clone()).with_id(&doc.alloc_id());
    if kind == NodeKind::OrderedList {
        list.attrs.insert("start".into(), AttrValue::Int(1));
    }
    list.content.push(item);
    finish_block_replace(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index,
            old: vec![block],
            new: vec![list],
        },
        &block_id,
        relative_selection,
    )
}

/// Insert a divider and a following editable paragraph after the active block.
pub fn insert_horizontal_rule(
    doc: &mut Document,
    selection: &Selection,
) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let rule_id = doc.alloc_id();
    let mut rule = Node::new(NodeKind::HorizontalRule);
    rule.attrs.insert("id".into(), AttrValue::Str(rule_id));
    insert_blocks_after(doc, selection, vec![rule], snapshot)
}

fn table_context(
    doc: &Document,
    selection: &Selection,
) -> Result<(Vec<usize>, usize, usize), String> {
    let (path, _, _) = active_textblock(doc, selection)?;
    let table_depth = (1..=path.len())
        .rev()
        .find(|depth| {
            node_at(doc, &path[..*depth]).is_some_and(|node| node.kind == NodeKind::Table)
        })
        .ok_or("selection is not inside a table")?;
    if path.len() < table_depth + 2 {
        return Err("table cell path is incomplete".into());
    }
    let table_path = path[..table_depth].to_vec();
    let row_index = path[table_depth];
    let cell_index = path[table_depth + 1];
    let table = node_at(doc, &table_path).ok_or("table not found")?;
    let row = table.content.get(row_index).ok_or("table row not found")?;
    if cell_index >= row.content.len() {
        return Err("table cell not found".into());
    }
    Ok((table_path, row_index, cell_index))
}

fn empty_table_cell(doc: &mut Document) -> Result<(Node, String), String> {
    let paragraph = Node::paragraph("").with_id(&doc.alloc_id());
    let focus_id = paragraph
        .id()
        .ok_or("inserted table paragraph has no id")?
        .to_owned();
    let mut cell = Node::new(NodeKind::TableCell).with_id(&doc.alloc_id());
    cell.content.push(paragraph);
    Ok((cell, focus_id))
}

fn table_column_count(table: &Node) -> Result<usize, String> {
    let column_count = table.content.first().map_or(0, |row| row.content.len());
    if column_count == 0
        || table
            .content
            .iter()
            .any(|row| row.content.len() != column_count)
    {
        return Err("table rows have inconsistent column counts".into());
    }
    Ok(column_count)
}

fn finish_focus_edit(
    doc: &mut Document,
    snapshot: Document,
    step: Step,
    focus_id: &str,
) -> Result<EditOutcome, String> {
    let inverse = match apply_seq(doc, vec![step]) {
        Ok(inverse) => inverse,
        Err(error) => {
            *doc = snapshot;
            return Err(error);
        }
    };
    let Some(path) = path_for_id(&doc.root, focus_id, &mut Vec::new()) else {
        *doc = snapshot;
        return Err("edited table cell not found".into());
    };
    let Some(pos) = path_open_pos(doc, &path).map(|pos| pos + 1) else {
        *doc = snapshot;
        return Err("edited table cell position not found".into());
    };
    Ok(EditOutcome {
        inverse,
        selection: Selection::cursor(pos),
    })
}

/// Insert a body row immediately after the row containing the selection.
pub fn table_add_row(doc: &mut Document, selection: &Selection) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let (table_path, row_index, cell_index) = table_context(doc, selection)?;
    let table = node_at(doc, &table_path).ok_or("table not found")?;
    if table.content.len() >= crate::schema::MAX_TABLE_ROWS {
        return Err("table row limit reached".into());
    }
    let column_count = table_column_count(table)?;
    let mut row = Node::new(NodeKind::TableRow).with_id(&doc.alloc_id());
    let mut focus_id = None;
    for column in 0..column_count {
        let (cell, id) = empty_table_cell(doc)?;
        if column == cell_index {
            focus_id = Some(id);
        }
        row.content.push(cell);
    }
    let Some(focus_id) = focus_id else {
        *doc = snapshot;
        return Err("table has no cells".into());
    };
    finish_focus_edit(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: table_path,
            index: row_index + 1,
            old: Vec::new(),
            new: vec![row],
        },
        &focus_id,
    )
}

/// Insert a column immediately after the cell containing the selection.
pub fn table_add_column(doc: &mut Document, selection: &Selection) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let (table_path, row_index, cell_index) = table_context(doc, selection)?;
    let table = node_at(doc, &table_path).ok_or("table not found")?.clone();
    let column_count = table_column_count(&table)?;
    if column_count >= crate::schema::MAX_TABLE_COLUMNS {
        return Err("table column limit reached".into());
    }
    let mut replacement = table.clone();
    let mut focus_id = None;
    for (current_row, row) in replacement.content.iter_mut().enumerate() {
        let (cell, id) = empty_table_cell(doc)?;
        if current_row == row_index {
            focus_id = Some(id);
        }
        row.content.insert(cell_index + 1, cell);
    }
    let Some(focus_id) = focus_id else {
        *doc = snapshot;
        return Err("inserted table cell not found".into());
    };
    let (&table_index, parent_path) = table_path.split_last().ok_or("table has no parent")?;
    finish_focus_edit(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index: table_index,
            old: vec![table],
            new: vec![replacement],
        },
        &focus_id,
    )
}

/// Remove the selected body row; the required header row cannot be removed.
pub fn table_remove_row(doc: &mut Document, selection: &Selection) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let (table_path, row_index, cell_index) = table_context(doc, selection)?;
    let table = node_at(doc, &table_path).ok_or("table not found")?.clone();
    table_column_count(&table)?;
    if row_index == 0 {
        return Err("the header row cannot be removed".into());
    }
    if table.content.len() <= 1 {
        return Err("a table must keep its header row".into());
    }
    let row = table
        .content
        .get(row_index)
        .ok_or("table row not found")?
        .clone();
    let focus_row_index = if row_index + 1 < table.content.len() {
        row_index + 1
    } else {
        row_index - 1
    };
    let focus_row = &table.content[focus_row_index];
    let focus_cell = focus_row
        .content
        .get(cell_index.min(focus_row.content.len() - 1))
        .ok_or("focus cell not found")?;
    let focus_id = first_textblock_id(focus_cell).ok_or("focus cell has no text block")?;
    finish_focus_edit(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: table_path,
            index: row_index,
            old: vec![row],
            new: Vec::new(),
        },
        &focus_id,
    )
}

/// Remove the selected column, keeping at least one cell in every row.
pub fn table_remove_column(
    doc: &mut Document,
    selection: &Selection,
) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let (table_path, row_index, cell_index) = table_context(doc, selection)?;
    let table = node_at(doc, &table_path).ok_or("table not found")?.clone();
    table_column_count(&table)?;
    if table.content.iter().any(|row| row.content.len() <= 1) {
        return Err("a table must keep at least one column".into());
    }
    let mut replacement = table.clone();
    for row in &mut replacement.content {
        if cell_index >= row.content.len() {
            return Err("table rows have inconsistent column counts".into());
        }
        row.content.remove(cell_index);
    }
    let focus_row = replacement
        .content
        .get(row_index)
        .ok_or("table row not found")?;
    let focus_cell = focus_row
        .content
        .get(cell_index.min(focus_row.content.len() - 1))
        .ok_or("focus cell not found")?;
    let focus_id = first_textblock_id(focus_cell).ok_or("focus cell has no text block")?;
    let (&table_index, parent_path) = table_path.split_last().ok_or("table has no parent")?;
    finish_focus_edit(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: parent_path.to_vec(),
            index: table_index,
            old: vec![table],
            new: vec![replacement],
        },
        &focus_id,
    )
}

fn first_textblock_id(node: &Node) -> Option<String> {
    if matches!(
        node.kind,
        NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
    ) {
        return node.id().map(str::to_owned);
    }
    node.content.iter().find_map(first_textblock_id)
}

/// Insert a small editable 3×3 table after the active text block.
pub fn insert_table(doc: &mut Document, selection: &Selection) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let mut table = Node::new(NodeKind::Table).with_id(&doc.alloc_id());
    for row_index in 0..3 {
        let row_kind = if row_index == 0 {
            NodeKind::TableHeader
        } else {
            NodeKind::TableRow
        };
        let mut row = Node::new(row_kind).with_id(&doc.alloc_id());
        for _ in 0..3 {
            let mut cell = Node::new(NodeKind::TableCell).with_id(&doc.alloc_id());
            cell.content
                .push(Node::paragraph("").with_id(&doc.alloc_id()));
            row.content.push(cell);
        }
        table.content.push(row);
    }
    insert_blocks_after(doc, selection, vec![table], snapshot)
}

/// Append an empty paragraph after the document's final top-level block.
pub fn append_paragraph(doc: &mut Document) -> Result<EditOutcome, String> {
    let snapshot = doc.clone();
    let index = doc.root.content.len();
    let paragraph = Node::paragraph("").with_id(&doc.alloc_id());
    let Some(focus_id) = paragraph.id().map(str::to_owned) else {
        *doc = snapshot;
        return Err("appended paragraph has no id".into());
    };
    finish_focus_edit(
        doc,
        snapshot,
        Step::ReplaceChildren {
            parent_path: Vec::new(),
            index,
            old: Vec::new(),
            new: vec![paragraph],
        },
        &focus_id,
    )
}

fn insert_blocks_after(
    doc: &mut Document,
    selection: &Selection,
    inserted: Vec<Node>,
    snapshot: Document,
) -> Result<EditOutcome, String> {
    let result = insert_blocks_after_inner(doc, selection, inserted);
    if result.is_err() {
        *doc = snapshot;
    }
    result
}

fn insert_blocks_after_inner(
    doc: &mut Document,
    selection: &Selection,
    mut inserted: Vec<Node>,
) -> Result<EditOutcome, String> {
    let (path, _, _) = active_textblock(doc, selection)?;
    let (&index, parent_path) = path.split_last().ok_or("cannot insert at document root")?;
    let block = node_at(doc, &path).ok_or("block not found")?.clone();
    let trailing = Node::paragraph("").with_id(&doc.alloc_id());
    let trailing_id = trailing
        .id()
        .ok_or("inserted paragraph has no id")?
        .to_owned();
    let mut replacement = vec![block.clone()];
    replacement.append(&mut inserted);
    replacement.push(trailing);
    let step = Step::ReplaceChildren {
        parent_path: parent_path.to_vec(),
        index,
        old: vec![block],
        new: replacement,
    };
    let inverse = apply_seq(doc, vec![step])?;
    let Some(paragraph_path) = path_for_id(&doc.root, &trailing_id, &mut Vec::new()) else {
        return Err("inserted paragraph not found".into());
    };
    let Some(cursor) = path_open_pos(doc, &paragraph_path).map(|pos| pos + 1) else {
        return Err("inserted paragraph position not found".into());
    };
    Ok(EditOutcome {
        inverse,
        selection: Selection::cursor(cursor),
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
    fn autoformat_heading_converts_only_a_leading_level_two_prefix() {
        let mut doc = para_doc("##");
        let inserted = insert_text(&mut doc, &Selection::cursor(4), " ").unwrap();
        let formatted = autoformat_heading(&mut doc, &inserted.selection)
            .unwrap()
            .unwrap();
        assert_eq!(doc.root.content[0].kind, NodeKind::Heading);
        assert_eq!(
            doc.root.content[0].attrs.get("level"),
            Some(&AttrValue::Int(2))
        );
        assert_eq!(doc.root.content[0].plain_text(), "");
        assert_eq!(formatted.selection, Selection::cursor(2));

        for inverse in formatted.inverse.iter().chain(inserted.inverse.iter()) {
            crate::step::apply_step(&mut doc, inverse).unwrap();
        }
        assert_eq!(doc.root.content[0].kind, NodeKind::Paragraph);
        assert_eq!(doc.root.content[0].plain_text(), "##");
        assert!(crate::schema::validate(&doc).is_ok());

        let mut doc = para_doc("text ##");
        let inserted = insert_text(&mut doc, &Selection::cursor(9), " ").unwrap();
        assert!(
            autoformat_heading(&mut doc, &inserted.selection)
                .unwrap()
                .is_none()
        );
        assert_eq!(doc.root.content[0].kind, NodeKind::Paragraph);
        assert_eq!(doc.root.content[0].plain_text(), "text ## ");
    }

    #[test]
    fn block_toolbar_commands_preserve_selection_and_roundtrip() {
        let mut doc = para_doc("abc");
        let selection = Selection::Text { anchor: 2, head: 4 };

        let heading = set_block_type(&mut doc, &selection, NodeKind::Heading, Some(2)).unwrap();
        assert_eq!(doc.root.content[0].kind, NodeKind::Heading);
        assert_eq!(
            doc.root.content[0].attrs.get("level"),
            Some(&AttrValue::Int(2))
        );
        assert_eq!(heading.selection, selection);

        let quote = toggle_blockquote(&mut doc, &heading.selection).unwrap();
        assert_eq!(doc.root.content[0].kind, NodeKind::Blockquote);
        let list = toggle_list(&mut doc, &quote.selection, NodeKind::TaskList).unwrap();
        assert_eq!(doc.root.content[0].content[0].kind, NodeKind::TaskList);
        assert_eq!(
            doc.root.content[0].content[0].content[0].kind,
            NodeKind::TaskItem
        );
        assert_eq!(
            doc.root.content[0].content[0].content[0].content[0].kind,
            NodeKind::Heading
        );
        assert!(crate::schema::validate(&doc).is_ok());

        let unlist = toggle_list(&mut doc, &list.selection, NodeKind::TaskList).unwrap();
        assert_eq!(doc.root.content[0].content[0].kind, NodeKind::Heading);
        let unquote = toggle_blockquote(&mut doc, &unlist.selection).unwrap();
        assert_eq!(doc.root.content[0].kind, NodeKind::Heading);
        assert_eq!(unquote.selection, selection);
        assert!(crate::schema::validate(&doc).is_ok());

        for inverse in unquote
            .inverse
            .iter()
            .chain(unlist.inverse.iter())
            .chain(list.inverse.iter())
            .chain(quote.inverse.iter())
            .chain(heading.inverse.iter())
        {
            crate::step::apply_step(&mut doc, inverse).unwrap();
        }
        assert_eq!(doc.root.content[0].kind, NodeKind::Paragraph);
        assert_eq!(doc.root.content[0].plain_text(), "abc");
        assert!(crate::schema::validate(&doc).is_ok());
    }

    #[test]
    fn toolbar_insertions_add_valid_blocks_and_a_following_cursor_target() {
        let mut doc = para_doc("text");
        let divider = insert_horizontal_rule(&mut doc, &Selection::cursor(4)).unwrap();
        assert_eq!(doc.root.content.len(), 3);
        assert_eq!(doc.root.content[1].kind, NodeKind::HorizontalRule);
        assert_eq!(doc.root.content[2].kind, NodeKind::Paragraph);
        assert_eq!(
            resolve(&doc, divider.selection.range(&doc).0)
                .and_then(|resolved| resolved.block_path())
                .and_then(|path| node_at(&doc, &path))
                .map(|block| block.kind.clone()),
            Some(NodeKind::Paragraph)
        );
        assert!(crate::schema::validate(&doc).is_ok());

        let table = insert_table(&mut doc, &divider.selection).unwrap();
        let table_node = doc
            .root
            .content
            .iter()
            .find(|node| node.kind == NodeKind::Table)
            .unwrap();
        assert_eq!(table_node.content.len(), 3);
        assert_eq!(table_node.content[0].kind, NodeKind::TableHeader);
        assert!(table_node.content.iter().all(|row| row.content.len() == 3));
        assert!(crate::schema::validate(&doc).is_ok());

        for inverse in table.inverse.iter().chain(divider.inverse.iter()) {
            crate::step::apply_step(&mut doc, inverse).unwrap();
        }
        assert_eq!(doc.root.content.len(), 1);
        assert_eq!(doc.root.content[0].plain_text(), "text");
        assert!(crate::schema::validate(&doc).is_ok());
    }

    #[test]
    fn table_row_and_column_commands_preserve_valid_structure_and_invert() {
        let mut doc = para_doc("before table");
        let _inserted = insert_table(&mut doc, &Selection::cursor(14)).unwrap();
        let initial_table_doc = doc.clone();
        let first_cell_path = [1, 0, 0, 0];
        let first_cell_pos = path_open_pos(&doc, &first_cell_path).unwrap() + 1;

        let add_row = table_add_row(&mut doc, &Selection::cursor(first_cell_pos)).unwrap();
        assert_eq!(doc.root.content[1].content.len(), 4);
        assert_eq!(
            resolve(&doc, add_row.selection.range(&doc).0)
                .unwrap()
                .block_path(),
            Some(vec![1, 1, 0, 0])
        );
        assert!(crate::schema::validate(&doc).is_ok());

        let add_column = table_add_column(&mut doc, &add_row.selection).unwrap();
        assert!(
            doc.root.content[1]
                .content
                .iter()
                .all(|row| row.content.len() == 4)
        );
        assert!(crate::schema::validate(&doc).is_ok());

        let remove_column = table_remove_column(&mut doc, &add_column.selection).unwrap();
        assert!(
            doc.root.content[1]
                .content
                .iter()
                .all(|row| row.content.len() == 3)
        );
        assert!(crate::schema::validate(&doc).is_ok());

        let remove_row = table_remove_row(&mut doc, &remove_column.selection).unwrap();
        assert_eq!(doc.root.content[1].content.len(), 3);
        assert!(crate::schema::validate(&doc).is_ok());

        for inverse in remove_row
            .inverse
            .iter()
            .chain(remove_column.inverse.iter())
            .chain(add_column.inverse.iter())
            .chain(add_row.inverse.iter())
        {
            crate::step::apply_step(&mut doc, inverse).unwrap();
        }
        assert_eq!(doc.root, initial_table_doc.root);
        assert!(doc.meta.next_id >= initial_table_doc.meta.next_id);

        let header_pos = path_open_pos(&doc, &[1, 0, 0, 0]).unwrap() + 1;
        let before_invalid_edit = doc.clone();
        assert!(table_remove_row(&mut doc, &Selection::cursor(header_pos)).is_err());
        assert_eq!(doc, before_invalid_edit);
    }

    #[test]
    fn table_commands_reject_inconsistent_rows_without_mutating_the_document() {
        let mut doc = para_doc("before table");
        insert_table(&mut doc, &Selection::cursor(14)).unwrap();
        doc.root.content[1].content[2].content.pop();
        let first_cell_pos = path_open_pos(&doc, &[1, 0, 0, 0]).unwrap() + 1;
        let before_invalid_edit = doc.clone();

        assert!(table_add_row(&mut doc, &Selection::cursor(first_cell_pos)).is_err());
        assert_eq!(doc, before_invalid_edit);
        assert!(table_add_column(&mut doc, &Selection::cursor(first_cell_pos)).is_err());
        assert_eq!(doc, before_invalid_edit);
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
