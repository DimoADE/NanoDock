//! Sidebar Drop Shelf staging session state.
//!
//! Deduplicates staged items by normalized Windows path, prunes paths that have disappeared on
//! disk, and builds batch copy / move / ZIP plans.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{ShelfItem, TransferKind};

/// Batch transfer plan derived from the current Drop Shelf contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfTransferPlan {
    pub kind: TransferKind,
    pub sources: Vec<PathBuf>,
    pub destination: PathBuf,
}

/// Session-scoped Drop Shelf storing staged file and folder paths.
#[derive(Debug, Default, Clone)]
pub struct DropShelf {
    items: Vec<ShelfItem>,
    keys: HashSet<String>,
}

impl DropShelf {
    /// Creates an empty Drop Shelf.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a local filesystem path to the shelf, ignoring duplicates after normalization.
    ///
    /// Returns `true` if the path was newly inserted.
    pub fn add_path(&mut self, path: PathBuf) -> bool {
        let key = normalize_shelf_key(&path);
        if self.keys.contains(&key) {
            return false;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let (is_dir, size_bytes) = match fs::metadata(&path) {
            Ok(meta) => {
                if meta.is_dir() {
                    (true, None)
                } else {
                    (false, Some(meta.len()))
                }
            }
            Err(_) => (false, None),
        };
        self.keys.insert(key.clone());
        self.items.push(ShelfItem {
            path,
            name,
            is_dir,
            size_bytes,
            normalized_key: key,
        });
        true
    }

    /// Adds a pre-populated `ShelfItem`, deduplicating by normalized path.
    pub fn add_item(&mut self, mut item: ShelfItem) -> bool {
        let key = if item.normalized_key.is_empty() {
            normalize_shelf_key(&item.path)
        } else {
            item.normalized_key.clone()
        };
        if !self.keys.insert(key.clone()) {
            return false;
        }
        item.normalized_key = key;
        self.items.push(item);
        true
    }

    /// Adds multiple paths and returns the count of newly inserted unique items.
    pub fn add_many(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut added = 0usize;
        for path in paths {
            if self.add_path(path) {
                added += 1;
            }
        }
        added
    }

    /// Removes a staged item matching `path` (after path normalization) without re-canonicalizing
    /// every staged entry on disk.
    pub fn remove(&mut self, path: &Path) -> bool {
        let lex_key = normalize_shelf_key_lexical(path);
        let matched_key = if self.keys.remove(&lex_key) {
            Some(lex_key)
        } else {
            let canon_key = normalize_shelf_key(path);
            self.keys.remove(&canon_key).then_some(canon_key)
        };
        let Some(key) = matched_key else {
            return false;
        };
        self.items.retain(|item| item.normalized_key != key);
        true
    }

    /// Removes all staged entries whose paths no longer exist on disk, returning how many were pruned.
    pub fn prune_missing(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|item| item.path.exists());
        self.keys.clear();
        for item in &self.items {
            self.keys.insert(item.normalized_key.clone());
        }
        before - self.items.len()
    }

    /// Clears all staged items.
    pub fn clear(&mut self) {
        self.items.clear();
        self.keys.clear();
    }

    #[must_use]
    pub fn items(&self) -> &[ShelfItem] {
        &self.items
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn contains(&self, path: &Path) -> bool {
        let lex = normalize_shelf_key_lexical(path);
        if self.keys.contains(&lex) {
            return true;
        }
        self.keys.contains(&normalize_shelf_key(path))
    }

    /// Generates a batch copy plan targeting `dest_dir` from all currently staged items.
    #[must_use]
    pub fn build_copy_plan(&self, dest_dir: PathBuf) -> ShelfTransferPlan {
        ShelfTransferPlan {
            kind: TransferKind::Copy,
            sources: self.items.iter().map(|i| i.path.clone()).collect(),
            destination: dest_dir,
        }
    }

    /// Generates a batch move plan targeting `dest_dir` from all currently staged items.
    #[must_use]
    pub fn build_move_plan(&self, dest_dir: PathBuf) -> ShelfTransferPlan {
        ShelfTransferPlan {
            kind: TransferKind::Move,
            sources: self.items.iter().map(|i| i.path.clone()).collect(),
            destination: dest_dir,
        }
    }

    /// Generates a ZIP creation plan targeting `output_zip` from all currently staged items.
    #[must_use]
    pub fn build_zip_plan(&self, output_zip: PathBuf) -> ShelfTransferPlan {
        ShelfTransferPlan {
            kind: TransferKind::CreateZip,
            sources: self.items.iter().map(|i| i.path.clone()).collect(),
            destination: output_zip,
        }
    }
}

fn normalize_shelf_key_lexical(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(stripped) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{stripped}");
    } else if let Some(stripped) = s.strip_prefix("\\\\?\\") {
        s = stripped.to_string();
    }
    // Preserve root drive backslash like `C:\` while stripping trailing separators elsewhere.
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_ascii_lowercase()
}

/// Normalizes a Windows path for case-insensitive deduplication (`/` -> `\`, trims trailing `\`,
/// canonicalizes if available without adding `\\?\` mismatch).
#[must_use]
pub fn normalize_shelf_key(path: &Path) -> String {
    let raw = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    normalize_shelf_key_lexical(&raw)
}
