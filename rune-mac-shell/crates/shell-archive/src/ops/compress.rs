//! Archive creation operation runners (synchronous and queued background tasks).

use std::path::PathBuf;

use crate::codecs::dispatch::create_archive;
use crate::model::{ArchiveResult, CompressSpec, TaskKind};
use crate::ops::queue::{ArchiveTaskQueue, CancelToken, PauseFlag, ProgressReporter};

/// Runs an archive creation job synchronously, returning all created file/volume paths.
pub fn run_compress(
    spec: &CompressSpec,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<Vec<PathBuf>> {
    create_archive(spec, cancel, pause, progress)
}

/// Enqueues an archive creation job onto `queue`, returning its `task_id`.
pub fn enqueue_compress(queue: &ArchiveTaskQueue, spec: CompressSpec) -> u64 {
    let title = spec
        .output_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| spec.output_path.display().to_string());
    let subtitle = format!(
        "{} · {} items",
        spec.format.to_archive_format().badge(),
        spec.sources.len()
    );
    queue.submit(TaskKind::Compress, title, subtitle, move |cancel, pause, progress| {
        let parts = create_archive(&spec, &cancel, &pause, progress)?;
        Ok(parts.into_iter().next())
    })
}
