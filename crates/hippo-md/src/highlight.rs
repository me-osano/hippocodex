//! Syntax highlighting for code blocks (syntect). Returns per-line segments
//! with RGB foreground triples; theming (mapping to palette tokens) is the
//! caller's job. Line count is capped per NOTESEDITOR §10 decoration caps.

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

/// One highlighted segment: text + RGB foreground + emphasis flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub text: String,
    pub fg: [u8; 3],
    pub bold: bool,
    pub italic: bool,
}

/// Highlight `code` (at most `max_lines` lines) as `language` (syntect
/// token, e.g. "rust"); unknown languages fall back to plain text.
pub fn highlight_code(code: &str, language: Option<&str>, max_lines: usize) -> Vec<Vec<Segment>> {
    let syntax_set = SyntaxSet::load_defaults_newlines();
    let syntax = language
        .and_then(|l| syntax_set.find_syntax_by_token(l))
        .unwrap_or_else(|| syntax_set.find_syntax_plain_text());
    let themes = ThemeSet::load_defaults();
    let mut hl = HighlightLines::new(syntax, &themes.themes["base16-ocean.dark"]);

    let mut out = Vec::new();
    for line in LinesWithEndings::from(code).take(max_lines) {
        let line = line.trim_end_matches(['\n', '\r']);
        let segs = hl
            .highlight_line(line, &syntax_set)
            .map(|parts| {
                parts
                    .into_iter()
                    .map(|(style, text)| Segment {
                        text: text.to_string(),
                        fg: [style.foreground.r, style.foreground.g, style.foreground.b],
                        bold: style.font_style.contains(FontStyle::BOLD),
                        italic: style.font_style.contains(FontStyle::ITALIC),
                    })
                    .collect()
            })
            .unwrap_or_else(|_| {
                vec![Segment {
                    text: line.to_string(),
                    fg: [255, 255, 255],
                    bold: false,
                    italic: false,
                }]
            });
        out.push(segs);
    }
    out
}
