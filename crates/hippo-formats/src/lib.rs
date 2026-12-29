//! Guarded ZIP/XML text extraction for EPUB/DOCX/XLSX (Hippocodex v1
//! `zipguard` lineage): entry-name validation and per-part size caps
//! before anything is decompressed for parsing. Extraction is text-only
//! (search indexing + plain-text viewing); no rendering of office layouts.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use zip::ZipArchive;

const MAX_ENTRIES: usize = 2000;
const MAX_PART_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;

type ZResult<T> = Result<T, String>;

fn open_zip(bytes: &[u8]) -> ZResult<ZipArchive<Cursor<&[u8]>>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if archive.len() > MAX_ENTRIES {
        return Err("too many zip entries".into());
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name();
        if name.is_empty() || name.starts_with('/') || name.split('/').any(|c| c == "..") {
            return Err(format!("unsafe zip entry name: {name}"));
        }
        total = total.saturating_add(entry.size());
        if total > MAX_TOTAL_BYTES {
            return Err("zip uncompressed size exceeds cap".into());
        }
    }
    Ok(archive)
}

fn read_entry(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> ZResult<Vec<u8>> {
    let mut entry = archive.by_name(name).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    entry
        .by_ref()
        .take(MAX_PART_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_PART_BYTES {
        return Err(format!("zip part {name} exceeds size cap"));
    }
    Ok(buf)
}

trait LocalName {
    fn local_name(&self) -> String;
}

impl LocalName for BytesStart<'_> {
    fn local_name(&self) -> String {
        String::from_utf8_lossy(self.name().as_ref())
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_string()
    }
}

impl LocalName for quick_xml::events::BytesEnd<'_> {
    fn local_name(&self) -> String {
        String::from_utf8_lossy(self.name().as_ref())
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_string()
    }
}

fn local_name<T: LocalName + ?Sized>(e: &T) -> String {
    e.local_name()
}

