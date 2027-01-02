//! Notes toolbar: action buttons (text and icon variants), separators,
//! and the toolbar assembly. Actions are applied by
//! `render::NotesView::apply_toolbar_action`.

use super::render::table_coordinates;
use super::*;
use crate::tooltip::TipExt;
use gpui::{px, svg};
use hippo_notes::Mark;

#[derive(Clone)]
pub(super) enum ToolbarAction {
    Undo,
    Redo,
    Save,
    Mark(Mark),
    Block(NodeKind, Option<i64>),
    List(NodeKind),
    Blockquote,
    Divider,
    Table,
    TableAddRow,
    TableAddColumn,
    TableRemoveRow,
    TableRemoveColumn,
    ReadingWidth(super::ReadingWidth),
    FocusToggle,
}

pub(super) fn toolbar_button(
    id: &'static str,
    label: &'static str,
    hint: &'static str,
    active: bool,
    disabled: bool,
    action: ToolbarAction,
    cx: &mut Context<NotesView>,
) -> AnyElement {
    let button = div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .px_2()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(if active {
            theme().overlay(0.3)
        } else {
            theme().overlay(0.08)
        })
        .bg(if active {
            theme().overlay(0.14)
        } else {
            theme().overlay(0.03)
        })
        .text_sm()
        .text_color(if disabled {
            theme().muted
        } else {
            theme().text
        })
        .child(label);
    if disabled {
        return button.opacity(0.45).into_any();
    }
    let button = button.on_click(cx.listener(move |this, _, window, cx| {
        this.apply_toolbar_action(action.clone(), cx);
        window.focus(&this.focus, cx);
        window.notify_text_input_changed(&this.focus);
        window.notify_text_selection_changed(&this.focus);
    }));
    if hint.is_empty() {
        button.tip(label).into_any()
    } else {
        button.tip_with_hint(label, hint).into_any()
    }
}

/// Icon-only variant of [`toolbar_button`] (Tauri toolbar parity): same
/// chrome and active/disabled semantics, with an SVG icon instead of a
/// text glyph. `name` is the tooltip title; `hint` an optional second line.
#[allow(clippy::too_many_arguments)]
pub(super) fn toolbar_icon_button(
    id: &'static str,
    icon: &'static str,
    name: &'static str,
    hint: &'static str,
    active: bool,
    disabled: bool,
    action: ToolbarAction,
    cx: &mut Context<NotesView>,
) -> AnyElement {
    let button = div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .px_2()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(if active {
            theme().overlay(0.3)
        } else {
            theme().overlay(0.08)
        })
        .bg(if active {
            theme().overlay(0.14)
        } else {
            theme().overlay(0.03)
        })
        .child(
            svg()
                .path(crate::icons::icon(icon))
                .w(px(16.0))
                .h(px(16.0))
                .text_color(if disabled {
                    theme().muted
                } else {
                    theme().text
                }),
        );
    if disabled {
        return button.opacity(0.45).into_any();
    }
    let button = button.on_click(cx.listener(move |this, _, window, cx| {
        this.apply_toolbar_action(action.clone(), cx);
        window.focus(&this.focus, cx);
        window.notify_text_input_changed(&this.focus);
        window.notify_text_selection_changed(&this.focus);
    }));
    if hint.is_empty() {
        button.tip(name).into_any()
    } else {
        button.tip_with_hint(name, hint).into_any()
    }
}

pub(super) fn toolbar_separator() -> AnyElement {
    div()
        .mx_1()
        .h(px(22.0))
        .w(px(1.0))
        .bg(theme().faint_line)
        .into_any()
}

pub(super) fn has_ancestor(doc: &Document, path: &[usize], kind: NodeKind) -> bool {
    (1..=path.len()).rev().any(|depth| {
        hippo_notes::position::node_at(doc, &path[..depth]).is_some_and(|node| node.kind == kind)
    })
}

pub(super) fn mark_is_active(doc: &Document, selection: &Selection, mark: &Mark) -> bool {
    let (from, to) = selection.range(doc);
    if from == to {
        return false;
    }
    let Some(start_path) = resolve(doc, from).and_then(|resolved| resolved.block_path()) else {
        return false;
    };
    let Some(end_path) = resolve(doc, to).and_then(|resolved| resolved.block_path()) else {
        return false;
    };
    if start_path != end_path {
        return false;
    }
    let Some(block) = hippo_notes::position::node_at(doc, &start_path) else {
        return false;
    };
    let Some(start) = path_open_pos(doc, &start_path).map(|pos| pos + 1) else {
        return false;
    };
    let units = hippo_notes::step::flatten_inline(block);
    let first = from.saturating_sub(start);
    let last = to.saturating_sub(start).min(units.len());
    first < last
        && units[first..last].iter().all(
            |unit| matches!(unit, hippo_notes::step::Unit::Ch(_, marks) if marks.contains(mark)),
        )
}

