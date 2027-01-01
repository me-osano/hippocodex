//! DOCX text extraction: `word/document.xml` paragraphs.

use std::io::Cursor;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::archive::{ZResult, open_zip, read_entry};
use crate::xml::{local_name, ref_text};

pub(crate) fn extract_docx(bytes: &[u8]) -> ZResult<Vec<(u32, String)>> {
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
            Ok(Event::GeneralRef(r)) => {
                if in_depth > 1 {
                    let s = ref_text(&r);
                    current.push_str(&s);
                }
            }
            Ok(Event::Text(t)) => {
                if in_depth > 1
                    && let Ok(s) = quick_xml::escape::unescape(&t)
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
