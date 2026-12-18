//! Archive integrity verification runners (synchronous and queued background tasks).

use std::path::{Path, PathBuf};

use crate::codecs::dispatch::test_archive;
use crate::model::{ArchiveResult, TaskKind, TestReport};
use crate::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};

/// Verifies archive integrity synchronously and returns a [`TestReport`].
pub fn run_test(
    archive_path: &Path,
    password: Option<&str>,
    external_7z_path: Option<&Path>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    test_archive(archive_path, password, external_7z_path, cancel, pause, progress)
}

/// Enqueues an archive integrity test onto `queue`, returning its `task_id`.
pub fn enqueue_test(
    queue: &ArchiveTaskQueue,
    archive_path: PathBuf,
    password: Option<String>,
    external_7z_path: Option<PathBuf>,
) -> u64 {
    let title = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| archive_path.display().to_string());
    queue.submit(
        TaskKind::Test,
        title,
        "Verify integrity",
        move |cancel, pause, progress| {
            let report = test_archive(
                &archive_path,
                password.as_deref(),
                external_7z_path.as_deref(),
                &cancel,
                &pause,
                progress,
            )?;
            if report.is_ok() {
                Ok(Some(archive_path))
            } else {
                Err(crate::model::ArchiveError::CorruptArchive(format!(
                    "{} integrity issue(s) found",
                    report.issues.len()
                )))
            }
        },
    )
}