pub(super) fn render_toolbar(view: &NotesView, cx: &mut Context<NotesView>) -> AnyElement {
    let selection = view.sel();
    let has_selection = !selection.is_empty(&view.doc);
    let block_path = resolve(&view.doc, view.cursor).and_then(|resolved| resolved.block_path());
    let block_kind = block_path
        .as_deref()
        .and_then(|path| hippo_notes::position::node_at(&view.doc, path))
        .map(|block| block.kind.clone());
    let can_undo = view.history.can_undo();
    let can_redo = view.history.can_redo();
    let table_context = block_path
        .as_deref()
        .and_then(|path| table_coordinates(&view.doc, path));
    let mut toolbar = div()
        .id("notes-toolbar")
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(theme().faint_line);

    toolbar = toolbar
        .child(toolbar_icon_button(
            "notes-toolbar-undo",
            "undo",
            "Undo",
            "",
            false,
            !can_undo,
            ToolbarAction::Undo,
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-redo",
            "redo",
            "Redo",
            "",
            false,
            !can_redo,
            ToolbarAction::Redo,
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_button(
            "notes-toolbar-paragraph",
            "P",
            "Paragraph",
            block_kind == Some(NodeKind::Paragraph),
            false,
            ToolbarAction::Block(NodeKind::Paragraph, None),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-heading-1",
            "H1",
            "Heading 1",
            block_kind == Some(NodeKind::Heading)
                && block_path
                    .as_deref()
                    .and_then(|path| hippo_notes::position::node_at(&view.doc, path))
                    .and_then(|block| block.attrs.get("level"))
                    == Some(&AttrValue::Int(1)),
            false,
            ToolbarAction::Block(NodeKind::Heading, Some(1)),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-heading-2",
            "H2",
            "Heading 2",
            block_kind == Some(NodeKind::Heading)
                && block_path
                    .as_deref()
                    .and_then(|path| hippo_notes::position::node_at(&view.doc, path))
                    .and_then(|block| block.attrs.get("level"))
                    == Some(&AttrValue::Int(2)),
            false,
            ToolbarAction::Block(NodeKind::Heading, Some(2)),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-heading-3",
            "H3",
            "Heading 3",
            block_kind == Some(NodeKind::Heading)
                && block_path
                    .as_deref()
                    .and_then(|path| hippo_notes::position::node_at(&view.doc, path))
                    .and_then(|block| block.attrs.get("level"))
                    == Some(&AttrValue::Int(3)),
            false,
            ToolbarAction::Block(NodeKind::Heading, Some(3)),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-code-block",
            "file-code",
            "Code block",
            "",
            block_kind == Some(NodeKind::CodeBlock),
            false,
            ToolbarAction::Block(NodeKind::CodeBlock, None),
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_icon_button(
            "notes-toolbar-bold",
            "letter-b",
            "Bold",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("strong")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("strong")),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-italic",
            "italic",
            "Italic",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("em")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("em")),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-underline",
            "underline",
            "Underline",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("underline")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("underline")),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-strike",
            "strikethrough",
            "Strikethrough",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("strike")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("strike")),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-highlight",
            "highlight",
            "Highlight",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("highlight")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("highlight")),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-inline-code",
            "code",
            "Inline code",
            "",
            mark_is_active(&view.doc, &selection, &Mark::new("code")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("code")),
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_icon_button(
            "notes-toolbar-bullet-list",
            "list",
            "Bullet list",
            "",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::BulletList)),
            false,
            ToolbarAction::List(NodeKind::BulletList),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-numbered-list",
            "list-ordered",
            "Numbered list",
            "",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::OrderedList)),
            false,
            ToolbarAction::List(NodeKind::OrderedList),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-task-list",
            "list-checks",
            "Task list",
            "",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::TaskList)),
            false,
            ToolbarAction::List(NodeKind::TaskList),
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-blockquote",
            "quote",
            "Blockquote",
            "",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::Blockquote)),
            false,
            ToolbarAction::Blockquote,
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_icon_button(
            "notes-toolbar-divider",
            "minus",
            "Insert divider",
            "",
            false,
            false,
            ToolbarAction::Divider,
            cx,
        ))
        .child(toolbar_icon_button(
            "notes-toolbar-table",
            "table",
            "Insert 3×3 table",
            "",
            false,
            false,
            ToolbarAction::Table,
            cx,
        ));
    if let Some((table_path, row_index, cell_index)) = table_context {
        let table = hippo_notes::position::node_at(&view.doc, &table_path);
        let row_count = table.map_or(0, |table| table.content.len());
        let column_count = table
            .and_then(|table| table.content.get(row_index))
            .map_or(0, |row| row.content.len());
        toolbar = toolbar
            .child(toolbar_separator())
            .child(toolbar_button(
                "notes-toolbar-add-row",
                "+ Row",
                "Insert row below",
                false,
                row_count >= hippo_notes::schema::MAX_TABLE_ROWS,
                ToolbarAction::TableAddRow,
                cx,
            ))
            .child(toolbar_button(
                "notes-toolbar-add-column",
                "+ Col",
                "Insert column after current",
                false,
                column_count >= hippo_notes::schema::MAX_TABLE_COLUMNS,
                ToolbarAction::TableAddColumn,
                cx,
            ))
            .child(toolbar_button(
                "notes-toolbar-remove-row",
                "− Row",
                "Remove current row",
                false,
                row_index == 0 || row_count <= 1,
                ToolbarAction::TableRemoveRow,
                cx,
            ))
            .child(toolbar_button(
                "notes-toolbar-remove-column",
                "− Col",
                "Remove current column",
                false,
                column_count <= 1 || cell_index >= column_count,
                ToolbarAction::TableRemoveColumn,
                cx,
            ));
    }
    toolbar = toolbar
        .child(toolbar_separator())
        .child(toolbar_icon_button(
            "notes-toolbar-save",
            "save",
            "Save",
            "Save note",
            false,
            false,
            ToolbarAction::Save,
            cx,
        ));
    // Reading width (Tauri toolbar parity): segmented column widths,
    // persisted; content column only — toolbar stays full width.
    toolbar = toolbar
        .child(toolbar_separator())
        .child(toolbar_button(
            "notes-toolbar-width-comfortable",
            "Comfortable",
            "Reading width \u{2248}896px",
            view.reading_width == super::ReadingWidth::Comfortable,
            false,
            ToolbarAction::ReadingWidth(super::ReadingWidth::Comfortable),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-width-wide",
            "Wide",
            "Reading width \u{2248}1152px",
            view.reading_width == super::ReadingWidth::Wide,
            false,
            ToolbarAction::ReadingWidth(super::ReadingWidth::Wide),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-width-full",
            "Full",
            "Reading width: full pane",
            view.reading_width == super::ReadingWidth::Full,
            false,
            ToolbarAction::ReadingWidth(super::ReadingWidth::Full),
            cx,
        ))
        .child(toolbar_separator())
        .child(
            div()
                .id("notes-toolbar-focus")
                .debug_selector(|| "notes-toolbar-focus".to_owned())
                .cursor_pointer()
                .px_2()
                .py_1()
                .rounded_sm()
                .border_1()
                .border_color(if view.focus_mode {
                    theme().overlay(0.3)
                } else {
                    theme().overlay(0.08)
                })
                .bg(if view.focus_mode {
                    theme().overlay(0.14)
                } else {
                    theme().overlay(0.03)
                })
                .hover(|s| s.bg(theme().overlay(0.10)))
                .tip_with_hint(
                    if view.focus_mode {
                        "Exit focus mode"
                    } else {
                        "Enter focus mode"
                    },
                    "Ctrl+Shift+F",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_toolbar_action(ToolbarAction::FocusToggle, cx);
                    window.focus(&this.focus, cx);
                    window.notify_text_input_changed(&this.focus);
                    window.notify_text_selection_changed(&this.focus);
                }))
                .child(
                    svg()
                        .path(crate::icons::icon("focus"))
                        .w(px(16.0))
                        .h(px(16.0))
                        .text_color(theme().text),
                ),
        );
    if let Some(status) = &view.status {
        toolbar = toolbar.child(
            div()
                .ml_auto()
                .text_xs()
                .text_color(theme().muted)
                .child(status.clone()),
        );
    }
    toolbar.into_any()
}
