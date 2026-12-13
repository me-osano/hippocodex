//! Stage 2 user query syntax for library search (see `docs/SEARCH.md` §6–§8).
//!
//! Grammar (precedence OR < AND < NOT):
//! - bare terms (prefix-matched, implicitly ANDed when juxtaposed)
//! - `"exact phrase"` (quoted, no prefix)
//! - field filters: `title:`, `author:` (FTS column filters) and
//!   `tag:`, `collection:`, `kind:` (SQL metadata predicates)
//! - `AND` / `OR` / `NOT` operators and parentheses
//!
//! The frontend sends raw user text only; this module is the security
//! boundary — the AST is translated to a parameterised FTS5 `MATCH`
//! plus bound SQL predicates. Raw user input never reaches SQL text.
//! Unknown fields are errors. Metadata filters may only appear as
//! top-level AND conjuncts, and `NOT` only as a top-level conjunct
//! (`a NOT b`) or a whole-query negation; anything else is a clear
//! error rather than a silently different query.

use rusqlite::types::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Term(String),
    Phrase(String),
    /// `title:` / `author:` — FTS column-filtered text.
    TextField {
        field: &'static str,
        value: String,
        phrase: bool,
    },
    /// `tag:` / `collection:` / `kind:` — SQL metadata predicate.
    MetaField {
        field: String,
        value: String,
    },
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Phrase(String),
    LParen,
    RParen,
}

fn lex(input: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' {
            tokens.push(Token::LParen);
            i += 1;
        } else if c == ')' {
            tokens.push(Token::RParen);
            i += 1;
        } else if c == '"' {
            i += 1;
            let mut phrase = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '\\' && i + 1 < chars.len() && chars[i + 1] == '"' {
                    phrase.push('"');
                    i += 2;
                } else if ch == '"' {
                    closed = true;
                    i += 1;
                    break;
                } else {
                    phrase.push(ch);
                    i += 1;
                }
            }
            if !closed {
                return Err("unterminated quote in search".to_string());
            }
            tokens.push(Token::Phrase(phrase));
        } else {
            let mut word = String::new();
            while i < chars.len()
                && !chars[i].is_whitespace()
                && chars[i] != '('
                && chars[i] != ')'
                && chars[i] != '"'
            {
                word.push(chars[i]);
                i += 1;
            }
            tokens.push(Token::Word(word));
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

const TEXT_FIELDS: [&str; 2] = ["title", "author"];
const META_FIELDS: [&str; 3] = ["tag", "collection", "kind"];

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn keyword(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(Token::Word(w)) if w.eq_ignore_ascii_case(kw))
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut parts = vec![self.parse_and()?];
        while self.keyword("or") {
            self.pos += 1;
            parts.push(self.parse_and()?);
        }
        if parts.len() == 1 {
            Ok(parts.remove(0))
        } else {
            Ok(Expr::Or(parts))
        }
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut parts = vec![self.parse_not()?];
        loop {
            if self.keyword("and") {
                self.pos += 1;
                parts.push(self.parse_not()?);
            } else if matches!(
                self.peek(),
                Some(Token::Word(_) | Token::Phrase(_) | Token::LParen)
            ) && !self.keyword("or")
            {
                // Juxtaposition is implicit AND (NOT-led factors included).
                parts.push(self.parse_not()?);
            } else {
                break;
            }
        }
        if parts.len() == 1 {
            Ok(parts.remove(0))
        } else {
            Ok(Expr::And(parts))
        }
    }

    fn parse_not(&mut self) -> Result<Expr, String> {
        if self.keyword("not") {
            self.pos += 1;
            Ok(Expr::Not(Box::new(self.parse_not()?)))
        } else {
            self.parse_primary()
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(Token::RParen) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err("unmatched '(' in search".to_string()),
                }
            }
            Some(Token::Phrase(p)) => {
                self.pos += 1;
                Ok(Expr::Phrase(p))
            }
            Some(Token::Word(w)) => {
                if w.eq_ignore_ascii_case("and")
                    || w.eq_ignore_ascii_case("or")
                    || w.eq_ignore_ascii_case("not")
                {
                    return Err(format!("unexpected '{w}' in search"));
                }
                self.pos += 1;
                self.word_expr(w)
            }
            Some(Token::RParen) => Err("unexpected ')' in search".to_string()),
            None => Err("unexpected end of search".to_string()),
        }
    }

    fn word_expr(&mut self, word: String) -> Result<Expr, String> {
        let Some(colon) = word.find(':') else {
            return Ok(Expr::Term(word));
        };
        let prefix = &word[..colon];
        let is_alpha = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphabetic());
        if !is_alpha {
            return Ok(Expr::Term(word));
        }
        let field = prefix.to_ascii_lowercase();
        let rest = &word[colon + 1..];
        if !TEXT_FIELDS.contains(&field.as_str()) && !META_FIELDS.contains(&field.as_str()) {
            return Err(format!(
                "unknown search field `{prefix}` (allowed: title, author, tag, collection, kind)"
            ));
        }
        // Value: inline after the colon, or the next word/phrase token.
        let (value, phrase) = if !rest.is_empty() {
            (rest.to_string(), false)
        } else {
            match self.peek().cloned() {
                Some(Token::Word(w)) => {
                    self.pos += 1;
                    (w, false)
                }
                Some(Token::Phrase(p)) => {
                    self.pos += 1;
                    (p, true)
                }
                _ => return Err(format!("field `{prefix}` needs a value")),
            }
        };
        if TEXT_FIELDS.contains(&field.as_str()) {
            let field: &'static str = if field == "title" { "title" } else { "author" };
            Ok(Expr::TextField {
                field,
                value,
                phrase,
            })
        } else {
            Ok(Expr::MetaField { field, value })
        }
    }
}

