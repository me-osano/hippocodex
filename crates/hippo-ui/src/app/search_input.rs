use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, GlobalElementId, InspectorElementId, KeyDownEvent, LayoutId, Pixels, Point,
    SharedString, Style, TextAlign, UTF16Selection, Window, fill, point, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use super::notes::NotesWorkspace;
use super::*;

#[derive(Clone)]
pub(super) struct SearchGeometry {
    bounds: Bounds<Pixels>,
    positions: Vec<Point<Pixels>>,
    line_height: Pixels,
}

impl SearchGeometry {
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

    fn range_bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let start = range.start.min(self.positions.len().saturating_sub(1));
        let end = range.end.min(self.positions.len().saturating_sub(1));
        let a = *self.positions.get(start)?;
        let b = *self.positions.get(end)?;
        Some(Bounds::new(
            point(
                self.bounds.left() + a.x.min(b.x),
                self.bounds.top() + a.y.min(b.y),
            ),
            size((a.x - b.x).abs().max(px(1.0)), self.line_height),
        ))
    }
}

pub(super) trait SearchInputModel: EntityInputHandler {
    fn search_value(&self) -> &str;
    fn set_search_value(&mut self, value: String);
    fn search_cursor(&self) -> usize;
    fn search_anchor(&self) -> Option<usize>;
    fn set_search_selection(&mut self, anchor: Option<usize>, head: usize);
    fn search_focus(&self) -> FocusHandle;
    fn search_marked_range(&self) -> Option<Range<usize>>;
    fn set_search_marked_range(&mut self, range: Option<Range<usize>>);
    fn search_geometry(&self) -> &Rc<RefCell<Option<SearchGeometry>>>;
    fn search_mouse_selecting(&self) -> bool;
    fn set_search_mouse_selecting(&mut self, selecting: bool);
    fn search_input_changed(&mut self, cx: &mut Context<Self>);
}

