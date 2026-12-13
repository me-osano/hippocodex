//! Bounded text-format parsers for the viewer: CSV/TSV tables, XLSX
//! worksheets, PPTX slide text, EPUB chapters, and HTML text.
//!
//! Everything is text-only by design (the same posture as the DOCX
//! parser): ZIP packages go through the guarded extractor, XML is
//! streamed with quick-xml, and output is plain strings/blocks — no
//! markup is ever injected into the webview. Caps mirror the DOCX
//! limits so a hostile package cannot flood memory or the UI.

use hippo_core::{TableData, TableSheet, WordBlock, WordBlockKind};
use quick_xml::events::{BytesStart, Event};
use std::collections::BTreeMap;

use crate::docx::{MAX_BLOCK_CHARS, MAX_BLOCKS, unescape};

// ---------------------------------------------------------------- CSV

const MAX_CSV_ROWS: usize = 10_000;
const MAX_CSV_COLS: usize = 100;
const MAX_CELL_CHARS: usize = 2_000;

/// Parse CSV/TSV text into a single-sheet table (RFC 4180-ish: quoted
/// fields, doubled quotes, embedded newlines; ragged rows padded).
pub fn parse_csv(text: &str, delimiter: char) -> TableData {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut field_started = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        if c == '"' && !field_started {
            in_quotes = true;
            field_started = true;
        } else if c == delimiter {
            row.pushle(field);
            field = String::new();
            field_started = false;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.pushle(field);
            field = String::new();
            field_started = false;
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
            field_started = true;
        }
    }
    if in_quotes || field_started || !field.is_empty() || !row.is_empty() {
        row.pushle(field);
        rows.push(row);
    }
    // Drop trailing fully-empty rows, cap shape, truncate cells.
    while rows.last().is_some_and(|r| r.iter().all(|c| c.is_empty())) {
        rows.pop();
    }
    rows.truncate(MAX_CSV_ROWS);
    let width = rows
        .iter()
        .map(|r| r.len())
        .max()
        .unwrap_or(0)
        .min(MAX_CSV_COLS);
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| {
            let mut cells: Vec<String> = r
                .into_iter()
                .take(width)
                .map(|c| c.chars().take(MAX_CELL_CHARS).collect())
                .collect();
            while cells.len() < width {
                cells.push(String::new());
            }
            cells
        })
        .collect();
    TableData {
        sheets: vec![TableSheet {
            name: "Sheet".to_string(),
            rows,
        }],
    }
}

/// Detect the delimiter of a CSV text from its first non-empty line
/// (candidates outside quotes; comma wins ties, as the RFC default).
pub fn detect_csv_delimiter(text: &str) -> char {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let candidates = [',', '\t', ';', '|'];
    let mut counts = [0usize; 4];
    let mut in_quotes = false;
    for c in line.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
        } else if !in_quotes && let Some(idx) = candidates.iter().position(|d| *d == c) {
            counts[idx] += 1;
        }
    }
    candidates[counts
        .iter()
        .position(|max| *max == counts.iter().max().copied().unwrap_or(0))
        .unwrap_or(0)]
}

/// Parse CSV/TSV with an auto-detected delimiter (see
/// [`detect_csv_delimiter`]); a leading tab-delimited file still
/// resolves to tabs because the header line decides.
pub fn parse_csv_auto(text: &str) -> TableData {
    parse_csv(text, detect_csv_delimiter(text))
}

trait PushLe {
    fn pushle(&mut self, v: String);
}
impl PushLe for Vec<String> {
    fn pushle(&mut self, v: String) {
        if self.len() < MAX_CSV_COLS {
            self.push(v);
        }
    }
}

/// Plain-text rendering of a table (search corpus / text payload).
pub fn table_to_text(table: &TableData) -> String {
    let mut out = String::new();
    for sheet in &table.sheets {
        if table.sheets.len() > 1 {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&sheet.name);
            out.push('\n');
        }
        for row in &sheet.rows {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&row.join(" "));
        }
    }
    out
}

// ------------------------------------------------------------ XML utils

fn local(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    s.rsplit(':').next().unwrap_or(&s).to_string()
}

fn attr(e: &BytesStart<'_>, wanted: &str) -> Option<String> {
    e.attributes().filter_map(|a| a.ok()).find_map(|a| {
        let key = String::from_utf8_lossy(a.key.as_ref());
        let local_key = key.rsplit(':').next().unwrap_or(&key);
        (local_key == wanted).then(|| String::from_utf8_lossy(&a.value).into_owned())
    })
}

