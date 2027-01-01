//! Markdown adapter (NOTESEDITOR §6): `hippo-md` block tree <-> document
//! tree, and the deterministic Markdown serializer. Export normalises
//! (accepted loss, §6) — notes are portable through export, not
//! byte-stable Markdown.

use hippo_md::{Align, Block as MdBlock, MdDocument, Span as MdSpan};

use crate::doc::{AttrValue, Attrs, Document, Mark, Node, NodeKind};

fn with_mark(nodes: Vec<Node>, mark: Mark) -> Vec<Node> {
    nodes
        .into_iter()
        .map(|mut n| {
            n.marks.push(mark.clone());
            n
        })
        .collect()
}

fn convert_spans(doc: &mut Document, spans: &[MdSpan]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for span in spans {
        match span {
            MdSpan::Text(t) => {
                if !t.is_empty() {
                    out.push(Node::text_node(t));
                }
            }
            MdSpan::Code(t) => {
                let mut n = Node::text_node(t);
                n.marks.push(Mark::new("code"));
                out.push(n);
            }
            MdSpan::Emphasis(inner) => {
                out.extend(with_mark(convert_spans(doc, inner), Mark::new("em")));
            }
            MdSpan::Strong(inner) => {
                out.extend(with_mark(convert_spans(doc, inner), Mark::new("strong")));
            }
            MdSpan::Strikethrough(inner) => {
                out.extend(with_mark(convert_spans(doc, inner), Mark::new("strike")));
            }
            MdSpan::Underline(inner) => {
                out.extend(with_mark(convert_spans(doc, inner), Mark::new("underline")));
            }
            MdSpan::TextColor { color, children } => {
                out.extend(with_mark(
                    convert_spans(doc, children),
                    Mark::with_attr("textColor", "color", AttrValue::Str(color.clone())),
                ));
            }
            MdSpan::Highlight { color, children } => {
                let mut mark = Mark::new("highlight");
                if let Some(color) = color {
                    mark.attrs
                        .insert("color".into(), AttrValue::Str(color.clone()));
                }
                out.extend(with_mark(convert_spans(doc, children), mark));
            }
            MdSpan::Link {
                href,
                title,
                children,
            } => {
                let mut mark = Mark::new("link");
                mark.attrs
                    .insert("href".into(), AttrValue::Str(href.clone()));
                if let Some(t) = title {
                    mark.attrs.insert("title".into(), AttrValue::Str(t.clone()));
                }
                out.extend(with_mark(convert_spans(doc, children), mark));
            }
            MdSpan::Image { src, alt, title } => {
                let mut n = Node::new(NodeKind::Image);
                n.attrs.insert("src".into(), AttrValue::Str(src.clone()));
                n.attrs.insert("alt".into(), AttrValue::Str(alt.clone()));
                if let Some(t) = title {
                    n.attrs.insert("title".into(), AttrValue::Str(t.clone()));
                }
                out.push(n);
            }
            MdSpan::InlineMath(latex) => {
                let mut n = Node::new(NodeKind::MathInline);
                n.attrs
                    .insert("latex".into(), AttrValue::Str(latex.clone()));
                out.push(n);
            }
            MdSpan::DisplayMath(latex) => {
                out.push(Node::text_node(&format!("$${latex}$$")));
            }
            MdSpan::HardBreak => out.push(Node::new(NodeKind::HardBreak)),
            MdSpan::SoftBreak => out.push(Node::text_node(" ")),
            MdSpan::FootnoteRef(name) => out.push(Node::text_node(&format!("[^{name}]"))),
            MdSpan::HtmlInline(raw) => {
                let v = serde_json::json!({"type": "htmlInline", "attrs": {"source": raw}});
                out.push(Node {
                    kind: NodeKind::Raw(v),
                    attrs: Attrs::new(),
                    marks: vec![],
                    text: None,
                    content: vec![],
                });
            }
        }
    }
    let _ = doc;
    out
}

