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

use crate::theme;

type SharedStore = Arc<std::sync::Mutex<hippo_store::Store>>;

pub struct NotesView {
    doc: Document,
    title: Option<String>,
    /// Editor font family from `notes.font_family` (None = inherit UI font).
    font_family: Option<String>,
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

mod render;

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
        Self {
            doc,
            title,
            font_family,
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

    /// Set the editor font from Settings (None = inherit the UI font).
    pub fn set_font_family(&mut self, family: Option<String>) {
        self.font_family = family;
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

    pub(super) fn after_edit(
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

    pub(super) fn move_cursor(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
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

    pub(super) fn move_line(&mut self, delta: i32, extend: bool, cx: &mut Context<Self>) {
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

    pub(super) fn block_char_offset(&self, resolved: &hippo_notes::position::Resolved) -> usize {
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
