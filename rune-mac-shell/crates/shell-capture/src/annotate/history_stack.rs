const MAX_UNDO_DEPTH: usize = 128;

/// Bounded undo/redo snapshot stack for non-destructive document editing.
#[derive(Debug, Clone)]
pub(crate) struct UndoRedoStack<T> {
    undo: Vec<T>,
    redo: Vec<T>,
}

impl<T> Default for UndoRedoStack<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl<T: Clone> UndoRedoStack<T> {
    pub(crate) fn record_before_mutation(&mut self, current: T) {
        if self.undo.len() >= MAX_UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.undo.push(current);
        self.redo.clear();
    }

    pub(crate) fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo.pop()?;
        if self.redo.len() >= MAX_UNDO_DEPTH {
            self.redo.remove(0);
        }
        self.redo.push(current);
        Some(prev)
    }

    pub(crate) fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo.pop()?;
        if self.undo.len() >= MAX_UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.undo.push(current);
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