macro_rules! impl_search_input_handler {
    ($model:ty) => {
        impl EntityInputHandler for $model {
            fn text_for_range(
                &mut self,
                range_utf16: Range<usize>,
                adjusted_range: &mut Option<Range<usize>>,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<String> {
                let text = self.search_value();
                let range = utf16_range_to_chars(text, range_utf16);
                adjusted_range.replace(char_range_to_utf16(text, range.clone()));
                Some(text.chars().skip(range.start).take(range.len()).collect())
            }
            fn selected_text_range(
                &mut self,
                _ignore_disabled_input: bool,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<UTF16Selection> {
                let text = self.search_value();
                let anchor = self.search_anchor().unwrap_or_else(|| self.search_cursor());
                let head = self.search_cursor();
                Some(UTF16Selection {
                    range: char_to_utf16(text, anchor.min(head))
                        ..char_to_utf16(text, anchor.max(head)),
                    reversed: head < anchor,
                })
            }

            fn marked_text_range(
                &self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<Range<usize>> {
                self.search_marked_range()
            }

            fn unmark_text(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
                self.set_search_marked_range(None);
                let focus = self.search_focus();
                window.notify_text_input_changed(&focus);
            }

            fn replace_text_in_range(
                &mut self,
                range_utf16: Option<Range<usize>>,
                text: &str,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let current = self.search_value().to_owned();
                let range = range_utf16
                    .map(|range| utf16_range_to_chars(&current, range))
                    .unwrap_or_else(|| selected_chars(self));
                replace_search_text(self, range, text);
                self.set_search_marked_range(None);
                self.search_input_changed(cx);
                let focus = self.search_focus();
                window.notify_text_input_changed(&focus);
                window.notify_text_selection_changed(&focus);
            }

            fn replace_and_mark_text_in_range(
                &mut self,
                range_utf16: Option<Range<usize>>,
                new_text: &str,
                new_selected_range_utf16: Option<Range<usize>>,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let current = self.search_value().to_owned();
                let range = range_utf16
                    .map(|range| utf16_range_to_chars(&current, range))
                    .unwrap_or_else(|| selected_chars(self));
                let marked_start = char_to_utf16(&current, range.start);
                let inserted = one_line(new_text);
                replace_search_text(self, range, &inserted);
                let marked_end = marked_start + inserted.encode_utf16().count();
                self.set_search_marked_range(Some(marked_start..marked_end));
                if let Some(selected) = new_selected_range_utf16 {
                    let value = self.search_value().to_owned();
                    let start = char_for_utf16(&inserted, selected.start);
                    let end = char_for_utf16(&inserted, selected.end);
                    let base = char_for_utf16(&value, marked_start);
                    self.set_search_selection(Some(base + start), base + end);
                }
                self.search_input_changed(cx);
                let focus = self.search_focus();
                window.notify_text_input_changed(&focus);
                window.notify_text_selection_changed(&focus);
            }

            fn bounds_for_range(
                &mut self,
                range_utf16: Range<usize>,
                _element_bounds: Bounds<Pixels>,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<Bounds<Pixels>> {
                let range = utf16_range_to_chars(self.search_value(), range_utf16);
                self.search_geometry()
                    .borrow()
                    .as_ref()?
                    .range_bounds(range)
            }

            fn selection_bounds_for_range(
                &mut self,
                range_utf16: Range<usize>,
                _element_bounds: Bounds<Pixels>,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Vec<Bounds<Pixels>> {
                self.bounds_for_range(range_utf16, Bounds::default(), _window, _cx)
                    .into_iter()
                    .collect()
            }

            fn character_index_for_point(
                &mut self,
                point: Point<Pixels>,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<usize> {
                let index = self
                    .search_geometry()
                    .borrow()
                    .as_ref()?
                    .char_for_point(point);
                Some(char_to_utf16(self.search_value(), index))
            }

            fn set_selected_text_range(
                &mut self,
                range_utf16: Range<usize>,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let range = utf16_range_to_chars(self.search_value(), range_utf16);
                self.set_search_selection(Some(range.start), range.end);
                self.search_input_changed(cx);
                window.notify_text_selection_changed(&self.search_focus());
            }

            fn text_length_utf16(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> Option<usize> {
                Some(self.search_value().encode_utf16().count())
            }
        }
    };
}

impl_search_input_handler!(AppView);
impl_search_input_handler!(NotesWorkspace);

fn selected_chars<M: SearchInputModel>(model: &M) -> Range<usize> {
    let head = model.search_cursor();
    let anchor = model.search_anchor().unwrap_or(head);
    anchor.min(head)..anchor.max(head)
}

fn replace_search_text<M: SearchInputModel>(model: &mut M, range: Range<usize>, insertion: &str) {
    let current = model.search_value();
    let start = char_to_byte(current, range.start);
    let end = char_to_byte(current, range.end);
    let insertion = one_line(insertion);
    let mut value = String::with_capacity(current.len() + insertion.len());
    value.push_str(&current[..start]);
    value.push_str(&insertion);
    value.push_str(&current[end..]);
    let cursor = range.start + insertion.chars().count();
    model.set_search_value(value);
    model.set_search_selection(None, cursor);
}

fn one_line(text: &str) -> String {
    text.chars()
        .filter(|ch| *ch != '\n' && *ch != '\r')
        .collect()
}

fn char_to_byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(byte, _)| byte)
}

fn char_to_utf16(text: &str, index: usize) -> usize {
    text.chars().take(index).map(char::len_utf16).sum()
}

fn char_for_utf16(text: &str, offset: usize) -> usize {
    let mut consumed = 0;
    for (index, ch) in text.chars().enumerate() {
        if offset < consumed + ch.len_utf16() {
            return index;
        }
        consumed += ch.len_utf16();
    }
    text.chars().count()
}

fn utf16_range_to_chars(text: &str, range: Range<usize>) -> Range<usize> {
    char_for_utf16(text, range.start)..char_for_utf16(text, range.end)
}

fn char_range_to_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    char_to_utf16(text, range.start)..char_to_utf16(text, range.end)
}

pub(super) fn handle_key_down<M: SearchInputModel>(
    model: &mut M,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<M>,
) {
    let focus = model.search_focus();
    if !focus.is_focused(window) {
        return;
    }
    let key = &event.keystroke;
    let modified = key.modifiers.control || key.modifiers.platform;
    let head = model.search_cursor();
    let selection = selected_chars(model);
    let extend = key.modifiers.shift;
    let mut handled = true;
    match key.key.as_str() {
        "a" if modified => {
            model.set_search_selection(Some(0), model.search_value().chars().count());
        }
        "left" | "right" => {
            let forward = key.key == "right";
            let next = if !extend && !selection.is_empty() {
                if forward {
                    selection.end
                } else {
                    selection.start
                }
            } else {
                adjacent_grapheme(model.search_value(), head, forward)
            };
            let anchor = if extend {
                model.search_anchor().or(Some(head))
            } else {
                None
            };
            model.set_search_selection(anchor, next);
        }
        "home" | "end" => {
            let next = if key.key == "home" {
                0
            } else {
                model.search_value().chars().count()
            };
            let anchor = if extend {
                model.search_anchor().or(Some(head))
            } else {
                None
            };
            model.set_search_selection(anchor, next);
        }
        "backspace" | "delete" => {
            let range = if selection.is_empty() {
                if key.key == "backspace" {
                    adjacent_grapheme(model.search_value(), head, false)..head
                } else {
                    head..adjacent_grapheme(model.search_value(), head, true)
                }
            } else {
                selection
            };
            if !range.is_empty() {
                replace_search_text(model, range, "");
                model.set_search_marked_range(None);
                model.search_input_changed(cx);
                window.notify_text_input_changed(&focus);
            }
        }
        "escape" => {
            if !model.search_value().is_empty() {
                let len = model.search_value().chars().count();
                replace_search_text(model, 0..len, "");
                model.set_search_marked_range(None);
                model.search_input_changed(cx);
                window.notify_text_input_changed(&focus);
            }
        }
        _ => handled = false,
    }
    if handled {
        cx.stop_propagation();
        window.notify_text_selection_changed(&focus);
        cx.notify();
    }
}

fn adjacent_grapheme(text: &str, cursor: usize, forward: bool) -> usize {
    let cursor = cursor.min(text.chars().count());
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(byte, _)| text[..byte].chars().count())
        .chain(std::iter::once(text.chars().count()))
        .collect();
    if forward {
        boundaries
            .into_iter()
            .find(|boundary| *boundary > cursor)
            .unwrap_or(cursor)
    } else {
        boundaries
            .into_iter()
            .rev()
            .find(|boundary| *boundary < cursor)
            .unwrap_or(cursor)
    }
}

pub(super) fn set_cursor_from_mouse<M: SearchInputModel>(
    model: &mut M,
    point: Point<Pixels>,
    extend: bool,
    window: &mut Window,
    cx: &mut Context<M>,
) {
    let Some(index) = model
        .search_geometry()
        .borrow()
        .as_ref()
        .map(|geometry| geometry.char_for_point(point))
    else {
        return;
    };
    let anchor = if extend {
        model.search_anchor().or(Some(model.search_cursor()))
    } else {
        None
    };
    model.set_search_selection(anchor, index);
    window.focus(&model.search_focus(), cx);
    window.notify_text_selection_changed(&model.search_focus());
    cx.notify();
}

pub(super) struct SearchInputElement<M: SearchInputModel> {
    view: Entity<M>,
    placeholder: SharedString,
}

impl<M: SearchInputModel> SearchInputElement<M> {
    pub(super) fn new(view: Entity<M>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            view,
            placeholder: placeholder.into(),
        }
    }
}

impl<M: SearchInputModel> IntoElement for SearchInputElement<M> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

pub(super) struct SearchInputPrepaint {
    line: gpui::WrappedLine,
    line_height: Pixels,
    caret: Point<Pixels>,
    color: gpui::Hsla,
}

impl<M: SearchInputModel> Element for SearchInputElement<M> {
    type RequestLayoutState = ();
    type PrepaintState = SearchInputPrepaint;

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
        let model = self.view.read(cx);
        let value = model.search_value().to_owned();
        let placeholder = value.is_empty();
        let display = if placeholder {
            self.placeholder.clone()
        } else {
            value.clone().into()
        };
        let text_style = window.text_style();
        let mut runs = Vec::new();
        if placeholder {
            let mut run = text_style.to_run(display.len());
            run.color = crate::theme().muted.into();
            runs.push(run);
        } else {
            let selection = selected_chars(model);
            let mut byte_offset = 0;
            for (index, ch) in value.chars().enumerate() {
                let mut run = text_style.to_run(ch.len_utf8());
                if selection.contains(&index) {
                    run.background_color = Some(crate::theme().sel_done);
                }
                byte_offset += ch.len_utf8();
                if let Some(last) = runs.last_mut()
                    && last.background_color == run.background_color
                {
                    last.len += run.len;
                } else {
                    runs.push(run);
                }
            }
            let _ = byte_offset;
        }
        if runs.is_empty() {
            runs.push(text_style.to_run(display.len()));
        }
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let display_line = window
            .text_system()
            .shape_text(display, font_size, &runs, None, None)
            .expect("search field text must shape")
            .into_iter()
            .next()
            .expect("search field should have one line");
        let value_for_shape: SharedString = if value.is_empty() {
            " ".into()
        } else {
            value.clone().into()
        };
        let value_run = text_style.to_run(value_for_shape.len());
        let value_line = window
            .text_system()
            .shape_text(value_for_shape, font_size, &[value_run], None, None)
            .expect("search field value must shape")
            .into_iter()
            .next()
            .expect("search field should have one line");
        let line_height = window.line_height();
        let positions: Vec<_> = (0..=value.chars().count())
            .map(|index| {
                let byte_index = char_to_byte(&value, index);
                value_line
                    .position_for_index(byte_index, line_height)
                    .unwrap_or_else(|| point(value_line.width(), Pixels::ZERO))
            })
            .collect();
        let cursor = if placeholder {
            0
        } else {
            model.search_cursor().min(positions.len().saturating_sub(1))
        };
        model
            .search_geometry()
            .borrow_mut()
            .replace(SearchGeometry {
                bounds,
                positions,
                line_height,
            });
        SearchInputPrepaint {
            line: display_line,
            line_height,
            caret: *model
                .search_geometry()
                .borrow()
                .as_ref()
                .and_then(|geometry| geometry.positions.get(cursor))
                .unwrap_or(&point(Pixels::ZERO, Pixels::ZERO)),
            color: text_style.color,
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
        let model = self.view.read(cx);
        let focus = model.search_focus();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        let origin = point(bounds.left(), bounds.top());
        prepaint
            .line
            .paint_background(
                origin,
                prepaint.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            )
            .expect("search field background must paint");
        prepaint
            .line
            .paint(
                origin,
                prepaint.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            )
            .expect("search field text must paint");
        if focus.is_focused(window) {
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.left() + prepaint.caret.x,
                        bounds.top() + prepaint.caret.y,
                    ),
                    size(px(1.2), prepaint.line_height),
                ),
                prepaint.color,
            ));
        }
    }
}

