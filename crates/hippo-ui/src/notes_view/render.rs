//! Structured-document block rendering for `NotesView` (the `Render`
//! impl plus inline/block element builders).

use super::text_input::EditorTextElement;
use super::*;
use crate::tooltip::TipExt;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, px, svg};
use hippo_notes::Mark;

#[derive(Clone)]
enum ToolbarAction {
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

#[derive(Clone, Copy)]
enum SlashCommandKind {
    Paragraph,
    Heading(i64),
    CodeBlock,
    BulletList,
    OrderedList,
    TaskList,
    Blockquote,
    Divider,
    Table,
}

#[derive(Clone, Copy)]
struct SlashCommand {
    name: &'static str,
    alias: &'static str,
    label: &'static str,
    description: &'static str,
    kind: SlashCommandKind,
}

const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "paragraph",
        alias: "p",
        label: "Paragraph",
        description: "Plain text block",
        kind: SlashCommandKind::Paragraph,
    },
    SlashCommand {
        name: "h1",
        alias: "heading1",
        label: "Heading 1",
        description: "Large section heading",
        kind: SlashCommandKind::Heading(1),
    },
    SlashCommand {
        name: "h2",
        alias: "heading2",
        label: "Heading 2",
        description: "Section heading",
        kind: SlashCommandKind::Heading(2),
    },
    SlashCommand {
        name: "h3",
        alias: "heading3",
        label: "Heading 3",
        description: "Small heading",
        kind: SlashCommandKind::Heading(3),
    },
    SlashCommand {
        name: "code",
        alias: "codeblock",
        label: "Code block",
        description: "Monospaced block",
        kind: SlashCommandKind::CodeBlock,
    },
    SlashCommand {
        name: "bullet",
        alias: "ul",
        label: "Bullet list",
        description: "Unordered list",
        kind: SlashCommandKind::BulletList,
    },
    SlashCommand {
        name: "ordered",
        alias: "ol",
        label: "Numbered list",
        description: "Ordered list",
        kind: SlashCommandKind::OrderedList,
    },
    SlashCommand {
        name: "task",
        alias: "todo",
        label: "Task list",
        description: "Checklist",
        kind: SlashCommandKind::TaskList,
    },
    SlashCommand {
        name: "quote",
        alias: "blockquote",
        label: "Blockquote",
        description: "Quoted block",
        kind: SlashCommandKind::Blockquote,
    },
    SlashCommand {
        name: "divider",
        alias: "hr",
        label: "Divider",
        description: "Horizontal rule",
        kind: SlashCommandKind::Divider,
    },
    SlashCommand {
        name: "table",
        alias: "",
        label: "Table",
        description: "Insert a 3×3 table",
        kind: SlashCommandKind::Table,
    },
];

fn slash_commands(query: &str) -> Vec<SlashCommand> {
    SLASH_COMMANDS
        .iter()
        .copied()
        .filter(|command| {
            command.name.starts_with(query)
                || (!command.alias.is_empty() && command.alias.starts_with(query))
        })
        .collect()
}

