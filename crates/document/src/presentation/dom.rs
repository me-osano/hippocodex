//! Minimal XML DOM over quick-xml for presentation parts (bounded
//! node count/depth). Split from the former monolithic
//! `presentation.rs`.

use super::{MAX_DOM_DEPTH, MAX_DOM_NODES};
use quick_xml::events::Event;

pub(super) fn attr_f64(node: &Node, name: &str) -> Option<f64> {
    node.attr(name).and_then(|s| s.parse::<f64>().ok())
}

// ---------------------------------------------------------------- mini DOM

#[derive(Debug, Clone, Default)]
pub(super) struct Node {
    pub(super) name: String,
    pub(super) attrs: Vec<(String, String)>,
    pub(super) children: Vec<Node>,
    pub(super) text: String,
}

impl Node {
    pub(super) fn attr(&self, wanted: &str) -> Option<String> {
        self.attrs.iter().find_map(|(k, v)| {
            let local = k.rsplit(':').next().unwrap_or(k);
            (local.eq_ignore_ascii_case(wanted) || k.eq_ignore_ascii_case(wanted))
                .then(|| v.clone())
        })
    }
    pub(super) fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub(super) fn children_named<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub(super) fn find_all<'a>(&'a self, name: &'a str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.find_all(name, out);
        }
    }
    pub(super) fn text_all(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.text_all());
        }
        s
    }
}

pub(super) fn local_of(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.rsplit(':').next().unwrap_or(&s).to_string()
}

pub(super) fn build_dom(xml: &[u8]) -> Option<Node> {
    let text = String::from_utf8_lossy(xml).into_owned();
    let mut reader = quick_xml::Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Node> = vec![Node {
        name: "#root".to_string(),
        ..Default::default()
    }];
    let mut nodes = 0usize;
    let make_node = |e: &quick_xml::events::BytesStart<'_>| Node {
        name: local_of(e.name().as_ref()),
        attrs: e
            .attributes()
            .filter_map(|a| a.ok())
            .map(|a| {
                (
                    String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                    String::from_utf8_lossy(&a.value).into_owned(),
                )
            })
            .collect(),
        ..Default::default()
    };
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                nodes += 1;
                if nodes > MAX_DOM_NODES || stack.len() > MAX_DOM_DEPTH {
                    return None;
                }
                stack.push(make_node(&e));
            }
            Ok(Event::Empty(e)) => {
                nodes += 1;
                if nodes > MAX_DOM_NODES {
                    return None;
                }
                let node = make_node(&e);
                stack.last_mut()?.children.push(node);
            }
            Ok(Event::Text(e)) => {
                let t = crate::docx::unescape(&e.decode().unwrap_or_default());
                stack.last_mut()?.text.push_str(&t);
            }
            Ok(Event::CData(e)) => {
                let t = String::from_utf8_lossy(&e).into_owned();
                stack.last_mut()?.text.push_str(t.as_str());
            }
            Ok(Event::End(_)) => {
                if stack.len() <= 1 {
                    return None;
                }
                let finished = stack.pop()?;
                stack.last_mut()?.children.push(finished);
            }
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    if stack.len() == 1 {
        stack.into_iter().next()
    } else {
        None
    }
}

pub(super) fn child_path<'a>(node: &'a Node, path: &[&str]) -> Option<&'a Node> {
    let mut cur = node;
    for p in path {
        cur = cur.child(p)?;
    }
    Some(cur)
}

// ---------------------------------------------------------------- utilities

pub(super) fn bool_attr(node: &Node, name: &str) -> Option<bool> {
    node.attr(name)
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on"))
}
