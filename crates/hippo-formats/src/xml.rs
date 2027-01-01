//! Minimal XML walking helpers shared by the format extractors:
//! namespace-prefix-stripped local names, attributes, element text.

use std::io::Cursor;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

pub(crate) trait LocalName {
    fn local_name(&self) -> String;
}

impl LocalName for BytesStart<'_> {
    fn local_name(&self) -> String {
        self.name()
            .as_ref()
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_string()
    }
}

impl LocalName for quick_xml::events::BytesEnd<'_> {
    fn local_name(&self) -> String {
        self.name()
            .as_ref()
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_string()
    }
}

/// Decode a `GeneralRef` event body (`amp`, `#42`, `#x2A`) back to its
/// character. quick-xml >= 0.38 splits entity references out of text
/// events, so text loops must handle `Event::GeneralRef` explicitly or
/// `&amp;` silently vanishes from extracted text.
pub(crate) fn ref_text(name: &str) -> String {
    quick_xml::escape::unescape(&format!("&{name};"))
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| format!("&{name};"))
}

pub(crate) fn local_name<T: LocalName + ?Sized>(e: &T) -> String {
    e.local_name()
}

pub(crate) fn attr_value(e: &BytesStart<'_>, key: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        let k = a.key.as_ref().rsplit(':').next().unwrap_or("").to_string();
        if k == key {
            return a
                .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                .ok()
                .map(|v| v.into_owned());
        }
    }
    None
}

/// Text contents of every element with local name `target`, in order.
/// Nested same-name elements are handled by depth counting.
pub(crate) fn element_texts(xml: &[u8], target: &str) -> Vec<String> {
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
            Ok(Event::GeneralRef(r)) => {
                if depth.is_some() {
                    let s = ref_text(&r);
                    current.push_str(&s);
                }
            }
            Ok(Event::Text(t)) => {
                if depth.is_some()
                    && let Ok(s) = quick_xml::escape::unescape(&t)
                {
                    current.push_str(&s);
                }
            }
            Ok(Event::CData(c)) => {
                if depth.is_some() {
                    current.push_str(c.as_ref());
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
