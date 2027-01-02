use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FontStyle, FontWeight, GlobalElementId, InspectorElementId, LayoutId, Pixels, Point,
    SharedString, StrikethroughStyle, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, fill, point, px, relative, size,
};
use hippo_notes::doc::{AttrValue, Node};
use hippo_notes::position::{node_at, path_open_pos, resolve};
use hippo_notes::selection::Selection;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use super::{NotesView, block_text};

#[derive(Clone)]
pub(super) struct EditorGeometry {
    pub bounds: Bounds<Pixels>,
    pub block_start: usize,
    pub text: String,
    positions: Vec<Point<Pixels>>,
    line_height: Pixels,
}

impl EditorGeometry {
    fn char_for_point(&self, point: Point<Pixels>) -> usize {
        let x = point.x - self.bounds.left();
        let y = point.y - self.bounds.top();
        self.positions
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (f32::from(a.x - x)).powi(2) + (f32::from(a.y - y)).powi(2);
                let db = (f32::from(b.x - x)).powi(2) + (f32::from(b.y - y)).powi(2);
                da.total_cmp(&db)
            })
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    fn utf16_to_char(&self, offset: usize) -> usize {
        char_index_from_utf16(&self.text, offset)
    }

    pub fn vertical_target(
        &self,
        current: usize,
        delta: i32,
        desired_x: Option<Pixels>,
    ) -> Option<(usize, Pixels)> {
        let current = *self.positions.get(current)?;
        let target_y = current.y + self.line_height * delta as f32;
        let desired_x = desired_x.unwrap_or(current.x);
        self.text
            .grapheme_indices(true)
            .map(|(byte, _)| self.text[..byte].chars().count())
            .chain(std::iter::once(self.text.chars().count()))
            .filter_map(|index| self.positions.get(index).map(|pos| (index, *pos)))
            .filter(|(_, position)| {
                (f32::from(position.y - target_y)).abs() < f32::from(self.line_height) / 2.0
            })
            .min_by(|(_, a), (_, b)| {
                f32::from(a.x - desired_x)
                    .abs()
                    .total_cmp(&f32::from(b.x - desired_x).abs())
            })
            .map(|(index, _)| (index, desired_x))
    }

    fn range_bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let start = range.start.min(self.positions.len().saturating_sub(1));
        let end = range.end.min(self.positions.len().saturating_sub(1));
        let a = *self.positions.get(start)?;
        let b = *self.positions.get(end)?;
        let left = a.x.min(b.x);
        let top = a.y.min(b.y);
        let width = (a.x - b.x).abs().max(px(1.0));
        let height = (a.y - b.y).abs() + self.line_height;
        Some(Bounds::new(
            point(self.bounds.left() + left, self.bounds.top() + top),
            size(width, height),
        ))
    }

    fn selection_bounds(&self, range_utf16: Range<usize>) -> Vec<Bounds<Pixels>> {
        let range = self.utf16_to_char(range_utf16.start)..self.utf16_to_char(range_utf16.end);
        if range.is_empty() {
            return self.range_bounds(range).into_iter().collect();
        }
        let mut fragments = Vec::new();
        let mut start = range.start.min(self.positions.len().saturating_sub(1));
        let end = range.end.min(self.positions.len().saturating_sub(1));
        while start < end {
            let line_y = self.positions[start].y;
            let mut last = start + 1;
            while last < end && self.positions[last].y == line_y {
                last += 1;
            }
            if let Some(bounds) = self.range_bounds(start..last) {
                fragments.push(bounds);
            }
            start = last;
        }
        fragments
    }
}

fn char_index_from_utf16(text: &str, offset: usize) -> usize {
    let mut consumed = 0;
    for (index, ch) in text.chars().enumerate() {
        let next = consumed + ch.len_utf16();
        if offset < next {
            return index;
        }
        consumed = next;
    }
    text.chars().count()
}

fn utf16_offset(text: &str, char_index: usize) -> usize {
    text.chars().take(char_index).map(char::len_utf16).sum()
}

fn utf16_range_to_chars(text: &str, range: Range<usize>) -> Range<usize> {
    char_index_from_utf16(text, range.start)..char_index_from_utf16(text, range.end)
}