/// Parse a user search string into an AST. Errors are user-facing.
pub fn parse_query(input: &str) -> Result<Expr, String> {
    let tokens = lex(input)?;
    if tokens.is_empty() {
        return Err("empty search".to_string());
    }
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.parse_or()?;
    if parser.pos != parser.tokens.len() {
        return Err("unexpected trailing input in search".to_string());
    }
    Ok(expr)
}

/// Alphanumeric/'_' tokens of a term or phrase (the FTS vocabulary).
pub fn tokens_of(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn quote_term(token: &str) -> String {
    format!("\"{}\"*", token.replace('"', "\"\""))
}

/// FTS5 fragment for a pure-text subexpression (no metadata/NOT inside).
fn text_fragment(expr: &Expr) -> Result<String, String> {
    match expr {
        Expr::Term(word) => {
            let toks = tokens_of(word);
            if toks.is_empty() {
                return Err("no searchable terms".to_string());
            }
            Ok(toks
                .iter()
                .map(|t| quote_term(t))
                .collect::<Vec<_>>()
                .join(" "))
        }
        Expr::Phrase(text) => {
            let toks = tokens_of(text);
            if toks.is_empty() {
                return Err("no searchable terms".to_string());
            }
            Ok(format!("\"{}\"", toks.join(" ").replace('"', "\"\"")))
        }
        Expr::TextField {
            field,
            value,
            phrase,
        } => {
            let toks = tokens_of(value);
            if toks.is_empty() {
                return Err("no searchable terms".to_string());
            }
            if *phrase || toks.len() > 1 {
                Ok(format!(
                    "{{{field}}} : \"{}\"",
                    toks.join(" ").replace('"', "\"\"")
                ))
            } else {
                Ok(format!("{{{field}}} : {}", quote_term(&toks[0])))
            }
        }
        Expr::And(parts) => {
            let mut frags = Vec::new();
            for p in parts {
                frags.push(text_fragment(p)?);
            }
            Ok(frags
                .iter()
                .map(|f| format!("({f})"))
                .collect::<Vec<_>>()
                .join(" AND "))
        }
        Expr::Or(parts) => {
            let mut frags = Vec::new();
            for p in parts {
                frags.push(text_fragment(p)?);
            }
            Ok(frags
                .iter()
                .map(|f| format!("({f})"))
                .collect::<Vec<_>>()
                .join(" OR "))
        }
        Expr::MetaField { field, .. } => Err(format!(
            "{field}: filters must be combined with AND at the top level"
        )),
        Expr::Not(_) => Err("NOT is only supported as `a NOT b` at the top level".to_string()),
    }
}

fn meta_predicate(field: &str, value: &str) -> (String, Vec<Value>) {
    match field {
        "tag" => (
            "EXISTS (SELECT 1 FROM document_tags dt JOIN tags t ON t.id = dt.tag_id \
             WHERE dt.document_id = f.document_id AND lower(t.name) = lower(?))"
                .to_string(),
            vec![Value::Text(value.to_string())],
        ),
        "collection" => (
            "EXISTS (SELECT 1 FROM document_collections dc JOIN collections c ON c.id = dc.collection_id \
             WHERE dc.document_id = f.document_id AND lower(c.name) = lower(?))"
                .to_string(),
            vec![Value::Text(value.to_string())],
        ),
        "kind" => {
            if value.eq_ignore_ascii_case("note") {
                ("f.origin = 'note'".to_string(), Vec::new())
            } else {
                (
                    "EXISTS (SELECT 1 FROM documents d2 WHERE d2.id = f.document_id \
                     AND lower(d2.kind) = lower(?))"
                        .to_string(),
                    vec![Value::Text(value.to_string())],
                )
            }
        }
        _ => unreachable!("parser restricts meta fields"),
    }
}

/// Collect bare terms (for title-hit reranking) and exact phrases.
fn collect_terms(expr: &Expr, bare: &mut Vec<String>, phrases: &mut Vec<String>) {
    match expr {
        Expr::Term(w) => bare.extend(tokens_of(w)),
        Expr::Phrase(p) => {
            let toks = tokens_of(p);
            if !toks.is_empty() {
                phrases.push(toks.join(" "));
            }
        }
        Expr::TextField { value, phrase, .. } => {
            if *phrase {
                let toks = tokens_of(value);
                if !toks.is_empty() {
                    phrases.push(toks.join(" "));
                }
            } else {
                bare.extend(tokens_of(value));
            }
        }
        Expr::And(parts) | Expr::Or(parts) => {
            for p in parts {
                collect_terms(p, bare, phrases);
            }
        }
        Expr::Not(inner) => collect_terms(inner, bare, phrases),
        Expr::MetaField { .. } => {}
    }
}

/// If the query is a plain AND of bare terms (the typo-tolerance shape),
/// return its terms; otherwise `None` (fields/operators/meta present).
pub fn simple_terms(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Term(w) => {
            let toks = tokens_of(w);
            (!toks.is_empty()).then_some(toks)
        }
        Expr::And(parts) => {
            let mut out = Vec::new();
            for p in parts {
                out.extend(simple_terms(p)?);
            }
            Some(out)
        }
        _ => None,
    }
}

