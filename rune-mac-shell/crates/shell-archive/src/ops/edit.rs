//! Atomic in-place archive edit runners (synchronous and queued background tasks).

use std::path::{Path, PathBuf};

use crate::codecs::dispatch::edit_archive_in_place;
use crate::model::{ArchiveResult, EditOperation, TaskKind};
use crate::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};

/// Applies a batch of in-place archive mutations atomically via a same-volume temporary file.
pub fn run_edit(
    archive_path: &Path,
    ops: &[EditOperation],
    password: Option<&str>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<()> {
    edit_archive_in_place(archive_path, ops, password, cancel, pause, progress)
}

/// Enqueues an atomic in-place archive edit onto `queue`, returning its `task_id`.
pub fn enqueue_edit(
    queue: &ArchiveTaskQueue,
    archive_path: PathBuf,
    ops: Vec<EditOperation>,
    password: Option<String>,
) -> u64 {
    let title = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| archive_path.display().to_string());
    let subtitle = format!("{} edit operations", ops.len());
    queue.submit(TaskKind::Edit, title, subtitle, move |cancel, pause, progress| {
        edit_archive_in_place(
            &archive_path,
            &ops,
            password.as_deref(),
            &cancel,
            &pause,
            progress,
        )?;
        Ok(Some(archive_path))
    })
}