fn convert_block(doc: &mut Document, block: &MdBlock) -> Node {
    match block {
        MdBlock::Heading { level, spans, .. } => {
            let mut n = Node::new(NodeKind::Heading);
            n.attrs
                .insert("level".into(), AttrValue::Int(i64::from(*level)));
            n.content = convert_spans(doc, spans);
            n.with_id(&doc.alloc_id())
        }
        MdBlock::Paragraph { spans } => {
            let mut n = Node::new(NodeKind::Paragraph);
            n.content = convert_spans(doc, spans);
            n.with_id(&doc.alloc_id())
        }
        MdBlock::CodeBlock { language, code } => {
            let mut n = Node::new(NodeKind::CodeBlock);
            if let Some(lang) = language {
                n.attrs
                    .insert("language".into(), AttrValue::Str(lang.clone()));
            }
            if !code.is_empty() {
                n.content.push(Node::text_node(code));
            }
            n.with_id(&doc.alloc_id())
        }
        MdBlock::DisplayMath(latex) => {
            let mut n = Node::new(NodeKind::MathBlock);
            n.attrs
                .insert("latex".into(), AttrValue::Str(latex.clone()));
            n.with_id(&doc.alloc_id())
        }
        MdBlock::BlockQuote { children } => {
            let mut n = Node::new(NodeKind::Blockquote);
            n.content = children.iter().map(|b| convert_block(doc, b)).collect();
            n.with_id(&doc.alloc_id())
        }
        MdBlock::List {
            ordered,
            start,
            items,
        } => {
            let is_task = items.iter().any(|i| i.checked.is_some());
            let (kind, item_kind) = if is_task {
                (NodeKind::TaskList, NodeKind::TaskItem)
            } else if *ordered {
                (NodeKind::OrderedList, NodeKind::ListItem)
            } else {
                (NodeKind::BulletList, NodeKind::ListItem)
            };
            let mut n = Node::new(kind);
            if *ordered
                && !is_task
                && let Some(s) = start
            {
                n.attrs.insert("start".into(), AttrValue::Int(*s as i64));
            }
            for item in items {
                let mut inode = Node::new(item_kind.clone());
                if is_task {
                    inode.attrs.insert(
                        "checked".into(),
                        AttrValue::Bool(item.checked.unwrap_or(false)),
                    );
                }
                inode.content = item.blocks.iter().map(|b| convert_block(doc, b)).collect();
                inode = inode.with_id(&doc.alloc_id());
                n.content.push(inode);
            }
            n.with_id(&doc.alloc_id())
        }
        MdBlock::Table { aligns, head, rows } => {
            let mut table = Node::new(NodeKind::Table);
            let mk_row = |cells: &[Vec<MdSpan>], kind: NodeKind, doc: &mut Document| {
                let mut row = Node::new(kind);
                for (i, cell) in cells.iter().enumerate() {
                    let mut c = Node::new(NodeKind::TableCell);
                    if let Some(align) = aligns.get(i) {
                        let name = match align {
                            Align::Left => "left",
                            Align::Center => "center",
                            Align::Right => "right",
                            Align::None => "",
                        };
                        if !name.is_empty() {
                            c.attrs.insert("align".into(), AttrValue::Str(name.into()));
                        }
                    }
                    let mut para = Node::new(NodeKind::Paragraph);
                    para.content = convert_spans(doc, cell);
                    para = para.with_id(&doc.alloc_id());
                    c.content = vec![para];
                    c = c.with_id(&doc.alloc_id());
                    row.content.push(c);
                }
                row.with_id(&doc.alloc_id())
            };
            table.content.push(mk_row(head, NodeKind::TableHeader, doc));
            for row in rows {
                table.content.push(mk_row(row, NodeKind::TableRow, doc));
            }
            table.with_id(&doc.alloc_id())
        }
        MdBlock::FootnoteDefinition { name, blocks } => {
            let children: Vec<serde_json::Value> = blocks
                .iter()
                .map(|b| crate::json::node_to_json(&convert_block(doc, b)))
                .collect();
            let v = serde_json::json!({
                "type": "footnoteDefinition",
                "attrs": {"name": name},
                "content": children,
            });
            Node {
                kind: NodeKind::Raw(v),
                attrs: Attrs::new(),
                marks: vec![],
                text: None,
                content: vec![],
            }
        }
        MdBlock::HtmlBlock { raw } => {
            let v = serde_json::json!({"type": "rawMarkdown", "attrs": {"source": raw}});
            Node {
                kind: NodeKind::Raw(v),
                attrs: Attrs::new(),
                marks: vec![],
                text: None,
                content: vec![],
            }
        }
        MdBlock::ThematicBreak => Node::new(NodeKind::HorizontalRule).with_id(&doc.alloc_id()),
    }
}

