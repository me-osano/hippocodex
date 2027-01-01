//! pulldown-cmark event walk -> sanitised block tree (`parse_markdown`).

use std::collections::HashMap;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::html;
use crate::model::*;

fn slugify(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "section".into()
    } else {
        slug
    }
}

fn split_frontmatter(source: &str) -> (Option<String>, &str) {
    let mut lines = source.lines();
    let Some(first) = lines.next() else {
        return (None, source);
    };
    if first.trim() != "---" {
        return (None, source);
    }
    let mut offset = first.len() + 1;
    for line in lines {
        if line.trim() == "---" {
            let end = offset + line.len();
            let body_start = (end + 1).min(source.len());
            return (Some(source[..end].to_string()), &source[body_start..]);
        }
        offset += line.len() + 1;
    }
    (None, source)
}

struct MdParser<'a> {
    events: Vec<Event<'a>>,
    pos: usize,
    slugs: HashMap<String, usize>,
}

fn end_matches(event: &Event<'_>, end: &TagEnd) -> bool {
    let Event::End(tag) = event else {
        return false;
    };
    matches!(
        (tag, end),
        (TagEnd::Paragraph, TagEnd::Paragraph)
            | (TagEnd::Heading(_), TagEnd::Heading(_))
            | (TagEnd::BlockQuote(_), TagEnd::BlockQuote(_))
            | (TagEnd::CodeBlock, TagEnd::CodeBlock)
            | (TagEnd::HtmlBlock, TagEnd::HtmlBlock)
            | (TagEnd::List(_), TagEnd::List(_))
            | (TagEnd::Item, TagEnd::Item)
            | (TagEnd::FootnoteDefinition, TagEnd::FootnoteDefinition)
            | (TagEnd::Table, TagEnd::Table)
            | (TagEnd::TableHead, TagEnd::TableHead)
            | (TagEnd::TableRow, TagEnd::TableRow)
            | (TagEnd::TableCell, TagEnd::TableCell)
            | (TagEnd::Emphasis, TagEnd::Emphasis)
            | (TagEnd::Strong, TagEnd::Strong)
            | (TagEnd::Strikethrough, TagEnd::Strikethrough)
            | (TagEnd::Link, TagEnd::Link)
            | (TagEnd::Image, TagEnd::Image)
    )
}

