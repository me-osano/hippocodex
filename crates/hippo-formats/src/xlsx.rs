//! XLSX text extraction: shared strings + worksheet cells by sheet.

use std::collections::HashMap;
use std::io::Cursor;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::archive::{ZResult, normalize_path, open_zip, read_entry};
use crate::xml::{attr_value, element_texts, local_name, ref_text};

pub(crate) fn extract_xlsx(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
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
                        let k = a.key.as_ref().to_string();
                        if (k == "r:id" || k.ends_with(":id"))
                            && let Ok(v) = a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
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
            Ok(Event::GeneralRef(r)) => {
                if in_cell {
                    let s = ref_text(&r);
                    cell_text.push_str(&s);
                }
            }
            Ok(Event::Text(t)) => {
                if in_cell && let Ok(s) = quick_xml::escape::unescape(&t) {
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