pub fn import_markdown(md: &MdDocument) -> Document {
    let mut doc = Document::empty();
    doc.meta.frontmatter = md.frontmatter.clone();
    let imported = md
        .blocks
        .iter()
        .map(|b| convert_block(&mut doc, b))
        .collect::<Vec<_>>();
    if !imported.is_empty() {
        doc.root.content = imported;
    }
    doc
}

// ---------- export ----------

fn escape_text(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if matches!(ch, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn code_span(s: &str) -> String {
    let longest = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let padded = s.starts_with('`')
        || s.ends_with('`')
        || (s.starts_with(' ') && s.ends_with(' ') && s.chars().any(|c| c != ' '));
    if padded {
        format!("{fence} {s} {fence}")
    } else {
        format!("{fence}{s}{fence}")
    }
}

fn escape_destination(destination: &str) -> String {
    destination
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
        .replace(' ', "%20")
}

fn escape_title(title: &str) -> String {
    let delimiter = if !title.contains('"') {
        '"'
    } else if !title.contains('\'') {
        '\''
    } else {
        '"'
    };
    let escaped = title
        .replace('\\', "\\\\")
        .replace(delimiter, &format!("\\{delimiter}"));
    format!("{delimiter}{escaped}{delimiter}")
}

fn inline_md(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        out.push_str(&inline_node_md(node));
    }
    out
}

fn inline_node_md(node: &Node) -> String {
    if let NodeKind::Raw(v) = &node.kind {
        return raw_source(v).unwrap_or_default();
    }
    if node.kind.is_leaf() {
        return leaf_md(node, true);
    }
    let base = if let Some(t) = &node.text {
        escape_text(t)
    } else {
        inline_md(&node.content)
    };
    let mut s = base;
    // Wrap innermost-out: code, strong/em/strike/underline, colour/highlight, link.
    let has = |k: &str| node.marks.iter().find(|m| m.kind == k);
    if has("code").is_some() {
        let inner = if let Some(t) = &node.text {
            t.clone()
        } else {
            s
        };
        s = code_span(&inner);
    }
    if has("strong").is_some() {
        s = format!("**{s}**");
    }
    if has("em").is_some() {
        s = format!("*{s}*");
    }
    if has("strike").is_some() {
        s = format!("~~{s}~~");
    }
    if has("underline").is_some() {
        s = format!("<u>{s}</u>");
    }
    if let Some(m) = has("textColor")
        && let Some(AttrValue::Str(c)) = m.attrs.get("color")
    {
        s = format!("<span data-hippo-color=\"{c}\">{s}</span>");
    }
    if let Some(m) = has("highlight") {
        if let Some(AttrValue::Str(c)) = m.attrs.get("color") {
            s = format!("<span data-hippo-color=\"{c}\" data-hippo-highlight=\"true\">{s}</span>");
        } else {
            s = format!("=={s}==");
        }
    }
    if let Some(m) = has("link")
        && let Some(AttrValue::Str(href)) = m.attrs.get("href")
    {
        let title = match m.attrs.get("title") {
            Some(AttrValue::Str(t)) => format!(" {}", escape_title(t)),
            _ => String::new(),
        };
        s = format!("[{s}]({}{title})", escape_destination(href));
    }
    s
}

fn attr_str<'a>(node: &'a Node, key: &str) -> Option<&'a str> {
    match node.attrs.get(key) {
        Some(AttrValue::Str(s)) => Some(s),
        _ => None,
    }
}

fn raw_source(v: &serde_json::Value) -> Option<String> {
    v.get("attrs")?.get("source")?.as_str().map(str::to_string)
}