impl<'a> MdParser<'a> {
    fn peek(&self) -> Option<&Event<'a>> {
        self.events.get(self.pos)
    }

    fn unique_slug(&mut self, text: &str) -> String {
        let base = slugify(text);
        let count = self.slugs.entry(base.clone()).or_insert(0);
        let n = *count;
        *count += 1;
        if n == 0 { base } else { format!("{base}-{n}") }
    }

    fn parse_blocks(&mut self, stop: Option<&TagEnd>) -> Vec<Block> {
        let mut blocks = Vec::new();
        while let Some(event) = self.peek().cloned() {
            if let Some(end) = stop
                && end_matches(&event, end)
            {
                self.pos += 1;
                break;
            }
            match event {
                Event::Start(Tag::Paragraph) => {
                    self.pos += 1;
                    let spans = self.parse_spans(&TagEnd::Paragraph);
                    blocks.extend(paragraph_blocks(spans));
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    self.pos += 1;
                    let level_u8 = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    let spans = self.parse_spans(&TagEnd::Heading(level));
                    let id = self.unique_slug(&spans_plain_text(&spans));
                    blocks.push(Block::Heading {
                        level: level_u8,
                        id,
                        spans,
                    });
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    self.pos += 1;
                    let language = match kind {
                        pulldown_cmark::CodeBlockKind::Fenced(info) if !info.is_empty() => {
                            Some(info.split_whitespace().next().unwrap_or("").to_string())
                        }
                        _ => None,
                    };
                    let mut code = String::new();
                    while let Some(ev) = self.peek().cloned() {
                        if matches!(ev, Event::End(TagEnd::CodeBlock)) {
                            self.pos += 1;
                            break;
                        }
                        if let Event::Text(t) = ev {
                            code.push_str(&t);
                        }
                        self.pos += 1;
                    }
                    blocks.push(Block::CodeBlock { language, code });
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    self.pos += 1;
                    let children = self.parse_blocks(Some(&TagEnd::BlockQuote(None)));
                    blocks.push(Block::BlockQuote { children });
                }
                Event::Start(Tag::List(start)) => {
                    self.pos += 1;
                    let ordered = start.is_some();
                    let items = self.parse_list();
                    blocks.push(Block::List {
                        ordered,
                        start,
                        items,
                    });
                }
                Event::Start(Tag::Table(aligns)) => {
                    self.pos += 1;
                    blocks.push(self.parse_table(aligns));
                }
                Event::Start(Tag::FootnoteDefinition(name)) => {
                    self.pos += 1;
                    let children = self.parse_blocks(Some(&TagEnd::FootnoteDefinition));
                    blocks.push(Block::FootnoteDefinition {
                        name: name.to_string(),
                        blocks: children,
                    });
                }
                Event::Start(Tag::HtmlBlock) => {
                    self.pos += 1;
                    let mut raw = String::new();
                    while let Some(ev) = self.peek().cloned() {
                        if matches!(ev, Event::End(TagEnd::HtmlBlock)) {
                            self.pos += 1;
                            break;
                        }
                        match ev {
                            Event::Html(s) | Event::Text(s) => raw.push_str(&s),
                            _ => {}
                        }
                        self.pos += 1;
                    }
                    let clean = html::sanitize_html(&raw);
                    if !clean.trim().is_empty() {
                        blocks.push(Block::HtmlBlock { raw: clean });
                    }
                }
                Event::Rule => {
                    self.pos += 1;
                    blocks.push(Block::ThematicBreak);
                }
                Event::DisplayMath(latex) => {
                    self.pos += 1;
                    blocks.push(Block::DisplayMath(latex.to_string()));
                }
                Event::Text(t) => {
                    self.pos += 1;
                    blocks.push(Block::Paragraph {
                        spans: vec![Span::Text(t.to_string())],
                    });
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        blocks
    }

    fn parse_list(&mut self) -> Vec<ListItem> {
        let mut items = Vec::new();
        loop {
            match self.peek().cloned() {
                Some(Event::End(TagEnd::List(_))) => {
                    self.pos += 1;
                    break;
                }
                Some(Event::Start(Tag::Item)) => {
                    self.pos += 1;
                    let mut checked = None;
                    if let Some(Event::TaskListMarker(b)) = self.peek().cloned() {
                        self.pos += 1;
                        checked = Some(b);
                    }
                    let blocks = self.parse_blocks(Some(&TagEnd::Item));
                    items.push(ListItem { blocks, checked });
                }
                Some(_) => {
                    self.pos += 1;
                }
                None => break,
            }
        }
        items
    }

    fn parse_table(&mut self, aligns: Vec<pulldown_cmark::Alignment>) -> Block {
        let mut head: Vec<Vec<Span>> = Vec::new();
        let mut rows: Vec<Vec<Vec<Span>>> = Vec::new();
        loop {
            match self.peek().cloned() {
                Some(Event::End(TagEnd::Table)) => {
                    self.pos += 1;
                    break;
                }
                Some(Event::Start(Tag::TableHead)) => {
                    self.pos += 1;
                    head = self.parse_table_row(&TagEnd::TableHead);
                }
                Some(Event::Start(Tag::TableRow)) => {
                    self.pos += 1;
                    rows.push(self.parse_table_row(&TagEnd::TableRow));
                }
                Some(_) => {
                    self.pos += 1;
                }
                None => break,
            }
        }
        Block::Table {
            aligns: aligns
                .into_iter()
                .map(|a| match a {
                    pulldown_cmark::Alignment::None => Align::None,
                    pulldown_cmark::Alignment::Left => Align::Left,
                    pulldown_cmark::Alignment::Center => Align::Center,
                    pulldown_cmark::Alignment::Right => Align::Right,
                })
                .collect(),
            head,
            rows,
        }
    }

    fn parse_table_row(&mut self, end: &TagEnd) -> Vec<Vec<Span>> {
        let mut cells = Vec::new();
        loop {
            match self.peek().cloned() {
                Some(Event::Start(Tag::TableCell)) => {
                    self.pos += 1;
                    cells.push(self.parse_spans(&TagEnd::TableCell));
                }
                Some(ev) if end_matches(&ev, end) => {
                    self.pos += 1;
                    break;
                }
                Some(_) => {
                    self.pos += 1;
                }
                None => break,
            }
        }
        cells
    }

    fn parse_spans(&mut self, end: &TagEnd) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        let mut skip_tag: Option<String> = None;
        while let Some(event) = self.peek().cloned() {
            if end_matches(&event, end) {
                self.pos += 1;
                break;
            }
            if let Some(tag) = &skip_tag {
                if let Event::Html(s) | Event::InlineHtml(s) = &event {
                    let raw = s.trim_start_matches('<').trim_start_matches('/');
                    if raw.to_ascii_lowercase().starts_with(tag.as_str()) && s.contains('/') {
                        skip_tag = None;
                    }
                }
                self.pos += 1;
                continue;
            }
            match event {
                Event::Text(t) => {
                    self.pos += 1;
                    push_text(&mut spans, t.to_string());
                }
                Event::Code(t) => {
                    self.pos += 1;
                    spans.push(Span::Code(t.to_string()));
                }
                Event::InlineMath(t) => {
                    self.pos += 1;
                    spans.push(Span::InlineMath(t.to_string()));
                }
                Event::DisplayMath(t) => {
                    self.pos += 1;
                    spans.push(Span::DisplayMath(t.to_string()));
                }
                Event::SoftBreak => {
                    self.pos += 1;
                    spans.push(Span::SoftBreak);
                }
                Event::HardBreak => {
                    self.pos += 1;
                    spans.push(Span::HardBreak);
                }
                Event::FootnoteReference(name) => {
                    self.pos += 1;
                    spans.push(Span::FootnoteRef(name.to_string()));
                }
                Event::Html(s) | Event::InlineHtml(s) => {
                    self.pos += 1;
                    // script/style: drop the *contents* too, not just tags.
                    let raw = s.trim_start_matches('<').trim_start_matches('/');
                    let name: String = raw
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric())
                        .collect::<String>()
                        .to_ascii_lowercase();
                    if (name == "script" || name == "style")
                        && !s.trim_start_matches('<').starts_with('/')
                    {
                        skip_tag = Some(name);
                        continue;
                    }
                    let clean = html::sanitize_html(&s);
                    if !clean.is_empty() {
                        spans.push(Span::HtmlInline(clean));
                    }
                }
                Event::Start(Tag::Emphasis) => {
                    self.pos += 1;
                    spans.push(Span::Emphasis(self.parse_spans(&TagEnd::Emphasis)));
                }
                Event::Start(Tag::Strong) => {
                    self.pos += 1;
                    spans.push(Span::Strong(self.parse_spans(&TagEnd::Strong)));
                }
                Event::Start(Tag::Strikethrough) => {
                    self.pos += 1;
                    spans.push(Span::Strikethrough(
                        self.parse_spans(&TagEnd::Strikethrough),
                    ));
                }
                Event::Start(Tag::Link {
                    dest_url, title, ..
                }) => {
                    self.pos += 1;
                    let children = self.parse_spans(&TagEnd::Link);
                    spans.push(Span::Link {
                        href: dest_url.to_string(),
                        title: if title.is_empty() {
                            None
                        } else {
                            Some(title.to_string())
                        },
                        children,
                    });
                }
                Event::Start(Tag::Image {
                    dest_url, title, ..
                }) => {
                    self.pos += 1;
                    let inner = self.parse_spans(&TagEnd::Image);
                    spans.push(Span::Image {
                        src: dest_url.to_string(),
                        alt: spans_plain_text(&inner),
                        title: if title.is_empty() {
                            None
                        } else {
                            Some(title.to_string())
                        },
                    });
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        interpret_inline_html(spans)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InlineHtmlMark {
    Underline,
    TextColor(String),
    Highlight(Option<String>),
}

fn palette_color(value: &str) -> bool {
    matches!(value, "red" | "green" | "blue" | "yellow")
}

fn inline_html_mark(raw: &str) -> Option<(bool, Option<InlineHtmlMark>)> {
    let tag = raw.trim();
    if matches!(tag, "</u>" | "</span>") {
        return Some((false, None));
    }
    if tag == "<u>" {
        return Some((true, Some(InlineHtmlMark::Underline)));
    }
    if !tag.starts_with("<span ") || !tag.ends_with('>') {
        return None;
    }
    let color = tag
        .split("data-hippo-color=\"")
        .nth(1)
        .and_then(|tail| tail.split('"').next())
        .filter(|value| palette_color(value))
        .map(str::to_string);
    let highlight = tag.contains("data-hippo-highlight=\"true\"");
    let mark = if highlight {
        InlineHtmlMark::Highlight(color)
    } else {
        InlineHtmlMark::TextColor(color?)
    };
    Some((true, Some(mark)))
}

fn wrap_inline_mark(mark: InlineHtmlMark, children: Vec<Span>) -> Span {
    match mark {
        InlineHtmlMark::Underline => Span::Underline(children),
        InlineHtmlMark::TextColor(color) => Span::TextColor { color, children },
        InlineHtmlMark::Highlight(color) => Span::Highlight { color, children },
    }
}

fn highlight_spans(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut rest = text;
    loop {
        let Some(open) = rest.find("==") else {
            if !rest.is_empty() {
                spans.push(Span::Text(rest.to_string()));
            }
            break;
        };
        let after_open = open + 2;
        let Some(close_rel) = rest[after_open..].find("==") else {
            spans.push(Span::Text(rest.to_string()));
            break;
        };
        let close = after_open + close_rel;
        if open > 0 {
            spans.push(Span::Text(rest[..open].to_string()));
        }
        spans.push(Span::Highlight {
            color: None,
            children: vec![Span::Text(rest[after_open..close].to_string())],
        });
        rest = &rest[close + 2..];
    }
    spans
}

fn interpret_inline_html(spans: Vec<Span>) -> Vec<Span> {
    let mut result = Vec::new();
    let mut stack: Vec<(InlineHtmlMark, Vec<Span>)> = Vec::new();
    for span in spans {
        if let Span::Text(text) = &span {
            let parsed = highlight_spans(text);
            if let Some((_, children)) = stack.last_mut() {
                children.extend(parsed);
            } else {
                result.extend(parsed);
            }
            continue;
        }
        let parsed = match &span {
            Span::HtmlInline(raw) => inline_html_mark(raw),
            _ => None,
        };
        match parsed {
            Some((true, Some(mark))) => stack.push((mark, Vec::new())),
            Some((false, None))
                if match &span {
                    Span::HtmlInline(raw) if raw.trim() == "</u>" => stack
                        .last()
                        .is_some_and(|(mark, _)| matches!(mark, InlineHtmlMark::Underline)),
                    Span::HtmlInline(_) => stack.last().is_some_and(|(mark, _)| {
                        matches!(
                            mark,
                            InlineHtmlMark::TextColor(_) | InlineHtmlMark::Highlight(_)
                        )
                    }),
                    _ => false,
                } =>
            {
                if let Some((mark, children)) = stack.pop() {
                    let wrapped = wrap_inline_mark(mark, children);
                    if let Some((_, parent)) = stack.last_mut() {
                        parent.push(wrapped);
                    } else {
                        result.push(wrapped);
                    }
                }
            }
            _ => {
                if let Some((_, children)) = stack.last_mut() {
                    children.push(span);
                } else {
                    result.push(span);
                }
            }
        }
    }
    while let Some((mark, children)) = stack.pop() {
        let wrapped = wrap_inline_mark(mark, children);
        if let Some((_, parent)) = stack.last_mut() {
            parent.push(wrapped);
        } else {
            result.push(wrapped);
        }
    }
    result
}

fn push_text(spans: &mut Vec<Span>, text: String) {
    if let Some(Span::Text(last)) = spans.last_mut() {
        last.push_str(&text);
    } else if !text.is_empty() {
        spans.push(Span::Text(text));
    }
}

fn paragraph_blocks(spans: Vec<Span>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut inline = Vec::new();
    let flush = |inline: &mut Vec<Span>, blocks: &mut Vec<Block>| {
        if !spans_plain_text(inline).trim().is_empty() || !inline.is_empty() {
            blocks.push(Block::Paragraph {
                spans: std::mem::take(inline),
            });
        }
    };
    for span in spans {
        match span {
            Span::DisplayMath(latex) => {
                flush(&mut inline, &mut blocks);
                blocks.push(Block::DisplayMath(latex));
            }
            other => inline.push(other),
        }
    }
    flush(&mut inline, &mut blocks);
    blocks
}

/// Parse Markdown source into the sanitised block tree.
pub fn parse_markdown(source: &str) -> MdDocument {
    let (frontmatter, body) = split_frontmatter(source);
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH;
    let events: Vec<Event<'_>> = Parser::new_ext(body, options).collect();
    let mut parser = MdParser {
        events,
        pos: 0,
        slugs: HashMap::new(),
    };
    let blocks = parser.parse_blocks(None);
    MdDocument {
        blocks,
        frontmatter,
    }
}
