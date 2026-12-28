//! Grouped undo/redo over inverse steps (NOTESEDITOR §5). Typing steps
//! coalesce into one group; discrete commands are their own group.

use crate::doc::Document;
use crate::step::{Step, Transaction, apply_step, apply_transaction};

const MAX_GROUPS: usize = 200;

#[derive(Default)]
pub struct History {
    undo: Vec<Vec<Step>>,
    redo: Vec<Vec<Step>>,
    last_typing: bool,
}

impl History {
    /// Record a transaction's inverse steps (already in undo order).
    pub fn push(&mut self, inverse_steps: Vec<Step>, typing: bool) {
        if typing && self.last_typing {
            if let Some(group) = self.undo.last_mut() {
                group.extend(inverse_steps);
            } else {
                self.undo.push(inverse_steps);
            }
        } else {
            self.undo.push(inverse_steps);
        }
        if self.undo.len() > MAX_GROUPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_typing = typing;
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
        let Some(group) = self.undo.pop() else {
            return Ok(false);
        };
        let mut forward = Vec::new();
        for step in &group {
            forward.push(apply_step(doc, step)?);
        }
        forward.reverse();
        self.redo.push(forward);
        self.last_typing = false;
        Ok(true)
    }

    pub fn redo(&mut self, doc: &mut Document) -> Result<bool, String> {
        let Some(group) = self.redo.pop() else {
            return Ok(false);
        };
        let mut inverse = Vec::new();
        for step in &group {
            inverse.push(apply_step(doc, step)?);
        }
        inverse.reverse();
        self.undo.push(inverse);
        self.last_typing = false;
        Ok(true)
    }
}
