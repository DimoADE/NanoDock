//! Cancellation tokens, conflict path resolution, and single-item create/rename helpers.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::model::{ConflictPolicy, UndoRecord};

/// Thread-safe cooperative pause flag supporting suspend/resume and cancel-aware waiting (`OP-P0-03`).
#[derive(Debug, Clone, Default)]
pub struct PauseFlag {
    inner: Arc<(Mutex<bool>, Condvar)>,
}

impl PauseFlag {
    /// Creates an active (unpaused) flag.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pauses workers waiting on this flag.
    pub fn pause(&self) {
        let mut paused = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *paused = true;
    }

    /// Resumes all workers waiting on this flag.
    pub fn resume(&self) {
        let mut paused = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *paused = false;
        self.inner.1.notify_all();
    }

    /// Toggles pause state and returns the new `is_paused` boolean.
    pub fn toggle(&self) -> bool {
        let mut paused = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *paused = !*paused;
        let now = *paused;
        if !now {
            self.inner.1.notify_all();
        }
        now
    }

    /// Returns `true` when currently paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        *self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Blocks while paused until resumed or `cancel` is triggered.
    ///
    /// Returns `true` if `cancel` became active while waiting.
    pub fn wait_if_paused(&self, cancel: &CancelToken) -> bool {
        if cancel.is_cancelled() {
            return true;
        }
        if !self.is_paused() {
            return false;
        }
        let mut paused = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *paused {
            if cancel.is_cancelled() {
                return true;
            }
            let (guard, _) = self
                .inner
                .1
                .wait_timeout(paused, Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            paused = guard;
        }
        cancel.is_cancelled()
    }
}

/// Thread-safe cooperative cancellation token shared across async file tasks.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates an active (non-cancelled) token.
    #[must_use]
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Signals cancellation to all clones of this token.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Returns `true` once `cancel()` has been invoked.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// Resets the cancellation flag to `false`.
    pub fn reset(&self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// Validates a single Windows file or folder name (rejects path separators, empty names,
/// traversal segments, and illegal Windows filename characters).
pub fn validate_file_name(name: &str) -> io::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file name cannot be empty or relative",
        ));
    }
    if trimmed.ends_with('.') || name.ends_with(' ') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Windows file name cannot end with a space or period",
        ));
    }
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    if name.chars().any(|c| invalid.contains(&c) || (c as u32) < 32) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file name contains illegal Windows characters",
        ));
    }
    Ok(())
}

/// Generates a non-colliding sibling path following macOS/Windows `name (2).ext` convention.
#[must_use]
pub fn unique_keep_both_path(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string());

    let (stem, ext) = split_stem_and_ext(&file_name);
    for idx in 2u32..=100_000 {
        let candidate_name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} (copy)"))
}

/// Splits `file_name` into `(stem, ext)` keeping dotfiles (`.gitignore`) intact as stem.
pub(crate) fn split_stem_and_ext(file_name: &str) -> (&str, &str) {
    if file_name.starts_with('.') && file_name[1..].find('.').is_none() {
        return (file_name, "");
    }
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, ext),
        _ => (file_name, ""),
    }
}

/// Resolves the final destination path according to `policy`.
///
/// - `ConflictPolicy::Overwrite` -> `Ok(Some(target))`
/// - `ConflictPolicy::Skip` -> `Ok(None)` when target already exists
/// - `ConflictPolicy::KeepBoth` -> `Ok(Some(unique_keep_both_path(target)))`
/// - `ConflictPolicy::Ask` -> `Err(AlreadyExists)` when target already exists
pub fn resolve_conflict_path(
    target: &Path,
    policy: ConflictPolicy,
) -> io::Result<Option<PathBuf>> {
    if !target.exists() {
        return Ok(Some(target.to_path_buf()));
    }
    match policy {
        ConflictPolicy::Overwrite => Ok(Some(target.to_path_buf())),
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::KeepBoth => Ok(Some(unique_keep_both_path(target))),
        ConflictPolicy::Ask => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("destination already exists: {}", target.display()),
        )),
    }
}

/// Creates a new subdirectory under `parent` and returns its path plus an `UndoRecord`.
pub fn create_directory(parent: &Path, name: &str) -> io::Result<(PathBuf, UndoRecord)> {
    validate_file_name(name)?;
    let target = parent.join(name);
    fs::create_dir(&target)?;
    Ok((target.clone(), UndoRecord::CreateDir { path: target }))
}

/// Safely renames `path` to `new_name` in the same parent directory.
///
/// Supports case-only renames on case-insensitive Windows NTFS volumes while preventing
/// accidental overwrites of distinct existing files.
pub fn safe_rename(path: &Path, new_name: &str) -> io::Result<(PathBuf, UndoRecord)> {
    validate_file_name(new_name)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let target = parent.join(new_name);

    let old_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if old_name == new_name {
        return Ok((
            target.clone(),
            UndoRecord::Rename {
                from: path.to_path_buf(),
                to: target,
            },
        ));
    }

    let is_case_only_rename = old_name.eq_ignore_ascii_case(new_name);
    if !is_case_only_rename && target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("target already exists: {}", target.display()),
        ));
    }

    fs::rename(path, &target)?;
    Ok((
        target.clone(),
        UndoRecord::Rename {
            from: path.to_path_buf(),
            to: target,
        },
    ))
}
