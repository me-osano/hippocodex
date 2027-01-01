use hippo_md::{Align, Block, Span, document_plain_text, highlight_code, parse_markdown};

const SAMPLE: &str = r#"---
title: Spike
---
# Hello World!

Some *emph* and **strong** text with `code` and $x^2$ math.[^1]

## Hello World

- [ ] todo item
- [x] done item
  - nested

> quoted
> > nested quote

```rust
fn main() {}
```

| A | B |
|:--|--:|
| 1 | 2 |

![alt text](img.png "T")

[^1]: footnote body
"#;

#[test]
fn parses_full_sample() {
    let doc = parse_markdown(SAMPLE);
    assert_eq!(
        doc.frontmatter
            .as_deref()
            .map(|f| f.contains("title: Spike")),
        Some(true)
    );

    let headings: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Heading { level, id, .. } => Some((*level, id.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        headings,
        vec![(1, "hello-world".into()), (2, "hello-world-1".into())]
    );

    let para = doc.blocks.iter().find_map(|b| match b {
        Block::Paragraph { spans } => Some(spans),
        _ => None,
    });
    let para = para.expect("paragraph");
    assert!(para.iter().any(|s| matches!(s, Span::Emphasis(_))));
    assert!(para.iter().any(|s| matches!(s, Span::Strong(_))));
    assert!(
        para.iter()
            .any(|s| matches!(s, Span::Code(c) if c == "code"))
    );
    assert!(
        para.iter()
            .any(|s| matches!(s, Span::InlineMath(m) if m == "x^2"))
    );
    assert!(
        para.iter()
            .any(|s| matches!(s, Span::FootnoteRef(n) if n == "1"))
    );

    let list = doc.blocks.iter().find_map(|b| match b {
        Block::List { ordered, items, .. } => Some((*ordered, items)),
        _ => None,
    });
    let (ordered, items) = list.expect("list");
    assert!(!ordered);
    assert_eq!(items[0].checked, Some(false));
    assert_eq!(items[1].checked, Some(true));
    // Nested list inside second item.
    assert!(
        items[1]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::List { .. }))
    );

    let quote = doc.blocks.iter().find_map(|b| match b {
        Block::BlockQuote { children } => Some(children),
        _ => None,
    });
    let quote = quote.expect("blockquote");
    assert!(
        quote.iter().any(|b| matches!(b, Block::BlockQuote { .. })),
        "nested quote: {quote:?}"
    );

    let code = doc.blocks.iter().find_map(|b| match b {
        Block::CodeBlock { language, code } => Some((language.clone(), code.clone())),
        _ => None,
    });
    assert_eq!(code, Some((Some("rust".into()), "fn main() {}\n".into())));

    let table = doc.blocks.iter().find_map(|b| match b {
        Block::Table { aligns, head, rows } => Some((aligns.clone(), head.clone(), rows.clone())),
        _ => None,
    });
    let (aligns, head, rows) = table.expect("table");
    assert_eq!(aligns, vec![Align::Left, Align::Right]);
    assert_eq!(head.len(), 2);
    assert_eq!(rows.len(), 1);

    assert!(doc.blocks.iter().any(|b| matches!(
        b,
        Block::Paragraph { spans } if spans.iter().any(|s| matches!(s, Span::Image { alt, .. } if alt == "alt text"))
    )));
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, Block::FootnoteDefinition { .. }))
    );

    let plain = document_plain_text(&doc);
    assert!(plain.contains("Hello World!"));
    assert!(plain.contains("todo item"));
    assert!(plain.contains("fn main()"));
}

#[test]
fn html_is_sanitised_in_blocks_and_spans() {
    let doc = parse_markdown(
        "Text <script>alert(1)</script> safe <u>underlined</u>\n\n<div onclick=\"x()\">block</div>\n",
    );
    let plain = document_plain_text(&doc);
    assert!(plain.contains("safe"), "{plain}");
    assert!(!plain.contains("alert"), "{plain}");
    let rendered = format!("{:?}", doc.blocks);
    assert!(!rendered.contains("onclick"), "{rendered}");
}

#[test]
fn highlight_code_segments() {
    let lines = highlight_code("fn main() { let x = 1; }\n// comment\n", Some("rust"), 500);
    assert_eq!(lines.len(), 2);
    let text: String = lines
        .iter()
        .flat_map(|l| l.iter().map(|s| s.text.clone()))
        .collect();
    assert!(text.contains("fn main"));
    // Unknown language falls back to plain text segments.
    let plain = highlight_code("hello\n", Some("no-such-lang-xyz"), 500);
    assert_eq!(plain[0][0].text, "hello");
}

#[test]
fn empty_and_plain_inputs() {
    let doc = parse_markdown("");
    assert!(doc.blocks.is_empty());
    let doc = parse_markdown("just text\n");
    assert_eq!(doc.blocks.len(), 1);
    assert!(matches!(&doc.blocks[0], Block::Paragraph { .. }));
}

#[test]
fn display_math_is_a_block() {
    let doc = parse_markdown("before\n\n$$\nx^2 + 1\n$$\n\nafter\n");
    assert!(
        doc.blocks
            .iter()
            .any(|block| matches!(block, Block::DisplayMath(latex) if latex.trim() == "x^2 + 1")),
        "{:?}",
        doc.blocks
    );
}

#[test]
fn supported_html_marks_import_and_hostile_markup_stays_inert() {
    let doc = parse_markdown(
        "Text <u>under</u> <span data-hippo-color=\"red\">red</span> \
         <span data-hippo-color=\"blue\" data-hippo-highlight=\"true\">marked</span> \
         ==highlighted== <script>alert(1)</script><img src=\"javascript:alert(1)\">\n",
    );
    let rendered = format!("{:?}", doc.blocks);
    assert!(
        rendered.contains("Underline([Text(\"under\")])"),
        "{rendered}"
    );
    assert!(
        rendered.contains("TextColor { color: \"red\""),
        "{rendered}"
    );
    assert!(
        rendered.contains("Highlight { color: Some(\"blue\")"),
        "{rendered}"
    );
    assert!(rendered.contains("Highlight { color: None"), "{rendered}");
    assert!(!rendered.contains("alert(1)"), "{rendered}");
    assert!(!rendered.contains("javascript:"), "{rendered}");
}

#[test]
fn malformed_html_is_safe_to_parse() {
    let doc = parse_markdown(
        "<span data-hippo-color=\"#fff\" onclick=\"evil()\">open \
         </u><script>drop<div>nested</script>tail</span>\n",
    );
    let rendered = format!("{:?}", doc.blocks);
    assert!(!rendered.contains("onclick"), "{rendered}");
    assert!(!rendered.contains("evil()"), "{rendered}");
    assert!(!rendered.contains("drop"), "{rendered}");
}
