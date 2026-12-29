//! Pause-aware archive extraction and ZIP creation bridges forwarding `shell-files`
//! [`crate::ops::PauseFlag`] + [`crate::ops::CancelToken`] into `shell-archive` workers
//! with real-time `speed_bytes_per_sec`, `eta_secs`, and `paused` HUD updates (`OP-P1-05`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use shell_archive::codecs::{
    create_archive as sa_create_archive, extract_archive as sa_extract_archive,
};
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag as ArchivePauseFlag, ProgressReporter,
};
use shell_archive::{
    ArchiveError, ArchiveResult, Codepage, CompressFormat, CompressLevel, CompressSpec,
    ConflictPolicy as ArchiveConflictPolicy, ExtractMode, ExtractOptions, SplitPreset, TaskKind,
    TaskSnapshot, TaskState,
};

use crate::model::{TransferKind, TransferProgress};
use crate::ops::{CancelToken, PauseFlag as FilesPauseFlag};

use super::bridge::{
    archive_error_to_io, cached_archive_password, propagate_motw_to_extracted_tree,
    read_motw_zone_identifier, snapshot_existing_files_if_motw, snapshot_to_transfer_progress,
};

const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Extracts `archive_path` into `dest_dir` with cooperative pause/resume, cancel, MOTW
/// inheritance, and real-time throughput/ETA progress callbacks.
pub fn extract_archive_with_pause<F: FnMut(TransferProgress)>(
    archive_path: &Path,
    dest_dir: &Path,
    task_id: u64,
    cancel: &CancelToken,
    pause: &FilesPauseFlag,
    mut on_progress: F,
) -> io::Result<usize> {
    let motw_bytes = read_motw_zone_identifier(archive_path);
    let preexisting = snapshot_existing_files_if_motw(dest_dir, motw_bytes.is_some());
    let options = ExtractOptions {
        mode: ExtractMode::Here, dest_parent: dest_dir.to_path_buf(),
        conflict_policy: ArchiveConflictPolicy::OverwriteAll, codepage: Codepage::Auto,
        password: cached_archive_password(archive_path), selected_entries: None,
        strip_prefix: None, ignore_os_junk: false, zip_bomb_guard: true,
        inherit_motw_zone: true, external_7z_path: None,
    };
    let summary = run_with_bridged_progress_opt_pause(
        task_id, TransferKind::ExtractArchive, TaskKind::Extract,
        archive_path.display().to_string(), cancel, Some(pause), &mut on_progress,
        |sa_cancel, sa_pause, reporter| sa_extract_archive(archive_path, &options, sa_cancel, sa_pause, reporter),
    )?;
    propagate_motw_to_extracted_tree(&summary.output_dir, &preexisting, motw_bytes.as_deref());
    Ok(summary.extracted_files + summary.extracted_dirs)
}

