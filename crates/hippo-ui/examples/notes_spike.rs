//! hippo-notes phase-0 spike (NOTESEDITOR.md §11): doc model + JSON
//! round-trip (unknown preservation), schema validation subset, linear
//! positions for flat paragraphs, one Replace step + invert, grouped
//! history stub, and a GPUI paragraph demo (caret, typing, CJK chars via
//! keydown, undo/redo). Timeboxed skeleton — NOT the phase-1 engine.
//! Run: cargo run -p hippo-ui --example notes_spike
#![allow(dead_code)] // spike: model/JSON fns exercised from tests only

use std::collections::BTreeMap;

use gpui::prelude::*;
use gpui::{App, Context, FocusHandle, KeyDownEvent, Render, Window, WindowOptions, div};

// ---------- document model ----------

#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<AttrValue>),
}

pub type Attrs = BTreeMap<String, AttrValue>;

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: String,
    pub attrs: Attrs,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Doc,
    Paragraph,
    Heading,
    BulletList,
    OrderedList,
    ListItem,
    Blockquote,
    CodeBlock,
    HardBreak,
    Text,
    Raw(serde_json::Value),
}

impl NodeKind {
    pub fn name(&self) -> &str {
        match self {
            NodeKind::Doc => "doc",
            NodeKind::Paragraph => "paragraph",
            NodeKind::Heading => "heading",
            NodeKind::BulletList => "bulletList",
            NodeKind::OrderedList => "orderedList",
            NodeKind::ListItem => "listItem",
            NodeKind::Blockquote => "blockquote",
            NodeKind::CodeBlock => "codeBlock",
            NodeKind::HardBreak => "hardBreak",
            NodeKind::Text => "text",
            NodeKind::Raw(_) => "raw",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "doc" => NodeKind::Doc,
            "paragraph" => NodeKind::Paragraph,
            "heading" => NodeKind::Heading,
            "bulletList" => NodeKind::BulletList,
            "orderedList" => NodeKind::OrderedList,
            "listItem" => NodeKind::ListItem,
            "blockquote" => NodeKind::Blockquote,
            "codeBlock" => NodeKind::CodeBlock,
            "hardBreak" => NodeKind::HardBreak,
            "text" => NodeKind::Text,
            _ => return None,
        })
    }

    fn is_block(&self) -> bool {
        matches!(
            self,
            NodeKind::Doc
                | NodeKind::Paragraph
                | NodeKind::Heading
                | NodeKind::BulletList
                | NodeKind::OrderedList
                | NodeKind::ListItem
                | NodeKind::Blockquote
                | NodeKind::CodeBlock
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub attrs: Attrs,
    pub marks: Vec<Mark>,
    pub text: Option<String>,
    pub content: Vec<Node>,
}

impl Node {
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            attrs: Attrs::new(),
            marks: Vec::new(),
            text: None,
            content: Vec::new(),
        }
    }

    pub fn text_node(text: &str) -> Self {
        let mut n = Self::new(NodeKind::Text);
        n.text = Some(text.to_string());
        n
    }

    pub fn paragraph(text: &str) -> Self {
        let mut n = Self::new(NodeKind::Paragraph);
        if !text.is_empty() {
            n.content.push(Self::text_node(text));
        }
        n
    }

    /// Linear size (PM-style): text counts chars, leaves count 1,
    /// containers count 2 (open+close tokens) + children.
    pub fn size(&self) -> usize {
        if let Some(t) = &self.text {
            return t.chars().count();
        }
        if self.content.is_empty() && self.kind != NodeKind::Doc {
            // Leaf (hardBreak) or empty container: containers still cost 2,
            // leaves 1. Empty textblocks also cost 2 in PM.
            return if self.kind.is_block() { 2 } else { 1 };
        }
        2 + self.content.iter().map(|c| c.size()).sum::<usize>()
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        if let Some(t) = &self.text {
            out.push_str(t);
        }
        for child in &self.content {
            out.push_str(&child.plain_text());
        }
        out
    }
}