fn block_at_path<'a>(view: &'a NotesView, path: &[usize]) -> Option<(usize, &'a Node)> {
    let block = node_at(&view.doc, path)?;
    let start = path_open_pos(&view.doc, path)? + 1;
    Some((start, block))
}

fn active_block(view: &NotesView) -> Option<(Vec<usize>, usize, &Node)> {
    let resolved = resolve(&view.doc, view.cursor)?;
    let path = resolved.block_path()?;
    let (start, block) = block_at_path(view, &path)?;
    Some((path, start, block))
}

fn local_selection_range(view: &NotesView, block_start: usize, block_len: usize) -> Range<usize> {
    match view.sel() {
        Selection::Text { anchor, head } => {
            let anchor = anchor.saturating_sub(block_start).min(block_len);
            let head = head.saturating_sub(block_start).min(block_len);
            anchor.min(head)..anchor.max(head)
        }
        _ => {
            let local = view.cursor.saturating_sub(block_start).min(block_len);
            local..local
        }
    }
}

fn mark_run(
    style: &gpui::TextStyle,
    marks: &[hippo_notes::Mark],
    selected: bool,
    len: usize,
) -> TextRun {
    let mut run = style.to_run(len);
    for mark in marks {
        match mark.kind.as_str() {
            "strong" => run.font.weight = FontWeight(700.0),
            "em" => run.font.style = FontStyle::Italic,
            "code" => run.font.family = "monospace".into(),
            "underline" | "link" => {
                run.underline = Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(run.color),
                    wavy: false,
                });
            }
            "strike" => {
                run.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(run.color),
                });
            }
            "textColor" => {
                if let Some(color) = mark.attrs.get("color").and_then(|value| match value {
                    AttrValue::Str(key) => super::render::palette_mark_color(key),
                    _ => None,
                }) {
                    run.color = color;
                }
            }
            "highlight" => {
                run.background_color = Some(
                    mark.attrs
                        .get("color")
                        .and_then(|value| match value {
                            AttrValue::Str(key) => super::render::palette_mark_color(key),
                            _ => None,
                        })
                        .unwrap_or_else(|| crate::theme().mark_yellow),
                );
            }
            _ => {}
        }
    }
    if selected {
        run.background_color = Some(crate::theme().sel_done);
    }
    run
}

fn append_run(runs: &mut Vec<TextRun>, run: TextRun) {
    if let Some(last) = runs.last_mut()
        && last.font == run.font
        && last.color == run.color
        && last.background_color == run.background_color
        && last.underline == run.underline
        && last.strikethrough == run.strikethrough
    {
        last.len += run.len;
    } else {
        runs.push(run);
    }
}

pub(super) struct EditorTextElement {
    pub view: Entity<NotesView>,
    pub path: Vec<usize>,
    pub active: bool,
}

pub(super) struct EditorTextPrepaint {
    lines: Vec<gpui::WrappedLine>,
    line_height: Pixels,
    caret: Option<Point<Pixels>>,
    color: gpui::Hsla,
}

