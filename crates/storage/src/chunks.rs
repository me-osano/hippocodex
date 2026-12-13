//! Structure-aware chunking of extracted page text (SEARCH.md Stage 3).
//!
//! Chunks are the provenance unit for future quote verification:
//! each chunk carries `page` + `char_start`/`char_end` (char offsets
//! into that page's `page_texts` row) and a stable id derived from
//! `(document_id, page, char_start)`, so the same text always yields
//! the same chunk ids across rebuilds. Chunk text is the exact char
//! slice of the page text — slicing `page_text[char_start..char_end]`
//! always reconstructs it.
//!
//! Splitting is paragraph-bounded: paragraphs (blank-line separated
//! blocks) accumulate into chunks of at most [`MAX_CHUNK_CHARS`],
//! heading lines (Markdown `#` or the tools heuristic: short lines
//! that are mostly uppercase / capitalized) start a new chunk and set
//! the heading context for following chunks. Overlong paragraphs are
//! cut at sentence/line boundaries where possible.

pub const MAX_CHUNK_CHARS: usize = 1200;
/// Minimum tail size when hard-splitting an overlong paragraph.
const MIN_SPLIT_CHARS: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub chunk_id: String,
    pub page: u32,
    pub char_start: u32,
    pub char_end: u32,
    pub text: String,
    pub heading: String,
}

