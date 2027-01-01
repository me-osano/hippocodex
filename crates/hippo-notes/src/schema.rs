//! Schema as data (NOTESEDITOR §4): content expressions + a validation
//! pass run on every transaction apply. Invalid results are rejected,
//! never partially applied. `Raw` subtrees are preserved, not validated.

use crate::doc::{AttrValue, Document, Node, NodeKind};

pub const MAX_DOCUMENT_JSON_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DOCUMENT_NODES: usize = 10_000;
pub const MAX_DOCUMENT_DEPTH: usize = 128;
pub const MAX_TABLE_ROWS: usize = 256;
pub const MAX_TABLE_COLUMNS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentExpr {
    /// Block children (doc-level).
    Blocks,
    /// Inline children only (paragraph/heading).
    Inline,
    /// Text nodes only (codeBlock).
    TextOnly,
    /// List items only.
    ListItems,
    /// Table rows only (header or body rows).
    TableRows,
    /// Table cells only.
    TableCells,
    /// No content (leaves, text).
    Leaf,
}

pub struct NodeSpec {
    pub kind: NodeKind,
    pub content: ContentExpr,
}

pub fn spec_for(kind: &NodeKind) -> Option<NodeSpec> {
    use ContentExpr::*;
    let (content,) = match kind {
        NodeKind::Doc => (Blocks,),
        NodeKind::Paragraph | NodeKind::Heading => (Inline,),
        NodeKind::Blockquote | NodeKind::ListItem | NodeKind::TaskItem | NodeKind::TableCell => {
            (Blocks,)
        }
        NodeKind::CodeBlock => (TextOnly,),
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList => (ListItems,),
        NodeKind::Table => (TableRows,),
        NodeKind::TableRow | NodeKind::TableHeader => (TableCells,),
        NodeKind::Image
        | NodeKind::MathInline
        | NodeKind::MathBlock
        | NodeKind::HardBreak
        | NodeKind::HorizontalRule
        | NodeKind::Text => (Leaf,),
        NodeKind::Raw(_) => return None,
    };
    Some(NodeSpec {
        kind: kind.clone(),
        content,
    })
}

fn child_ok(expr: ContentExpr, child: &Node) -> bool {
    match expr {
        ContentExpr::Blocks => child.kind.is_block() || matches!(child.kind, NodeKind::Raw(_)),
        ContentExpr::Inline => !child.kind.is_block() || matches!(child.kind, NodeKind::Raw(_)),
        ContentExpr::TextOnly => child.kind == NodeKind::Text,
        ContentExpr::ListItems => {
            matches!(child.kind, NodeKind::ListItem | NodeKind::TaskItem)
        }
        ContentExpr::TableRows => matches!(child.kind, NodeKind::TableRow | NodeKind::TableHeader),
        ContentExpr::TableCells => {
            matches!(child.kind, NodeKind::TableCell | NodeKind::TableHeader)
        }
        ContentExpr::Leaf => false,
    }
}

