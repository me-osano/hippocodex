//! GPUI notes view (NOTESEDITOR phase 2, slice 1): renders the structured
//! document tree as styled blocks and edits it through `hippo-notes`
//! commands. Keyboard editing with a `|` caret inserted at the cursor
//! char; autosaves (debounced, revision-checked) into `hippo-store`.
//!
//! Owed in phase 2b (custom shaped-line Element): accurate caret/selection
//! painting, mouse hit-testing to place the cursor, IME composition via
//! `EntityInputHandler`, and marks styling inside the cursor block
//! (rendered as plain text with the caret while editing).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Render, ScrollHandle, Window, div, px};
use hippo_notes::commands;
use hippo_notes::doc::{AttrValue, Document, Node, NodeKind};
use hippo_notes::extract;
use hippo_notes::history::History;
use hippo_notes::position::{doc_size, path_open_pos, resolve};
use hippo_notes::selection::Selection;

type SharedStore = Arc<std::sync::Mutex<hippo_store::Store>>;

pub struct NotesView {
    doc: Document,
    title: Option<String>,
    cursor: usize,
    anchor: Option<usize>,
    history: History,
    focus: FocusHandle,
    scroll: ScrollHandle,
    store: Option<SharedStore>,
    note_id: Option<i64>,
    revision: i64,
    save_gen: Arc<AtomicU64>,
    status: Option<String>,
}

fn text_bounds(doc: &Document) -> (usize, usize) {
    let size = doc_size(doc);
    let mut first = None;
    let mut last = 1usize;
    for pos in 0..=size {
        if let Some(r) = resolve(doc, pos)
            && r.text_offset.is_some()
        {
            if first.is_none() {
                first = Some(pos);
            }
            last = pos;
        }
    }
    (first.unwrap_or(1), last)
}

impl NotesView {
    pub fn new(
        doc: Document,
        title: Option<String>,
        store: Option<SharedStore>,
        note_id: Option<i64>,
        revision: i64,
        cx: &mut Context<Self>,
    ) -> Self {
        let cursor = text_bounds(&doc).0;
        Self {
            doc,
            title,
            cursor,
            anchor: None,
            history: History::default(),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            store,
            note_id,
            revision,
            save_gen: Arc::new(AtomicU64::new(0)),
            status: None,
        }
    }

