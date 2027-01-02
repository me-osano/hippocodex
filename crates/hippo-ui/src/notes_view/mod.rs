//! GPUI notes view (NOTESEDITOR phase 2, slice 1): renders the structured
//! document tree as styled blocks and edits it through `hippo-notes`
//! commands. Autosaves (debounced, revision-checked) into `hippo-store`.
//!
//! The active block preserves inline marks and uses shaped text layout for
//! selection, hit-testing, and native text input.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use unicode_segmentation::UnicodeSegmentation;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, Pixels, Render, ScrollHandle, Window, div,
};
use hippo_notes::commands;
use hippo_notes::doc::{AttrValue, Document, Node, NodeKind};
use hippo_notes::extract;
use hippo_notes::history::History;
use hippo_notes::position::{doc_size, path_open_pos, resolve};
use hippo_notes::selection::Selection;

use crate::theme;

type SharedStore = Arc<std::sync::Mutex<hippo_store::Store>>;

fn serialize_document(doc: &Document) -> Result<(String, String), String> {
    hippo_notes::schema::validate(doc)?;
    let json = serde_json::to_string(&doc.to_json())
        .map_err(|e| format!("note serialization failed: {e}"))?;
    Ok((json, extract::plain_text(doc)))
}

/// Editor reading column width (Tauri NotesSettings parity), persisted
/// as `notes.reading_width`. Content stays centered; the toolbar and
/// append area keep the full pane width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadingWidth {
    Comfortable,
    Wide,
    Full,
}

impl ReadingWidth {
    pub(super) fn from_setting(value: &str) -> Self {
        match value {
            "wide" => ReadingWidth::Wide,
            "full" => ReadingWidth::Full,
            _ => ReadingWidth::Comfortable,
        }
    }

    pub(super) fn setting_value(self) -> &'static str {
        match self {
            ReadingWidth::Comfortable => "comfortable",
            ReadingWidth::Wide => "wide",
            ReadingWidth::Full => "full",
        }
    }

    /// Column max width in px (None = full pane width).
    pub(super) fn px(self) -> Option<f32> {
        match self {
            ReadingWidth::Comfortable => Some(896.0),
            ReadingWidth::Wide => Some(1152.0),
            ReadingWidth::Full => None,
        }
    }
}

pub struct NotesView {
    doc: Document,
    title: Option<String>,
    /// Editor font family from `notes.font_family` (None = inherit UI font).
    font_family: Option<String>,
    /// Reading column width from `notes.reading_width`.
    reading_width: ReadingWidth,
    /// Focus mode: the app shell hides its chrome (titlebar/sidebar) and
    /// the notes workspace hides its list pane while this is set. The
    /// shell mirrors this flag (see AppView render sync).
    focus_mode: bool,
    cursor: usize,
    anchor: Option<usize>,
    history: History,
    focus: FocusHandle,
    scroll: ScrollHandle,
    store: Option<SharedStore>,
    note_id: Option<i64>,
    revision: i64,
    recovery_note: Option<(i64, i64)>,
    save_gen: Arc<AtomicU64>,
    status: Option<String>,
    layout_cache: Rc<RefCell<Option<text_input::EditorGeometry>>>,
    mouse_geometry: Rc<RefCell<HashMap<Vec<usize>, text_input::EditorGeometry>>>,
    marked_range: Option<Range<usize>>,
    mouse_selecting: bool,
    desired_x: Option<Pixels>,
    slash_menu: Option<SlashMenuState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SlashMenuState {
    pub start: usize,
    pub query: String,
    pub selected: usize,
}

fn text_bounds(doc: &Document) -> (usize, usize) {
    fn collect(
        doc: &Document,
        node: &Node,
        path: &mut Vec<usize>,
        bounds: &mut Option<(usize, usize)>,
    ) {
        if matches!(
            node.kind,
            NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
        ) {
            let start = path_open_pos(doc, path).unwrap_or(0) + 1;
            let end = start + hippo_notes::step::flatten_inline(node).len();
            match bounds {
                Some((_, last)) => *last = end,
                None => *bounds = Some((start, end)),
            }
            return;
        }
        for (index, child) in node.content.iter().enumerate() {
            path.push(index);
            collect(doc, child, path, bounds);
            path.pop();
        }
    }
    let mut bounds = None;
    collect(doc, &doc.root, &mut Vec::new(), &mut bounds);
    bounds.unwrap_or((1, 1))
}

fn textblock_paths(doc: &Document) -> Vec<Vec<usize>> {
    fn collect(node: &Node, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if matches!(
            node.kind,
            NodeKind::Paragraph | NodeKind::Heading | NodeKind::CodeBlock
        ) {
            out.push(path.clone());
            return;
        }
        for (index, child) in node.content.iter().enumerate() {
            path.push(index);
            collect(child, path, out);
            path.pop();
        }
    }
    let mut paths = Vec::new();
    collect(&doc.root, &mut Vec::new(), &mut paths);
    paths
}

fn block_text(node: &Node) -> String {
    hippo_notes::step::flatten_inline(node)
        .into_iter()
        .map(|unit| match unit {
            hippo_notes::step::Unit::Ch(ch, _) => ch,
            hippo_notes::step::Unit::Leaf(_) => '\u{fffc}',
        })
        .collect()
}

pub(crate) fn first_line_title(doc: &Document) -> Option<String> {
    let text = extract::plain_text(doc);
    let body = if let Some(frontmatter) = &doc.meta.frontmatter {
        text.strip_prefix(frontmatter)
            .unwrap_or(&text)
            .trim_start_matches('\n')
    } else {
        &text
    };
    body.lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}

pub(crate) fn title_from_json(body_json: &str, fallback: Option<&str>) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body_json)
        .ok()
        .and_then(|value| Document::try_from_json(&value).ok())
        .and_then(|doc| first_line_title(&doc))
        .or_else(|| fallback.map(str::to_owned))
}