// ---------- JSON (document-level PM compatibility) ----------

fn attr_to_json(v: &AttrValue) -> serde_json::Value {
    match v {
        AttrValue::Null => serde_json::Value::Null,
        AttrValue::Bool(b) => serde_json::Value::Bool(*b),
        AttrValue::Int(i) => serde_json::Value::Number((*i).into()),
        AttrValue::Str(s) => serde_json::Value::String(s.clone()),
        AttrValue::List(l) => serde_json::Value::Array(l.iter().map(attr_to_json).collect()),
    }
}

fn attr_from_json(v: &serde_json::Value) -> AttrValue {
    match v {
        serde_json::Value::Null => AttrValue::Null,
        serde_json::Value::Bool(b) => AttrValue::Bool(*b),
        serde_json::Value::Number(n) => AttrValue::Int(n.as_i64().unwrap_or(0)),
        serde_json::Value::String(s) => AttrValue::Str(s.clone()),
        serde_json::Value::Array(a) => AttrValue::List(a.iter().map(attr_from_json).collect()),
        other => AttrValue::Str(other.to_string()),
    }
}

fn to_pm_json(node: &Node) -> serde_json::Value {
    if let NodeKind::Raw(raw) = &node.kind {
        return raw.clone();
    }
    let mut obj = serde_json::Map::new();
    obj.insert(
        "type".into(),
        serde_json::Value::String(node.kind.name().into()),
    );
    if !node.attrs.is_empty() {
        obj.insert(
            "attrs".into(),
            serde_json::Value::Object(
                node.attrs
                    .iter()
                    .map(|(k, v)| (k.clone(), attr_to_json(v)))
                    .collect(),
            ),
        );
    }
    if !node.marks.is_empty() {
        obj.insert(
            "marks".into(),
            serde_json::Value::Array(
                node.marks
                    .iter()
                    .map(|m| {
                        let mut mo = serde_json::Map::new();
                        mo.insert("type".into(), serde_json::Value::String(m.kind.clone()));
                        if !m.attrs.is_empty() {
                            mo.insert(
                                "attrs".into(),
                                serde_json::Value::Object(
                                    m.attrs
                                        .iter()
                                        .map(|(k, v)| (k.clone(), attr_to_json(v)))
                                        .collect(),
                                ),
                            );
                        }
                        serde_json::Value::Object(mo)
                    })
                    .collect(),
            ),
        );
    }
    if let Some(t) = &node.text {
        obj.insert("text".into(), serde_json::Value::String(t.clone()));
    }
    if !node.content.is_empty() || matches!(node.kind, NodeKind::Doc) {
        obj.insert(
            "content".into(),
            serde_json::Value::Array(node.content.iter().map(to_pm_json).collect()),
        );
    }
    serde_json::Value::Object(obj)
}

fn from_pm_json(v: &serde_json::Value) -> Node {
    let Some(obj) = v.as_object() else {
        return Node {
            kind: NodeKind::Raw(v.clone()),
            attrs: Attrs::new(),
            marks: vec![],
            text: None,
            content: vec![],
        };
    };
    let type_name = obj.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let Some(kind) = NodeKind::from_name(type_name) else {
        // Unknown preservation: keep the whole value byte-for-byte.
        return Node {
            kind: NodeKind::Raw(v.clone()),
            attrs: Attrs::new(),
            marks: vec![],
            text: None,
            content: vec![],
        };
    };
    let mut node = Node::new(kind);
    if let Some(attrs) = obj.get("attrs").and_then(|a| a.as_object()) {
        for (k, val) in attrs {
            node.attrs.insert(k.clone(), attr_from_json(val));
        }
    }
    if let Some(marks) = obj.get("marks").and_then(|m| m.as_array()) {
        for m in marks {
            if let Some(mo) = m.as_object() {
                let mkind = mo
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                let mut mattrs = Attrs::new();
                if let Some(attrs) = mo.get("attrs").and_then(|a| a.as_object()) {
                    for (k, val) in attrs {
                        mattrs.insert(k.clone(), attr_from_json(val));
                    }
                }
                node.marks.push(Mark {
                    kind: mkind,
                    attrs: mattrs,
                });
            }
        }
    }
    node.text = obj.get("text").and_then(|t| t.as_str()).map(str::to_string);
    if let Some(content) = obj.get("content").and_then(|c| c.as_array()) {
        node.content = content.iter().map(from_pm_json).collect();
    }
    node
}

