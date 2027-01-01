//! Grouped undo/redo over inverse steps (NOTESEDITOR §5). Typing steps
//! coalesce into one group; discrete commands are their own group.

use std::time::{Duration, Instant};

use crate::doc::Document;
use crate::selection::Selection;
use crate::step::{Step, Transaction, apply_transaction};

const MAX_GROUPS: usize = 200;
const TYPING_GROUP_PAUSE: Duration = Duration::from_millis(750);

#[derive(Clone, Debug, Default)]
struct Group {
    steps: Vec<Step>,
    before: Option<Selection>,
    after: Option<Selection>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Group>,
    redo: Vec<Group>,
    last_typing_at: Option<Instant>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Record a transaction's inverse steps (already in undo order).
    pub fn push(&mut self, inverse_steps: Vec<Step>, typing: bool) {
        self.push_edit(inverse_steps, typing, None, None);
    }

    /// Record an edit together with selections for cursor restoration.
    pub fn push_edit(
        &mut self,
        inverse_steps: Vec<Step>,
        typing: bool,
        before: Option<Selection>,
        after: Option<Selection>,
    ) {
        self.push_edit_at(inverse_steps, typing, before, after, Instant::now());
    }

    pub fn push_edit_at(
        &mut self,
        inverse_steps: Vec<Step>,
        typing: bool,
        before: Option<Selection>,
        after: Option<Selection>,
        now: Instant,
    ) {
        let coalesce = typing
            && self
                .last_typing_at
                .is_some_and(|last| now.saturating_duration_since(last) <= TYPING_GROUP_PAUSE);
        if coalesce {
            if let Some(group) = self.undo.last_mut() {
                group.steps.splice(0..0, inverse_steps);
                group.after = after;
            } else {
                self.undo.push(Group {
                    steps: inverse_steps,
                    before,
                    after,
                });
            }
        } else {
            self.undo.push(Group {
                steps: inverse_steps,
                before,
                after,
            });
        }
        if self.undo.len() > MAX_GROUPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_typing_at = typing.then_some(now);
    }

    /// Convenience: apply a transaction and record its inverse.
    pub fn record(
        &mut self,
        doc: &mut Document,
        tx: &Transaction,
        typing: bool,
    ) -> Result<(), String> {
        let inverse = apply_transaction(doc, tx)?;
        self.push(inverse, typing);
        Ok(())
    }

    pub fn undo(&mut self, doc: &mut Document) -> Result<bool, String> {
        self.undo_with_selection(doc).map(|(changed, _)| changed)
    }

    pub fn undo_with_selection(
        &mut self,
        doc: &mut Document,
    ) -> Result<(bool, Option<Selection>), String> {
        let Some(group) = self.undo.last().cloned() else {
            return Ok((false, None));
        };
        let forward = apply_transaction(
            doc,
            &Transaction {
                steps: group.steps.clone(),
            },
        )?;
        self.undo.pop();
        self.redo.push(Group {
            steps: forward,
            before: group.before,
            after: group.after,
        });
        self.last_typing_at = None;
        Ok((true, group.before))
    }

    pub fn redo(&mut self, doc: &mut Document) -> Result<bool, String> {
        self.redo_with_selection(doc).map(|(changed, _)| changed)
    }

    pub fn redo_with_selection(
        &mut self,
        doc: &mut Document,
    ) -> Result<(bool, Option<Selection>), String> {
        let Some(group) = self.redo.last().cloned() else {
            return Ok((false, None));
        };
        let inverse = apply_transaction(
            doc,
            &Transaction {
                steps: group.steps.clone(),
            },
        )?;
        self.redo.pop();
        self.undo.push(Group {
            steps: inverse,
            before: group.before,
            after: group.after,
        });
        self.last_typing_at = None;
        Ok((true, group.after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;
    use crate::step::{Slice, Step, apply_step};

    #[test]
    fn typing_coalesces_until_pause_and_restores_selection() {
        let mut doc = Document::empty();
        let mut history = History::default();
        let start = Instant::now();

        let first = apply_step(
            &mut doc,
            &Step::Replace {
                from: 2,
                to: 2,
                slice: Slice::text("a"),
            },
        )
        .unwrap();
        history.push_edit_at(
            vec![first],
            true,
            Some(Selection::cursor(2)),
            Some(Selection::cursor(3)),
            start,
        );

        let second = apply_step(
            &mut doc,
            &Step::Replace {
                from: 3,
                to: 3,
                slice: Slice::text("b"),
            },
        )
        .unwrap();
        history.push_edit_at(
            vec![second],
            true,
            Some(Selection::cursor(3)),
            Some(Selection::cursor(4)),
            start + Duration::from_millis(500),
        );

        let (undone, selection) = history.undo_with_selection(&mut doc).unwrap();
        assert!(undone);
        assert_eq!(doc.root.content[0].plain_text(), "");
        assert_eq!(selection, Some(Selection::cursor(2)));
        let (redone, selection) = history.redo_with_selection(&mut doc).unwrap();
        assert!(redone);
        assert_eq!(doc.root.content[0].plain_text(), "ab");
        assert_eq!(selection, Some(Selection::cursor(4)));

        let third = apply_step(
            &mut doc,
            &Step::Replace {
                from: 4,
                to: 4,
                slice: Slice::text("c"),
            },
        )
        .unwrap();
        history.push_edit_at(
            vec![third],
            true,
            Some(Selection::cursor(4)),
            Some(Selection::cursor(5)),
            start + Duration::from_secs(2),
        );
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.root.content[0].plain_text(), "ab");
    }

    #[test]
    fn failed_undo_keeps_history_and_document_atomic() {
        let mut doc = Document::empty();
        let mut history = History::default();
        let before = doc.clone();
        history.push(
            vec![
                Step::Replace {
                    from: 2,
                    to: 2,
                    slice: Slice::text("partial"),
                },
                Step::Replace {
                    from: usize::MAX,
                    to: usize::MAX,
                    slice: Slice::empty(),
                },
            ],
            false,
        );
        assert!(history.undo(&mut doc).is_err());
        assert_eq!(doc, before);
        assert!(history.undo(&mut doc).is_err());
        assert_eq!(doc, before);
    }
}