/// Bounded Levenshtein distance (early-exits above `limit`).
pub fn edit_distance(a: &str, b: &str, limit: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > limit {
        return limit + 1;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur: Vec<usize> = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            row_min = row_min.min(cur[j]);
        }
        if row_min > limit {
            return limit + 1;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub struct TranslatedQuery {
    /// FTS5 MATCH expression (bound as the first parameter), if any.
    pub fts: Option<String>,
    /// SQL predicate fragments (with `?` placeholders) + their params, in order.
    pub predicates: Vec<(String, Vec<Value>)>,
    pub bare_terms: Vec<String>,
    pub phrases: Vec<String>,
}

fn flatten_and<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::And(parts) => {
            for p in parts {
                flatten_and(p, out);
            }
        }
        other => out.push(other),
    }
}

/// Translate a parsed query. See module docs for the supported shapes.
pub fn translate(expr: &Expr) -> Result<TranslatedQuery, String> {
    let mut bare_terms = Vec::new();
    let mut phrases = Vec::new();
    collect_terms(expr, &mut bare_terms, &mut phrases);

    let mut conjuncts: Vec<&Expr> = Vec::new();
    flatten_and(expr, &mut conjuncts);

    let mut positives: Vec<String> = Vec::new();
    let mut not_frags: Vec<String> = Vec::new();
    let mut predicates: Vec<(String, Vec<Value>)> = Vec::new();

    for conjunct in conjuncts {
        match conjunct {
            Expr::MetaField { field, value } => {
                predicates.push(meta_predicate(field, value));
            }
            Expr::Not(inner) => {
                not_frags.push(text_fragment(inner)?);
            }
            Expr::Term(_) | Expr::Phrase(_) | Expr::TextField { .. } | Expr::Or(_) => {
                positives.push(text_fragment(conjunct)?);
            }
            Expr::And(_) => unreachable!("flattened"),
        }
    }

    let fts = if !positives.is_empty() {
        let mut combined = if positives.len() == 1 {
            positives.remove(0)
        } else {
            positives
                .iter()
                .map(|f| format!("({f})"))
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        for nf in &not_frags {
            combined = format!("{combined} NOT ({nf})");
        }
        Some(combined)
    } else if !not_frags.is_empty() {
        for nf in &not_frags {
            predicates.push((
                "f.rowid NOT IN (SELECT rowid FROM search_fts WHERE search_fts MATCH ?)"
                    .to_string(),
                vec![Value::Text(nf.clone())],
            ));
        }
        None
    } else {
        None
    };

    Ok(TranslatedQuery {
        fts,
        predicates,
        bare_terms,
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fts_of(q: &str) -> Result<Option<String>, String> {
        let expr = parse_query(q)?;
        Ok(translate(&expr)?.fts)
    }

    #[test]
    fn parses_terms_phrases_and_operators() {
        assert_eq!(
            fts_of("consciousness").unwrap().unwrap(),
            "\"consciousness\"*"
        );
        assert_eq!(
            fts_of("alpha beta").unwrap().unwrap(),
            "(\"alpha\"*) AND (\"beta\"*)"
        );
        assert_eq!(
            fts_of("alpha OR beta").unwrap().unwrap(),
            "(\"alpha\"*) OR (\"beta\"*)"
        );
        assert_eq!(
            fts_of("alpha NOT beta").unwrap().unwrap(),
            "\"alpha\"* NOT (\"beta\"*)"
        );
        assert_eq!(
            fts_of("\"exact phrase\"").unwrap().unwrap(),
            "\"exact phrase\""
        );
        assert_eq!(
            fts_of("(alpha OR beta) gamma").unwrap().unwrap(),
            "((\"alpha\"*) OR (\"beta\"*)) AND (\"gamma\"*)"
        );
    }

    #[test]
    fn parses_fields() {
        assert_eq!(
            fts_of("title:report").unwrap().unwrap(),
            "{title} : \"report\"*"
        );
        assert_eq!(
            fts_of("author:\"Ada Lovelace\"").unwrap().unwrap(),
            "{author} : \"Ada Lovelace\""
        );
        // metadata-only query has no MATCH, just predicates
        let expr = parse_query("tag:work").unwrap();
        let tr = translate(&expr).unwrap();
        assert!(tr.fts.is_none());
        assert_eq!(tr.predicates.len(), 1);
        assert!(tr.predicates[0].0.contains("document_tags"));
    }

    #[test]
    fn rejects_unknown_fields_and_bad_syntax() {
        assert!(
            parse_query("foo:bar")
                .unwrap_err()
                .contains("unknown search field")
        );
        assert!(parse_query("\"unterminated").is_err());
        assert!(parse_query("(alpha").is_err());
        assert!(parse_query("alpha AND").is_err());
        assert!(parse_query("title:").is_err());
        // metadata under OR is rejected at translation
        assert!(fts_of("tag:work OR alpha").is_err());
        // keywords are inert as terms only when quoted/fields; bare OR alone errors
        assert!(parse_query("OR").is_err());
    }

    #[test]
    fn keyword_terms_stay_quoted() {
        // Stage-1 safety property preserved: OR as a term is quoted.
        let expr = parse_query("\"OR\"").unwrap();
        let tr = translate(&expr).unwrap();
        assert_eq!(tr.fts.unwrap(), "\"OR\"");
    }
}