// ---------- schema validation (subset) ----------

fn validate(node: &Node) -> Result<(), String> {
    match &node.kind {
        NodeKind::Raw(_) => Ok(()), // preserved verbatim, never validated
        NodeKind::Doc => {
            for c in &node.content {
                validate(c)?;
                if !c.kind.is_block() {
                    return Err(format!("doc child {} is not a block", c.kind.name()));
                }
            }
            Ok(())
        }
        NodeKind::Paragraph | NodeKind::Heading => {
            for c in &node.content {
                validate(c)?;
                if c.kind.is_block() {
                    return Err(format!(
                        "{} cannot contain block {}",
                        node.kind.name(),
                        c.kind.name()
                    ));
                }
            }
            Ok(())
        }
        NodeKind::BulletList | NodeKind::OrderedList => {
            for c in &node.content {
                validate(c)?;
                if c.kind != NodeKind::ListItem {
                    return Err(format!("list child {} is not listItem", c.kind.name()));
                }
            }
            Ok(())
        }
        NodeKind::ListItem | NodeKind::Blockquote => {
            for c in &node.content {
                validate(c)?;
            }
            Ok(())
        }
        NodeKind::CodeBlock | NodeKind::Text => {
            for c in &node.content {
                validate(c)?;
                if c.kind != NodeKind::Text {
                    return Err(format!(
                        "{} contains non-text {}",
                        node.kind.name(),
                        c.kind.name()
                    ));
                }
            }
            Ok(())
        }
        NodeKind::HardBreak => {
            if node.text.is_some() || !node.content.is_empty() {
                return Err("hardBreak must be a leaf".into());
            }
            Ok(())
        }
    }
}

// ---------- positions + Replace step (flat paragraphs only, spike scope) ----------

