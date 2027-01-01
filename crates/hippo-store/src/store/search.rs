//! Shared FTS query construction and source-text hit provenance.
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(super) fn matching_text_range(text: &str, query: &str) -> Option<(usize, usize)> {
    let terms = search_terms(query);
    let folded_text: Vec<(char, usize, usize)> = text
        .chars()
        .enumerate()
        .flat_map(|(char_index, character)| {
            character
                .to_string()
                .nfd()
                .filter(|character| !is_combining_mark(*character))
                .flat_map(char::to_lowercase)
                .map(move |folded| (folded, char_index, char_index + 1))
                .collect::<Vec<_>>()
                .into_iter()
        })
        .collect();

    terms.into_iter().find_map(|term| {
        let folded_term: Vec<char> = term
            .nfd()
            .filter(|character| !is_combining_mark(*character))
            .flat_map(char::to_lowercase)
            .collect();
        if folded_term.is_empty() {
            return None;
        }
        folded_text
            .windows(folded_term.len())
            .position(|window| {
                window
                    .iter()
                    .map(|(character, _, _)| *character)
                    .eq(folded_term.iter().copied())
            })
            .map(|start| {
                (
                    folded_text[start].1,
                    folded_text[start + folded_term.len() - 1].2,
                )
            })
    })
}

fn search_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            if let Some(end) = quoted.find('"') {
                terms.push(quoted[..end].to_owned());
                rest = quoted[end + 1..].trim_start();
            } else {
                terms.push(quoted.to_owned());
                break;
            }
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let term = rest[..end].trim_matches(|ch: char| matches!(ch, '(' | ')' | '*'));
            if !matches!(term, "AND" | "OR" | "NOT" | "NEAR") && !term.is_empty() {
                terms.push(term.to_owned());
                terms.extend(
                    term.split(|character: char| !character.is_alphanumeric())
                        .filter(|token| !token.is_empty() && *token != term)
                        .map(str::to_owned),
                );
            }
            rest = rest[end..].trim_start();
        }
    }
    terms
}

pub(super) fn snippet_for_match(
    text: &str,
    range: Option<(usize, usize)>,
) -> (String, Option<(u32, u32)>) {
    let Some((match_start, match_end)) = range else {
        return (text.chars().take(120).collect(), None);
    };
    let chars: Vec<char> = text.chars().collect();
    let start = match_start.saturating_sub(56);
    let end = (match_end + 56).min(chars.len());
    let left_ellipsis = usize::from(start > 0);
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    snippet.extend(chars[start..end].iter());
    if end < chars.len() {
        snippet.push('…');
    }
    let relative_start = left_ellipsis + match_start.saturating_sub(start);
    let relative_end = relative_start + match_end.saturating_sub(match_start);
    (snippet, Some((relative_start as u32, relative_end as u32)))
}

/// Quote plain terms as FTS5 phrases to keep punctuation out of the query
/// grammar; explicit phrases and Boolean operators retain their semantics.
pub(super) fn to_fts_query(query: &str) -> String {
    let mut out = String::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('"') {
            match stripped.find('"') {
                Some(end) => {
                    let phrase_end = rest.len() - stripped.len() + end + 1;
                    out.push_str(&rest[..phrase_end]);
                    rest = rest[phrase_end..].trim_start();
                }
                None => {
                    out.push_str(rest);
                    break;
                }
            }
        } else {
            let term_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let term = &rest[..term_end];
            if matches!(term, "AND" | "OR" | "NOT" | "NEAR") {
                out.push_str(term);
            } else {
                out.push('"');
                out.push_str(&term.replace('"', "\"\""));
                out.push('"');
            }
            rest = rest[term_end..].trim_start();
        }
        if !rest.is_empty() {
            out.push(' ');
        }
    }
    out
}

pub(crate) fn upsert_document_search_tx(
    tx: &rusqlite::Transaction<'_>,
    doc_id: i64,
    title: Option<&str>,
    display_name: &str,
) -> Result<(), rusqlite::Error> {
    let visible_title = title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(display_name);
    let search_text = if visible_title == display_name {
        display_name.to_owned()
    } else {
        format!("{visible_title} {display_name}")
    };
    tx.execute("DELETE FROM documents_fts WHERE doc_id = ?1", [doc_id])?;
    tx.execute(
        "INSERT INTO documents_fts (doc_id, title) VALUES (?1, ?2)",
        rusqlite::params![doc_id, search_text],
    )?;
    Ok(())
}
