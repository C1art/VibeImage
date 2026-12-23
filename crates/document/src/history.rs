use std::collections::VecDeque;

use crate::{Document, LayerId};

const MAX_STEPS: usize = 200;

/// Identifies a continuous edit, such as dragging one slider of one layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditKey {
    pub layer: Option<LayerId>,
    pub what: &'static str,
}

/// A document with undo and redo.
///
/// Steps are whole documents. They share their pixels, so each costs only a few kilobytes.
#[derive(Clone, Debug)]
pub struct History {
    current: Document,
    past: VecDeque<Document>,
    future: Vec<Document>,
    open_edit: Option<EditKey>,
}

impl History {
    pub const fn new(document: Document) -> Self {
        Self {
            current: document,
            past: VecDeque::new(),
            future: Vec::new(),
            open_edit: None,
        }
    }

    pub const fn document(&self) -> &Document {
        &self.current
    }

    /// Makes one undoable change. Changes that turn out to do nothing leave no step behind.
    pub fn edit<T>(&mut self, change: impl FnOnce(&mut Document) -> T) -> T {
        self.finish_edit();
        let before = self.current.clone();
        let result = change(&mut self.current);
        if self.current != before {
            self.push(before);
        }
        result
    }

    /// Like [`edit`](Self::edit), but consecutive changes with the same key become one step
    /// until [`finish_edit`](Self::finish_edit).
    pub fn edit_continuously<T>(
        &mut self,
        key: EditKey,
        change: impl FnOnce(&mut Document) -> T,
    ) -> T {
        if self.open_edit == Some(key) {
            return change(&mut self.current);
        }
        self.finish_edit();
        let before = self.current.clone();
        let result = change(&mut self.current);
        if self.current != before {
            self.push(before);
            self.open_edit = Some(key);
        }
        result
    }

    pub fn finish_edit(&mut self) {
        self.open_edit = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.finish_edit();
        let Some(previous) = self.past.pop_back() else {
            return false;
        };
        self.future
            .push(std::mem::replace(&mut self.current, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_edit();
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past
            .push_back(std::mem::replace(&mut self.current, next));
        true
    }

    fn push(&mut self, before: Document) {
        self.future.clear();
        self.past.push_back(before);
        if self.past.len() > MAX_STEPS {
            self.past.pop_front();
        }
    }
}
