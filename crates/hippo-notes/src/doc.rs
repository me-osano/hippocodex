//! Document model (NOTESEDITOR §4): typed nodes + marks + attrs, stable
//! block IDs allocated from `meta.next_id`, unknown kinds preserved as
//! `Raw(Value)` byte-for-byte. Extracted from the phase-0 spike.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AttrValue {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<AttrValue>),
}

pub type Attrs = BTreeMap<String, AttrValue>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub kind: String,
    pub attrs: Attrs,
}

impl Mark {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.to_string(),
            attrs: Attrs::new(),
        }
    }

    pub fn with_attr(kind: &str, key: &str, value: AttrValue) -> Self {
        let mut attrs = Attrs::new();
        attrs.insert(key.to_string(), value);
        Self {
            kind: kind.to_string(),
            attrs,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Doc,
    Paragraph,
    Heading,
    BulletList,
    OrderedList,
    TaskList,
    ListItem,
    TaskItem,
    Blockquote,
    CodeBlock,
    Table,
    TableRow,
    TableHeader,
    TableCell,
    Image,
    MathInline,
    MathBlock,
    HardBreak,
    HorizontalRule,
    Text,
    Raw(serde_json::Value),
}

impl NodeKind {
    pub fn name(&self) -> &str {
        match self {
            NodeKind::Doc => "doc",
            NodeKind::Paragraph => "paragraph",
            NodeKind::Heading => "heading",
            NodeKind::BulletList => "bulletList",
            NodeKind::OrderedList => "orderedList",
            NodeKind::TaskList => "taskList",
            NodeKind::ListItem => "listItem",
            NodeKind::TaskItem => "taskItem",
            NodeKind::Blockquote => "blockquote",
            NodeKind::CodeBlock => "codeBlock",
            NodeKind::Table => "table",
            NodeKind::TableRow => "tableRow",
            NodeKind::TableHeader => "tableHeader",
            NodeKind::TableCell => "tableCell",
            NodeKind::Image => "image",
            NodeKind::MathInline => "mathInline",
            NodeKind::MathBlock => "mathBlock",
            NodeKind::HardBreak => "hardBreak",
            NodeKind::HorizontalRule => "horizontalRule",
            NodeKind::Text => "text",
            NodeKind::Raw(_) => "raw",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "doc" => NodeKind::Doc,
            "paragraph" => NodeKind::Paragraph,
            "heading" => NodeKind::Heading,
            "bulletList" => NodeKind::BulletList,
            "orderedList" => NodeKind::OrderedList,
            "taskList" => NodeKind::TaskList,
            "listItem" => NodeKind::ListItem,
            "taskItem" => NodeKind::TaskItem,
            "blockquote" => NodeKind::Blockquote,
            "codeBlock" => NodeKind::CodeBlock,
            "table" => NodeKind::Table,
            "tableRow" => NodeKind::TableRow,
            "tableHeader" => NodeKind::TableHeader,
            "tableCell" => NodeKind::TableCell,
            "image" => NodeKind::Image,
            "mathInline" => NodeKind::MathInline,
            "mathBlock" => NodeKind::MathBlock,
            "hardBreak" => NodeKind::HardBreak,
            "horizontalRule" => NodeKind::HorizontalRule,
            "text" => NodeKind::Text,
            _ => return None,
        })
    }

    pub fn is_block(&self) -> bool {
        matches!(
            self,
            NodeKind::Doc
                | NodeKind::Paragraph
                | NodeKind::Heading
                | NodeKind::BulletList
                | NodeKind::OrderedList
                | NodeKind::TaskList
                | NodeKind::ListItem
                | NodeKind::TaskItem
                | NodeKind::Blockquote
                | NodeKind::CodeBlock
                | NodeKind::Table
                | NodeKind::TableRow
                | NodeKind::TableHeader
                | NodeKind::TableCell
                | NodeKind::MathBlock
                | NodeKind::HorizontalRule
        )
    }

    /// Leaf atoms count as one position and hold no content.
    pub fn is_leaf(&self) -> bool {
        matches!(
            self,
            NodeKind::Image
                | NodeKind::MathInline
                | NodeKind::MathBlock
                | NodeKind::HardBreak
                | NodeKind::HorizontalRule
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub attrs: Attrs,
    pub marks: Vec<Mark>,
    pub text: Option<String>,
    pub content: Vec<Node>,
}

impl Node {
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            attrs: Attrs::new(),
            marks: Vec::new(),
            text: None,
            content: Vec::new(),
        }
    }

    pub fn text_node(text: &str) -> Self {
        let mut n = Self::new(NodeKind::Text);
        n.text = Some(text.to_string());
        n
    }

    pub fn paragraph(text: &str) -> Self {
        let mut n = Self::new(NodeKind::Paragraph);
        if !text.is_empty() {
            n.content.push(Self::text_node(text));
        }
        n
    }

    pub fn with_id(mut self, id: &str) -> Self {
        self.attrs
            .insert("id".into(), AttrValue::Str(id.to_string()));
        self
    }

    pub fn id(&self) -> Option<&str> {
        match self.attrs.get("id") {
            Some(AttrValue::Str(s)) => Some(s),
            _ => None,
        }
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        if let Some(t) = &self.text {
            out.push_str(t);
        }
        for child in &self.content {
            out.push_str(&child.plain_text());
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocMeta {
    /// Next stable block-id counter value (`n{next_id}`).
    pub next_id: u64,
    /// Verbatim frontmatter block (incl. fences), re-emitted first on export.
    pub frontmatter: Option<String>,
}

impl Default for DocMeta {
    fn default() -> Self {
        Self {
            next_id: 1,
            frontmatter: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub root: Node,
    pub meta: DocMeta,
}

impl Document {
    pub fn empty() -> Self {
        let mut root = Node::new(NodeKind::Doc);
        root.content.push(Node::paragraph(""));
        Self {
            root,
            meta: DocMeta::default(),
        }
    }

    pub fn from_root(root: Node) -> Self {
        Self {
            root,
            meta: DocMeta::default(),
        }
    }

    pub fn alloc_id(&mut self) -> String {
        let id = format!("n{}", self.meta.next_id);
        self.meta.next_id += 1;
        id
    }

    pub fn plain_text(&self) -> String {
        self.root
            .content
            .iter()
            .map(|c| c.plain_text())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_allocate_monotonically() {
        let mut doc = Document::empty();
        assert_eq!(doc.alloc_id(), "n1");
        assert_eq!(doc.alloc_id(), "n2");
    }
}