    /// Load + parse a stored note record (no GPUI context needed);
    /// returns (document, title, revision) for `new`.
    pub fn load_record(
        store: &SharedStore,
        note_id: i64,
    ) -> Result<(Document, Option<String>, i64), String> {
        let rec = {
            let guard = store.lock().map_err(|_| "store locked".to_string())?;
            guard.get_note(note_id).map_err(|e| e.to_string())?
        }
        .ok_or_else(|| format!("note {note_id} not found"))?;
        let value: serde_json::Value =
            serde_json::from_str(&rec.body_json).map_err(|e| format!("note JSON: {e}"))?;
        let doc = Document::from_json(&value).ok_or("note JSON: missing doc")?;
        Ok((doc, rec.title.clone(), rec.revision))
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn sel(&self) -> Selection {
        match self.anchor {
            Some(a) => Selection::Text {
                anchor: a,
                head: self.cursor,
            },
            None => Selection::cursor(self.cursor),
        }
    }

    fn clamp_cursor(&mut self) {
        let (lo, hi) = text_bounds(&self.doc);
        self.cursor = self.cursor.clamp(lo, hi.max(lo));
    }

    fn after_edit(
        &mut self,
        result: Result<Vec<hippo_notes::Step>, String>,
        typing: bool,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(inverse) => {
                if !inverse.is_empty() {
                    self.history.push(inverse, typing);
                    self.anchor = None;
                    self.clamp_cursor();
                    self.schedule_save(cx);
                }
            }
            Err(e) => self.status = Some(format!("Rejected: {e}")),
        }
        cx.notify();
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let (Some(store), Some(note_id)) = (&self.store, self.note_id) else {
            return;
        };
        let generation = self.save_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let counter = self.save_gen.clone();
        let store = store.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(700))
                .await;
            let snapshot = this.update(cx, |this, _cx| (this.doc.clone(), this.revision));
            let Ok((doc_snapshot, expected)) = snapshot else {
                return;
            };
            let (json, plain) = cx
                .background_executor()
                .spawn(async move {
                    (
                        serde_json::to_string(&doc_snapshot.to_json()).unwrap_or_default(),
                        extract::plain_text(&doc_snapshot),
                    )
                })
                .await;
            if counter.load(Ordering::SeqCst) != generation {
                return; // a newer edit superseded this save
            }
            let result = {
                let mut guard = store.lock().expect("store poisoned");
                guard.update_note(note_id, &json, &plain, expected)
            };
            let _ = this.update(cx, |this, cx| {
                if counter.load(Ordering::SeqCst) == generation {
                    match result {
                        Ok(rec) => {
                            this.revision = rec.revision;
                            this.status = Some("Saved".into());
                        }
                        Err(e) => this.status = Some(format!("Save failed: {e}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Synchronous save (used when leaving the editor so a debounced
    /// save can't be lost with the view).
    pub fn save_now(&mut self) {
        let (Some(store), Some(note_id)) = (&self.store, self.note_id) else {
            return;
        };
        self.save_gen.fetch_add(1, Ordering::SeqCst);
        let json = serde_json::to_string(&self.doc.to_json()).unwrap_or_default();
        let plain = extract::plain_text(&self.doc);
        let mut guard = store.lock().expect("store poisoned");
        match guard.update_note(note_id, &json, &plain, self.revision) {
            Ok(rec) => {
                self.revision = rec.revision;
                self.status = Some("Saved".into());
            }
            Err(e) => self.status = Some(format!("Save failed: {e}")),
        }
    }

    fn move_cursor(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
        if !extend {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        let (lo, hi) = text_bounds(&self.doc);
        let next = (self.cursor as i64 + i64::from(delta)).clamp(lo as i64, hi as i64);
        self.cursor = next as usize;
        cx.notify();
    }

    fn move_line(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
        // Collect textblock paths (paragraph/heading/code) in document order.
        fn collect(node: &Node, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
            if matches!(
                node.kind,
                NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
            ) {
                out.push(path.clone());
                return;
            }
            for (i, child) in node.content.iter().enumerate() {
                path.push(i);
                collect(child, path, out);
                path.pop();
            }
        }
        let Some(resolved) = resolve(&self.doc, self.cursor) else {
            return;
        };
        let Some(cur_path) = resolved.block_path() else {
            return;
        };
        let mut blocks = Vec::new();
        collect(&self.doc.root, &mut Vec::new(), &mut blocks);
        // collect() paths are relative to root children (root itself not counted):
        // normalize by matching suffixes is overkill — compare by resolved equality
        // after re-rooting: our collect starts at root with empty path, so paths
        // align with resolve() paths directly.
        let Some(idx) = blocks.iter().position(|p| *p == cur_path) else {
            return;
        };
        let target_ix = (idx as i32 + delta).clamp(0, blocks.len() as i32 - 1) as usize;
        let target_path = &blocks[target_ix];
        let Some(target) = hippo_notes::position::node_at(&self.doc, target_path) else {
            return;
        };
        let char_in_block = {
            let cur = hippo_notes::position::node_at(&self.doc, &cur_path);
            let cur_len = cur.map(|b| b.plain_text().chars().count()).unwrap_or(0);
            let cur_start = path_open_pos(&self.doc, &cur_path).unwrap_or(1) + 1;
            (self.cursor - cur_start).min(cur_len)
        };
        let target_len = target.plain_text().chars().count();
        let open = path_open_pos(&self.doc, target_path).unwrap_or(1);
        if !extend {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = open + 1 + char_in_block.min(target_len);
        cx.notify();
    }

    fn block_char_offset(&self, resolved: &hippo_notes::position::Resolved) -> usize {
        let Some(path) = resolved.block_path() else {
            return 0;
        };
        let Some(block) = hippo_notes::position::node_at(&self.doc, &path) else {
            return 0;
        };
        let mut acc = 0usize;
        for (i, child) in block.content.iter().enumerate() {
            if resolved.path.last().copied() == Some(i) {
                return acc + resolved.text_offset.unwrap_or(0);
            }
            acc += hippo_notes::position::size(child);
        }
        acc
    }
}

impl Render for NotesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cursor_block = resolve(&self.doc, self.cursor).and_then(|r| r.block_path());
        let cursor_char = resolve(&self.doc, self.cursor)
            .map(|r| self.block_char_offset(&r))
            .unwrap_or(0);

        let mut body = div()
            .id("notes-body")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (i, child) in self.doc.root.content.clone().iter().enumerate() {
            body = body.child(render_block(
                self,
                child,
                &[i],
                cursor_block.as_deref(),
                cursor_char,
                cx,
            ));
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(gpui::white())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if modified && ks.key == "z" {
                    let res = if ks.modifiers.shift {
                        this.history.redo(&mut this.doc)
                    } else {
                        this.history.undo(&mut this.doc)
                    };
                    match res {
                        Ok(_) => {
                            this.anchor = None;
                            this.clamp_cursor();
                            this.schedule_save(cx);
                        }
                        Err(e) => this.status = Some(format!("History rejected: {e}")),
                    }
                    cx.notify();
                    return;
                }
                if modified && ks.key == "s" {
                    this.save_now();
                    cx.notify();
                    return;
                }
                match ks.key.as_str() {
                    "backspace" => {
                        let sel = this.sel();
                        let r = commands::delete_backward(&mut this.doc, &sel);
                        this.after_edit(r, false, cx);
                    }
                    "delete" => {
                        let (lo, hi) = text_bounds(&this.doc);
                        if this.sel().is_empty(&this.doc) && this.cursor < hi {
                            let sel = Selection::Text {
                                anchor: this.cursor,
                                head: this.cursor + 1,
                            };
                            let r = commands::delete_selection(&mut this.doc, &sel);
                            this.after_edit(r, false, cx);
                        } else {
                            let sel = this.sel();
                            let r = commands::delete_selection(&mut this.doc, &sel);
                            this.after_edit(r, false, cx);
                        }
                        let _ = lo;
                    }
                    "left" => this.move_cursor(-1, ks.modifiers.shift, cx),
                    "right" => this.move_cursor(1, ks.modifiers.shift, cx),
                    "up" => this.move_line(-1, ks.modifiers.shift, cx),
                    "down" => this.move_line(1, ks.modifiers.shift, cx),
                    "home" => {
                        if let Some(r) = resolve(&this.doc, this.cursor)
                            && let Some(path) = r.block_path()
                        {
                            this.cursor = path_open_pos(&this.doc, &path).unwrap_or(1) + 1;
                            if !ks.modifiers.shift {
                                this.anchor = None;
                            }
                            cx.notify();
                        }
                    }
                    "end" => {
                        if let Some(r) = resolve(&this.doc, this.cursor)
                            && let Some(path) = r.block_path()
                            && let Some(block) = hippo_notes::position::node_at(&this.doc, &path)
                        {
                            let start = path_open_pos(&this.doc, &path).unwrap_or(1) + 1;
                            this.cursor = start + block.plain_text().chars().count();
                            if !ks.modifiers.shift {
                                this.anchor = None;
                            }
                            cx.notify();
                        }
                    }
                    "enter" => {
                        let sel = this.sel();
                        let r = commands::split_block(&mut this.doc, &sel);
                        this.after_edit(r, false, cx);
                    }
                    _ => {
                        if !modified && let Some(chars) = &ks.key_char {
                            let owned = chars.clone();
                            let sel = this.sel();
                            let r = commands::insert_text(&mut this.doc, &sel, &owned);
                            this.after_edit(r, true, cx);
                        }
                    }
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .text_lg()
                            .child(self.title.clone().unwrap_or_else(|| "Untitled note".into())),
                    )
                    .child(
                        div()
                            .text_color(gpui::rgb(0x888888))
                            .child(self.status.clone().unwrap_or_default()),
                    ),
            )
            .child(body)
    }
}

fn inline_render(
    view: &NotesView,
    node: &Node,
    is_cursor_block: bool,
    cursor_char: usize,
    path: &[usize],
) -> AnyElement {
    let _ = view;
    let _ = path;
    if is_cursor_block {
        let text = node.plain_text();
        let mut shown = String::new();
        for (i, ch) in text.chars().enumerate() {
            if i == cursor_char {
                shown.push('|');
            }
            shown.push(ch);
        }
        if cursor_char >= text.chars().count() {
            shown.push('|');
        }
        return div().child(shown).into_any();
    }
    let mut row = div().flex().flex_wrap();
    for child in &node.content {
        row = row.child(inline_node(child));
    }
    row.into_any()
}

fn inline_node(node: &Node) -> AnyElement {
    if let Some(t) = &node.text {
        let mut d = div().child(t.clone());
        for m in &node.marks {
            match m.kind.as_str() {
                "strong" => d = d.font_weight(gpui::FontWeight::BOLD),
                "em" => d = d.italic(),
                "code" => d = d.font_family("monospace"),
                _ => {}
            }
        }
        return d.into_any();
    }
    match &node.kind {
        NodeKind::HardBreak => div().child("\n").into_any(),
        NodeKind::Image => {
            let alt = match node.attrs.get("alt") {
                Some(AttrValue::Str(s)) => s.clone(),
                _ => String::new(),
            };
            div().child(format!("[image: {alt}]")).into_any()
        }
        NodeKind::MathInline | NodeKind::MathBlock => {
            let latex = match node.attrs.get("latex") {
                Some(AttrValue::Str(s)) => s.clone(),
                _ => String::new(),
            };
            div().child(format!("${latex}$")).into_any()
        }
        NodeKind::Raw(v) => {
            let src = v
                .get("attrs")
                .and_then(|a| a.get("source"))
                .and_then(|s| s.as_str())
                .unwrap_or("");
            div().child(src.to_string()).into_any()
        }
        _ => {
            let mut row = div().flex().flex_wrap();
            for child in &node.content {
                row = row.child(inline_node(child));
            }
            row.into_any()
        }
    }
}

fn render_block(
    view: &mut NotesView,
    node: &Node,
    path: &[usize],
    cursor_block: Option<&[usize]>,
    cursor_char: usize,
    cx: &mut Context<NotesView>,
) -> AnyElement {
    let is_cursor = cursor_block == Some(path);
    match &node.kind {
        NodeKind::Paragraph => inline_render(view, node, is_cursor, cursor_char, path),
        NodeKind::Heading => {
            let level = match node.attrs.get("level") {
                Some(AttrValue::Int(i)) => *i,
                _ => 1,
            };
            let mut d = div().font_weight(gpui::FontWeight::BOLD);
            d = match level {
                1 => d.text_xl(),
                2 => d.text_lg(),
                _ => d.text_base(),
            };
            d.child(inline_render(view, node, is_cursor, cursor_char, path))
                .into_any()
        }
        NodeKind::CodeBlock => div()
            .p_2()
            .bg(gpui::hsla(0.0, 0.0, 1.0, 0.08))
            .font_family("monospace")
            .child(inline_render(view, node, is_cursor, cursor_char, path))
            .into_any(),
        NodeKind::Blockquote => {
            let mut col = div()
                .flex()
                .flex_col()
                .gap_2()
                .pl_3()
                .border_l_1()
                .border_color(gpui::rgb(0x666666));
            for (i, child) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                col = col.child(render_block(view, child, &p, cursor_block, cursor_char, cx));
            }
            col.into_any()
        }
        NodeKind::BulletList | NodeKind::OrderedList | NodeKind::TaskList => {
            let mut col = div().flex().flex_col().gap_1();
            let mut number: i64 = match node.attrs.get("start") {
                Some(AttrValue::Int(i)) => *i,
                _ => 1,
            };
            for (i, item) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                let marker = match node.kind {
                    NodeKind::BulletList => "•".to_string(),
                    NodeKind::OrderedList => {
                        let m = format!("{number}.");
                        number += 1;
                        m
                    }
                    NodeKind::TaskList => {
                        let checked =
                            matches!(item.attrs.get("checked"), Some(AttrValue::Bool(true)));
                        if checked { "☑".into() } else { "☐".into() }
                    }
                    _ => "•".into(),
                };
                let mut content_col = div().flex_1().min_w_0().flex().flex_col().gap_1();
                for (j, child) in item.content.iter().enumerate() {
                    let mut cp = p.clone();
                    cp.push(j);
                    content_col = content_col.child(render_block(
                        view,
                        child,
                        &cp,
                        cursor_block,
                        cursor_char,
                        cx,
                    ));
                }
                let mut row = div().flex().gap_2().child(div().w(px(28.0)).child(marker));
                row = row.child(content_col);
                // Clicking the marker of a task toggles it.
                if node.kind == NodeKind::TaskList {
                    let item_path = p.clone();
                    row = row.on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let pos = path_open_pos(&this.doc, &item_path).unwrap_or(1);
                            if let Ok(inv) = commands::toggle_task(&mut this.doc, pos) {
                                this.after_edit(Ok(inv), false, cx);
                            }
                        }),
                    );
                }
                col = col.child(row);
            }
            col.into_any()
        }
        NodeKind::ListItem | NodeKind::TaskItem => {
            let mut col = div().flex().flex_col().gap_1();
            for (i, child) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                col = col.child(render_block(view, child, &p, cursor_block, cursor_char, cx));
            }
            col.into_any()
        }
        NodeKind::Table => {
            let mut col = div().flex().flex_col().gap_1();
            for (i, row) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                let mut cells = div().flex().gap_1();
                for (j, cell) in row.content.iter().enumerate() {
                    let mut cp = p.clone();
                    cp.push(j);
                    let mut cell_col = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_1()
                        .border_1()
                        .border_color(gpui::rgb(0x444444));
                    for (k, child) in cell.content.iter().enumerate() {
                        let mut cpp = cp.clone();
                        cpp.push(k);
                        cell_col = cell_col.child(render_block(
                            view,
                            child,
                            &cpp,
                            cursor_block,
                            cursor_char,
                            cx,
                        ));
                    }
                    if row.kind == NodeKind::TableHeader {
                        cell_col = cell_col.font_weight(gpui::FontWeight::BOLD);
                    }
                    cells = cells.child(cell_col);
                }
                col = col.child(cells);
            }
            col.into_any()
        }
        NodeKind::TableRow | NodeKind::TableHeader | NodeKind::TableCell => {
            let mut col = div().flex().flex_col().gap_1();
            for (i, child) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                col = col.child(render_block(view, child, &p, cursor_block, cursor_char, cx));
            }
            col.into_any()
        }
        NodeKind::HorizontalRule => div()
            .h(px(1.0))
            .bg(gpui::hsla(0.0, 0.0, 1.0, 0.25))
            .into_any(),
        NodeKind::MathBlock => {
            let latex = match node.attrs.get("latex") {
                Some(AttrValue::Str(s)) => s.clone(),
                _ => String::new(),
            };
            div().child(format!("$${latex}$$")).into_any()
        }
        NodeKind::Image => inline_node(node),
        NodeKind::Raw(v) => {
            let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
            if ty == "rawMarkdown" {
                let src = v
                    .get("attrs")
                    .and_then(|a| a.get("source"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("");
                div()
                    .text_color(gpui::rgb(0x888888))
                    .child(src.to_string())
                    .into_any()
            } else if ty == "footnoteDefinition" {
                let name = v
                    .get("attrs")
                    .and_then(|a| a.get("name"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("");
                let text = raw_plain_text(v);
                div().child(format!("[^{name}]: {text}")).into_any()
            } else {
                div().into_any()
            }
        }
        NodeKind::HardBreak | NodeKind::MathInline | NodeKind::Text => inline_node(node),
        NodeKind::Doc => {
            let mut col = div().flex().flex_col().gap_2();
            for (i, child) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                col = col.child(render_block(view, child, &p, cursor_block, cursor_char, cx));
            }
            col.into_any()
        }
    }
}

fn raw_plain_text(v: &serde_json::Value) -> String {
    match v.get("content").and_then(|c| c.as_array()) {
        Some(children) => children
            .iter()
            .map(|c| {
                c.get("content")
                    .and_then(|cc| cc.as_array())
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n"),
        None => String::new(),
    }
}
