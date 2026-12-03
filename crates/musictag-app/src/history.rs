//! Bounded transactional undo/redo history supporting single-file and atomic batch edits.

use std::collections::VecDeque;
use std::path::PathBuf;

use musictag_core::{FileId, TrackMetadata};

/// Default maximum number of undo transactions kept in memory.
pub const DEFAULT_MAX_HISTORY: usize = 100;

/// Before/after state delta for one file within an [`EditTransaction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChangeRecord {
    /// Target file ID.
    pub file_id: FileId,
    /// Metadata prior to this transaction.
    pub before_metadata: TrackMetadata,
    /// Metadata produced by this transaction.
    pub after_metadata: TrackMetadata,
    /// Pending rename path prior to this transaction.
    pub before_pending_path: Option<PathBuf>,
    /// Pending rename path produced by this transaction.
    pub after_pending_path: Option<PathBuf>,
}

/// Atomic single-file or multi-file batch operation stored in [`UndoHistory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditTransaction {
    /// Human-readable label shown in UI menus/tooltips (e.g., `"Auto-number 12 tracks"`).
    pub label: String,
    /// All individual file changes applied together as one reversible unit.
    pub changes: Vec<FileChangeRecord>,
}

/// Bounded dual-stack undo/redo manager.
#[derive(Debug, Clone)]
pub struct UndoHistory {
    max_entries: usize,
    undo_stack: VecDeque<EditTransaction>,
    redo_stack: Vec<EditTransaction>,
}

impl Default for UndoHistory {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY)
    }
}

impl UndoHistory {
    /// Creates an empty undo/redo history capped at `max_entries` transactions.
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Pushes a new non-empty transaction, clearing any stale redo branch and enforcing capacity.
    pub fn push(&mut self, tx: EditTransaction) {
        if tx.changes.is_empty() {
            return;
        }
        self.redo_stack.clear();
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(tx);
    }

    /// Pops the latest transaction from the undo stack and moves it onto the redo stack.
    pub fn pop_undo(&mut self) -> Option<EditTransaction> {
        let tx = self.undo_stack.pop_back()?;
        self.redo_stack.push(tx.clone());
        Some(tx)
    }

    /// Pops the latest transaction from the redo stack and returns it to the undo stack.
    pub fn pop_redo(&mut self) -> Option<EditTransaction> {
        let tx = self.redo_stack.pop()?;
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(tx.clone());
        Some(tx)
    }

    /// Returns `true` if at least one transaction can be undone.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` if at least one transaction can be redone.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Label of the next transaction that would be undone.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.back().map(|tx| tx.label.as_str())
    }

    /// Label of the next transaction that would be redone.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|tx| tx.label.as_str())
    }

    /// Clears all undo and redo entries (e.g., when opening a new directory).
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Number of undo transactions currently stored.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn dummy_tx(label: &str, id: u64) -> EditTransaction {
        EditTransaction {
            label: label.to_owned(),
            changes: vec![FileChangeRecord {
                file_id: FileId(id),
                before_metadata: TrackMetadata::default(),
                after_metadata: TrackMetadata {
                    title: Some(label.to_owned()),
                    ..TrackMetadata::default()
                },
                before_pending_path: None,
                after_pending_path: None,
            }],
        }
    }

    #[test]
    fn enforces_bound_and_clears_redo_on_new_edit() {
        let mut history = UndoHistory::new(2);
        history.push(dummy_tx("one", 1));
        history.push(dummy_tx("two", 1));
        history.push(dummy_tx("three", 1));

        assert_eq!(history.undo_len(), 2);
        assert_eq!(history.undo_label(), Some("three"));

        let undone = history.pop_undo().expect("undo three");
        assert_eq!(undone.label, "three");
        assert!(history.can_redo());
        assert_eq!(history.redo_label(), Some("three"));

        // New edit discards redo branch
        history.push(dummy_tx("four", 1));
        assert!(!history.can_redo());
        assert_eq!(history.undo_label(), Some("four"));
    }
}