fn text_of(e: &quick_xml::events::BytesText<'_>) -> String {
    unescape(&e.decode().unwrap_or_default())
}

// ---------------------------------------------------------------- XLSX

fn col_index_of_ref(reference: &str) -> usize {
    let mut col = 0usize;
    for c in reference.chars() {
        if c.is_ascii_alphabetic() {
            col = col * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else {
            break;
        }
    }
    col.saturating_sub(1)
}

fn parse_shared_strings(xml: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    let mut strings = Vec::new();
    let mut current: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if local(e.name().as_ref()) == "si" => {
                current = Some(String::new());
            }
            Ok(Event::End(e)) if local(e.name().as_ref()) == "si" => {
                if let Some(s) = current.take() {
                    strings.push(s);
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(cur) = &mut current {
                    cur.push_str(&text_of(&e));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    strings
}

fn parse_workbook_names(workbook_xml: &[u8], rels_xml: Option<&[u8]>) -> Vec<(String, String)> {
    // id -> target from workbook.xml.rels
    let mut targets: BTreeMap<String, String> = BTreeMap::new();
    if let Some(rels) = rels_xml {
        let rels_text = String::from_utf8_lossy(rels);
        let mut reader = quick_xml::Reader::from_str(&rels_text);
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                    if local(e.name().as_ref()).eq_ignore_ascii_case("relationship")
                        && let (Some(id), Some(target)) = (attr(&e, "Id"), attr(&e, "Target"))
                    {
                        targets.insert(id, target);
                    }
                }
                Ok(Event::Eof) => break,
                Err(_) => break,
                _ => {}
            }
        }
    }
    let text = String::from_utf8_lossy(workbook_xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    let mut sheets = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local(e.name().as_ref()) == "sheet"
                    && let Some(name) = attr(&e, "name")
                {
                    let id = attr(&e, "id").unwrap_or_default();
                    let target = targets.get(&id).cloned().unwrap_or_default();
                    sheets.push((name, target));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    sheets
}

fn parse_sheet(xml: &[u8], shared: &[String]) -> Vec<Vec<String>> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut cell_kind = String::new(); // "", "s", "inlineStr", "str"
    let mut cell_text = String::new();
    let mut in_value = false;
    let mut in_inline_text = false;
    let mut cell_col: Option<usize> = None;
    let mut next_col = 0usize;

    let flush_cell = |row: &mut Vec<String>, col: usize, value: String| {
        if row.len() <= col {
            row.resize(col + 1, String::new());
        }
        row[col] = value.chars().take(MAX_CELL_CHARS).collect();
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match local(e.name().as_ref()).as_str() {
                "row" => {
                    current_row = Vec::new();
                    next_col = 0;
                }
                "c" => {
                    cell_kind = attr(&e, "t").unwrap_or_default();
                    cell_text = String::new();
                    cell_col = attr(&e, "r").and_then(|r| {
                        let digits: String =
                            r.chars().filter(|c| c.is_ascii_alphabetic()).collect();
                        (!digits.is_empty()).then(|| col_index_of_ref(&digits))
                    });
                }
                "v" => in_value = true,
                "is" => in_inline_text = true,
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_value || in_inline_text {
                    cell_text.push_str(&text_of(&e));
                }
            }
            Ok(Event::End(e)) => {
                match local(e.name().as_ref()).as_str() {
                    "v" => in_value = false,
                    "is" => in_inline_text = false,
                    "c" => {
                        let value = if cell_kind == "s" {
                            cell_text
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| shared.get(i))
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            cell_text.trim().to_string()
                        };
                        let col = cell_col.unwrap_or(next_col);
                        flush_cell(&mut current_row, col, value);
                        next_col = col + 1;
                        cell_col = None;
                    }
                    // Drop fully-empty trailing rows at sheet end later.
                    "row" if rows.len() < MAX_CSV_ROWS => {
                        rows.push(std::mem::take(&mut current_row));
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    while rows.last().is_some_and(|r| r.iter().all(|c| c.is_empty())) {
        rows.pop();
    }
    let width = rows
        .iter()
        .map(|r| r.len())
        .max()
        .unwrap_or(0)
        .min(MAX_CSV_COLS);
    for r in &mut rows {
        r.truncate(width);
        while r.len() < width {
            r.push(String::new());
        }
    }
    rows
}

/// Parse an .xlsx package into sheets of string cells (cached formula
/// values only; formatting, charts and macros are ignored).
pub fn parse_xlsx(bytes: &[u8]) -> Result<TableData, String> {
    let parts = crate::zipguard::extract_parts(
        bytes,
        "Excel document",
        &|name| {
            name == "xl/workbook.xml"
                || name == "xl/_rels/workbook.xml.rels"
                || name == "xl/sharedstrings.xml"
                || (name
                    .strip_prefix("xl/worksheets/")
                    .is_some_and(|rest| !rest.contains('/'))
                    && name.ends_with(".xml"))
        },
        &["xl/workbook.xml"],
    )?;
    let shared: Vec<String> = parts
        .get("xl/sharedstrings.xml")
        .map(|x| parse_shared_strings(x))
        .unwrap_or_default();
    let sheets_meta = parse_workbook_names(
        parts
            .get("xl/workbook.xml")
            .map(|v| v.as_slice())
            .unwrap_or(&[]),
        parts
            .get("xl/_rels/workbook.xml.rels")
            .map(|v| v.as_slice()),
    );
    let mut sheets: Vec<TableSheet> = Vec::new();
    for (name, target) in sheets_meta {
        let key = if let Some(stripped) = target.strip_prefix('/') {
            stripped.to_ascii_lowercase()
        } else if target.starts_with("xl/") {
            target.to_ascii_lowercase()
        } else {
            format!("xl/{target}").to_ascii_lowercase()
        };
        let Some(xml) = parts.get(&key) else {
            continue;
        };
        sheets.push(TableSheet {
            name,
            rows: parse_sheet(xml, &shared),
        });
    }
    if sheets.is_empty() {
        return Err("this Excel document contains no readable worksheets".to_string());
    }
    Ok(TableData { sheets })
}

// ---------------------------------------------------------------- PPTX

fn parse_slide_texts(xml: &[u8]) -> Vec<(bool, String)> {
    // (is_title, paragraph_text) per a:p
    let text = String::from_utf8_lossy(xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    let mut paras: Vec<(bool, String)> = Vec::new();
    let mut current = String::new();
    let mut in_para = false;
    let mut is_title = false;
    let mut pending_title = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()).as_str() {
                "ph" => {
                    let ty = attr(&e, "type").unwrap_or_default();
                    pending_title = ty == "title" || ty == "ctrTitle";
                }
                "p" => {
                    in_para = true;
                    current = String::new();
                    is_title = pending_title;
                    pending_title = false;
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_para {
                    current.push_str(&text_of(&e));
                }
            }
            Ok(Event::End(e)) => {
                if local(e.name().as_ref()) == "p" && in_para {
                    in_para = false;
                    let collapsed: String =
                        current.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !collapsed.is_empty() {
                        paras.push((is_title, collapsed));
                    }
                    current = String::new();
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    paras
}

fn rel_targets(xml: &[u8]) -> BTreeMap<String, String> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    let mut map = BTreeMap::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local(e.name().as_ref()).eq_ignore_ascii_case("relationship")
                    && let (Some(id), Some(target)) = (attr(&e, "Id"), attr(&e, "Target"))
                {
                    map.insert(id, target);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    map
}

/// Parse a .pptx package into slide blocks (title heading + text lines).
pub fn parse_pptx(bytes: &[u8]) -> Result<Vec<WordBlock>, String> {
    let parts = crate::zipguard::extract_parts(
        bytes,
        "PowerPoint document",
        &|name| {
            name == "ppt/presentation.xml"
                || name == "ppt/_rels/presentation.xml.rels"
                || (name.starts_with("ppt/slides/")
                    && name.ends_with(".xml")
                    && !name[11..].contains('/'))
        },
        &["ppt/presentation.xml"],
    )?;
    let rels = parts
        .get("ppt/_rels/presentation.xml.rels")
        .map(|x| rel_targets(x))
        .unwrap_or_default();
    // Slide order from presentation.xml sldIdLst (r:id refs).
    let pres_text = String::from_utf8_lossy(parts.get("ppt/presentation.xml").unwrap());
    let mut reader = quick_xml::Reader::from_str(&pres_text);
    let mut slide_keys: Vec<String> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local(e.name().as_ref()) == "sldId"
                    && let Some(id) = attr(&e, "id")
                    && let Some(target) = rels.get(&id)
                {
                    let key = if let Some(stripped) = target.strip_prefix('/') {
                        stripped.to_ascii_lowercase()
                    } else if target.starts_with("ppt/") {
                        target.to_ascii_lowercase()
                    } else {
                        format!("ppt/{target}").to_ascii_lowercase()
                    };
                    slide_keys.push(key);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    if slide_keys.is_empty() {
        // Fallback: every slide part present, sorted by name.
        slide_keys = parts
            .keys()
            .filter(|k| k.starts_with("ppt/slides/"))
            .cloned()
            .collect();
    }
    if slide_keys.len() > 512 {
        slide_keys.truncate(512);
    }
    let mut blocks: Vec<WordBlock> = Vec::new();
    for (idx, key) in slide_keys.iter().enumerate() {
        let Some(xml) = parts.get(key) else { continue };
        let paras = parse_slide_texts(xml);
        if paras.is_empty() {
            continue;
        }
        let (first_is_title, first_text) = paras[0].clone();
        if first_is_title {
            blocks.push(WordBlock {
                kind: WordBlockKind::Heading,
                text: first_text.chars().take(MAX_BLOCK_CHARS).collect(),
            });
            for (_, text) in paras.iter().skip(1) {
                blocks.push(WordBlock {
                    kind: WordBlockKind::Paragraph,
                    text: text.chars().take(MAX_BLOCK_CHARS).collect(),
                });
            }
        } else {
            blocks.push(WordBlock {
                kind: WordBlockKind::Heading,
                text: format!("Slide {}", idx + 1),
            });
            for (_, text) in &paras {
                blocks.push(WordBlock {
                    kind: WordBlockKind::Paragraph,
                    text: text.chars().take(MAX_BLOCK_CHARS).collect(),
                });
            }
        }
        if blocks.len() >= MAX_BLOCKS {
            break;
        }
    }
    Ok(blocks)
}

// ------------------------------------------------------------ HTML/EPUB

fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

/// Extract text blocks from an HTML/XHTML document (no markup kept):
/// headings, paragraphs, and list items become blocks; script/style/
/// head subtrees are skipped (except a `<title>` seen before any body
/// content, which becomes the first heading).
#[allow(unused_assignments)]
pub fn parse_html_blocks(xml: &str) -> Vec<WordBlock> {
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut blocks: Vec<WordBlock> = Vec::new();
    let mut current = String::new();
    let mut current_kind = WordBlockKind::Paragraph;
    let mut skip_depth = 0usize;
    let mut saw_body = false;

    macro_rules! flush {
        () => {
            let collapsed: String = current.split_whitespace().collect::<Vec<_>>().join(" ");
            if !collapsed.is_empty() && blocks.len() < MAX_BLOCKS {
                blocks.push(WordBlock {
                    kind: current_kind,
                    text: collapsed.chars().take(MAX_BLOCK_CHARS).collect(),
                });
            }
            current = String::new();
            current_kind = WordBlockKind::Paragraph;
        };
    }

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = local(e.name().as_ref()).to_ascii_lowercase();
                if skip_depth > 0 {
                    if !matches!(tag.as_str(), "script" | "style" | "head") {
                        skip_depth += 1;
                    }
                    continue;
                }
                match tag.as_str() {
                    "script" | "style" | "head" => skip_depth = 1,
                    "body" => {
                        saw_body = true;
                        flush!();
                    }
                    _ => {
                        if heading_level(&tag).is_some() {
                            flush!();
                            current_kind = WordBlockKind::Heading;
                        } else if tag == "li" {
                            flush!();
                            current_kind = WordBlockKind::List;
                        } else if matches!(
                            tag.as_str(),
                            "p" | "div" | "section" | "article" | "main" | "blockquote" | "tr"
                        ) {
                            flush!();
                            current_kind = WordBlockKind::Paragraph;
                        } else if tag == "br" {
                            current.push(' ');
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local(e.name().as_ref()).to_ascii_lowercase();
                if skip_depth == 0 && tag == "br" {
                    current.push(' ');
                }
            }
            Ok(Event::Text(e)) => {
                if skip_depth == 0 {
                    let t = text_of(&e);
                    // Before a body exists, keep only title-ish text when
                    // it is the document title element's content — handled
                    // by head-skip above (titles inside head are skipped),
                    // so pre-body stray text is ignored unless no body tag
                    // ever appears (fragment inputs rely on saw_body=false).
                    if saw_body || current_kind != WordBlockKind::Paragraph || !current.is_empty() {
                        current.push_str(&t);
                        if !t.ends_with(char::is_whitespace) && current.len() > 1 {
                            current.push(' ');
                        }
                    } else {
                        current.push_str(&t);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = local(e.name().as_ref()).to_ascii_lowercase();
                if skip_depth > 0 {
                    if matches!(tag.as_str(), "script" | "style" | "head") && skip_depth == 1 {
                        // The `saw_body` guard above handles pre-body text;
                        // exiting head does not flush.
                        skip_depth = 0;
                    } else {
                        skip_depth = skip_depth.saturating_sub(1);
                    }
                    continue;
                }
                if heading_level(&tag).is_some()
                    || matches!(
                        tag.as_str(),
                        "p" | "li" | "div" | "section" | "article" | "blockquote" | "tr"
                    )
                {
                    flush!();
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    flush!();
    blocks
}

fn resolve_relative(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let mut parts: Vec<&str> = Vec::new();
    let joined = format!("{base_dir}{href}");
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/").to_ascii_lowercase()
}

/// Parse an EPUB package into text blocks in spine order.
pub fn parse_epub(bytes: &[u8]) -> Result<Vec<WordBlock>, String> {
    // Phase 1: container.xml (also validates the whole directory).
    let container_parts = crate::zipguard::extract_parts(
        bytes,
        "EPUB document",
        &|name| name == "meta-inf/container.xml",
        &["meta-inf/container.xml"],
    )?;
    let container_xml =
        String::from_utf8_lossy(container_parts.get("meta-inf/container.xml").unwrap());
    let mut reader = quick_xml::Reader::from_str(&container_xml);
    let mut opf_path: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local(e.name().as_ref()) == "rootfile" {
                    opf_path = attr(&e, "full-path");
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    let opf_path = opf_path
        .ok_or_else(|| "this EPUB has no package document (container.xml)".to_string())?
        .to_ascii_lowercase();
    // Phase 2: the OPF (manifest + spine).
    let opf_parts = crate::zipguard::extract_parts(
        bytes,
        "EPUB document",
        &|name| name == opf_path,
        &[opf_path.as_str()],
    )?;
    let opf_xml = String::from_utf8_lossy(opf_parts.get(&opf_path).unwrap());
    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    let mut manifest: BTreeMap<String, String> = BTreeMap::new();
    let mut spine: Vec<String> = Vec::new();
    let mut reader = quick_xml::Reader::from_str(&opf_xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()).as_str() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(&e, "id"), attr(&e, "href")) {
                        manifest.insert(id, resolve_relative(&opf_dir, &href));
                    }
                }
                "itemref" => {
                    if let Some(idref) = attr(&e, "idref") {
                        spine.push(idref);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    if spine.len() > 512 {
        spine.truncate(512);
    }
    let chapter_paths: Vec<String> = spine
        .iter()
        .filter_map(|id| manifest.get(id).cloned())
        .collect();
    if chapter_paths.is_empty() {
        return Err("this EPUB has no readable chapters".to_string());
    }
    let chapter_set: std::collections::HashSet<&str> =
        chapter_paths.iter().map(|s| s.as_str()).collect();
    // Phase 3: chapters.
    let parts = crate::zipguard::extract_parts(
        bytes,
        "EPUB document",
        &|name| chapter_set.contains(name),
        &[],
    )?;
    let mut blocks: Vec<WordBlock> = Vec::new();
    for path in &chapter_paths {
        let Some(xml) = parts.get(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(xml);
        blocks.extend(parse_html_blocks(&text));
        if blocks.len() >= MAX_BLOCKS {
            break;
        }
    }
    blocks.truncate(MAX_BLOCKS);
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(
                    *name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .expect("start");
            writer.write_all(data).expect("write");
        }
        writer.finish().expect("finish").into_inner()
    }

    #[test]
    fn csv_parses_quotes_and_ragged_rows() {
        let t = parse_csv("a,b,\"c,d\"\r\n1,\"x\"\"y\",3\nshort\n", ',');
        assert_eq!(
            t.sheets[0].rows,
            vec![
                vec!["a", "b", "c,d"],
                vec!["1", "x\"y", "3"],
                vec!["short", "", ""],
            ]
        );
        let tsv = parse_csv("a\tb\n1\t2\n", '\t');
        assert_eq!(tsv.sheets[0].rows.len(), 2);
        let semi = parse_csv_auto("a;b;c\n1;2;3\n");
        assert_eq!(semi.sheets[0].rows[0], vec!["a", "b", "c"]);
    }

    #[test]
    fn xlsx_reads_shared_and_inline_cells() {
        let workbook = br#"<workbook xmlns:r="http://x"><sheets><sheet name="Data" r:id="rId1"/></sheets></workbook>"#;
        let rels = br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let shared = br#"<sst><si><t>alpha</t></si><si><t>beta</t></si></sst>"#;
        let sheet = br#"<worksheet><sheetData><row><c r="A1" t="s"><v>0</v></c><c r="B1"><v>42</v></c></row><row><c r="A2" t="inlineStr"><is><t>hi</t></is></c><c r="C2" t="s"><v>1</v></c></row></sheetData></worksheet>"#;
        let bytes = zip_bytes(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/sharedStrings.xml", shared),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let t = parse_xlsx(&bytes).unwrap();
        assert_eq!(t.sheets.len(), 1);
        assert_eq!(t.sheets[0].name, "Data");
        assert_eq!(t.sheets[0].rows[0], vec!["alpha", "42", ""]);
        assert_eq!(t.sheets[0].rows[1], vec!["hi", "", "beta"]);
    }

    #[test]
    fn pptx_orders_slides_by_presentation() {
        let pres = br#"<p:presentation xmlns:r="http://x"><p:sldIdLst><p:sldId r:id="rId2"/><p:sldId r:id="rId1"/></p:sldIdLst></p:presentation>"#;
        let rels = br#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/><Relationship Id="rId2" Target="slides/slide2.xml"/></Relationships>"#;
        let slide = |title: &str, body: &str| {
            format!(
                "<p:sld><p:cSld><p:sp><p:nvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{title}</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:txBody><a:p><a:r><a:t>{body}</a:t></a:r></a:p></p:txBody></p:sp></p:cSld></p:sld>"
            )
        };
        let bytes = zip_bytes(&[
            ("ppt/presentation.xml", pres),
            ("ppt/_rels/presentation.xml.rels", rels),
            (
                "ppt/slides/slide1.xml",
                slide("First", "body one").as_bytes(),
            ),
            (
                "ppt/slides/slide2.xml",
                slide("Second", "body two").as_bytes(),
            ),
        ]);
        let blocks = parse_pptx(&bytes).unwrap();
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        // presentation order: slide2 (rId2) before slide1 (rId1)
        assert_eq!(texts[0], "Second");
        assert_eq!(texts[1], "body two");
        assert_eq!(texts[2], "First");
    }

    #[test]
    fn epub_follows_container_opf_spine() {
        let container = br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;
        let opf = br#"<package><manifest><item id="c1" href="ch1.xhtml"/><item id="c2" href="ch2.xhtml"/></manifest><spine><itemref idref="c2"/><itemref idref="c1"/></spine></package>"#;
        let ch = |h: &str, p: &str| {
            format!(
                "<html><head><title>t</title></head><body><h1>{h}</h1><p>{p}</p><script>evil()</script></body></html>"
            )
        };
        let bytes = zip_bytes(&[
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf),
            ("OEBPS/ch1.xhtml", ch("One", "alpha text").as_bytes()),
            ("OEBPS/ch2.xhtml", ch("Two", "beta text").as_bytes()),
        ]);
        let blocks = parse_epub(&bytes).unwrap();
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts[0], "Two"); // spine order c2 first
        assert!(texts.contains(&"beta text"));
        assert!(!texts.iter().any(|t| t.contains("evil")));
    }

    #[test]
    fn html_blocks_skip_script_and_keep_headings() {
        let blocks = parse_html_blocks(
            "<html><head><title>Doc Title</title><style>.x{}</style></head><body><h1>Head</h1><p>Para <b>bold</b> text.</p><ul><li>item one</li></ul><script>bad()</script></body></html>",
        );
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert!(texts.contains(&"Head"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains("Para bold text")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains("item one")), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("bad")), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("Doc Title")), "{texts:?}");
    }
}