impl IntoElement for EditorTextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for EditorTextElement {
    type RequestLayoutState = ();
    type PrepaintState = EditorTextPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.view.read(cx);
        let Some((block_start, block)) = block_at_path(editor, &self.path) else {
            return EditorTextPrepaint {
                lines: Vec::new(),
                line_height: window.line_height(),
                caret: None,
                color: window.text_style().color,
            };
        };
        let units = hippo_notes::step::flatten_inline(block);
        let text = block_text(block);
        let mut runs = Vec::new();
        let text_style = window.text_style();
        let selection = if self.active {
            editor
                .anchor
                .map(|anchor| anchor.min(editor.cursor)..anchor.max(editor.cursor))
        } else {
            None
        };
        let mut byte_offset = 0;
        let mut char_offsets = vec![0];
        for (index, unit) in units.iter().enumerate() {
            let (ch, marks) = match unit {
                hippo_notes::step::Unit::Ch(ch, marks) => (*ch, marks.as_slice()),
                hippo_notes::step::Unit::Leaf(_) => ('\u{fffc}', &[][..]),
            };
            byte_offset += ch.len_utf8();
            char_offsets.push(byte_offset);
            let selected = selection
                .as_ref()
                .is_some_and(|range| range.contains(&(block_start + index)));
            append_run(
                &mut runs,
                mark_run(&text_style, marks, selected, ch.len_utf8()),
            );
        }
        let shape_text: SharedString = if text.is_empty() {
            " ".into()
        } else {
            text.clone().into()
        };
        if runs.is_empty() {
            runs.push(text_style.to_run(shape_text.len()));
        }
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let shaped = window
            .text_system()
            .shape_text(shape_text, font_size, &runs, Some(bounds.size.width), None)
            .expect("notes block text must shape");
        let lines: Vec<_> = shaped.into_iter().collect();
        let line_height = window.line_height();
        let positions = text_positions(&lines, &char_offsets, line_height);
        let cursor_char = editor
            .cursor
            .saturating_sub(block_start)
            .min(positions.len().saturating_sub(1));
        let cache_text = text.clone();
        let geometry = EditorGeometry {
            bounds,
            block_start,
            text: cache_text,
            positions: positions.clone(),
            line_height,
        };
        editor
            .mouse_geometry
            .borrow_mut()
            .insert(self.path.clone(), geometry.clone());
        if self.active {
            *editor.layout_cache.borrow_mut() = Some(geometry);
        }
        let caret = positions.get(cursor_char).copied();
        EditorTextPrepaint {
            lines,
            line_height,
            caret,
            color: window.text_style().color,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.active {
            return;
        }
        let focus = self.view.read(cx).focus_handle();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        let mut y = bounds.top();
        for line in &prepaint.lines {
            let origin = point(bounds.left(), y);
            line.paint_background(
                origin,
                prepaint.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            )
            .expect("notes block background must paint");
            line.paint(
                origin,
                prepaint.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            )
            .expect("notes block text must paint");
            y += line.size(prepaint.line_height).height;
        }
        if focus.is_focused(window)
            && let Some(caret) = prepaint.caret
        {
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + caret.x, bounds.top() + caret.y),
                    size(px(1.2), prepaint.line_height),
                ),
                prepaint.color,
            ));
        }
    }
}

fn text_positions(
    lines: &[gpui::WrappedLine],
    char_offsets: &[usize],
    line_height: Pixels,
) -> Vec<Point<Pixels>> {
    let mut starts = Vec::with_capacity(lines.len());
    let mut offset = 0;
    let mut y = Pixels::ZERO;
    for (index, line) in lines.iter().enumerate() {
        starts.push((offset, y));
        offset += line.text.len();
        if index + 1 < lines.len() {
            offset += 1;
        }
        y += line.size(line_height).height;
    }
    char_offsets
        .iter()
        .map(|byte| {
            for (index, (start, y)) in starts.iter().copied().enumerate() {
                let line = &lines[index];
                let end = start + line.text.len();
                if *byte <= end || index + 1 == lines.len() {
                    let local = byte.saturating_sub(start).min(line.text.len());
                    let pos = line
                        .position_for_index(local, line_height)
                        .unwrap_or_else(|| point(line.width(), Pixels::ZERO));
                    return point(pos.x, y + pos.y);
                }
            }
            point(Pixels::ZERO, Pixels::ZERO)
        })
        .collect()
}

