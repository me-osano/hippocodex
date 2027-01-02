use super::*;
use gpui::{Modifiers, TestAppContext, point};
use hippo_notes::Mark;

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
fn clicking_below_note_content_appends_and_focuses_one_blank_paragraph(cx: &mut TestAppContext) {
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
