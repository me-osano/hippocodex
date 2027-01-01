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
        document_to_json(self)
    }

    /// Parse and validate canonical note JSON, repairing only missing block
    /// IDs from documents written before stable IDs were introduced.
    pub fn try_from_json(v: &Value) -> Result<Self, String> {
        validate_json_limits(v)?;
        let root_v = v.get("doc").ok_or("note JSON: missing doc")?;
        let meta = match v.get("meta") {
            Some(meta) => {
                serde_json::from_value(meta.clone()).map_err(|e| format!("note JSON meta: {e}"))?
            }
            None => crate::doc::DocMeta::default(),
        };
        let mut doc = Self {
            root: node_from_json(root_v),
            meta,
        };
        doc.normalize_ids()?;
        crate::schema::validate(&doc)?;
        Ok(doc)
    }

    /// Compatibility wrapper; prefer `try_from_json` when reporting load errors.
    pub fn from_json(v: &Value) -> Option<Self> {
        Self::try_from_json(v).ok()
    }
}

pub fn document_to_json(doc: &Document) -> Value {
    serde_json::json!({
        "doc": node_to_json(&doc.root),
        "meta": serde_json::to_value(&doc.meta).unwrap_or(Value::Null),
    })
}

fn validate_json_limits(v: &Value) -> Result<(), String> {
    let mut stack = vec![(v, 1usize)];
    while let Some((value, depth)) = stack.pop() {
        if depth > crate::schema::MAX_DOCUMENT_DEPTH {
            return Err(format!(
                "note JSON nesting exceeds {}",
                crate::schema::MAX_DOCUMENT_DEPTH
            ));
        }
        match value {
            Value::Array(values) => {
                stack.extend(values.iter().map(|value| (value, depth + 1)));
            }
            Value::Object(values) => {
                stack.extend(values.values().map(|value| (value, depth + 1)));
            }
            _ => {}
        }
    }
    let encoded = serde_json::to_vec(v).map_err(|e| format!("note JSON: {e}"))?;
    if encoded.len() > crate::schema::MAX_DOCUMENT_JSON_BYTES {
        return Err(format!(
            "note JSON exceeds {} byte limit",
            crate::schema::MAX_DOCUMENT_JSON_BYTES
        ));
    }
    Ok(())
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
        doc.normalize_ids().unwrap();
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

    #[test]
    fn load_repairs_missing_ids_and_rejects_oversized_or_deep_json() {
        let legacy = serde_json::json!({
            "doc": {"type": "doc", "content": [
                {"type": "paragraph", "content": [
                    {"type": "text", "text": "old"}
                ]}
            ]},
            "meta": {"next_id": 1}
        });
        let doc = Document::try_from_json(&legacy).unwrap();
        assert_eq!(doc.root.content[0].id(), Some("n1"));
        assert_eq!(doc.meta.next_id, 2);

        let oversized = serde_json::json!({
            "doc": {"type": "doc", "content": [{
                "type": "paragraph",
                "attrs": {"id": "n1"},
                "content": [{"type": "text", "text": "x".repeat(
                    crate::schema::MAX_DOCUMENT_JSON_BYTES
                )}]
            }]},
            "meta": {"next_id": 2}
        });
        assert!(
            Document::try_from_json(&oversized)
                .unwrap_err()
                .contains("byte limit")
        );

        let mut deep = serde_json::json!({"type": "unknown"});
        for _ in 0..crate::schema::MAX_DOCUMENT_DEPTH {
            deep = serde_json::json!({"child": deep});
        }
        let hostile = serde_json::json!({
            "doc": {"type": "doc", "content": [deep]},
            "meta": {"next_id": 1}
        });
        assert!(
            Document::try_from_json(&hostile)
                .unwrap_err()
                .contains("nesting")
        );
    }
}
