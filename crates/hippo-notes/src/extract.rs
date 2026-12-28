//! Plain-text extraction for FTS (NOTESEDITOR §9): computed by the caller
//! (`hippo-store` commits it in the save transaction). Search hits map
//! back to blocks by stable node ID.

use crate::doc::{Document, Node, NodeKind};

#[derive(Clone, Debug, PartialEq)]
pub struct HeadingInfo {
    pub node_id: Option<String>,
    pub level: u8,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextChunk {
    pub block_id: Option<String>,
    pub text: String,
}

fn inline_text(node: &Node) -> String {
    let mut out = String::new();
    if let Some(t) = &node.text {
        out.push_str(t);
        return out;
    }
    match &node.kind {
        NodeKind::HardBreak => out.push('\n'),
        NodeKind::MathInline | NodeKind::MathBlock => {
            if let Some(crate::doc::AttrValue::Str(s)) = node.attrs.get("latex") {
                out.push_str(s);
            }
        }
        NodeKind::Image => {
            if let Some(crate::doc::AttrValue::Str(s)) = node.attrs.get("alt") {
                out.push_str(s);
            }
        }
        _ => {
            for child in &node.content {
                out.push_str(&inline_text(child));
            }
        }
    }
    out
}

fn block_text(node: &Node) -> String {
    match &node.kind {
        NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock | NodeKind::TableCell => {
            node.content.iter().map(inline_text).collect()
        }
        NodeKind::TableRow | NodeKind::TableHeader => node
            .content
            .iter()
            .map(|c| c.content.iter().map(inline_text).collect::<String>())
            .collect::<Vec<_>>()
            .join("\t"),
        NodeKind::Table => node
            .content
            .iter()
            .map(block_text)
            .collect::<Vec<_>>()
            .join("\n"),
        NodeKind::Text => node.text.clone().unwrap_or_default(),
        _ => node
            .content
            .iter()
            .map(block_text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub fn plain_text(doc: &Document) -> String {
    let body = doc
        .root
        .content
        .iter()
        .map(block_text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    match &doc.meta.frontmatter {
        Some(fm) => format!("{fm}\n\n{body}"),
        None => body,
    }
}

fn collect_headings(node: &Node, out: &mut Vec<HeadingInfo>) {
    if node.kind == NodeKind::Heading {
        let level = match node.attrs.get("level") {
            Some(crate::doc::AttrValue::Int(i)) => (*i as u8).clamp(1, 6),
            _ => 1,
        };
        out.push(HeadingInfo {
            node_id: node.id().map(str::to_string),
            level,
            title: node.content.iter().map(inline_text).collect(),
        });
    }
    for child in &node.content {
        collect_headings(child, out);
    }
}

pub fn outline(doc: &Document) -> Vec<HeadingInfo> {
    let mut out = Vec::new();
    collect_headings(&doc.root, &mut out);
    out
}

/// One chunk per top-level block (block_id anchors FTS hits to nodes).
pub fn text_chunks(doc: &Document) -> Vec<TextChunk> {
    doc.root
        .content
        .iter()
        .map(|b| TextChunk {
            block_id: b.id().map(str::to_string),
            text: block_text(b),
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}