impl NotesView {
    fn apply_toolbar_action(&mut self, action: ToolbarAction, cx: &mut Context<Self>) {
        match action {
            ToolbarAction::Undo | ToolbarAction::Redo => {
                let result = if matches!(action, ToolbarAction::Redo) {
                    self.history.redo_with_selection(&mut self.doc)
                } else {
                    self.history.undo_with_selection(&mut self.doc)
                };
                match result {
                    Ok((changed, selection)) => {
                        if let Some(selection) = selection {
                            self.set_selection(selection);
                        } else {
                            self.anchor = None;
                        }
                        self.clamp_cursor();
                        if changed {
                            self.schedule_save(cx);
                        }
                    }
                    Err(error) => self.status = Some(format!("History rejected: {error}")),
                }
            }
            ToolbarAction::Save => self.save_now(),
            ToolbarAction::ReadingWidth(width) => {
                self.reading_width = width;
                self.persist_reading_width();
                cx.notify();
            }
            ToolbarAction::FocusToggle => {
                self.focus_mode = !self.focus_mode;
                cx.notify();
            }
            ToolbarAction::Mark(mark) => {
                let selection = self.sel();
                let result = commands::toggle_mark(&mut self.doc, &selection, &mark);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::Block(kind, level) => {
                let selection = self.sel();
                let result = commands::set_block_type(&mut self.doc, &selection, kind, level);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::List(kind) => {
                let selection = self.sel();
                let result = commands::toggle_list(&mut self.doc, &selection, kind);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::Blockquote => {
                let selection = self.sel();
                let result = commands::toggle_blockquote(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::Divider => {
                let selection = self.sel();
                let result = commands::insert_horizontal_rule(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::Table => {
                let selection = self.sel();
                let result = commands::insert_table(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::TableAddRow => {
                let selection = self.sel();
                let result = commands::table_add_row(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::TableAddColumn => {
                let selection = self.sel();
                let result = commands::table_add_column(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::TableRemoveRow => {
                let selection = self.sel();
                let result = commands::table_remove_row(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
            ToolbarAction::TableRemoveColumn => {
                let selection = self.sel();
                let result = commands::table_remove_column(&mut self.doc, &selection);
                self.after_edit(result, false, cx);
            }
        }
        cx.notify();
    }

    fn execute_slash_command(&mut self, kind: SlashCommandKind, cx: &mut Context<Self>) {
        let Some(menu) = self.slash_menu.take() else {
            return;
        };
        let snapshot = self.doc.clone();
        let query_end = self.cursor;
        let result = (|| {
            let deletion = commands::delete_selection(
                &mut self.doc,
                &Selection::Text {
                    anchor: menu.start,
                    head: query_end,
                },
            )?;
            let selection = deletion.selection;
            let mut action = match kind {
                SlashCommandKind::Paragraph => {
                    commands::set_block_type(&mut self.doc, &selection, NodeKind::Paragraph, None)?
                }
                SlashCommandKind::Heading(level) => commands::set_block_type(
                    &mut self.doc,
                    &selection,
                    NodeKind::Heading,
                    Some(level),
                )?,
                SlashCommandKind::CodeBlock => {
                    commands::set_block_type(&mut self.doc, &selection, NodeKind::CodeBlock, None)?
                }
                SlashCommandKind::BulletList => {
                    commands::toggle_list(&mut self.doc, &selection, NodeKind::BulletList)?
                }
                SlashCommandKind::OrderedList => {
                    commands::toggle_list(&mut self.doc, &selection, NodeKind::OrderedList)?
                }
                SlashCommandKind::TaskList => {
                    commands::toggle_list(&mut self.doc, &selection, NodeKind::TaskList)?
                }
                SlashCommandKind::Blockquote => {
                    commands::toggle_blockquote(&mut self.doc, &selection)?
                }
                SlashCommandKind::Divider => {
                    commands::insert_horizontal_rule(&mut self.doc, &selection)?
                }
                SlashCommandKind::Table => commands::insert_table(&mut self.doc, &selection)?,
            };
            action.inverse.extend(deletion.inverse);
            Ok(action)
        })();
        if result.is_err() {
            self.doc = snapshot;
        }
        self.after_edit(result, false, cx);
    }

    fn move_slash_selection(&mut self, delta: isize) {
        let Some(menu) = &mut self.slash_menu else {
            return;
        };
        let count = slash_commands(&menu.query).len();
        if count == 0 {
            menu.selected = 0;
        } else {
            menu.selected = (menu.selected as isize + delta).rem_euclid(count as isize) as usize;
        }
    }

    fn move_table_cell(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let Some(block_path) =
            resolve(&self.doc, self.cursor).and_then(|resolved| resolved.block_path())
        else {
            return false;
        };
        let Some((table_path, row_index, cell_index)) = table_coordinates(&self.doc, &block_path)
        else {
            return false;
        };
        let Some(table) = hippo_notes::position::node_at(&self.doc, &table_path) else {
            return false;
        };
        let cell_count: usize = table.content.iter().map(|row| row.content.len()).sum();
        let current_index: usize = table.content[..row_index]
            .iter()
            .map(|row| row.content.len())
            .sum::<usize>()
            + cell_index;
        let target = if forward {
            current_index + 1
        } else if current_index > 0 {
            current_index - 1
        } else {
            return false;
        };

        if target < cell_count {
            if let Some(pos) = table_cell_cursor(&self.doc, &table_path, target) {
                self.cursor = pos;
                self.anchor = None;
                self.slash_menu = None;
                cx.notify();
                return true;
            }
            return false;
        }

        if !forward {
            return false;
        }
        let selection = self.sel();
        match commands::table_add_row(&mut self.doc, &selection) {
            Ok(edit) => {
                self.after_edit(Ok(edit), false, cx);
                if let Some(pos) = table_cell_cursor(&self.doc, &table_path, cell_count) {
                    self.cursor = pos;
                    self.anchor = None;
                }
                cx.notify();
                true
            }
            Err(error) => {
                self.status = Some(format!("Could not add table row: {error}"));
                cx.notify();
                true
            }
        }
    }
}

fn toolbar_button(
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

fn toolbar_separator() -> AnyElement {
    div()
        .mx_1()
        .h(px(22.0))
        .w(px(1.0))
        .bg(theme().faint_line)
        .into_any()
}

fn has_ancestor(doc: &Document, path: &[usize], kind: NodeKind) -> bool {
    (1..=path.len()).rev().any(|depth| {
        hippo_notes::position::node_at(doc, &path[..depth]).is_some_and(|node| node.kind == kind)
    })
}

fn table_coordinates(doc: &Document, path: &[usize]) -> Option<(Vec<usize>, usize, usize)> {
    let depth = (1..=path.len()).rev().find(|depth| {
        hippo_notes::position::node_at(doc, &path[..*depth])
            .is_some_and(|node| node.kind == NodeKind::Table)
    })?;
    if path.len() < depth + 2 {
        return None;
    }
    Some((path[..depth].to_vec(), path[depth], path[depth + 1]))
}

fn table_cell_cursor(doc: &Document, table_path: &[usize], index: usize) -> Option<usize> {
    let table = hippo_notes::position::node_at(doc, table_path)?;
    let mut remaining = index;
    for (row_index, row) in table.content.iter().enumerate() {
        for cell_index in 0..row.content.len() {
            if remaining == 0 {
                let mut cell_path = table_path.to_vec();
                cell_path.extend([row_index, cell_index]);
                return textblock_paths(doc)
                    .into_iter()
                    .find(|path| path.starts_with(&cell_path))
                    .and_then(|path| path_open_pos(doc, &path))
                    .map(|pos| pos + 1);
            }
            remaining -= 1;
        }
    }
    None
}

fn mark_is_active(doc: &Document, selection: &Selection, mark: &Mark) -> bool {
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

fn render_toolbar(view: &NotesView, cx: &mut Context<NotesView>) -> AnyElement {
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
        .child(toolbar_button(
            "notes-toolbar-undo",
            "↶",
            "Undo",
            false,
            !can_undo,
            ToolbarAction::Undo,
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-redo",
            "↷",
            "Redo",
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
        .child(toolbar_button(
            "notes-toolbar-code-block",
            "</>",
            "Code block",
            block_kind == Some(NodeKind::CodeBlock),
            false,
            ToolbarAction::Block(NodeKind::CodeBlock, None),
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_button(
            "notes-toolbar-bold",
            "B",
            "Bold",
            mark_is_active(&view.doc, &selection, &Mark::new("strong")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("strong")),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-italic",
            "I",
            "Italic",
            mark_is_active(&view.doc, &selection, &Mark::new("em")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("em")),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-underline",
            "U",
            "Underline",
            mark_is_active(&view.doc, &selection, &Mark::new("underline")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("underline")),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-strike",
            "S",
            "Strikethrough",
            mark_is_active(&view.doc, &selection, &Mark::new("strike")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("strike")),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-highlight",
            "H",
            "Highlight",
            mark_is_active(&view.doc, &selection, &Mark::new("highlight")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("highlight")),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-inline-code",
            "`",
            "Inline code",
            mark_is_active(&view.doc, &selection, &Mark::new("code")),
            !has_selection,
            ToolbarAction::Mark(Mark::new("code")),
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_button(
            "notes-toolbar-bullet-list",
            "•",
            "Bullet list",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::BulletList)),
            false,
            ToolbarAction::List(NodeKind::BulletList),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-numbered-list",
            "1.",
            "Numbered list",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::OrderedList)),
            false,
            ToolbarAction::List(NodeKind::OrderedList),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-task-list",
            "☐",
            "Task list",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::TaskList)),
            false,
            ToolbarAction::List(NodeKind::TaskList),
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-blockquote",
            "❞",
            "Blockquote",
            block_path
                .as_deref()
                .is_some_and(|path| has_ancestor(&view.doc, path, NodeKind::Blockquote)),
            false,
            ToolbarAction::Blockquote,
            cx,
        ))
        .child(toolbar_separator())
        .child(toolbar_button(
            "notes-toolbar-divider",
            "—",
            "Insert divider",
            false,
            false,
            ToolbarAction::Divider,
            cx,
        ))
        .child(toolbar_button(
            "notes-toolbar-table",
            "▦",
            "Insert 3×3 table",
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
    toolbar = toolbar.child(toolbar_separator()).child(toolbar_button(
        "notes-toolbar-save",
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

fn render_slash_menu(view: &NotesView, cx: &mut Context<NotesView>) -> AnyElement {
    let Some(menu) = &view.slash_menu else {
        return div().into_any();
    };
    let matches = slash_commands(&menu.query);
    let mut list = div()
        .id("notes-slash-menu")
        .debug_selector(|| "notes-slash-menu".to_owned())
        .absolute()
        .top(px(44.0))
        .left_3()
        .w(px(280.0))
        .max_h(px(320.0))
        .flex()
        .flex_col()
        .gap_1()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(theme().overlay(0.16))
        .bg(theme().surface)
        .shadow_md();
    if matches.is_empty() {
        list = list.child(
            div()
                .px_2()
                .py_2()
                .text_sm()
                .text_color(theme().muted)
                .child("No matching commands"),
        );
    } else {
        for (index, command) in matches.into_iter().enumerate() {
            let selected = index == menu.selected;
            list = list.child(
                div()
                    .id(format!("slash-command-{}", command.name))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(if selected {
                        theme().overlay(0.12)
                    } else {
                        theme().overlay(0.0)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_slash_command(command.kind, cx);
                        window.focus(&this.focus, cx);
                        window.notify_text_input_changed(&this.focus);
                        window.notify_text_selection_changed(&this.focus);
                    }))
                    .child(
                        div()
                            .w(px(72.0))
                            .flex_none()
                            .font_family("monospace")
                            .text_sm()
                            .child(format!("/{}", command.name)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(div().text_sm().child(command.label))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme().muted)
                                    .child(command.description),
                            ),
                    ),
            );
        }
    }
    list.into_any()
}

impl Render for NotesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.mouse_geometry.borrow_mut().clear();
        let cursor_block = resolve(&self.doc, self.cursor).and_then(|r| r.block_path());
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
        let mut column = div().flex().flex_col().gap_2().w_full();
        if let Some(max_w) = self.reading_width.px() {
            column = column.max_w(px(max_w)).mx_auto();
        }
        for (i, child) in self.doc.root.content.clone().iter().enumerate() {
            column = column.child(render_block(child, &[i], cursor_block.as_deref(), cx));
        }
        body = body.child(column);
        body = body.child(
            div()
                .id("notes-append-area")
                .debug_selector(|| "notes-append-area".to_owned())
                .w_full()
                .flex_1()
                .min_h(px(24.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        this.place_cursor_below_content(window, cx);
                    }),
                ),
        );

        div()
            .id("notes-editor-shell")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme().text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if ks.key == "tab" && this.move_table_cell(!ks.modifiers.shift, cx) {
                    cx.stop_propagation();
                    window.notify_text_input_changed(&this.focus);
                    window.notify_text_selection_changed(&this.focus);
                    return;
                }
                if this.slash_menu.is_some() && !modified {
                    match ks.key.as_str() {
                        "up" => {
                            this.move_slash_selection(-1);
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        "down" => {
                            this.move_slash_selection(1);
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        "escape" => {
                            this.slash_menu = None;
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        "enter" => {
                            let selected = this.slash_menu.as_ref().and_then(|menu| {
                                slash_commands(&menu.query).get(menu.selected).copied()
                            });
                            if let Some(command) = selected {
                                this.execute_slash_command(command.kind, cx);
                                window.notify_text_input_changed(&this.focus);
                                window.notify_text_selection_changed(&this.focus);
                                cx.stop_propagation();
                                return;
                            }
                            this.slash_menu = None;
                        }
                        "left" | "right" | "home" | "end" => this.slash_menu = None,
                        _ => {}
                    }
                }
                if ks.key == "escape" && !modified && this.focus_mode {
                    this.focus_mode = false;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // Ctrl+Shift+F toggles focus mode here (the focused
                // editor's IME handler intercepts the key before it can
                // bubble to the app-level binding, which covers the
                // workspace search field and other surfaces).
                if modified && ks.modifiers.shift && ks.key == "f" {
                    this.focus_mode = !this.focus_mode;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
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
                                window.notify_text_input_changed(&this.focus);
                            }
                            window.notify_text_selection_changed(&this.focus);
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
                    _ => {}
                }
                window.notify_text_input_changed(&this.focus);
                window.notify_text_selection_changed(&this.focus);
            }))
            .child(render_toolbar(self, cx))
            .child(render_slash_menu(self, cx))
            .child(body)
    }
}

fn inline_render(
    node: &Node,
    is_cursor_block: bool,
    path: &[usize],
    entity: gpui::Entity<NotesView>,
    cx: &mut Context<NotesView>,
) -> AnyElement {
    let path_key = path
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("-");
    let content = if is_cursor_block {
        let text = super::block_text(node);
        let reserve = if text.is_empty() {
            div().w_full().h(px(18.0)).into_any()
        } else {
            div().w_full().child(text).into_any()
        };
        div()
            .relative()
            .w_full()
            .child(div().w_full().opacity(0.0).child(reserve))
            .child(div().absolute().inset_0().child(EditorTextElement {
                view: entity.clone(),
                path: path.to_vec(),
                active: true,
            }))
            .into_any()
    } else {
        let mut row = div().flex().flex_wrap();
        for child in &node.content {
            row = row.child(inline_node(child));
        }
        div()
            .relative()
            .w_full()
            .child(row)
            .child(div().absolute().inset_0().child(EditorTextElement {
                view: entity.clone(),
                path: path.to_vec(),
                active: false,
            }))
            .into_any()
    };

    let element_id = if is_cursor_block {
        format!("active-note-block-{path_key}")
    } else {
        format!("note-block-{path_key}")
    };
    let down_path = path.to_vec();
    let move_path = path.to_vec();
    let debug_id = element_id.clone();
    div()
        .id(element_id)
        .debug_selector(move || debug_id.clone())
        .relative()
        .w_full()
        .child(content)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if let Some(cursor) = this.set_cursor_from_mouse(event.position, &down_path) {
                    this.cursor = cursor;
                    this.anchor = Some(cursor);
                    this.mouse_selecting = true;
                    this.desired_x = None;
                    window.focus(&this.focus, cx);
                    window.notify_text_selection_changed(&this.focus);
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                if this.mouse_selecting
                    && let Some(cursor) = this.set_cursor_from_mouse(event.position, &move_path)
                {
                    this.cursor = cursor;
                    window.notify_text_selection_changed(&this.focus);
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.mouse_selecting = false;
                if this.anchor == Some(this.cursor) {
                    this.anchor = None;
                }
                cx.notify();
            }),
        )
        .into_any()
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

pub(super) fn palette_mark_color(key: &str) -> Option<gpui::Hsla> {
    match key {
        "red" => Some(theme().mark_red),
        "green" => Some(theme().mark_green),
        "blue" => Some(theme().mark_blue),
        "yellow" => Some(theme().mark_yellow),
        _ => None,
    }
}

fn render_block(
    node: &Node,
    path: &[usize],
    cursor_block: Option<&[usize]>,
    cx: &mut Context<NotesView>,
) -> AnyElement {
    let is_cursor = cursor_block == Some(path);
    match &node.kind {
        NodeKind::Paragraph => inline_render(node, is_cursor, path, cx.entity(), cx),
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
            d.child(inline_render(node, is_cursor, path, cx.entity(), cx))
                .into_any()
        }
        NodeKind::CodeBlock => div()
            .p_2()
            .bg(theme().overlay(0.08))
            .font_family("monospace")
            .child(inline_render(node, is_cursor, path, cx.entity(), cx))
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
                col = col.child(render_block(child, &p, cursor_block, cx));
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
                    content_col = content_col.child(render_block(child, &cp, cursor_block, cx));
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
                col = col.child(render_block(child, &p, cursor_block, cx));
            }
            col.into_any()
        }
        NodeKind::Table => {
            let mut grid = div()
                .id(format!("notes-table-{}", node.id().unwrap_or("table")))
                .min_w(px(420.0))
                .flex()
                .flex_col()
                .rounded_md()
                .border_1()
                .border_color(theme().overlay(0.16))
                .overflow_hidden();
            for (i, row) in node.content.iter().enumerate() {
                let mut row_path = path.to_vec();
                row_path.push(i);
                let is_header = row.kind == NodeKind::TableHeader;
                let mut row_el = div()
                    .flex()
                    .w_full()
                    .border_b_1()
                    .border_color(theme().overlay(0.12));
                for (j, cell) in row.content.iter().enumerate() {
                    let mut cp = row_path.clone();
                    cp.push(j);
                    let active = cursor_block.is_some_and(|active| active.starts_with(&cp));
                    let mut cell_el = div()
                        .flex_1()
                        .min_w(px(140.0))
                        .min_h(px(48.0))
                        .p_2()
                        .border_r_1()
                        .border_color(theme().overlay(0.12))
                        .bg(if active {
                            theme().overlay(0.10)
                        } else if is_header {
                            theme().overlay(0.09)
                        } else if i % 2 == 0 {
                            theme().overlay(0.025)
                        } else {
                            theme().overlay(0.0)
                        });
                    if active {
                        cell_el = cell_el.border_l_1().border_color(theme().check_on_border);
                    }
                    if is_header {
                        cell_el = cell_el.font_weight(gpui::FontWeight::BOLD);
                    }
                    let mut content = div()
                        .w_full()
                        .min_h(px(28.0))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_1();
                    for (k, child) in cell.content.iter().enumerate() {
                        let mut cell_block_path = cp.clone();
                        cell_block_path.push(k);
                        content =
                            content.child(render_block(child, &cell_block_path, cursor_block, cx));
                    }
                    cell_el = cell_el.child(content);
                    row_el = row_el.child(cell_el);
                }
                grid = grid.child(row_el);
            }
            div()
                .id(format!(
                    "notes-table-scroll-{}",
                    node.id().unwrap_or("table")
                ))
                .debug_selector(|| "notes-table-scroll".to_owned())
                .w_full()
                .overflow_x_scroll()
                .child(grid)
                .into_any()
        }
        NodeKind::TableRow | NodeKind::TableHeader | NodeKind::TableCell => {
            let mut col = div().flex().flex_col().gap_1();
            for (i, child) in node.content.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                col = col.child(render_block(child, &p, cursor_block, cx));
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
                col = col.child(render_block(child, &p, cursor_block, cx));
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, point};

    #[gpui::test]
    fn toolbar_mark_action_preserves_selection_and_supports_undo(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("hello")];
        doc.normalize_ids().unwrap();
        let view = cx.new(|cx| NotesView::new(doc, None, None, None, 0, cx));

        view.update(cx, |view, cx| {
            view.anchor = Some(2);
            view.cursor = 5;
            view.apply_toolbar_action(ToolbarAction::Mark(Mark::new("strong")), cx);
        });
        let (marked, selection, can_undo) = view.read_with(cx, |view, _| {
            let units = hippo_notes::step::flatten_inline(&view.doc.root.content[0]);
            (
                units[..3].iter().all(
                    |unit| matches!(unit, hippo_notes::step::Unit::Ch(_, marks) if marks.contains(&Mark::new("strong"))),
                ),
                view.sel(),
                view.history.can_undo(),
            )
        });
        assert!(marked);
        assert_eq!(selection, Selection::Text { anchor: 2, head: 5 });
        assert!(can_undo);

        view.update(cx, |view, cx| {
            view.apply_toolbar_action(ToolbarAction::Undo, cx);
        });
        let (unmarked, selection, can_redo) = view.read_with(cx, |view, _| {
            let units = hippo_notes::step::flatten_inline(&view.doc.root.content[0]);
            (
                units.iter().all(
                    |unit| matches!(unit, hippo_notes::step::Unit::Ch(_, marks) if !marks.contains(&Mark::new("strong"))),
                ),
                view.sel(),
                view.history.can_redo(),
            )
        });
        assert!(unmarked);
        assert_eq!(selection, Selection::Text { anchor: 2, head: 5 });
        assert!(can_redo);
    }

    #[gpui::test]
    fn slash_command_filters_executes_and_undo_restores_invocation(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("")];
        doc.normalize_ids().unwrap();
        let view = cx.new(|cx| NotesView::new(doc, None, None, None, 0, cx));

        view.update(cx, |view, cx| {
            view.cursor = 2;
            let selection = view.sel();
            let edit = view.insert_text_at_selection(&selection, "/h2", false);
            view.after_edit(edit, true, cx);
        });
        view.read_with(cx, |view, _| {
            let menu = view.slash_menu.as_ref().expect("slash command menu opens");
            assert_eq!(menu.query, "h2");
            assert_eq!(slash_commands(&menu.query).len(), 1);
        });

        view.update(cx, |view, cx| {
            view.execute_slash_command(SlashCommandKind::Heading(2), cx);
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[0].kind, NodeKind::Heading);
            assert_eq!(view.doc.root.content[0].plain_text(), "");
            assert!(view.slash_menu.is_none());
            assert!(view.history.can_undo());
        });

        view.update(cx, |view, _cx| {
            let (changed, selection) = view.history.undo_with_selection(&mut view.doc).unwrap();
            assert!(changed);
            view.set_selection(selection.unwrap());
            view.refresh_slash_menu();
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[0].kind, NodeKind::Paragraph);
            assert_eq!(view.doc.root.content[0].plain_text(), "/h2");
            assert_eq!(
                view.slash_menu.as_ref().map(|menu| menu.query.as_str()),
                Some("h2")
            );
        });
    }

    #[gpui::test]
    fn slash_menu_supports_keyboard_navigation_and_execution(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("")];
        doc.normalize_ids().unwrap();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesView::new(doc, None, None, None, 0, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        cx.simulate_input("/");
        assert!(cx.debug_bounds("notes-slash-menu").is_some());
        cx.simulate_keystrokes("down");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[0].kind, NodeKind::Heading);
            assert_eq!(
                view.doc.root.content[0].attrs.get("level"),
                Some(&AttrValue::Int(1))
            );
            assert_eq!(view.doc.root.content[0].plain_text(), "");
            assert!(view.slash_menu.is_none());
        });
    }

    #[gpui::test]
    fn table_tab_moves_between_cells_and_adds_a_row_at_the_end(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        commands::insert_table(&mut doc, &Selection::cursor(2)).unwrap();
        let end_cell = path_open_pos(&doc, &[1, 2, 2, 0]).unwrap() + 1;
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let mut view = NotesView::new(doc, None, None, None, 0, cx);
            view.cursor = end_cell;
            window.focus(&view.focus_handle(), cx);
            view
        });

        assert!(cx.debug_bounds("notes-table-scroll").is_some());
        cx.simulate_keystrokes("tab");
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[1].content.len(), 4);
            assert_eq!(
                resolve(&view.doc, view.cursor).unwrap().block_path(),
                Some(vec![1, 3, 0, 0])
            );
        });
        cx.simulate_input("next row");
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.doc.root.content[1].content[3].content[0].content[0].plain_text(),
                "next row"
            );
        });
    }

    #[gpui::test]
    fn table_toolbar_controls_insert_a_row(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        commands::insert_table(&mut doc, &Selection::cursor(2)).unwrap();
        let cell = path_open_pos(&doc, &[1, 1, 1, 0]).unwrap() + 1;
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let mut view = NotesView::new(doc, None, None, None, 0, cx);
            view.cursor = cell;
            window.focus(&view.focus_handle(), cx);
            view
        });

        view.read_with(cx, |view, _| {
            assert_eq!(
                resolve(&view.doc, view.cursor).unwrap().block_path(),
                Some(vec![1, 1, 1, 0])
            );
        });
        let bounds = cx
            .debug_bounds("notes-toolbar-add-row")
            .expect("table controls are visible when editing a cell");
        cx.simulate_click(
            point(bounds.left() + px(12.0), bounds.top() + px(12.0)),
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[1].content.len(), 4);
            assert_eq!(
                resolve(&view.doc, view.cursor).unwrap().block_path(),
                Some(vec![1, 2, 1, 0])
            );
        });
    }

    #[gpui::test]
    fn clicking_an_inactive_note_line_places_cursor_at_hit_position(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        doc.root.content = vec![
            Node::paragraph("First line"),
            Node::paragraph("Second line"),
        ];
        doc.normalize_ids().unwrap();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesView::new(doc, None, None, None, 0, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        let line_bounds = cx
            .debug_bounds("note-block-1")
            .expect("inactive note line has a hit-test target");
        cx.simulate_click(
            point(line_bounds.left() + px(32.0), line_bounds.top() + px(10.0)),
            Modifiers::default(),
        );
        let insertion_index = view.read_with(cx, |view, _| {
            assert_eq!(
                resolve(&view.doc, view.cursor)
                    .unwrap()
                    .block_path()
                    .as_deref(),
                Some(&[1][..])
            );
            let start = path_open_pos(&view.doc, &[1]).unwrap() + 1;
            let local = view.cursor - start;
            assert!(local > 0 && local < "Second line".chars().count());
            local
        });

        cx.simulate_input("X");
        view.read_with(cx, |view, _| {
            let mut expected = "Second line".chars().collect::<Vec<_>>();
            expected.insert(insertion_index, 'X');
            assert_eq!(
                view.doc.root.content[1].plain_text(),
                expected.into_iter().collect::<String>()
            );
        });
    }

    #[gpui::test]
    fn dragging_across_note_lines_extends_selection(cx: &mut TestAppContext) {
        let mut doc = Document::empty();
        doc.root.content = vec![
            Node::paragraph("First line"),
            Node::paragraph("Second line"),
        ];
        doc.normalize_ids().unwrap();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesView::new(doc, None, None, None, 0, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        let first = cx
            .debug_bounds("active-note-block-0")
            .expect("first line bounds");
        let second = cx.debug_bounds("note-block-1").expect("second line bounds");
        cx.simulate_mouse_down(
            point(first.left() + px(30.0), first.top() + px(10.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(
            point(second.left() + px(45.0), second.top() + px(10.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(second.left() + px(45.0), second.top() + px(10.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| {
            let cursor_path = resolve(&view.doc, view.cursor)
                .unwrap()
                .block_path()
                .expect("cursor in a block");
            assert_eq!(cursor_path, vec![1], "drag end lands in the second line");
            let anchor = view.anchor.expect("drag keeps the anchor");
            assert_eq!(
                resolve(&view.doc, anchor).unwrap().block_path(),
                Some(vec![0]),
                "anchor stays in the first line"
            );
            assert!(view.cursor > anchor, "selection spans both lines");
        });
    }

    #[gpui::test]
    fn reading_width_and_focus_toolbar_actions(cx: &mut TestAppContext) {
        use super::super::ReadingWidth;

        assert_eq!(
            ReadingWidth::from_setting("bogus"),
            ReadingWidth::Comfortable
        );
        assert_eq!(ReadingWidth::Comfortable.px(), Some(896.0));
        assert_eq!(ReadingWidth::Wide.px(), Some(1152.0));
        assert_eq!(ReadingWidth::Full.px(), None);

        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("A line of reading width")];
        doc.normalize_ids().unwrap();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesView::new(doc, None, None, None, 0, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.reading_width, ReadingWidth::Comfortable);
            assert!(!view.focus_mode());
        });
        view.update(cx, |view, cx| {
            view.apply_toolbar_action(ToolbarAction::ReadingWidth(ReadingWidth::Full), cx);
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.reading_width, ReadingWidth::Full);
        });
        view.update(cx, |view, cx| {
            view.apply_toolbar_action(ToolbarAction::FocusToggle, cx);
        });
        view.read_with(cx, |view, _| assert!(view.focus_mode()));
        view.update(cx, |view, cx| {
            view.apply_toolbar_action(ToolbarAction::FocusToggle, cx);
        });
        view.read_with(cx, |view, _| assert!(!view.focus_mode()));
    }

    #[gpui::test]
    fn clicking_below_note_content_appends_and_focuses_one_blank_paragraph(
        cx: &mut TestAppContext,
    ) {
        let mut doc = Document::empty();
        doc.root.content = vec![Node::paragraph("Last line")];
        doc.normalize_ids().unwrap();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let view = NotesView::new(doc, None, None, None, 0, cx);
            window.focus(&view.focus_handle(), cx);
            view
        });

        let below_content = cx
            .debug_bounds("notes-append-area")
            .expect("an editable area follows note content");
        cx.simulate_click(
            point(
                below_content.left() + px(20.0),
                below_content.top() + px(12.0),
            ),
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content.len(), 2);
            assert_eq!(view.doc.root.content[1].plain_text(), "");
            assert_eq!(
                resolve(&view.doc, view.cursor).unwrap().block_path(),
                Some(vec![1])
            );
            assert!(view.history.can_undo());
        });

        let below_new_paragraph = cx
            .debug_bounds("notes-append-area")
            .expect("append area remains after the new paragraph");
        cx.simulate_click(
            point(
                below_new_paragraph.left() + px(20.0),
                below_new_paragraph.top() + px(12.0),
            ),
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| assert_eq!(view.doc.root.content.len(), 2));
        cx.simulate_input("continued");
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[1].plain_text(), "continued");
        });
        view.update(cx, |view, _| {
            for _ in 0..2 {
                let (changed, selection) = view.history.undo_with_selection(&mut view.doc).unwrap();
                assert!(changed);
                if let Some(selection) = selection {
                    view.set_selection(selection);
                }
            }
            assert_eq!(view.doc.root.content.len(), 1);
        });
    }
}