fn note_title_for(doc: &Document, fallback: Option<&str>) -> String {
    first_line_title(doc)
        .or_else(|| fallback.map(str::to_owned))
        .unwrap_or_else(|| "Untitled".into())
}

mod render;
mod slash;
mod text_input;
mod toolbar;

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
        let font_family = store
            .as_ref()
            .and_then(|s| {
                s.lock()
                    .ok()
                    .and_then(|g| g.get_setting("notes.font_family").ok().flatten())
            })
            .filter(|v| crate::fonts::is_note_font_family(v) && !v.is_empty());
        let reading_width = store
            .as_ref()
            .and_then(|s| {
                s.lock()
                    .ok()
                    .and_then(|g| g.get_setting("notes.reading_width").ok().flatten())
            })
            .map(|v| ReadingWidth::from_setting(&v))
            .unwrap_or(ReadingWidth::Comfortable);
        Self {
            doc,
            title,
            font_family,
            reading_width,
            focus_mode: false,
            cursor,
            anchor: None,
            history: History::default(),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            store,
            note_id,
            revision,
            recovery_note: None,
            save_gen: Arc::new(AtomicU64::new(0)),
            status: None,
            layout_cache: Rc::new(RefCell::new(None)),
            mouse_geometry: Rc::new(RefCell::new(HashMap::new())),
            marked_range: None,
            mouse_selecting: false,
            desired_x: None,
            slash_menu: None,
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
        let doc = Document::try_from_json(&value)?;
        let title = first_line_title(&doc).or(rec.title.clone());
        Ok((doc, title, rec.revision))
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn note_title(&self) -> String {
        note_title_for(&self.doc, self.title.as_deref())
    }

    /// Set the editor font from Settings (None = inherit the UI font).
    pub fn set_font_family(&mut self, family: Option<String>) {
        self.font_family = family;
    }

    pub fn focus_mode(&self) -> bool {
        self.focus_mode
    }

    pub fn set_focus_mode(&mut self, on: bool) {
        self.focus_mode = on;
    }

    fn persist_reading_width(&self) {
        if let Some(store) = &self.store
            && let Ok(mut guard) = store.lock()
        {
            let _ = guard.set_setting("notes.reading_width", self.reading_width.setting_value());
        }
    }

    pub(super) fn sel(&self) -> Selection {
        match self.anchor {
            Some(a) => Selection::Text {
                anchor: a,
                head: self.cursor,
            },
            None => Selection::cursor(self.cursor),
        }
    }

    pub(super) fn clamp_cursor(&mut self) {
        let (lo, hi) = text_bounds(&self.doc);
        self.cursor = self.cursor.clamp(lo, hi.max(lo));
    }

    pub(super) fn place_cursor_below_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trailing_empty_paragraph =
            self.doc.root.content.last().is_some_and(|node| {
                node.kind == NodeKind::Paragraph && node.plain_text().is_empty()
            });
        if trailing_empty_paragraph {
            let path = [self.doc.root.content.len() - 1];
            if let Some(pos) = path_open_pos(&self.doc, &path).map(|pos| pos + 1) {
                self.set_selection(Selection::cursor(pos));
                self.slash_menu = None;
                self.mouse_selecting = false;
                cx.notify();
            }
        } else {
            self.marked_range = None;
            let result = commands::append_paragraph(&mut self.doc);
            self.after_edit(result, false, cx);
        }
        self.marked_range = None;
        window.focus(&self.focus, cx);
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
    }

    pub(super) fn after_edit(
        &mut self,
        result: Result<commands::EditOutcome, String>,
        typing: bool,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(edit) => {
                if !edit.inverse.is_empty() {
                    self.desired_x = None;
                    let before = self.sel();
                    self.history.push_edit(
                        edit.inverse,
                        typing,
                        Some(before),
                        Some(edit.selection),
                    );
                    self.set_selection(edit.selection);
                    self.clamp_cursor();
                    self.refresh_slash_menu();
                    self.schedule_save(cx);
                }
            }
            Err(e) => self.status = Some(format!("Rejected: {e}")),
        }
        cx.notify();
    }

    fn refresh_slash_menu(&mut self) {
        let selection = self.sel();
        if !selection.is_empty(&self.doc) {
            self.slash_menu = None;
            return;
        }
        let Some(path) = resolve(&self.doc, self.cursor).and_then(|resolved| resolved.block_path())
        else {
            self.slash_menu = None;
            return;
        };
        let Some(block) = hippo_notes::position::node_at(&self.doc, &path) else {
            self.slash_menu = None;
            return;
        };
        if block.kind != NodeKind::Paragraph {
            self.slash_menu = None;
            return;
        }
        let Some(start) = path_open_pos(&self.doc, &path).map(|pos| pos + 1) else {
            self.slash_menu = None;
            return;
        };
        if self.cursor < start {
            self.slash_menu = None;
            return;
        }
        let text = block_text(block);
        let cursor = self.cursor - start;
        let prefix: String = text.chars().take(cursor).collect();
        if cursor != text.chars().count()
            || !prefix.starts_with('/')
            || prefix[1..].chars().any(|ch| !ch.is_ascii_alphanumeric())
        {
            self.slash_menu = None;
            return;
        }
        let query = prefix[1..].to_ascii_lowercase();
        let selected = self
            .slash_menu
            .as_ref()
            .filter(|menu| menu.start == start && menu.query == query)
            .map(|menu| menu.selected)
            .unwrap_or(0);
        self.slash_menu = Some(SlashMenuState {
            start,
            query,
            selected,
        });
    }

    pub(super) fn insert_text_at_selection(
        &mut self,
        selection: &Selection,
        text: &str,
        autoformat: bool,
    ) -> Result<commands::EditOutcome, String> {
        let collapsed = selection.is_empty(&self.doc);
        let mut edit = commands::insert_text(&mut self.doc, selection, text)?;
        if autoformat && collapsed && text == " " {
            match commands::autoformat_heading(&mut self.doc, &edit.selection) {
                Ok(Some(format)) => {
                    let mut inverse = format.inverse;
                    inverse.extend(edit.inverse);
                    edit.inverse = inverse;
                    edit.selection = format.selection;
                }
                Ok(None) => {}
                Err(error) => {
                    self.status = Some(format!("Heading autoformat failed: {error}"));
                }
            }
        }
        Ok(edit)
    }

    pub(super) fn set_selection(&mut self, selection: Selection) {
        self.desired_x = None;
        match selection {
            Selection::Text { anchor, head } => {
                self.cursor = head;
                self.anchor = (anchor != head).then_some(anchor);
            }
            Selection::Node { pos } => {
                self.cursor = pos;
                self.anchor = None;
            }
            Selection::All => {
                self.anchor = Some(0);
                self.cursor = doc_size(&self.doc);
            }
        }
    }

    pub(super) fn schedule_save(&mut self, cx: &mut Context<Self>) {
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
            let snapshot = this.update(cx, |this, _cx| {
                (this.doc.clone(), this.revision, this.title.clone())
            });
            let Ok((doc_snapshot, expected, title_fallback)) = snapshot else {
                return;
            };
            let title = note_title_for(&doc_snapshot, title_fallback.as_deref());
            let doc_for_save = doc_snapshot.clone();
            let serialized = cx
                .background_executor()
                .spawn(async move { crate::notes_view::serialize_document(&doc_for_save) })
                .await;
            if counter.load(Ordering::SeqCst) != generation {
                return; // a newer edit superseded this save
            }
            let result = match serialized {
                Ok((json, plain)) => store
                    .lock()
                    .map_err(|_| "store lock poisoned".to_string())
                    .and_then(|mut guard| {
                        guard
                            .update_note_with_title(note_id, &title, &json, &plain, expected)
                            .map_err(|e| e.to_string())
                    }),
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                if counter.load(Ordering::SeqCst) == generation {
                    match result {
                        Ok(rec) => {
                            this.revision = rec.revision;
                            this.title = rec.title;
                            this.status = Some("Saved".into());
                        }
                        Err(error) => {
                            let status = match this.persist_recovery_copy(&doc_snapshot) {
                                Ok(id) => format!(
                                    "Save failed: {error}. Draft preserved as recovery note #{id}."
                                ),
                                Err(recovery_error) => format!(
                                    "Save failed: {error}. Recovery copy failed: {recovery_error}"
                                ),
                            };
                            this.status = Some(status);
                        }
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
        let title = self.note_title();
        let serialized = serialize_document(&self.doc);
        let result = match serialized {
            Ok((json, plain)) => store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())
                .and_then(|mut guard| {
                    guard
                        .update_note_with_title(note_id, &title, &json, &plain, self.revision)
                        .map_err(|e| e.to_string())
                }),
            Err(error) => Err(error),
        };
        match result {
            Ok(rec) => {
                self.revision = rec.revision;
                self.title = rec.title;
                self.status = Some("Saved".into());
            }
            Err(error) => {
                let snapshot = self.doc.clone();
                self.status = Some(match self.persist_recovery_copy(&snapshot) {
                    Ok(id) => {
                        format!("Save failed: {error}. Draft preserved as recovery note #{id}.")
                    }
                    Err(recovery_error) => {
                        format!("Save failed: {error}. Recovery copy failed: {recovery_error}")
                    }
                });
            }
        }
    }

    fn persist_recovery_copy(&mut self, doc: &Document) -> Result<i64, String> {
        let Some(store) = &self.store else {
            return Err("no note store is available".into());
        };
        let (json, plain) = serialize_document(doc)?;
        let mut guard = store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        let record = if let Some((id, revision)) = self.recovery_note {
            guard
                .update_note(id, &json, &plain, revision)
                .map_err(|e| e.to_string())?
        } else {
            let title = format!(
                "{} (recovered draft)",
                note_title_for(doc, self.title.as_deref())
            );
            guard
                .create_note(None, Some(&title), &json, &plain)
                .map_err(|e| e.to_string())?
        };
        self.recovery_note = Some((record.id, record.revision));
        Ok(record.id)
    }

    pub(super) fn move_cursor(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
        self.desired_x = None;
        if !extend {
            if let Some(anchor) = self.anchor {
                self.cursor = if delta < 0 {
                    anchor.min(self.cursor)
                } else {
                    anchor.max(self.cursor)
                };
                self.anchor = None;
                cx.notify();
                return;
            }
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        let paths = textblock_paths(&self.doc);
        if let Some(resolved) = resolve(&self.doc, self.cursor)
            && let Some(path) = resolved.block_path()
            && let Some(index) = paths.iter().position(|candidate| *candidate == path)
        {
            let block = hippo_notes::position::node_at(&self.doc, &path);
            let start = path_open_pos(&self.doc, &path).unwrap_or(0) + 1;
            let text = block.map(block_text).unwrap_or_default();
            let local = self.cursor.saturating_sub(start).min(text.chars().count());
            let boundaries: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(byte, _)| text[..byte].chars().count())
                .chain(std::iter::once(text.chars().count()))
                .collect();
            let target = if delta < 0 {
                boundaries
                    .iter()
                    .rev()
                    .copied()
                    .find(|pos| *pos < local)
                    .map(|pos| start + pos)
                    .or_else(|| {
                        index
                            .checked_sub(1)
                            .and_then(|prev| paths.get(prev))
                            .and_then(|prev| {
                                let node = hippo_notes::position::node_at(&self.doc, prev)?;
                                Some(
                                    path_open_pos(&self.doc, prev)?
                                        + 1
                                        + hippo_notes::step::flatten_inline(node).len(),
                                )
                            })
                    })
            } else {
                boundaries
                    .iter()
                    .copied()
                    .find(|pos| *pos > local)
                    .map(|pos| start + pos)
                    .or_else(|| {
                        paths
                            .get(index + 1)
                            .and_then(|next| path_open_pos(&self.doc, next).map(|open| open + 1))
                    })
            };
            if let Some(target) = target {
                self.cursor = target;
            }
        }
        cx.notify();
    }

    pub(super) fn previous_grapheme_position(&self) -> Option<usize> {
        self.adjacent_grapheme_position(false)
    }

    pub(super) fn next_grapheme_position(&self) -> Option<usize> {
        self.adjacent_grapheme_position(true)
    }

    fn vertical_layout_target(&mut self, delta: i32) -> Option<usize> {
        let resolved = resolve(&self.doc, self.cursor)?;
        let path = resolved.block_path()?;
        let cache = self.layout_cache.borrow();
        let geometry = cache.as_ref()?;
        if path_open_pos(&self.doc, &path)? + 1 != geometry.block_start {
            return None;
        }
        let local = self.cursor.saturating_sub(geometry.block_start);
        let (target, desired_x) = geometry.vertical_target(local, delta, self.desired_x)?;
        self.desired_x = Some(desired_x);
        Some(geometry.block_start + target)
    }

    fn adjacent_grapheme_position(&self, forward: bool) -> Option<usize> {
        let resolved = resolve(&self.doc, self.cursor)?;
        let path = resolved.block_path()?;
        let block = hippo_notes::position::node_at(&self.doc, &path)?;
        let start = path_open_pos(&self.doc, &path)? + 1;
        let text = block_text(block);
        let local = self.cursor.saturating_sub(start).min(text.chars().count());
        let boundaries: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(byte, _)| text[..byte].chars().count())
            .chain(std::iter::once(text.chars().count()))
            .collect();
        let target = if forward {
            boundaries.into_iter().find(|pos| *pos > local)
        } else {
            boundaries.into_iter().rev().find(|pos| *pos < local)
        }?;
        Some(start + target)
    }

    pub(super) fn move_line(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
        if let Some(target) = self.vertical_layout_target(delta) {
            if !extend {
                self.anchor = None;
            } else if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            self.cursor = target;
            cx.notify();
            return;
        }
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
        self.desired_x = None;
        if !extend {
            self.anchor = None;
        } else if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = open + 1 + char_in_block.min(target_len);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn document_with_paragraphs(paragraphs: &[&str]) -> Document {
        let mut doc = Document::empty();
        doc.root.content = paragraphs
            .iter()
            .map(|text| Node::paragraph(text))
            .collect();
        doc.normalize_ids().unwrap();
        doc
    }

    fn new_view(cx: &mut TestAppContext, doc: Document) -> gpui::Entity<NotesView> {
        cx.new(|cx| NotesView::new(doc, None, None, None, 0, cx))
    }

    #[gpui::test]
    fn typing_advances_cursor_and_replaces_selection(cx: &mut TestAppContext) {
        let view = new_view(cx, document_with_paragraphs(&["hello"]));
        view.update(cx, |view, cx| {
            view.cursor = 3;
            view.anchor = Some(5);
            let selection = view.sel();
            let edit = commands::insert_text(&mut view.doc, &selection, "X");
            view.after_edit(edit, true, cx);
        });
        let (text, cursor, anchor) = view.read_with(cx, |view, _| {
            (
                view.doc.root.content[0].plain_text(),
                view.cursor,
                view.anchor,
            )
        });
        assert_eq!(text, "hXlo");
        assert_eq!(cursor, 4);
        assert_eq!(anchor, None);
    }

    #[gpui::test]
    fn space_autoformats_markdown_heading_and_uses_first_line_as_title(cx: &mut TestAppContext) {
        let view = new_view(cx, document_with_paragraphs(&["##"]));
        view.update(cx, |view, cx| {
            view.cursor = 4;
            let selection = view.sel();
            let edit = view.insert_text_at_selection(&selection, " ", true);
            view.after_edit(edit, true, cx);
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.doc.root.content[0].kind, NodeKind::Heading);
            assert_eq!(
                view.doc.root.content[0].attrs.get("level"),
                Some(&AttrValue::Int(2))
            );
            assert_eq!(view.doc.root.content[0].plain_text(), "");
            assert_eq!(view.cursor, 2);
            assert_eq!(view.note_title(), "Untitled");
        });

        view.update(cx, |view, cx| {
            let edit = view.insert_text_at_selection(&view.sel(), "Heading title", true);
            view.after_edit(edit, true, cx);
        });
        assert_eq!(
            view.read_with(cx, |view, _| view.note_title()),
            "Heading title"
        );
    }

    #[gpui::test]
    fn save_persists_first_line_as_note_title(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "hippo-note-first-line-title-{}-{stamp}",
            std::process::id()
        ));
        let store = Arc::new(std::sync::Mutex::new(
            hippo_store::Store::open(&root).unwrap(),
        ));
        let empty = Document::empty();
        let (json, plain) = serialize_document(&empty).unwrap();
        let record = store
            .lock()
            .unwrap()
            .create_note(None, Some("Old title"), &json, &plain)
            .unwrap();
        let view = cx.new(|cx| {
            NotesView::new(
                document_with_paragraphs(&["New first line"]),
                record.title.clone(),
                Some(store.clone()),
                Some(record.id),
                record.revision,
                cx,
            )
        });
        view.update(cx, |view, _| view.save_now());
        assert_eq!(
            store
                .lock()
                .unwrap()
                .get_note(record.id)
                .unwrap()
                .unwrap()
                .title
                .as_deref(),
            Some("New first line")
        );
        drop(view);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[gpui::test]
    fn enter_splits_and_backspace_merges_with_mapped_cursors(cx: &mut TestAppContext) {
        let view = new_view(cx, document_with_paragraphs(&["hello"]));
        view.update(cx, |view, cx| {
            view.cursor = 4;
            let selection = view.sel();
            let edit = commands::split_block(&mut view.doc, &selection);
            view.after_edit(edit, false, cx);
        });
        let (left, right, split_cursor) = view.read_with(cx, |view, _| {
            (
                view.doc.root.content[0].plain_text(),
                view.doc.root.content[1].plain_text(),
                view.cursor,
            )
        });
        assert_eq!((left.as_str(), right.as_str()), ("he", "llo"));
        assert_eq!(split_cursor, 6);

        view.update(cx, |view, cx| {
            let selection = view.sel();
            let edit = commands::delete_backward(&mut view.doc, &selection);
            view.after_edit(edit, false, cx);
        });
        let (text, cursor, blocks) = view.read_with(cx, |view, _| {
            (
                view.doc.root.content[0].plain_text(),
                view.cursor,
                view.doc.root.content.len(),
            )
        });
        assert_eq!(text, "hello");
        assert_eq!(cursor, 7);
        assert_eq!(blocks, 1);
    }

    #[gpui::test]
    fn horizontal_navigation_uses_grapheme_boundaries(cx: &mut TestAppContext) {
        let view = new_view(cx, document_with_paragraphs(&["e\u{301}x"]));
        view.update(cx, |view, cx| {
            view.cursor = 5;
            view.move_cursor(-1, false, cx);
        });
        assert_eq!(view.read_with(cx, |view, _| view.cursor), 4);
        view.update(cx, |view, cx| {
            view.move_cursor(-1, false, cx);
        });
        assert_eq!(view.read_with(cx, |view, _| view.cursor), 2);
    }

    #[gpui::test]
    fn stale_save_preserves_the_local_draft_as_a_recovery_note(cx: &mut TestAppContext) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "hippo-notes-recovery-{}-{stamp}",
            std::process::id()
        ));
        let store = Arc::new(std::sync::Mutex::new(
            hippo_store::Store::open(&root).unwrap(),
        ));
        let original = document_with_paragraphs(&["original"]);
        let (json, plain) = serialize_document(&original).unwrap();
        let record = store
            .lock()
            .unwrap()
            .create_note(None, Some("Recovery test"), &json, &plain)
            .unwrap();
        store
            .lock()
            .unwrap()
            .update_note(record.id, &json, &plain, record.revision)
            .unwrap();

        let view = cx.new(|cx| {
            NotesView::new(
                document_with_paragraphs(&["local draft"]),
                record.title.clone(),
                Some(store.clone()),
                Some(record.id),
                record.revision,
                cx,
            )
        });
        view.update(cx, |view, _| view.save_now());

        let (recovery_id, status) = view.read_with(cx, |view, _| {
            (
                view.recovery_note.map(|(id, _)| id),
                view.status.clone().unwrap_or_default(),
            )
        });
        let recovery_id = recovery_id.expect("stale save should create a recovery note");
        assert!(status.contains("Draft preserved as recovery note"));
        let recovered = store
            .lock()
            .unwrap()
            .get_note(recovery_id)
            .unwrap()
            .unwrap();
        let recovered_json: serde_json::Value = serde_json::from_str(&recovered.body_json).unwrap();
        let recovered_doc = Document::try_from_json(&recovered_json).unwrap();
        assert_eq!(recovered_doc.root.content[0].plain_text(), "local draft");

        drop(view);
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[gpui::test]
    fn undo_redo_and_task_toggle_update_the_view_document(cx: &mut TestAppContext) {
        let mut doc = document_with_paragraphs(&["note"]);
        let mut task = Node::new(NodeKind::TaskItem).with_id("n4");
        task.attrs.insert("checked".into(), AttrValue::Bool(false));
        task.content.push(Node::paragraph("todo").with_id("n3"));
        let mut list = Node::new(NodeKind::TaskList).with_id("n5");
        list.content.push(task);
        doc.root.content = vec![doc.root.content.remove(0), list];
        doc.meta.next_id = 6;
        let view = new_view(cx, doc);

        view.update(cx, |view, cx| {
            view.cursor = 6;
            let selection = view.sel();
            let edit = commands::insert_text(&mut view.doc, &selection, "!").unwrap();
            view.after_edit(Ok(edit), true, cx);
        });
        view.update(cx, |view, cx| {
            let (changed, selection) = view.history.undo_with_selection(&mut view.doc).unwrap();
            assert!(changed);
            view.set_selection(selection.unwrap());
            let task_pos = path_open_pos(&view.doc, &[1, 0, 0]).unwrap() + 1;
            assert!(
                resolve(&view.doc, task_pos).is_some(),
                "task position {task_pos}, size {}",
                doc_size(&view.doc)
            );
            let edit = commands::toggle_task(&mut view.doc, task_pos).unwrap();
            view.after_edit(Ok(edit), false, cx);
        });
        let checked = view.read_with(cx, |view, _| {
            matches!(
                view.doc.root.content[1].content[0].attrs.get("checked"),
                Some(AttrValue::Bool(true))
            )
        });
        assert!(checked);

        view.update(cx, |view, _| {
            let (changed, _) = view.history.undo_with_selection(&mut view.doc).unwrap();
            assert!(changed);
        });
        let checked = view.read_with(cx, |view, _| {
            matches!(
                view.doc.root.content[1].content[0].attrs.get("checked"),
                Some(AttrValue::Bool(false))
            )
        });
        assert!(checked);
        view.update(cx, |view, _| {
            let (changed, _) = view.history.redo_with_selection(&mut view.doc).unwrap();
            assert!(changed);
        });
        let checked = view.read_with(cx, |view, _| {
            matches!(
                view.doc.root.content[1].content[0].attrs.get("checked"),
                Some(AttrValue::Bool(true))
            )
        });
        assert!(checked);
    }
}
