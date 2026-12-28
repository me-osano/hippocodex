//! Document <-> PM-style JSON (document-level compatibility only, per
//! ADR-0004). Unknown node kinds preserve their whole JSON value verbatim.

use serde_json::{Map, Value};

use crate::doc::{AttrValue, Attrs, Document, Mark, Node, NodeKind};

fn attr_to_json(v: &AttrValue) -> Value {
    match v {
        AttrValue::Null => Value::Null,
        AttrValue::Bool(b) => Value::Bool(*b),
        AttrValue::Int(i) => Value::Number((*i).into()),
        AttrValue::Str(s) => Value::String(s.clone()),
        AttrValue::List(l) => Value::Array(l.iter().map(attr_to_json).collect()),
    }
}

fn attr_from_json(v: &Value) -> AttrValue {
    match v {
        Value::Null => AttrValue::Null,
        Value::Bool(b) => AttrValue::Bool(*b),
        Value::Number(n) => AttrValue::Int(n.as_i64().unwrap_or(0)),
        Value::String(s) => AttrValue::Str(s.clone()),
        Value::Array(a) => AttrValue::List(a.iter().map(attr_from_json).collect()),
        other => AttrValue::Str(other.to_string()),
    }
}

fn attrs_to_json(attrs: &Attrs) -> Value {
    Value::Object(
        attrs
            .iter()
            .map(|(k, v)| (k.clone(), attr_to_json(v)))
            .collect(),
    )
}

fn attrs_from_json(v: Option<&Value>) -> Attrs {
    let mut out = Attrs::new();
    if let Some(Value::Object(map)) = v {
        for (k, val) in map {
            out.insert(k.clone(), attr_from_json(val));
        }
    }
    out
}

pub fn node_to_json(node: &Node) -> Value {
    if let NodeKind::Raw(raw) = &node.kind {
        return raw.clone();
    }
    let mut obj = Map::new();
    obj.insert("type".into(), Value::String(node.kind.name().into()));
    if !node.attrs.is_empty() {
        obj.insert("attrs".into(), attrs_to_json(&node.attrs));
    }
    if !node.marks.is_empty() {
        obj.insert(
            "marks".into(),
            Value::Array(
                node.marks
                    .iter()
                    .map(|m| {
                        let mut mo = Map::new();
                        mo.insert("type".into(), Value::String(m.kind.clone()));
                        if !m.attrs.is_empty() {
                            mo.insert("attrs".into(), attrs_to_json(&m.attrs));
                        }
                        Value::Object(mo)
                    })
                    .collect(),
            ),
        );
    }
    if let Some(t) = &node.text {
        obj.insert("text".into(), Value::String(t.clone()));
    }
    if !node.content.is_empty() || matches!(node.kind, NodeKind::Doc) {
        obj.insert(
            "content".into(),
            Value::Array(node.content.iter().map(node_to_json).collect()),
        );
    }
    Value::Object(obj)
}

pub fn node_from_json(v: &Value) -> Node {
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
        return Node {
            kind: NodeKind::Raw(v.clone()),
            attrs: Attrs::new(),
            marks: vec![],
            text: None,
            content: vec![],
        };
    };
    let mut node = Node::new(kind);
    node.attrs = attrs_from_json(obj.get("attrs"));
    if let Some(Value::Array(marks)) = obj.get("marks") {
        for m in marks {
            if let Some(mo) = m.as_object() {
                let mkind = mo
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                node.marks.push(Mark {
                    kind: mkind,
                    attrs: attrs_from_json(mo.get("attrs")),
                });
            }
        }
    }
    node.text = obj.get("text").and_then(|t| t.as_str()).map(str::to_string);
    if let Some(Value::Array(content)) = obj.get("content") {
        node.content = content.iter().map(node_from_json).collect();
    }
    node
}

impl Document {
    /// Serialize as `{"doc": <root>, "meta": {...}}` (store body_json shape).
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "doc": node_to_json(&self.root),
            "meta": serde_json::to_value(&self.meta).unwrap_or(Value::Null),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let root_v = v.get("doc")?;
        let meta: crate::doc::DocMeta = v
            .get("meta")
            .and_then(|m| serde_json::from_value(m.clone()).ok())
            .unwrap_or_default();
        Some(Self {
            root: node_from_json(root_v),
            meta,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{AttrValue, Document};

    #[test]
    fn document_json_roundtrip() {
        let mut doc = Document::empty();
        doc.root.content[0] = Node::paragraph("hello");
        doc.root.content[0].content[0]
            .marks
            .push(Mark::new("strong"));
        let json = doc.to_json();
        let back = Document::from_json(&json).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn unknown_preserved() {
        let v = serde_json::json!({"type": "futureThing", "attrs": {"x": [1,2]}, "content": []});
        let node = node_from_json(&v);
        assert_eq!(node_to_json(&node), v);
        assert_eq!(attr_from_json(&Value::Null), AttrValue::Null);
    }
}