/// Packages `sources` into `output_zip` with cooperative pause/resume, cancel, and
/// real-time throughput/ETA progress callbacks.
pub fn create_zip_from_paths_with_pause<F: FnMut(TransferProgress)>(
    sources: &[PathBuf],
    output_zip: &Path,
    task_id: u64,
    cancel: &CancelToken,
    pause: &FilesPauseFlag,
    mut on_progress: F,
) -> io::Result<usize> {
    let spec = CompressSpec {
        sources: sources.to_vec(), output_path: output_zip.to_path_buf(),
        format: CompressFormat::Zip, level: CompressLevel::Normal, encryption: None,
        split: SplitPreset::None, exclude_os_junk: false, exclude_dev_build_dirs: false,
        comment: None, flatten_roots: false,
    };
    run_with_bridged_progress_opt_pause(
        task_id, TransferKind::CreateZip, TaskKind::Compress,
        output_zip.display().to_string(), cancel, Some(pause), &mut on_progress,
        |sa_cancel, sa_pause, reporter| {
            sa_create_archive(&spec, sa_cancel, sa_pause, reporter)?;
            Ok(reporter.snapshot().completed_items)
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_with_bridged_progress_opt_pause<T, F, Job>(
    task_id: u64,
    transfer_kind: TransferKind,
    archive_kind: TaskKind,
    title: String,
    cancel: &CancelToken,
    external_pause: Option<&FilesPauseFlag>,
    on_progress: &mut F,
    job: Job,
) -> io::Result<T>
where
    T: Send,
    F: FnMut(TransferProgress),
    Job: FnOnce(&ArchiveCancelToken, &ArchivePauseFlag, &mut ProgressReporter) -> ArchiveResult<T>
        + Send,
{
    if cancel.is_cancelled() {
        let mut p = TransferProgress::started(task_id, transfer_kind, 0, 0);
        p.cancelled = true;
        p.finished = true;
        on_progress(p);
        return Err(io::Error::new(io::ErrorKind::Interrupted, "archive operation cancelled"));
    }

    let sa_cancel = ArchiveCancelToken::new();
    let sa_pause = ArchivePauseFlag::new();
    let mut last_paused = external_pause.is_some_and(FilesPauseFlag::is_paused);
    if last_paused {
        sa_pause.pause();
        emit_pause_transition(task_id, transfer_kind, true, None, on_progress);
    }
    let (tx, rx) = mpsc::channel::<TaskSnapshot>();
    let (res_tx, res_rx) = mpsc::sync_channel::<ArchiveResult<T>>(1);

    thread::scope(|scope| {
        let (worker_cancel, worker_pause) = (sa_cancel.clone(), sa_pause.clone());
        scope.spawn(move || {
            let mut reporter =
                ProgressReporter::new(task_id, archive_kind, title, String::new(), move |snap| {
                    let _ = tx.send(snap.clone());
                });
            let res = job(&worker_cancel, &worker_pause, &mut reporter);
            match &res {
                Ok(_) => reporter.finish_ok(None),
                Err(ArchiveError::Cancelled) => reporter.finish_cancelled(),
                Err(err) => reporter.finish_err(err.to_string()),
            }
            let _ = res_tx.send(res);
        });

        let mut last_snap: Option<TaskSnapshot> = None;
        loop {
            if cancel.is_cancelled() {
                sa_cancel.cancel();
                sa_pause.wake_all();
            }
            if let Some(ext_pause) = external_pause {
                let now_paused = ext_pause.is_paused();
                if now_paused != last_paused {
                    last_paused = now_paused;
                    if now_paused { sa_pause.pause(); } else { sa_pause.resume(); }
                    emit_pause_transition(task_id, transfer_kind, now_paused, last_snap.as_ref(), on_progress);
                }
            }
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(mut snap) => {
                    if last_paused && snap.state == TaskState::Running {
                        snap.state = TaskState::Paused;
                    }
                    last_snap = Some(snap.clone());
                    on_progress(snapshot_to_transfer_progress(task_id, transfer_kind, &snap));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    let result = res_rx
        .recv()
        .unwrap_or_else(|_| Err(ArchiveError::Other("archive worker thread panicked".into())));
    result.map_err(archive_error_to_io)
}

fn emit_pause_transition<F: FnMut(TransferProgress)>(
    task_id: u64,
    kind: TransferKind,
    paused: bool,
    last_snap: Option<&TaskSnapshot>,
    on_progress: &mut F,
) {
    if let Some(prev) = last_snap {
        let mut patched = prev.clone();
        patched.state = if paused { TaskState::Paused } else { TaskState::Running };
        if paused {
            patched.speed_bytes_per_sec = 0;
            patched.eta_secs = None;
        }
        on_progress(snapshot_to_transfer_progress(task_id, kind, &patched));
    } else {
        let mut p = TransferProgress::started(task_id, kind, 0, 0);
        p.paused = paused;
        on_progress(p);
    }
}
