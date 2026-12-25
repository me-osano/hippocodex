//! In-document full-text search over extracted page text.
//!
//! The reference [`DocumentSearch`] implementation: linear scan over
//! the open document's pages (no index). Library-wide search lives in
//! `hippo-storage` (FTS5) behind its own API. Merged here from the
//! former `hippo-search` crate — the impl is std-only and belongs
//! beside the trait it implements.

use crate::{DocumentSearch, OcrLine, PageIndex, SearchHit};

#[derive(Debug, Clone)]
pub struct PageText {
    pub page: PageIndex,
    pub text: String,
    /// OCR line boxes when this page's text came from OCR (empty for
    /// embedded-text pages). Carried to storage by the indexer.
    pub ocr_lines: Vec<OcrLine>,
}

#[derive(Debug, Default, Clone)]
pub struct InMemorySearcher {
    pages: Vec<PageText>,
}

impl InMemorySearcher {
    pub fn new(pages: Vec<PageText>) -> Self {
        Self { pages }
    }

    pub fn is_empty(&self) -> bool {
        self.pages.iter().all(|p| p.text.trim().is_empty())
    }

    /// Append pages (incremental indexing). Pages are kept in insertion
    /// order; callers feed them in page order.
    pub fn add_pages(&mut self, pages: Vec<PageText>) {
        self.pages.extend(pages);
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
}

fn snippet(text: &str, start: usize, len: usize) -> String {
    // `len` is the match length in chars. The match is wrapped in
    // the same private-use markers as the FTS snippet() call
    // (\u{E000}/\u{E001}) so the frontend's SearchSnippet
    // highlights it identically everywhere.
    let chars: Vec<char> = text.chars().collect();
    let start_char = text[..start.min(text.len())].chars().count();
    let match_end = (start_char + len).min(chars.len());
    let from = start_char.saturating_sub(40);
    let to = (match_end + 40).min(chars.len());
    let clean = |slice: &[char]| slice.iter().collect::<String>().replace('\n', " ");
    let mut s = String::new();
    if from > 0 {
        s.push('…');
    }
    s.push_str(&clean(&chars[from..start_char]));
    s.push('\u{E000}');
    s.push_str(&clean(&chars[start_char..match_end]));
    s.push('\u{E001}');
    s.push_str(&clean(&chars[match_end..to]));
    if to < chars.len() {
        s.push('…');
    }
    s
}

impl DocumentSearch for InMemorySearcher {
    fn search(&self, query: &str) -> Vec<SearchHit> {
        let query = query.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let needle = query.to_lowercase();
        let mut hits = Vec::new();
        for page in &self.pages {
            let haystack = page.text.to_lowercase();
            let mut from = 0usize;
            while let Some(rel) = haystack[from..].find(&needle) {
                // Byte offsets in the lowercased copy match the original
                // for ASCII; for other scripts this is approximate, which
                // is acceptable for snippet display.
                let at = from + rel;
                hits.push(SearchHit {
                    page: page.page,
                    offset: at,
                    snippet: snippet(&page.text, at, needle.chars().count()),
                });
                from = at + needle.len().max(1);
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn searcher() -> InMemorySearcher {
        InMemorySearcher::new(vec![
            PageText {
                page: 0,
                text: "The quick brown Fox jumps".into(),
                ocr_lines: vec![],
            },
            PageText {
                page: 1,
                text: "fox fox FOX".into(),
                ocr_lines: vec![],
            },
        ])
    }

    #[test]
    fn case_insensitive_search() {
        let hits = searcher().search("fox");
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].page, 0);
        assert_eq!(hits[1].page, 1);
    }

    #[test]
    fn empty_query_and_no_match() {
        assert!(searcher().search("  ").is_empty());
        assert!(searcher().search("zebra").is_empty());
    }

    #[test]
    fn snippet_marks_the_match() {
        let hits = searcher().search("fox");
        // Original case preserved inside the markers, one marked
        // match per hit snippet.
        assert!(
            hits[0].snippet.contains("\u{E000}Fox\u{E001}"),
            "{}",
            hits[0].snippet
        );
        assert!(
            hits[1].snippet.contains("\u{E000}fox\u{E001}"),
            "{}",
            hits[1].snippet
        );
        assert!(
            hits[3].snippet.contains("\u{E000}FOX\u{E001}"),
            "{}",
            hits[3].snippet
        );
        // Stripping the markers yields the plain context snippet.
        let plain: String = hits[0]
            .snippet
            .chars()
            .filter(|c| *c != '\u{E000}' && *c != '\u{E001}')
            .collect();
        assert_eq!(plain, "The quick brown Fox jumps");
    }

    #[test]
    fn snippet_has_context() {
        let hits = searcher().search("quick");
        assert!(hits[0].snippet.contains("quick"));
    }
}
