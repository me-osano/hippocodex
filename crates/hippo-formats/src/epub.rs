//! EPUB text extraction: container.xml -> OPF manifest/spine -> XHTML.

use std::collections::HashMap;
use std::io::Cursor;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::archive::{ZResult, normalize_path, open_zip, read_entry};
use crate::xml::{attr_value, local_name, ref_text, validate_xml};

pub(crate) fn extract_epub(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
    let mut archive = open_zip(bytes)?;
    let container = read_entry(&mut archive, "META-INF/container.xml")?;
    let opf_path = find_rootfile(&container)?.ok_or("epub: no rootfile in container.xml")?;
    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    let opf = read_entry(&mut archive, &opf_path)?;
    let manifest = parse_manifest(&opf)?;
    let spine = parse_spine(&opf)?;
    if spine.is_empty() {
        return Err("epub: empty spine".into());
    }
    let mut pages = Vec::new();
    for (i, idref) in spine.iter().enumerate() {
        let href = manifest
            .get(idref)
            .ok_or_else(|| format!("epub: spine item {idref} is missing from manifest"))?;
        let resource_path = href
            .split(['?', '#'])
            .next()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| format!("epub: invalid spine path for item {idref}"))?;
        let entry_name = normalize_path(&format!("{opf_dir}{resource_path}"));
        let xhtml = read_entry(&mut archive, &entry_name)?;
        let text = xhtml_text(&xhtml)?;
        if !text.is_empty() {
            pages.push((i as u32, text));
        }
    }
    if pages.is_empty() {
        return Err("epub: no readable spine text".into());
    }
    Ok(pages)
}

fn find_rootfile(container_xml: &[u8]) -> ZResult<Option<String>> {
    validate_xml(container_xml, "epub: container XML")?;
    let mut reader = Reader::from_reader(Cursor::new(container_xml));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(&e) == "rootfile"
                    && let Some(fp) = attr_value(&e, "full-path")
                {
                    return Ok(Some(normalize_path(&fp)));
                }
            }
            Ok(Event::Eof) => return Ok(None),
            Ok(_) => {}
            Err(error) => return Err(format!("epub: invalid container XML: {error}")),
        }
        buf.clear();
    }
}

fn parse_manifest(opf: &[u8]) -> ZResult<HashMap<String, String>> {
    validate_xml(opf, "epub: package XML")?;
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
            Err(error) => return Err(format!("epub: invalid package XML: {error}")),
        }
        buf.clear();
    }
    Ok(map)
}

fn parse_spine(opf: &[u8]) -> ZResult<Vec<String>> {
    validate_xml(opf, "epub: package XML")?;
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
            Err(error) => return Err(format!("epub: invalid package XML: {error}")),
        }
        buf.clear();
    }
    Ok(out)
}

/// XHTML -> plain text: block boundaries become blank lines.
fn xhtml_text(xml: &[u8]) -> ZResult<String> {
    validate_xml(xml, "epub: XHTML")?;
    let mut reader = Reader::from_reader(Cursor::new(xml));
    let mut buf = Vec::new();
    let mut out = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::GeneralRef(r)) => {
                let s = ref_text(&r);
                out.push_str(&s);
            }
            Ok(Event::Text(t)) => {
                if let Ok(s) = quick_xml::escape::unescape(&t) {
                    out.push_str(&s);
                }
            }
            Ok(Event::CData(c)) => {
                out.push_str(c.as_ref());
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
            Err(error) => return Err(format!("epub: invalid XHTML: {error}")),
        }
        buf.clear();
    }
    Ok(collapse_blank_lines(&out))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_xhtml_is_not_returned_as_partial_text() {
        assert!(xhtml_text(b"<html><body><p>partial").is_err());
    }
}
