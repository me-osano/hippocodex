//! Schema as data (NOTESEDITOR §4): content expressions + a validation
//! pass run on every transaction apply. Invalid results are rejected,
//! never partially applied. `Raw` subtrees are preserved, not validated.

use crate::doc::{AttrValue, Document, Node, NodeKind};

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
        ContentExpr::Blocks => child.kind.is_block(),
        ContentExpr::Inline => !child.kind.is_block(),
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
    validate_node(&doc.root)
}

fn validate_node(node: &Node) -> Result<(), String> {
    if matches!(node.kind, NodeKind::Raw(_)) {
        return Ok(());
    }
    let Some(spec) = spec_for(&node.kind) else {
        return Ok(());
    };
    // Attr sanity for the typed attrs v1 parity depends on.
    match &node.kind {
        NodeKind::Heading => {
            if let Some(AttrValue::Int(level)) = node.attrs.get("level")
                && !(1..=6).contains(level)
            {
                return Err(format!("heading level {level} out of range"));
            }
        }
        NodeKind::TaskItem => {
            if let Some(v) = node.attrs.get("checked")
                && !matches!(v, AttrValue::Bool(_))
            {
                return Err("taskItem.checked must be bool".into());
            }
        }
        _ => {}
    }
    if matches!(node.kind, NodeKind::Text) {
        return Ok(());
    }
    for child in &node.content {
        validate_node(child)?;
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
}
