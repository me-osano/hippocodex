//! Document model (NOTESEDITOR §4): typed nodes + marks + attrs, stable
//! block IDs allocated from `meta.next_id`, unknown kinds preserved as
//! `Raw(Value)` byte-for-byte. Extracted from the phase-0 spike.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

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
        root.content.push(Node::paragraph("").with_id("n1"));
        Self {
            root,
            meta: DocMeta {
                next_id: 2,
                frontmatter: None,
            },
        }
    }

    pub fn from_root(root: Node) -> Result<Self, String> {
        let mut doc = Self {
            root,
            meta: DocMeta::default(),
        };
        doc.normalize_ids()?;
        crate::schema::validate(&doc)?;
        Ok(doc)
    }

    /// Assign missing block IDs while preserving and checking existing IDs.
    /// Also advances a stale counter so subsequent allocations cannot collide.
    pub fn normalize_ids(&mut self) -> Result<(), String> {
        fn collect(
            node: &Node,
            ids: &mut BTreeSet<String>,
            max_id: &mut u64,
        ) -> Result<(), String> {
            if node.kind.is_block() && node.kind != NodeKind::Doc {
                if let Some(value) = node.attrs.get("id") {
                    let AttrValue::Str(id) = value else {
                        return Err("block id must be a string".into());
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
                }
            } else if node.attrs.contains_key("id") {
                return Err("only block nodes may have stable ids".into());
            }
            for child in &node.content {
                collect(child, ids, max_id)?;
            }
            Ok(())
        }

        fn assign_missing(
            node: &mut Node,
            ids: &mut BTreeSet<String>,
            next_id: &mut u64,
        ) -> Result<(), String> {
            if node.kind.is_block() && node.kind != NodeKind::Doc && !node.attrs.contains_key("id")
            {
                loop {
                    let id = format!("n{next_id}");
                    *next_id = next_id
                        .checked_add(1)
                        .ok_or_else(|| "block id counter exhausted".to_string())?;
                    if ids.insert(id.clone()) {
                        node.attrs.insert("id".into(), AttrValue::Str(id));
                        break;
                    }
                }
            }
            for child in &mut node.content {
                assign_missing(child, ids, next_id)?;
            }
            Ok(())
        }

        let mut ids = BTreeSet::new();
        let mut max_id = 0;
        collect(&self.root, &mut ids, &mut max_id)?;
        let after_max = max_id
            .checked_add(1)
            .ok_or_else(|| "block id counter exhausted".to_string())?;
        let mut next_id = self.meta.next_id.max(after_max).max(1);
        assign_missing(&mut self.root, &mut ids, &mut next_id)?;
        self.meta.next_id = next_id;
        Ok(())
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
        assert_eq!(doc.alloc_id(), "n2");
        assert_eq!(doc.alloc_id(), "n3");
    }
}