pub(super) fn mouse_down<M: SearchInputModel>(
    model: &mut M,
    point: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<M>,
) {
    set_cursor_from_mouse(model, point, false, window, cx);
    model.set_search_mouse_selecting(true);
}

pub(super) fn mouse_move<M: SearchInputModel>(
    model: &mut M,
    point: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<M>,
) {
    if model.search_mouse_selecting() {
        set_cursor_from_mouse(model, point, true, window, cx);
    }
}

pub(super) fn mouse_up<M: SearchInputModel>(model: &mut M) {
    model.set_search_mouse_selecting(false);
    if model.search_anchor() == Some(model.search_cursor()) {
        model.set_search_selection(None, model.search_cursor());
    }
}

impl SearchInputModel for AppView {
    fn search_value(&self) -> &str {
        &self.query
    }

    fn set_search_value(&mut self, value: String) {
        self.query = value;
    }

    fn search_cursor(&self) -> usize {
        self.query_cursor
    }

    fn search_anchor(&self) -> Option<usize> {
        self.query_anchor
    }

    fn set_search_selection(&mut self, anchor: Option<usize>, head: usize) {
        self.query_cursor = head.min(self.query.chars().count());
        self.query_anchor = anchor
            .map(|position| position.min(self.query.chars().count()))
            .filter(|position| *position != self.query_cursor);
    }

