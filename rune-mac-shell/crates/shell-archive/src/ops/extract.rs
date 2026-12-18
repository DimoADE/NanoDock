//! Archive extraction operation runners (synchronous and queued background tasks).

use std::path::{Path, PathBuf};

use crate::codecs::dispatch::extract_archive;
use crate::model::{ArchiveResult, ExtractOptions, ExtractSummary, TaskKind};
use crate::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};

/// Runs an extraction synchronously with caller-provided cancel/pause/progress controls.
pub fn run_extract(
    archive_path: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    extract_archive(archive_path, options, cancel, pause, progress)
}

/// Enqueues an extraction job onto `queue`, returning its `task_id`.
pub fn enqueue_extract(
    queue: &ArchiveTaskQueue,
    archive_path: PathBuf,
    options: ExtractOptions,
) -> u64 {
    let title = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| archive_path.display().to_string());
    let subtitle = options.dest_parent.display().to_string();
    queue.submit(TaskKind::Extract, title, subtitle, move |cancel, pause, progress| {
        let summary = extract_archive(&archive_path, &options, &cancel, &pause, progress)?;
        Ok(Some(summary.output_dir))
    })
}