/// Locate a linear position inside a top-level textblock paragraph.
/// Returns (block_index, char_index_in_block_text).
fn resolve_in_doc(doc: &Node, pos: usize) -> Option<(usize, usize)> {
    let mut cursor = 1usize; // doc open token
    for (i, child) in doc.content.iter().enumerate() {
        let start = cursor;
        let size = child.size();
        if pos >= start && pos <= start + size {
            // Only paragraphs/headings (own text) are resolvable in the spike.
            let text_len = child.plain_text().chars().count();
            let inner = pos.saturating_sub(start + 1).min(text_len);
            return Some((i, inner));
        }
        cursor += size;
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplaceStep {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// Apply a same-paragraph replace; returns the inverse step.
fn apply_replace(doc: &mut Node, step: &ReplaceStep) -> Result<ReplaceStep, String> {
    let (block_from, char_from) = resolve_in_doc(doc, step.from).ok_or("from out of range")?;
    let (block_to, char_to) = resolve_in_doc(doc, step.to).ok_or("to out of range")?;
    if block_from != block_to {
        return Err("spike: cross-block replace unsupported".into());
    }
    let block = &mut doc.content[block_from];
    let text = block.plain_text();
    let chars: Vec<char> = text.chars().collect();
    if char_from > char_to || char_to > chars.len() {
        return Err("invalid range".into());
    }
    let replaced: String = chars[char_from..char_to].iter().collect();
    let mut new_text: String = chars[..char_from].iter().collect();
    new_text.push_str(&step.insert);
    new_text.extend(&chars[char_to..]);
    // Rebuild as a single text run (run normalisation invariant, simplified).
    block.content = if new_text.is_empty() {
        vec![]
    } else {
        vec![Node::text_node(&new_text)]
    };
    validate(doc)?;
    Ok(ReplaceStep {
        from: step.from,
        to: step.from + step.insert.chars().count(),
        insert: replaced,
    })
}

#[derive(Default)]
struct History {
    undo: Vec<Vec<ReplaceStep>>,
    redo: Vec<Vec<ReplaceStep>>,
    last_was_typing: bool,
}

impl History {
    fn push(&mut self, inverse: ReplaceStep, typing: bool) {
        if typing && self.last_was_typing {
            if let Some(group) = self.undo.last_mut() {
                group.push(inverse);
            }
        } else {
            self.undo.push(vec![inverse]);
        }
        self.redo.clear();
        self.last_was_typing = typing;
    }

    fn undo(&mut self, doc: &mut Node) -> Result<(), String> {
        let Some(group) = self.undo.pop() else {
            return Ok(());
        };
        let mut redo_group = Vec::new();
        for step in group.iter().rev() {
            redo_group.push(apply_replace(doc, step)?);
        }
        redo_group.reverse();
        self.redo.push(redo_group);
        self.last_was_typing = false;
        Ok(())
    }

    fn redo(&mut self, doc: &mut Node) -> Result<(), String> {
        let Some(group) = self.redo.pop() else {
            return Ok(());
        };
        let mut undo_group = Vec::new();
        for step in &group {
            undo_group.push(apply_replace(doc, step)?);
        }
        self.undo.push(undo_group);
        self.last_was_typing = false;
        Ok(())
    }
}

// ---------- GPUI demo ----------

struct Demo {
    doc: Node,
    cursor: usize, // linear position in doc space
    history: History,
    focus: FocusHandle,
}

impl Demo {
    fn para_text(&self) -> String {
        self.doc
            .content
            .first()
            .map(|p| p.plain_text())
            .unwrap_or_default()
    }

    fn apply_step(&mut self, step: ReplaceStep, typing: bool, cx: &mut Context<Self>) {
        match apply_replace(&mut self.doc, &step) {
            Ok(inverse) => {
                self.cursor = step.from + step.insert.chars().count();
                self.history.push(inverse, typing);
            }
            Err(e) => eprintln!("[spike] step rejected: {e}"),
        }
        cx.notify();
    }

    fn type_text(&mut self, s: &str, cx: &mut Context<Self>) {
        self.apply_step(
            ReplaceStep {
                from: self.cursor,
                to: self.cursor,
                insert: s.to_string(),
            },
            true,
            cx,
        );
    }
}

impl Render for Demo {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.para_text();
        let char_idx = resolve_in_doc(&self.doc, self.cursor)
            .map(|(_, c)| c)
            .unwrap_or(0);
        let mut shown = String::new();
        for (i, ch) in text.chars().enumerate() {
            if i == char_idx {
                shown.push('|');
            }
            shown.push(ch);
        }
        if char_idx >= text.chars().count() {
            shown.push('|');
        }
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .text_color(gpui::white())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if modified && ks.key == "z" {
                    if ks.modifiers.shift {
                        let _ = this.history.redo(&mut this.doc);
                    } else {
                        let _ = this.history.undo(&mut this.doc);
                    }
                    this.cursor = 2 + this.para_text().chars().count();
                    cx.notify();
                    return;
                }
                match ks.key.as_str() {
                    "backspace" if this.cursor > 1 => {
                        this.apply_step(
                            ReplaceStep {
                                from: this.cursor - 1,
                                to: this.cursor,
                                insert: String::new(),
                            },
                            false,
                            cx,
                        );
                    }
                    "left" => {
                        this.cursor = this.cursor.saturating_sub(1).max(1);
                        cx.notify();
                    }
                    "right" => {
                        this.cursor += 1;
                        cx.notify();
                    }
                    "enter" => this.type_text("\n", cx),
                    _ => {
                        if !modified && let Some(chars) = &ks.key_char {
                            let owned = chars.clone();
                            this.type_text(&owned, cx);
                        }
                    }
                }
            }))
            .child(div().text_xl().child("hippo-notes phase-0 spike"))
            .child(
                div()
                    .text_color(gpui::rgb(0x888888))
                    .child("Type, Backspace, Left/Right, Ctrl+Z / Ctrl+Shift+Z. Try CJK input."),
            )
            .child(
                div()
                    .p_3()
                    .border_1()
                    .border_color(gpui::rgb(0x555555))
                    .child(shown),
            )
    }
}

