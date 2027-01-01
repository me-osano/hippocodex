//! Structured-document block rendering for `NotesView` (the `Render`
//! impl plus inline/block element builders).

use super::*;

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
        if let Some(family) = &self.font_family {
            body = body.font_family(family.clone());
        }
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
            .text_color(theme().text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if modified && ks.key == "z" {
                    let res = if ks.modifiers.shift {
                        this.history.redo_with_selection(&mut this.doc)
                    } else {
                        this.history.undo_with_selection(&mut this.doc)
                    };
                    match res {
                        Ok((changed, selection)) => {
                            if let Some(selection) = selection {
                                this.set_selection(selection);
                            } else {
                                this.anchor = None;
                            }
                            this.clamp_cursor();
                            if changed {
                                this.schedule_save(cx);
                            }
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
                        let r = if sel.is_empty(&this.doc)
                            && let Some(previous) = this.previous_grapheme_position()
                        {
                            commands::delete_selection(
                                &mut this.doc,
                                &Selection::Text {
                                    anchor: previous,
                                    head: this.cursor,
                                },
                            )
                        } else {
                            commands::delete_backward(&mut this.doc, &sel)
                        };
                        this.after_edit(r, false, cx);
                    }
                    "delete" => {
                        let sel = this.sel();
                        if sel.is_empty(&this.doc)
                            && let Some(next) = this.next_grapheme_position()
                        {
                            let sel = Selection::Text {
                                anchor: this.cursor,
                                head: next,
                            };
                            let r = commands::delete_selection(&mut this.doc, &sel);
                            this.after_edit(r, false, cx);
                        } else {
                            let r = commands::delete_selection(&mut this.doc, &sel);
                            this.after_edit(r, false, cx);
                        }
                    }
                    "left" => this.move_cursor(-1, ks.modifiers.shift, cx),
                    "right" => this.move_cursor(1, ks.modifiers.shift, cx),
                    "up" => this.move_line(-1, ks.modifiers.shift, cx),
                    "down" => this.move_line(1, ks.modifiers.shift, cx),
                    "home" => {
                        if let Some(r) = resolve(&this.doc, this.cursor)
                            && let Some(path) = r.block_path()
                        {
                            if ks.modifiers.shift && this.anchor.is_none() {
                                this.anchor = Some(this.cursor);
                            } else if !ks.modifiers.shift {
                                this.anchor = None;
                            }
                            this.cursor = path_open_pos(&this.doc, &path).unwrap_or(1) + 1;
                            cx.notify();
                        }
                    }
                    "end" => {
                        if let Some(r) = resolve(&this.doc, this.cursor)
                            && let Some(path) = r.block_path()
                            && let Some(block) = hippo_notes::position::node_at(&this.doc, &path)
                        {
                            let start = path_open_pos(&this.doc, &path).unwrap_or(1) + 1;
                            if ks.modifiers.shift && this.anchor.is_none() {
                                this.anchor = Some(this.cursor);
                            } else if !ks.modifiers.shift {
                                this.anchor = None;
                            }
                            this.cursor = start + hippo_notes::step::flatten_inline(block).len();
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
                            .text_color(theme().muted)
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
    let _ = path;
    if is_cursor_block {
        let units = hippo_notes::step::flatten_inline(node);
        let selection = view.anchor.map(|anchor| {
            let (start, end) = (anchor.min(view.cursor), anchor.max(view.cursor));
            let block_start = path_open_pos(&view.doc, path).unwrap_or(0) + 1;
            (
                start.saturating_sub(block_start).min(units.len()),
                end.saturating_sub(block_start).min(units.len()),
            )
        });
        let mut row = div().flex().flex_wrap().items_baseline();
        let cursor = cursor_char.min(units.len());
        let mut index = 0;
        while index <= units.len() {
            if index == cursor {
                row = row.child(div().w(px(1.0)).h(px(18.0)).bg(theme().text).flex_none());
            }
            if index == units.len() {
                break;
            }
            match &units[index] {
                hippo_notes::step::Unit::Ch(ch, marks) => {
                    let selected =
                        selection.is_some_and(|(start, end)| start <= index && index < end);
                    let mut text = ch.to_string();
                    index += 1;
                    while index < units.len()
                        && index != cursor
                        && matches!(&units[index], hippo_notes::step::Unit::Ch(next, next_marks)
                        if next_marks == marks
                            && selection.is_some_and(|(start, end)| {
                                (start <= index && index < end) == selected
                            }))
                    {
                        if let hippo_notes::step::Unit::Ch(next, _) = &units[index] {
                            text.push(*next);
                        }
                        index += 1;
                    }
                    row = row.child(render_marked_text(&text, marks, selected));
                }
                hippo_notes::step::Unit::Leaf(leaf) => {
                    row = row.child(inline_node(leaf));
                    index += 1;
                }
            }
        }
        return row.into_any();
    }
    let mut row = div().flex().flex_wrap();
    for child in &node.content {
        row = row.child(inline_node(child));
    }
    row.into_any()
}

fn inline_node(node: &Node) -> AnyElement {
    if let Some(t) = &node.text {
        return render_marked_text(t, &node.marks, false);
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

fn render_marked_text(text: &str, marks: &[hippo_notes::Mark], selected: bool) -> AnyElement {
    let mut element = div().child(text.to_string());
    for mark in marks {
        match mark.kind.as_str() {
            "strong" => element = element.font_weight(gpui::FontWeight::BOLD),
            "em" => element = element.italic(),
            "code" => element = element.font_family("monospace"),
            "underline" | "link" => element = element.underline(),
            "textColor" => {
                if let Some(color) = mark.attrs.get("color").and_then(|value| match value {
                    AttrValue::Str(key) => palette_mark_color(key),
                    _ => None,
                }) {
                    element = element.text_color(color);
                }
            }
            "highlight" => {
                if let Some(color) = mark.attrs.get("color").and_then(|value| match value {
                    AttrValue::Str(key) => palette_mark_color(key),
                    _ => Some(theme().mark_yellow),
                }) {
                    element = element.bg(color);
                }
            }
            _ => {}
        }
    }
    if selected {
        element = element.bg(theme().sel_done);
    }
    element.into_any()
}

fn palette_mark_color(key: &str) -> Option<gpui::Hsla> {
    match key {
        "red" => Some(theme().mark_red),
        "green" => Some(theme().mark_green),
        "blue" => Some(theme().mark_blue),
        "yellow" => Some(theme().mark_yellow),
        _ => None,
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
            .bg(theme().overlay(0.08))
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
                .border_color(theme().faint_line);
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
                        .border_color(theme().line);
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
        NodeKind::HorizontalRule => div().h(px(1.0)).bg(theme().overlay(0.25)).into_any(),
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
                    .text_color(theme().muted)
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