impl EntityInputHandler for NotesView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (_, _, block) = active_block(self)?;
        let text = block_text(block);
        let range = utf16_range_to_chars(&text, range_utf16);
        adjusted_range.replace(utf16_offset(&text, range.start)..utf16_offset(&text, range.end));
        Some(
            text.chars()
                .skip(range.start)
                .take(range.end - range.start)
                .collect(),
        )
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (_, start, block) = active_block(self)?;
        let text = block_text(block);
        let anchor = self.anchor.unwrap_or(self.cursor).saturating_sub(start);
        let head = self.cursor.saturating_sub(start);
        let lo = utf16_offset(&text, anchor.min(text.chars().count()));
        let hi = utf16_offset(&text, head.min(text.chars().count()));
        Some(UTF16Selection {
            range: lo.min(hi)..lo.max(hi),
            reversed: head < anchor,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range.clone()
    }

    fn unmark_text(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_range(range_utf16, text, window, cx, true);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, start, block)) = active_block(self) else {
            return;
        };
        let current_text = block_text(block);
        let replace_range = range_utf16
            .map(|range| utf16_range_to_chars(&current_text, range))
            .unwrap_or_else(|| local_selection_range(self, start, current_text.chars().count()));
        let marked_start = utf16_offset(&current_text, replace_range.start);
        let inserted_len = new_text.encode_utf16().count();
        self.replace_text_range(
            Some(
                marked_start
                    ..marked_start + utf16_offset(&current_text, replace_range.end) - marked_start,
            ),
            new_text,
            window,
            cx,
            false,
        );
        self.marked_range = Some(marked_start..marked_start + inserted_len);
        if let Some(selected) = new_selected_range_utf16 {
            self.set_selected_text_range(
                marked_start + selected.start..marked_start + selected.end,
                window,
                cx,
            );
        }
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cache = self.layout_cache.borrow();
        let geometry = cache.as_ref()?;
        let start = geometry.utf16_to_char(range_utf16.start);
        let end = geometry.utf16_to_char(range_utf16.end);
        geometry.range_bounds(start..end)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.layout_cache
            .borrow()
            .as_ref()
            .map(|geometry| geometry.selection_bounds(range_utf16))
            .unwrap_or_default()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let cache = self.layout_cache.borrow();
        let geometry = cache.as_ref()?;
        let char_index = geometry.char_for_point(point);
        Some(utf16_offset(&geometry.text, char_index))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, start, block)) = active_block(self) else {
            return;
        };
        let text = block_text(block);
        let range = utf16_range_to_chars(&text, range_utf16);
        self.set_selection(Selection::Text {
            anchor: start + range.start,
            head: start + range.end,
        });
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (_, _, block) = active_block(self)?;
        Some(block_text(block).encode_utf16().count())
    }
}

impl NotesView {
    fn replace_text_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        autoformat: bool,
    ) {
        let Some((_, start, block)) = active_block(self) else {
            return;
        };
        let block_text = block_text(block);
        let range = range_utf16
            .map(|range| utf16_range_to_chars(&block_text, range))
            .unwrap_or_else(|| local_selection_range(self, start, block_text.chars().count()));
        let selection = Selection::Text {
            anchor: start + range.start,
            head: start + range.end,
        };
        self.marked_range = None;
        let edit = self.insert_text_at_selection(&selection, text, autoformat);
        self.after_edit(edit, true, cx);
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
    }
}

impl NotesView {
    pub(super) fn set_cursor_from_mouse(
        &mut self,
        point: Point<Pixels>,
        path: &[usize],
    ) -> Option<usize> {
        let cache = self.mouse_geometry.borrow();
        let geometry = cache.get(path)?;
        Some(geometry.block_start + geometry.char_for_point(point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn utf16_ranges_round_trip_supplementary_characters() {
        let text = "a😀e\u{301}";
        assert_eq!(char_index_from_utf16(text, 0), 0);
        assert_eq!(char_index_from_utf16(text, 1), 1);
        assert_eq!(char_index_from_utf16(text, 2), 1);
        assert_eq!(char_index_from_utf16(text, 3), 2);
        assert_eq!(char_index_from_utf16(text, 5), 4);
        assert_eq!(utf16_offset(text, 2), 3);
        assert_eq!(utf16_range_to_chars(text, 1..3), 1..2);
    }

    #[test]
    fn vertical_navigation_keeps_the_preferred_horizontal_position() {
        let geometry = EditorGeometry {
            bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(30.0), px(40.0))),
            block_start: 1,
            text: "abcd".into(),
            positions: vec![
                point(px(0.0), px(0.0)),
                point(px(10.0), px(0.0)),
                point(px(20.0), px(0.0)),
                point(px(0.0), px(20.0)),
                point(px(10.0), px(20.0)),
            ],
            line_height: px(20.0),
        };
        let (down, desired_x) = geometry.vertical_target(2, 1, None).unwrap();
        assert_eq!(down, 4);
        assert_eq!(desired_x, px(20.0));
        assert_eq!(
            geometry.vertical_target(down, -1, Some(desired_x)),
            Some((2, px(20.0)))
        );
    }
}
