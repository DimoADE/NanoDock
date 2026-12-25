use std::collections::VecDeque;

const MAX_UNDO_DEPTH: usize = 128;

/// Bounded O(1) undo/redo snapshot stack for non-destructive document editing.
#[derive(Debug, Clone)]
pub(crate) struct UndoRedoStack<T> {
    undo: VecDeque<T>,
    redo: VecDeque<T>,
}

impl<T> Default for UndoRedoStack<T> {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }
}

impl<T: Clone> UndoRedoStack<T> {
    pub(crate) fn record_before_mutation(&mut self, current: T) {
        if self.undo.len() >= MAX_UNDO_DEPTH {
            self.undo.pop_front();
        }
        self.undo.push_back(current);
        self.redo.clear();
    }

    pub(crate) fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo.pop_back()?;
        if self.redo.len() >= MAX_UNDO_DEPTH {
            self.redo.pop_front();
        }
        self.redo.push_back(current);
        Some(prev)
    }

    pub(crate) fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo.pop_back()?;
        if self.undo.len() >= MAX_UNDO_DEPTH {
            self.undo.pop_front();
        }
        self.undo.push_back(current);
        Some(next)
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}