fn attr_value(e: &BytesStart<'_>, key: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        let k = String::from_utf8_lossy(a.key.as_ref())
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_string();
        if k == key {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

/// Text contents of every element with local name `target`, in order.
/// Nested same-name elements are handled by depth counting.
fn element_texts(xml: &[u8], target: &str) -> Vec<String> {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut depth: Option<usize> = None;
    let mut current = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if let Some(d) = depth.as_mut() {
                    *d += 1;
                } else if local_name(&e) == target {
                    depth = Some(1);
                    current.clear();
                }
            }
            Ok(Event::End(e)) => {
                if let Some(d) = depth.as_mut() {
                    *d -= 1;
                    if *d == 0 {
                        out.push(std::mem::take(&mut current));
                        depth = None;
                    }
                }
                let _ = e;
            }
            Ok(Event::Text(t)) => {
                if depth.is_some()
                    && let Ok(s) = t.unescape()
                {
                    current.push_str(&s);
                }
            }
            Ok(Event::CData(c)) => {
                if depth.is_some()
                    && let Ok(s) = std::str::from_utf8(c.as_ref())
                {
                    current.push_str(s);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    out
}

fn extract_epub(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
    let mut archive = open_zip(bytes)?;
    let container = read_entry(&mut archive, "META-INF/container.xml")?;
    let opf_path = find_rootfile(&container).ok_or("epub: no rootfile in container.xml")?;
    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    let opf = read_entry(&mut archive, &opf_path)?;
    let manifest = parse_manifest(&opf);
    let spine = parse_spine(&opf);
    if spine.is_empty() {
        return Err("epub: empty spine".into());
    }
    let mut pages = Vec::new();
    for (i, idref) in spine.iter().enumerate() {
        let Some(href) = manifest.get(idref) else {
            continue;
        };
        let entry_name = normalize_path(&format!("{opf_dir}{href}"));
        let Ok(xhtml) = read_entry(&mut archive, &entry_name) else {
            continue;
        };
        let text = xhtml_text(&xhtml);
        if !text.is_empty() {
            pages.push((i as u32, text));
        }
    }
    if pages.is_empty() {
        return Err("epub: no readable spine text".into());
    }
    Ok(pages)
}

fn normalize_path(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for comp in p.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}

fn find_rootfile(container_xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(Cursor::new(container_xml));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(&e) == "rootfile"
                    && let Some(fp) = attr_value(&e, "full-path")
                {
                    return Some(normalize_path(&fp));
                }
            }
            Ok(Event::Eof) => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
        buf.clear();
    }
}

fn parse_manifest(opf: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut reader = Reader::from_reader(Cursor::new(opf));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(&e) == "item"
                    && let (Some(id), Some(href)) = (attr_value(&e, "id"), attr_value(&e, "href"))
                {
                    map.insert(id, href);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    map
}

fn parse_spine(opf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut reader = Reader::from_reader(Cursor::new(opf));
    let mut buf = Vec::new();
    let mut in_spine = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if local_name(&e) == "spine" => in_spine = true,
            Ok(Event::End(e)) if local_name(&e) == "spine" => break,
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if in_spine
                    && local_name(&e) == "itemref"
                    && let Some(idref) = attr_value(&e, "idref")
                {
                    out.push(idref);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    out
}

/// XHTML -> plain text: block boundaries become blank lines.
fn xhtml_text(xml: &[u8]) -> String {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    let mut buf = Vec::new();
    let mut out = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Text(t)) => {
                if let Ok(s) = t.unescape() {
                    out.push_str(&s);
                }
            }
            Ok(Event::CData(c)) => {
                if let Ok(s) = std::str::from_utf8(c.as_ref()) {
                    out.push_str(s);
                }
            }
            Ok(Event::Start(e)) => {
                if local_name(&e) == "br" {
                    out.push('\n');
                }
            }
            Ok(Event::End(e)) => {
                if matches!(
                    local_name(&e).as_str(),
                    "p" | "div"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "li"
                        | "tr"
                        | "blockquote"
                ) {
                    out.push_str("\n\n");
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    collapse_blank_lines(&out)
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::new();
    let mut blanks = 0;
    for line in s.lines().map(str::trim_end) {
        if line.is_empty() {
            blanks += 1;
            if blanks <= 1 {
                out.push('\n');
            }
        } else {
            blanks = 0;
            out.push_str(line.trim());
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn extract_docx(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
    let mut archive = open_zip(bytes)?;
    let xml = read_entry(&mut archive, "word/document.xml")?;
    let paragraphs = docx_paragraphs(&xml);
    let text = paragraphs.join("\n\n");
    if text.trim().is_empty() {
        return Err("docx: no paragraph text".into());
    }
    Ok(vec![(0, text)])
}

fn docx_paragraphs(xml: &[u8]) -> Vec<String> {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_depth = 0usize;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(&e).as_str() {
                "p" => {
                    in_depth = 1;
                    current.clear();
                }
                "t" if in_depth > 0 => in_depth += 1,
                "tab" if in_depth > 0 => current.push('\t'),
                "br" if in_depth > 0 => current.push('\n'),
                _ => {
                    if in_depth > 0 {
                        in_depth += 1;
                    }
                }
            },
            Ok(Event::End(e)) => {
                if in_depth > 0 {
                    if local_name(&e) == "p" && in_depth == 1 {
                        out.push(std::mem::take(&mut current));
                        in_depth = 0;
                    } else {
                        in_depth = in_depth.saturating_sub(1);
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if in_depth > 1
                    && let Ok(s) = t.unescape()
                {
                    current.push_str(&s);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    out.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

fn extract_xlsx(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
    let mut archive = open_zip(bytes)?;
    let shared: Vec<String> = match read_entry(&mut archive, "xl/sharedStrings.xml") {
        Ok(xml) => element_texts(&xml, "si"),
        Err(_) => Vec::new(),
    };
    // Sheet order from workbook.xml + rels; fallback: sorted sheet entries.
    let mut sheet_entries: Vec<String> = Vec::new();
    if let (Ok(wb), Ok(rels)) = (
        read_entry(&mut archive, "xl/workbook.xml"),
        read_entry(&mut archive, "xl/_rels/workbook.xml.rels"),
    ) {
        let relmap = parse_relationships(&rels);
        for rid in sheet_rids(&wb) {
            if let Some(target) = relmap.get(&rid) {
                sheet_entries.push(normalize_path(&format!("xl/{target}")));
            }
        }
    }
    if sheet_entries.is_empty() {
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|e| e.name().to_string()))
            .filter(|n| n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
            .collect();
        names.sort();
        sheet_entries = names;
    }
    let mut pages = Vec::new();
    for (si, entry) in sheet_entries.iter().enumerate() {
        let Ok(xml) = read_entry(&mut archive, entry) else {
            continue;
        };
        let text = sheet_text(&xml, &shared);
        if !text.is_empty() {
            pages.push((si as u32, text));
        }
    }
    if pages.is_empty() {
        return Err("xlsx: no readable sheets".into());
    }
    Ok(pages)
}

fn parse_relationships(rels: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut reader = Reader::from_reader(Cursor::new(rels));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(&e) == "Relationship"
                    && let (Some(id), Some(target)) =
                        (attr_value(&e, "Id"), attr_value(&e, "Target"))
                {
                    map.insert(id, target);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    map
}

fn sheet_rids(workbook: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut reader = Reader::from_reader(Cursor::new(workbook));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(&e) == "sheet" {
                    // r:id attribute (local name "id" after the namespace prefix).
                    for a in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
                        if (k == "r:id" || k.ends_with(":id"))
                            && let Ok(v) = a.unescape_value()
                        {
                            out.push(v.into_owned());
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    out
}

fn sheet_text(xml: &[u8], shared: &[String]) -> String {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    let mut buf = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_text = String::new();
    let mut cell_type = String::new();
    let mut in_cell = false;
    let mut in_row = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(&e).as_str() {
                "row" => {
                    in_row = true;
                    row_cells.clear();
                }
                "c" => {
                    in_cell = true;
                    cell_text.clear();
                    cell_type = attr_value(&e, "t").unwrap_or_default();
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local_name(&e).as_str() {
                "c" if in_cell => {
                    let value = if cell_type == "s" {
                        cell_text
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default()
                    } else {
                        cell_text.clone()
                    };
                    row_cells.push(value);
                    in_cell = false;
                }
                "row" if in_row => {
                    lines.push(row_cells.join("\t"));
                    in_row = false;
                }
                _ => {}
            },
            Ok(Event::Text(t)) => {
                if in_cell && let Ok(s) = t.unescape() {
                    cell_text.push_str(&s);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        buf.clear();
    }
    lines.join("\n")
}

/// Extract (page, text) pairs from a document by filename extension.
/// PDF is handled by hippo-pdf directly; this covers epub/docx/xlsx/txt/md.
pub fn extract_text(bytes: &[u8], filename: &str) -> ZResult<Vec<(u32, String)>> {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "epub" => extract_epub(bytes),
        "docx" => extract_docx(bytes),
        "xlsx" => extract_xlsx(bytes),
        "md" | "markdown" => {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let doc = hippo_md::parse_markdown(&text);
            Ok(vec![(0, hippo_md::document_plain_text(&doc))])
        }
        "txt" | "text" => Ok(vec![(0, String::from_utf8_lossy(bytes).into_owned())]),
        _ => Err(format!("unsupported format: .{ext}")),
    }
}

/// Best-effort extraction for search indexing: any failure yields no pages.
pub fn extract_for_index(bytes: &[u8], filename: &str) -> Vec<(u32, String)> {
    extract_text(bytes, filename).unwrap_or_default()
}

/// Whether `filename` is a format this crate can extract text from.
pub fn is_supported(filename: &str) -> bool {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "epub" | "docx" | "xlsx" | "md" | "markdown" | "txt" | "text"
    )
}