pub fn validate(doc: &Document) -> Result<(), String> {
    if doc.root.kind != NodeKind::Doc {
        return Err(format!("root must be doc, got {}", doc.root.kind.name()));
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut count = 0;
    let mut max_id = 0;
    validate_node(&doc.root, 1, &mut count, &mut ids, &mut max_id)?;
    if doc.meta.next_id == 0 || doc.meta.next_id <= max_id {
        return Err("meta.next_id must be greater than every block id".into());
    }
    let json = serde_json::to_vec(&crate::json::document_to_json(doc))
        .map_err(|e| format!("document JSON: {e}"))?;
    if json.len() > MAX_DOCUMENT_JSON_BYTES {
        return Err(format!(
            "document JSON exceeds {} byte limit",
            MAX_DOCUMENT_JSON_BYTES
        ));
    }
    Ok(())
}

fn count_raw_tree(
    raw: &serde_json::Value,
    start_depth: usize,
    count: &mut usize,
) -> Result<(), String> {
    let mut stack = vec![(raw, start_depth, true)];
    while let Some((value, depth, is_root)) = stack.pop() {
        if depth > MAX_DOCUMENT_DEPTH {
            return Err(format!("document nesting exceeds {MAX_DOCUMENT_DEPTH}"));
        }
        match value {
            serde_json::Value::Object(object) => {
                if !is_root && object.contains_key("type") {
                    *count += 1;
                    if *count > MAX_DOCUMENT_NODES {
                        return Err(format!("document exceeds {MAX_DOCUMENT_NODES} nodes"));
                    }
                }
                stack.extend(object.values().map(|child| (child, depth + 1, false)));
            }
            serde_json::Value::Array(array) => {
                stack.extend(array.iter().map(|child| (child, depth + 1, false)));
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_node(
    node: &Node,
    depth: usize,
    count: &mut usize,
    ids: &mut std::collections::BTreeSet<String>,
    max_id: &mut u64,
) -> Result<(), String> {
    if depth > MAX_DOCUMENT_DEPTH {
        return Err(format!("document nesting exceeds {MAX_DOCUMENT_DEPTH}"));
    }
    *count += 1;
    if *count > MAX_DOCUMENT_NODES {
        return Err(format!("document exceeds {MAX_DOCUMENT_NODES} nodes"));
    }
    if let NodeKind::Raw(raw) = &node.kind {
        count_raw_tree(raw, depth, count)?;
        return Ok(());
    }
    let Some(spec) = spec_for(&node.kind) else {
        return Ok(());
    };
    let is_block = node.kind.is_block() && node.kind != NodeKind::Doc;
    if is_block {
        let Some(AttrValue::Str(id)) = node.attrs.get("id") else {
            return Err(format!("{} is missing its stable id", node.kind.name()));
        };
        let number = id
            .strip_prefix('n')
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("invalid block id {id:?}"))?;
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate block id {id}"));
        }
        *max_id = (*max_id).max(number);
    } else if node.attrs.contains_key("id") {
        return Err("only block nodes may have stable ids".into());
    }

    match &node.kind {
        NodeKind::Heading => {
            let Some(AttrValue::Int(level)) = node.attrs.get("level") else {
                return Err("heading.level is required".into());
            };
            if !(1..=6).contains(level) {
                return Err(format!("heading level {level} out of range"));
            }
        }
        NodeKind::TaskItem => {
            if !matches!(node.attrs.get("checked"), Some(AttrValue::Bool(_))) {
                return Err("taskItem.checked must be bool".into());
            }
        }
        NodeKind::OrderedList => {
            if let Some(v) = node.attrs.get("start")
                && !matches!(v, AttrValue::Int(i) if *i > 0)
            {
                return Err("orderedList.start must be a positive integer".into());
            }
        }
        NodeKind::Image => {
            if !matches!(node.attrs.get("src"), Some(AttrValue::Str(_)))
                || !matches!(node.attrs.get("alt"), Some(AttrValue::Str(_)))
            {
                return Err("image requires string src and alt attributes".into());
            }
        }
        NodeKind::MathInline | NodeKind::MathBlock
            if !matches!(node.attrs.get("latex"), Some(AttrValue::Str(_))) =>
        {
            return Err("math node requires a string latex attribute".into());
        }
        _ => {}
    }
    for mark in &node.marks {
        if mark.kind.is_empty() {
            return Err("mark kind cannot be empty".into());
        }
        if matches!(mark.kind.as_str(), "textColor" | "highlight")
            && let Some(color) = mark.attrs.get("color")
            && !matches!(
                color,
                AttrValue::Str(key)
                    if matches!(key.as_str(), "red" | "green" | "blue" | "yellow")
            )
        {
            return Err(format!("{} mark has an invalid palette key", mark.kind));
        }
        if mark.kind == "link" && !matches!(mark.attrs.get("href"), Some(AttrValue::Str(_))) {
            return Err("link mark requires a string href".into());
        }
    }

    match &node.kind {
        NodeKind::Text => {
            if node.text.as_deref().is_none_or(str::is_empty) || !node.content.is_empty() {
                return Err("text nodes require nonempty text and no children".into());
            }
        }
        _ if node.text.is_some() => {
            return Err(format!("{} cannot contain text", node.kind.name()));
        }
        _ => {}
    }

    match node.kind {
        NodeKind::Doc if node.content.is_empty() => {
            return Err("doc requires at least one block".into());
        }
        NodeKind::Blockquote | NodeKind::ListItem | NodeKind::TaskItem | NodeKind::TableCell
            if node.content.is_empty() =>
        {
            return Err(format!("{} requires block content", node.kind.name()));
        }
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList
            if node.content.is_empty() =>
        {
            return Err(format!("{} requires at least one item", node.kind.name()));
        }
        NodeKind::Table => {
            if node.content.is_empty() || node.content.len() > MAX_TABLE_ROWS {
                return Err(format!("table must have 1..={MAX_TABLE_ROWS} rows"));
            }
            if node.content[0].kind != NodeKind::TableHeader {
                return Err("table must start with a header row".into());
            }
        }
        NodeKind::TableRow | NodeKind::TableHeader
            if node.content.is_empty() || node.content.len() > MAX_TABLE_COLUMNS =>
        {
            return Err(format!("table row must have 1..={MAX_TABLE_COLUMNS} cells"));
        }
        _ => {}
    }

    if matches!(node.kind, NodeKind::Text) {
        return Ok(());
    }
    for child in &node.content {
        validate_node(child, depth + 1, count, ids, max_id)?;
        if !child_ok(spec.content, child) {
            return Err(format!(
                "{} cannot contain {}",
                node.kind.name(),
                child.kind.name()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{AttrValue, Node};

    fn doc_with(node: Node) -> Document {
        let mut d = Document::empty();
        d.root.content = vec![node];
        d.normalize_ids().unwrap();
        d
    }

    #[test]
    fn rejects_block_in_paragraph() {
        let mut p = Node::paragraph("x");
        p.content.push(Node::paragraph("nested"));
        assert!(validate(&doc_with(p)).is_err());
    }

    #[test]
    fn accepts_valid_shapes() {
        assert!(validate(&doc_with(Node::paragraph("hi"))).is_ok());
        let mut item = Node::new(NodeKind::TaskItem);
        item.attrs.insert("checked".into(), AttrValue::Bool(true));
        item.content.push(Node::paragraph("done"));
        let mut list = Node::new(NodeKind::TaskList);
        list.content.push(item);
        assert!(validate(&doc_with(list)).is_ok());
    }

    #[test]
    fn rejects_missing_required_shape_and_duplicate_ids() {
        let mut heading = Node::new(NodeKind::Heading).with_id("n2");
        heading.content.push(Node::text_node("heading"));
        assert!(validate(&doc_with(heading)).is_err());

        let mut doc = Document::empty();
        doc.root.content = vec![
            Node::paragraph("one").with_id("n1"),
            Node::paragraph("two").with_id("n1"),
        ];
        doc.meta.next_id = 2;
        assert!(validate(&doc).unwrap_err().contains("duplicate block id"));
    }

    #[test]
    fn enforces_depth_node_and_table_caps() {
        let mut nested = Node::paragraph("leaf").with_id("n1");
        for id in 2..=MAX_DOCUMENT_DEPTH as u64 {
            let mut quote = Node::new(NodeKind::Blockquote).with_id(&format!("n{id}"));
            quote.content.push(nested);
            nested = quote;
        }
        let mut deep = Document::empty();
        deep.root.content = vec![nested];
        deep.meta.next_id = MAX_DOCUMENT_DEPTH as u64 + 1;
        assert!(validate(&deep).unwrap_err().contains("nesting"));

        let mut many = Document::empty();
        many.root.content = (1..=MAX_DOCUMENT_NODES)
            .map(|id| Node::paragraph("").with_id(&format!("n{id}")))
            .collect();
        many.meta.next_id = MAX_DOCUMENT_NODES as u64 + 1;
        assert!(validate(&many).unwrap_err().contains("nodes"));

        let mut id = 1u64;
        let mut cells = Vec::new();
        for _ in 0..=MAX_TABLE_COLUMNS {
            let paragraph = Node::paragraph("").with_id(&format!("n{}", id + 1));
            id += 1;
            let mut cell = Node::new(NodeKind::TableCell).with_id(&format!("n{}", id + 1));
            id += 1;
            cell.content.push(paragraph);
            cells.push(cell);
        }
        let mut header = Node::new(NodeKind::TableHeader).with_id("n1");
        header.content = cells;
        let mut table = Node::new(NodeKind::Table).with_id(&format!("n{}", id + 1));
        table.content.push(header);
        let mut table_doc = Document::empty();
        table_doc.root.content = vec![table];
        table_doc.meta.next_id = id + 2;
        assert!(validate(&table_doc).unwrap_err().contains("table row"));
    }
}
