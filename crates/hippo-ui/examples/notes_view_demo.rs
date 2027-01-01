//! Dev demo for the GPUI notes view (phase 2 slice 1).
//! Run: cargo run -p hippo-ui --example notes_view_demo
//! Type / Backspace / Enter / arrows / Ctrl+Z to edit; Ctrl+S is a no-op
//! without a store binding (demo document is in-memory only).

use gpui::prelude::*;
use gpui::{App, WindowOptions};
use hippo_notes::doc::{AttrValue, Document, Node, NodeKind};
use hippo_notes::json::node_to_json;
use hippo_ui::NotesView;

fn sample() -> Document {
    let mut doc = Document::empty();
    let mut heading = Node::new(NodeKind::Heading);
    heading.attrs.insert("level".into(), AttrValue::Int(1));
    heading.content.push(Node::text_node("Quarterly notes"));
    heading = heading.with_id(&doc.alloc_id());

    let mut para = Node::paragraph("A paragraph with ");
    let mut strong = Node::text_node("strong");
    strong.marks.push(hippo_notes::Mark::new("strong"));
    para.content.push(strong);
    para.content.push(Node::text_node(" text and $x^2$ math."));
    para = para.with_id(&doc.alloc_id());

    let mut task = Node::new(NodeKind::TaskItem);
    task.attrs.insert("checked".into(), AttrValue::Bool(false));
    task.content.push(Node::paragraph("first task"));
    task = task.with_id(&doc.alloc_id());
    let mut task2 = Node::new(NodeKind::TaskItem);
    task2.attrs.insert("checked".into(), AttrValue::Bool(true));
    task2.content.push(Node::paragraph("done task"));
    task2 = task2.with_id(&doc.alloc_id());
    let mut task_list = Node::new(NodeKind::TaskList);
    task_list.content = vec![task, task2];
    task_list = task_list.with_id(&doc.alloc_id());

    let mut code = Node::new(NodeKind::CodeBlock);
    code.attrs
        .insert("language".into(), AttrValue::Str("rust".into()));
    code.content.push(Node::text_node("fn main() {}"));
    code = code.with_id(&doc.alloc_id());

    doc.root.content = vec![heading, para, task_list, code];
    doc.normalize_ids().expect("valid demo document");
    let _ = node_to_json(&doc.root); // exercise JSON path in demo build
    doc
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.open_window(WindowOptions::default(), |window, cx| {
            let view =
                cx.new(|cx| NotesView::new(sample(), Some("Demo note".into()), None, None, 0, cx));
            let focus = view.read(cx).focus_handle();
            window.focus(&focus, cx);
            view
        })
        .expect("open window");
    });
}