    fn search_focus(&self) -> FocusHandle {
        self.query_focus.clone()
    }

    fn search_marked_range(&self) -> Option<Range<usize>> {
        self.query_marked_range.clone()
    }

    fn set_search_marked_range(&mut self, range: Option<Range<usize>>) {
        self.query_marked_range = range;
    }

    fn search_geometry(&self) -> &Rc<RefCell<Option<SearchGeometry>>> {
        &self.query_geometry
    }

    fn search_mouse_selecting(&self) -> bool {
        self.search_mouse_selecting
    }

    fn set_search_mouse_selecting(&mut self, selecting: bool) {
        self.search_mouse_selecting = selecting;
    }

    fn search_input_changed(&mut self, cx: &mut Context<Self>) {
        self.schedule_search(cx);
    }
}

impl SearchInputModel for NotesWorkspace {
    fn search_value(&self) -> &str {
        &self.query
    }

    fn set_search_value(&mut self, value: String) {
        self.query = value;
    }

    fn search_cursor(&self) -> usize {
        self.query_cursor
    }

    fn search_anchor(&self) -> Option<usize> {
        self.query_anchor
    }

    fn set_search_selection(&mut self, anchor: Option<usize>, head: usize) {
        self.query_cursor = head.min(self.query.chars().count());
        self.query_anchor = anchor
            .map(|position| position.min(self.query.chars().count()))
            .filter(|position| *position != self.query_cursor);
    }

    fn search_focus(&self) -> FocusHandle {
        self.search_focus.clone()
    }

    fn search_marked_range(&self) -> Option<Range<usize>> {
        self.query_marked_range.clone()
    }

    fn set_search_marked_range(&mut self, range: Option<Range<usize>>) {
        self.query_marked_range = range;
    }

    fn search_geometry(&self) -> &Rc<RefCell<Option<SearchGeometry>>> {
        &self.query_geometry
    }

    fn search_mouse_selecting(&self) -> bool {
        self.mouse_selecting
    }

    fn set_search_mouse_selecting(&mut self, selecting: bool) {
        self.mouse_selecting = selecting;
    }

    fn search_input_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}
