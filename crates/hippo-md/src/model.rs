//! Sanitised Markdown block tree model and plain-text extraction.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MdDocument {
    pub blocks: Vec<Block>,
    /// Verbatim frontmatter block including `---` fences, if present.
    pub frontmatter: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Heading {
        level: u8,
        id: String,
        spans: Vec<Span>,
    },
    Paragraph {
        spans: Vec<Span>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    DisplayMath(String),
    BlockQuote {
        children: Vec<Block>,
    },
    List {
        ordered: bool,
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    FootnoteDefinition {
        name: String,
        blocks: Vec<Block>,
    },
    HtmlBlock {
        raw: String,
    },
    ThematicBreak,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    pub blocks: Vec<Block>,
    pub checked: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Span {
    Text(String),
    Code(String),
    Emphasis(Vec<Span>),
    Strong(Vec<Span>),
    Strikethrough(Vec<Span>),
    Underline(Vec<Span>),
    TextColor {
        color: String,
        children: Vec<Span>,
    },
    Highlight {
        color: Option<String>,
        children: Vec<Span>,
    },
    Link {
        href: String,
        title: Option<String>,
        children: Vec<Span>,
    },
    Image {
        src: String,
        alt: String,
        title: Option<String>,
    },
    InlineMath(String),
    DisplayMath(String),
    FootnoteRef(String),
    SoftBreak,
    HardBreak,
    HtmlInline(String),
}

pub fn spans_plain_text(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        match span {
            Span::Text(t) | Span::Code(t) => out.push_str(t),
            Span::Emphasis(s) | Span::Strong(s) | Span::Strikethrough(s) | Span::Underline(s) => {
                out.push_str(&spans_plain_text(s))
            }
            Span::TextColor { children, .. } | Span::Highlight { children, .. } => {
                out.push_str(&spans_plain_text(children))
            }
            Span::Link { children, .. } => out.push_str(&spans_plain_text(children)),
            Span::Image { alt, .. } => out.push_str(alt),
            Span::InlineMath(t) | Span::DisplayMath(t) => out.push_str(t),
            Span::FootnoteRef(name) => out.push_str(&format!("[^{name}]")),
            Span::SoftBreak => out.push(' '),
            Span::HardBreak | Span::HtmlInline(_) => {
                if matches!(span, Span::HardBreak) {
                    out.push('\n');
                }
            }
        }
    }
    out
}

pub fn blocks_plain_text(blocks: &[Block]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { spans, .. } | Block::Paragraph { spans } => {
                parts.push(spans_plain_text(spans))
            }
            Block::CodeBlock { code, .. } => parts.push(code.clone()),
            Block::DisplayMath(latex) => parts.push(latex.clone()),
            Block::BlockQuote { children } => parts.push(blocks_plain_text(children)),
            Block::List { items, .. } => {
                for item in items {
                    parts.push(blocks_plain_text(&item.blocks));
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head {
                    parts.push(spans_plain_text(cell));
                }
                for row in rows {
                    for cell in row {
                        parts.push(spans_plain_text(cell));
                    }
                }
            }
            Block::FootnoteDefinition { blocks, .. } => parts.push(blocks_plain_text(blocks)),
            Block::HtmlBlock { .. } | Block::ThematicBreak => {}
        }
    }
    parts.join("\n\n")
}

pub fn document_plain_text(doc: &MdDocument) -> String {
    match &doc.frontmatter {
        Some(fm) => format!("{fm}\n\n{}", blocks_plain_text(&doc.blocks)),
        None => blocks_plain_text(&doc.blocks),
    }
}