/// Is this line a heading? Returns (level, display text) if so.
/// Markdown `#` prefixes win; otherwise the heuristic used by the
/// PDF-to-Markdown tool (short line, mostly uppercase → H1, mostly
/// capitalized words → H2).
fn heading_of(line: &str) -> Option<(u8, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('#') {
        let level = trimmed.chars().take_while(|c| *c == '#').count().min(6) as u8;
        let text = trimmed[level as usize..].trim();
        if !text.is_empty() {
            return Some((level.max(1), text.to_string()));
        }
        return None;
    }
    let char_len = trimmed.chars().count();
    if !(3..=90).contains(&char_len) {
        return None;
    }
    if trimmed.ends_with(['.', ',', ';', ':']) {
        return None;
    }
    let letters: Vec<char> = trimmed.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    let uppercase = letters.iter().filter(|c| c.is_uppercase()).count();
    if uppercase * 100 / letters.len() > 70 {
        return Some((1, trimmed.to_string()));
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() >= 2 {
        let capitalized = words
            .iter()
            .filter(|w| w.chars().next().is_some_and(|c| c.is_uppercase()))
            .count();
        if capitalized * 100 / words.len() >= 80 {
            return Some((2, trimmed.to_string()));
        }
    }
    None
}

fn flush_chunk(
    chunk_start: &mut Option<usize>,
    chars: &[char],
    document_id: &str,
    page: u32,
    end: usize,
    heading: &str,
    chunks: &mut Vec<Chunk>,
) {
    if let Some(s) = chunk_start.take()
        && end > s
    {
        chunks.push(Chunk {
            chunk_id: format!("{document_id}:{page}:{s}"),
            page,
            char_start: s as u32,
            char_end: end as u32,
            text: chars[s..end].iter().collect(),
            heading: heading.to_string(),
        });
    }
}

/// Split one page's text into chunks. `document_id` seeds stable ids.
pub fn chunk_page(document_id: &str, page: u32, text: &str) -> Vec<Chunk> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    // Lines with char ranges [start, end) excluding the newline.
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    for (i, c) in chars.iter().enumerate() {
        if *c == '\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    lines.push((start, chars.len()));

    let line_text = |&(a, b): &(usize, usize)| -> String { chars[a..b].iter().collect() };

    // Paragraphs: runs of non-blank lines. Each entry:
    // (char_start, char_end, first_line_is_heading: Option<(level, text)>)
    struct Para {
        start: usize,
        end: usize,
        heading: Option<(u8, String)>,
    }
    let mut paras: Vec<Para> = Vec::new();
    let mut cur: Option<Para> = None;
    for &(a, b) in &lines {
        let lt = line_text(&(a, b));
        if lt.trim().is_empty() {
            if let Some(p) = cur.take() {
                let end = p.end;
                paras.push(Para { end, ..p });
            }
            continue;
        }
        let heading = heading_of(&lt);
        match &mut cur {
            None => {
                cur = Some(Para {
                    start: a,
                    end: b,
                    heading,
                });
            }
            Some(p) => {
                p.end = b;
            }
        }
    }
    if let Some(p) = cur.take() {
        paras.push(p);
    }

    let mut chunks: Vec<Chunk> = Vec::new();
    let mut heading_path = String::new();
    let mut chunk_start: Option<usize> = None;
    let mut chunk_end = 0usize;

    for para in paras {
        if let Some((level, htext)) = &para.heading {
            // New heading: flush current chunk, descend/update the path.
            flush_chunk(
                &mut chunk_start,
                &chars,
                document_id,
                page,
                chunk_end,
                &heading_path,
                &mut chunks,
            );
            if *level == 1 || heading_path.is_empty() {
                heading_path = htext.clone();
            } else {
                // Replace-or-append the level-2 component.
                let top = heading_path
                    .split(" > ")
                    .next()
                    .unwrap_or(&heading_path)
                    .to_string();
                heading_path = if top == *htext {
                    top
                } else {
                    format!("{top} > {htext}")
                };
            }
        }
        let para_len = para.end - para.start;
        // Overlong paragraph: cut into <= MAX pieces at sentence/line breaks.
        if para_len > MAX_CHUNK_CHARS {
            // Flush whatever is accumulating first (para starts fresh).
            flush_chunk(
                &mut chunk_start,
                &chars,
                document_id,
                page,
                chunk_end,
                &heading_path,
                &mut chunks,
            );
            let mut seg_start = para.start;
            while para.end - seg_start > MAX_CHUNK_CHARS {
                let hard_end = seg_start + MAX_CHUNK_CHARS;
                let mut cut = hard_end;
                // Prefer a sentence/line break in [seg_start+MIN, hard_end].
                let lower = seg_start + MIN_SPLIT_CHARS;
                let mut best: Option<usize> = None;
                let mut j = hard_end;
                while j > lower {
                    let c = chars[j - 1];
                    if c == '\n' || c == '.' || c == '!' || c == '?' {
                        best = Some(j);
                        break;
                    }
                    j -= 1;
                }
                if let Some(b) = best {
                    cut = b;
                }
                let text: String = chars[seg_start..cut].iter().collect();
                chunks.push(Chunk {
                    chunk_id: format!("{document_id}:{page}:{seg_start}"),
                    page,
                    char_start: seg_start as u32,
                    char_end: cut as u32,
                    text,
                    heading: heading_path.clone(),
                });
                seg_start = cut;
                // Skip the separator whitespace at the cut for the next piece
                // only if it is a newline boundary already consumed exactly;
                // keep offsets exact by continuing at seg_start.
                while seg_start < para.end && chars[seg_start] == '\n' {
                    seg_start += 1;
                }
            }
            chunk_start = Some(seg_start);
            chunk_end = para.end;
            continue;
        }
        match chunk_start {
            None => {
                chunk_start = Some(para.start);
                chunk_end = para.end;
            }
            Some(s) => {
                if para.end - s > MAX_CHUNK_CHARS {
                    flush_chunk(
                        &mut chunk_start,
                        &chars,
                        document_id,
                        page,
                        chunk_end,
                        &heading_path,
                        &mut chunks,
                    );
                    chunk_start = Some(para.start);
                }
                chunk_end = para.end;
            }
        }
    }
    flush_chunk(
        &mut chunk_start,
        &chars,
        document_id,
        page,
        chunk_end,
        &heading_path,
        &mut chunks,
    );
    chunks
}

/// Chunk every page of a document, in page order.
pub fn chunk_pages(document_id: &str, pages: &[(u32, String)]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for (page, text) in pages {
        out.extend(chunk_page(document_id, *page, text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice_of(text: &str, chunk: &Chunk) -> String {
        text.chars()
            .skip(chunk.char_start as usize)
            .take((chunk.char_end - chunk.char_start) as usize)
            .collect()
    }

    #[test]
    fn offsets_reconstruct_chunk_text() {
        let text = "First para here.\n\nSecond para\nspans lines.\n\n\nThird para.";
        let chunks = chunk_page("doc1", 3, text);
        assert!(!chunks.is_empty());
        for c in &chunks {
            assert_eq!(
                slice_of(text, c),
                c.text,
                "chunk {} slice mismatch",
                c.chunk_id
            );
            assert_eq!(c.page, 3);
            assert!(c.chunk_id.starts_with("doc1:3:"));
        }
    }

    #[test]
    fn paragraphs_accumulate_and_split_at_limit() {
        let p1 = "a".repeat(500);
        let p2 = "b".repeat(500);
        let p3 = "c".repeat(500);
        let text = format!("{p1}\n\n{p2}\n\n{p3}");
        let chunks = chunk_page("d", 0, &text);
        // 500+2+500 = 1002 fits; adding third (1504) exceeds 1200.
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].text.contains("aaa"));
        assert!(chunks[1].text.contains("ccc"));
        for c in &chunks {
            assert!((c.char_end - c.char_start) as usize <= MAX_CHUNK_CHARS);
        }
    }

    #[test]
    fn headings_start_new_chunks_and_set_context() {
        let text = "Intro paragraph here.\n\n# Big Title\n\nBody under title.\n\n## Sub Part\n\nMore body text follows here.";
        let chunks = chunk_page("d", 0, text);
        assert!(chunks.len() >= 3, "{}", chunks.len());
        let titled = chunks
            .iter()
            .find(|c| c.text.contains("Big Title"))
            .unwrap();
        assert_eq!(titled.heading, "Big Title");
        let sub = chunks.iter().find(|c| c.text.contains("Sub Part")).unwrap();
        assert_eq!(sub.heading, "Big Title > Sub Part");
    }

    #[test]
    fn overlong_paragraph_splits_at_sentence_breaks() {
        let sentence = "This is a sentence with several words in it. ";
        let text = sentence.repeat(60); // ~2700 chars, one paragraph
        let chunks = chunk_page("d", 0, &text);
        assert!(chunks.len() >= 3);
        for c in &chunks {
            assert!((c.char_end - c.char_start) as usize <= MAX_CHUNK_CHARS);
            assert_eq!(slice_of(&text, c), c.text);
        }
        // Coverage: chunks tile the paragraph without gaps (modulo the
        // single separator newline skipped at cuts, none here since
        // cuts land after '.').
        let covered: usize = chunks
            .iter()
            .map(|c| (c.char_end - c.char_start) as usize)
            .sum();
        assert!(covered >= text.chars().count() - chunks.len(), "{covered}");
    }

    #[test]
    fn empty_and_blank_pages_yield_no_chunks() {
        assert!(chunk_page("d", 0, "").is_empty());
        assert!(chunk_page("d", 0, "\n\n  \n").is_empty());
    }
}