fn leaf_md(node: &Node, inline: bool) -> String {
    match node.kind {
        NodeKind::HardBreak => "\\\n".into(),
        NodeKind::Image => {
            let alt = escape_text(attr_str(node, "alt").unwrap_or(""));
            let src = escape_destination(attr_str(node, "src").unwrap_or(""));
            match attr_str(node, "title") {
                Some(t) => format!("![{alt}]({src} {})", escape_title(t)),
                None => format!("![{alt}]({src})"),
            }
        }
        NodeKind::MathInline => match attr_str(node, "latex") {
            Some(l) => format!("${l}$"),
            None => String::new(),
        },
        NodeKind::MathBlock => match attr_str(node, "latex") {
            Some(l) => format!("$${l}$$"),
            None => String::new(),
        },
        NodeKind::HorizontalRule => {
            if inline {
                String::new()
            } else {
                "---".into()
            }
        }
        _ => String::new(),
    }
}

fn block_md(node: &Node) -> String {
    match &node.kind {
        NodeKind::Raw(v) => {
            let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            match ty {
                "rawMarkdown" => raw_source(v).unwrap_or_default(),
                "footnoteDefinition" => {
                    let name = v
                        .get("attrs")
                        .and_then(|a| a.get("name"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("");
                    let children: Vec<Node> = v
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|a| a.iter().map(crate::json::node_from_json).collect())
                        .unwrap_or_default();
                    let body = blocks_md(&children);
                    let indented = body
                        .lines()
                        .map(|l| format!("    {l}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!("[^{name}]: {indented}")
                }
                "htmlInline" => raw_source(v).unwrap_or_default(),
                _ => String::new(),
            }
        }
        NodeKind::Paragraph => inline_md(&node.content),
        NodeKind::Heading => {
            let level = match node.attrs.get("level") {
                Some(AttrValue::Int(i)) => (*i as usize).clamp(1, 6),
                _ => 1,
            };
            format!("{} {}", "#".repeat(level), inline_md(&node.content))
        }
        NodeKind::CodeBlock => {
            let lang = attr_str(node, "language").unwrap_or("");
            format!(
                "```{lang}\n{}\n```",
                node.plain_text().trim_end_matches('\n')
            )
        }
        NodeKind::Blockquote => blocks_md(&node.content)
            .lines()
            .map(|l| {
                if l.is_empty() {
                    ">".to_string()
                } else {
                    format!("> {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList => {
            let mut start: i64 = match node.attrs.get("start") {
                Some(AttrValue::Int(i)) => *i,
                _ => 1,
            };
            let mut lines = Vec::new();
            for item in &node.content {
                let body = blocks_md(&item.content);
                let mut item_lines = body.lines();
                let first = item_lines.next().unwrap_or("");
                let marker = match node.kind {
                    NodeKind::BulletList => "- ".to_string(),
                    NodeKind::OrderedList => {
                        let m = format!("{start}. ");
                        start += 1;
                        m
                    }
                    NodeKind::TaskList => {
                        let checked =
                            matches!(item.attrs.get("checked"), Some(AttrValue::Bool(true)));
                        if checked {
                            "- [x] ".to_string()
                        } else {
                            "- [ ] ".to_string()
                        }
                    }
                    _ => "- ".to_string(),
                };
                lines.push(format!("{marker}{first}"));
                for cont in item_lines {
                    lines.push(format!("{}{cont}", " ".repeat(marker.len())));
                }
            }
            lines.join("\n")
        }
        NodeKind::ListItem | NodeKind::TaskItem => blocks_md(&node.content),
        NodeKind::Table => {
            let mut rows_md: Vec<String> = Vec::new();
            for (i, row) in node.content.iter().enumerate() {
                let cells: Vec<String> =
                    row.content.iter().map(|c| inline_md(&c.content)).collect();
                rows_md.push(format!("| {} |", cells.join(" | ")));
                if i == 0 {
                    let seps: Vec<&str> = row
                        .content
                        .iter()
                        .map(|c| match attr_str(c, "align") {
                            Some("left") => ":---",
                            Some("right") => "---:",
                            Some("center") => ":---:",
                            _ => "---",
                        })
                        .collect();
                    rows_md.push(format!("| {} |", seps.join(" | ")));
                }
            }
            rows_md.join("\n")
        }
        NodeKind::TableRow | NodeKind::TableHeader => node
            .content
            .iter()
            .map(|c| inline_md(&c.content))
            .collect::<Vec<_>>()
            .join(" | "),
        NodeKind::TableCell => inline_md(&node.content),
        NodeKind::Image
        | NodeKind::MathInline
        | NodeKind::MathBlock
        | NodeKind::HardBreak
        | NodeKind::HorizontalRule => leaf_md(node, false),
        NodeKind::Text => inline_node_md(node),
        NodeKind::Doc => blocks_md(&node.content),
    }
}

fn blocks_md(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(block_md)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Deterministic Markdown export (NOTESEDITOR §6 serializer subset).
/// Blank line after tables comes from block joining (`\n\n`).
pub fn to_markdown(doc: &Document) -> String {
    let mut out = String::new();
    if let Some(fm) = &doc.meta.frontmatter {
        out.push_str(fm);
        if !fm.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&blocks_md(&doc.root.content));
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::plain_text;

    #[test]
    fn import_export_roundtrip_contains() {
        let src = "# Title\n\nHello **bold** and [link](https://example.com).\n\n- [ ] todo\n- [x] done\n\n| A | B |\n|:--|--:|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\nInline $x^2$ math.\n";
        let md = hippo_md::parse_markdown(src);
        let doc = import_markdown(&md);
        assert_eq!(crate::schema::validate(&doc), Ok(()));
        let out = to_markdown(&doc);
        assert!(out.contains("# Title"), "{out}");
        assert!(out.contains("**bold**"), "{out}");
        assert!(out.contains("[link](https://example.com)"), "{out}");
        assert!(out.contains("- [ ] todo"), "{out}");
        assert!(out.contains("- [x] done"), "{out}");
        assert!(out.contains("| A | B |"), "{out}");
        assert!(out.contains("| :--- | ---: |"), "{out}");
        assert!(out.contains("```rust"), "{out}");
        assert!(out.contains("$x^2$"), "{out}");

        // Re-importing the export keeps the same plain text (containment).
        let doc2 = import_markdown(&hippo_md::parse_markdown(&out));
        assert_eq!(plain_text(&doc), plain_text(&doc2));
    }

    #[test]
    fn footnote_and_raw_preserved() {
        let src = "Text.[^1]\n\n<div>custom</div>\n\n[^1]: note body\n";
        let doc = import_markdown(&hippo_md::parse_markdown(src));
        let out = to_markdown(&doc);
        assert!(out.contains("[^1]:"), "{out}");
        assert!(out.contains("note body"), "{out}");
    }

    #[test]
    fn markdown_roundtrip_preserves_structured_edges() {
        let src = r#"---
title: Interop
---

Code ``a`b`` and [link](https://example.test/a_(b) "a \"quoted\" title").

$$
x^2 + 1
$$

<u>underlined</u> <span data-hippo-color="red">red</span> ==highlighted==

| A | B |
|:--|--:|
| 1 | 2 |
"#;
        let first = import_markdown(&hippo_md::parse_markdown(src));
        let exported = to_markdown(&first);
        let second = import_markdown(&hippo_md::parse_markdown(&exported));
        assert_eq!(first, second, "{exported}");
        assert!(
            first
                .root
                .content
                .iter()
                .any(|node| node.kind == NodeKind::MathBlock)
        );
        assert!(!exported.contains("`` a\\`b ``"), "{exported}");
    }

    #[test]
    fn hostile_html_does_not_import_as_active_marks() {
        let doc = import_markdown(&hippo_md::parse_markdown(
            r##"<span data-hippo-color="#fff" onclick="evil()">safe</span><script>drop</script>"##,
        ));
        let exported = to_markdown(&doc);
        assert!(!exported.contains("onclick"), "{exported}");
        assert!(!exported.contains("evil()"), "{exported}");
        assert!(!exported.contains("drop"), "{exported}");
    }
}
