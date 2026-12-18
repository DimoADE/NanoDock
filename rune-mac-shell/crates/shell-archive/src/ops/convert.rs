//! Archive format conversion runners (synchronous and queued background tasks).

use std::path::{Path, PathBuf};

use crate::codecs::dispatch::convert_archive;
use crate::model::{ArchiveResult, Codepage, CompressSpec, TaskKind};
use crate::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};

/// Converts `source_path` into a new archive described by `target_spec`.
pub fn run_convert(
    source_path: &Path,
    target_spec: &CompressSpec,
    source_password: Option<&str>,
    source_codepage: Codepage,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<Vec<PathBuf>> {
    convert_archive(
        source_path,
        target_spec,
        source_password,
        source_codepage,
        cancel,
        pause,
        progress,
    )
}

/// Enqueues an archive conversion job onto `queue`, returning its `task_id`.
pub fn enqueue_convert(
    queue: &ArchiveTaskQueue,
    source_path: PathBuf,
    target_spec: CompressSpec,
    source_password: Option<String>,
    source_codepage: Codepage,
) -> u64 {
    let title = source_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| source_path.display().to_string());
    let subtitle = format!("-> {}", target_spec.format.to_archive_format().badge());
    queue.submit(TaskKind::Convert, title, subtitle, move |cancel, pause, progress| {
        let parts = convert_archive(
            &source_path,
            &target_spec,
            source_password.as_deref(),
            source_codepage,
            &cancel,
            &pause,
            progress,
        )?;
        Ok(parts.into_iter().next())
    })
}
