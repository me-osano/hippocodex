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

pub(crate) fn local_name<T: LocalName + ?Sized>(e: &T) -> String {
    e.local_name()
}

pub(crate) fn attr_value(e: &BytesStart<'_>, key: &str) -> Option<String> {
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