fn main() {
    let mut doc = Node::new(NodeKind::Doc);
    doc.content.push(Node::paragraph("Type here — "));
    gpui_platform::application().run(move |cx: &mut App| {
        cx.open_window(WindowOptions::default(), |window, cx| {
            let view = cx.new(|cx| Demo {
                doc: doc.clone(),
                cursor: 2 + doc.content[0].plain_text().chars().count(),
                history: History::default(),
                focus: cx.focus_handle(),
            });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        })
        .expect("open spike window");
    });
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_doc() -> Node {
        let mut doc = Node::new(NodeKind::Doc);
        let mut p = Node::paragraph("hello ");
        let mut strong = Node::text_node("bold");
        strong.marks.push(Mark {
            kind: "strong".into(),
            attrs: Attrs::new(),
        });
        p.content.push(strong);
        doc.content.push(p);
        doc
    }

    #[test]
    fn json_roundtrip_exact() {
        let doc = sample_doc();
        let json = to_pm_json(&doc);
        let back = from_pm_json(&json);
        assert_eq!(back, doc);
        assert_eq!(to_pm_json(&back), json);
    }

    #[test]
    fn unknown_node_preserved_verbatim() {
        let v: serde_json::Value = serde_json::json!({
            "type": "futureWidget", "attrs": {"x": 1}, "content": [{"type": "text", "text": "hi"}]
        });
        let node = from_pm_json(&v);
        assert!(matches!(node.kind, NodeKind::Raw(_)));
        assert_eq!(to_pm_json(&node), v);
    }

    #[test]
    fn validation_rejects_block_in_paragraph() {
        let mut doc = sample_doc();
        doc.content[0].content.push(Node::paragraph("nested"));
        assert!(validate(&doc).is_err());
        assert!(validate(&sample_doc()).is_ok());
    }

    #[test]
    fn replace_and_invert_identity() {
        let mut doc = sample_doc();
        // Doc layout: pos1 = start of para text ("hello bold", 10 chars).
        // pos 8 = char 6 (after "hello ") given doc+paragraph open tokens
        let step = ReplaceStep {
            from: 8,
            to: 8,
            insert: "big ".into(),
        };
        let inverse = apply_replace(&mut doc, &step).unwrap();
        assert_eq!(doc.content[0].plain_text(), "hello big bold");
        let _back = apply_replace(&mut doc, &inverse).unwrap();
        assert_eq!(doc.content[0].plain_text(), "hello bold");
    }

    #[test]
    fn history_groups_typing() {
        let mut doc = sample_doc();
        let mut history = History::default();
        let mut cursor = 2 + doc.content[0].plain_text().chars().count();
        for ch in "abc".chars() {
            let step = ReplaceStep {
                from: cursor,
                to: cursor,
                insert: ch.to_string(),
            };
            let inverse = apply_replace(&mut doc, &step).unwrap();
            cursor += 1;
            history.push(inverse, true);
        }
        assert_eq!(history.undo.len(), 1, "typing coalesces into one group");
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.content[0].plain_text(), "hello bold");
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.content[0].plain_text(), "hello boldabc");
    }
}
