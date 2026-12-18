//! Volume source abstraction (`ServiceVolumeSource`) for `nanosearch-svc`.
//!
//! Decouples the Named Pipe server from direct Win32 volume handles so:
//! - Loopback integration tests can inject deterministic [`MockVolumeSource`] streams
//!   (MFT chunks, USN batches, journal invalidation, volume hot-unplug).
//! - Production service mode uses [`StubLiveVolumeSource`] (ready for single-line Wave 3
//!   wiring to `shell_search::usn::VolumeHandle`).

use std::collections::HashMap;
#[cfg(test)]
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::Condvar;
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;

use shell_search::ipc::{IpcVolumeInfo, PackedMftRecord, PackedUsnRecord};
use shell_search::usn::Usn;

/// Summary metadata returned after completing a volume MFT stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MftStreamSummary {
    pub journal_id: u64,
    pub next_usn: Usn,
}

/// Result of a single USN journal polling step for an active subscriber.
///
/// Variants `Batch`, `JournalInvalidated`, and `VolumeRemoved` are constructed by
/// `MockVolumeSource` in tests and by the live `VolumeHandle` adapter wired in Wave 3.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsnPollOutcome {
    /// One or more USN delta records are ready to push.
    Batch {
        next_usn: Usn,
        records: Vec<PackedUsnRecord>,
    },
    /// No records arrived within the poll window; caller should check cancel and poll again.
    Idle,
    /// Journal ID changed or `start_usn` wrapped past `lowest_valid_usn`.
    JournalInvalidated { reason: String },
    /// The target volume was removed / safely ejected.
    VolumeRemoved,
    /// Non-recoverable OS/volume error.
    Error { code: u32, message: String },
}

/// Strictly read-only volume access interface consumed by [`crate::pipe_server::PipeServer`].
pub trait ServiceVolumeSource: Send + Sync {
    /// Lists eligible local volumes, optionally including removable NTFS/ReFS volumes.
    fn list_volumes(&self, include_removable: bool) -> io::Result<Vec<IpcVolumeInfo>>;

    /// Streams MFT records in packed chunks for `volume_guid`, returning the post-scan USN bookmark.
    fn stream_mft_chunks(
        &self,
        volume_guid: &str,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(Vec<PackedMftRecord>) -> io::Result<()>,
    ) -> io::Result<MftStreamSummary>;

    /// Polls or waits for the next USN delta batch for `volume_guid` starting at `start_usn`.
    fn poll_usn_batch(
        &self,
        volume_guid: &str,
        journal_id: u64,
        start_usn: Usn,
        cancel: &AtomicBool,
    ) -> UsnPollOutcome;

    /// Immediately cancels any in-flight I/O and releases handles for `volume_guid`.
    fn cancel_volume(&self, volume_guid: &str);

    /// Cancels all active volume operations during service shutdown.
    fn cancel_all(&self);
}

/// Placeholder live volume source ready for Wave 3 wiring to `shell_search::usn::VolumeHandle`.
///
/// Tracks per-volume cancellation flags so `SERVICE_CONTROL_DEVICEEVENT` (`DBT_DEVICEQUERYREMOVE`)
/// and service shutdown already propagate cleanly through the service lifecycle.
#[derive(Default)]
pub struct StubLiveVolumeSource {
    volume_cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl StubLiveVolumeSource {
    /// Creates a new stub live volume source.
    pub fn new() -> Self {
        Self::default()
    }

    fn cancel_flag_for(&self, volume_guid: &str) -> Arc<AtomicBool> {
        let key = volume_guid.to_ascii_lowercase();
        let mut map = self
            .volume_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.entry(key)
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone()
    }
}

impl ServiceVolumeSource for StubLiveVolumeSource {
    fn list_volumes(&self, _include_removable: bool) -> io::Result<Vec<IpcVolumeInfo>> {
        // Wave 3 wiring: delegate to `shell_search::usn::list_local_volumes(include_removable)`
        // and enrich each volume with `VolumeHandle::query_usn_journal()`.
        Ok(Vec::new())
    }

    fn stream_mft_chunks(
        &self,
        volume_guid: &str,
        cancel: &AtomicBool,
        _on_chunk: &mut dyn FnMut(Vec<PackedMftRecord>) -> io::Result<()>,
    ) -> io::Result<MftStreamSummary> {
        let vol_cancel = self.cancel_flag_for(volume_guid);
        if cancel.load(Ordering::Acquire) || vol_cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "volume MFT stream cancelled",
            ));
        }
        // Wave 3 wiring: open `VolumeHandle::open_read_only(volume_guid)` and batch
        // `for_each_mft_record` callbacks into `PackedMftRecord` chunks.
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("live VolumeHandle not wired yet for {volume_guid}"),
        ))
    }

    fn poll_usn_batch(
        &self,
        volume_guid: &str,
        _journal_id: u64,
        _start_usn: Usn,
        cancel: &AtomicBool,
    ) -> UsnPollOutcome {
        let vol_cancel = self.cancel_flag_for(volume_guid);
        if cancel.load(Ordering::Acquire) || vol_cancel.load(Ordering::Acquire) {
            return UsnPollOutcome::Idle;
        }
        // Wave 3 wiring: call `VolumeHandle::read_usn_journal_batch(...)`.
        UsnPollOutcome::Error {
            code: 50,
            message: format!("live USN journal reader not wired yet for {volume_guid}"),
        }
    }

    fn cancel_volume(&self, volume_guid: &str) {
        let key = volume_guid.to_ascii_lowercase();
        let map = self
            .volume_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = map.get(&key) {
            flag.store(true, Ordering::Release);
        }
    }

    fn cancel_all(&self) {
        let map = self
            .volume_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for flag in map.values() {
            flag.store(true, Ordering::Release);
        }
    }
}

/// Scriptable mock volume source for real Windows Named Pipe loopback integration tests.
#[cfg(test)]
pub struct MockVolumeSource {
    state: Mutex<MockVolumeState>,
    cv: Condvar,
}

#[cfg(test)]
#[derive(Default)]
struct MockVolumeState {
    volumes: Vec<IpcVolumeInfo>,
    mft_chunks: HashMap<String, (Vec<Vec<PackedMftRecord>>, MftStreamSummary)>,
    usn_queues: HashMap<String, VecDeque<UsnPollOutcome>>,
    cancelled_volumes: Vec<String>,
    all_cancelled: bool,
}

#[cfg(test)]
impl MockVolumeSource {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MockVolumeState::default()),
            cv: Condvar::new(),
        }
    }

    pub fn add_volume(&self, vol: IpcVolumeInfo) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.volumes.push(vol);
    }

    pub fn set_mft_chunks(
        &self,
        volume_guid: &str,
        chunks: Vec<Vec<PackedMftRecord>>,
        summary: MftStreamSummary,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.mft_chunks
            .insert(volume_guid.to_ascii_lowercase(), (chunks, summary));
    }

    pub fn push_usn_event(&self, volume_guid: &str, outcome: UsnPollOutcome) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.usn_queues
            .entry(volume_guid.to_ascii_lowercase())
            .or_default()
            .push_back(outcome);
        self.cv.notify_all();
    }

    pub fn cancelled_volumes(&self) -> Vec<String> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cancelled_volumes.clone()
    }
}

#[cfg(test)]
impl ServiceVolumeSource for MockVolumeSource {
    fn list_volumes(&self, include_removable: bool) -> io::Result<Vec<IpcVolumeInfo>> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(st
            .volumes
            .iter()
            .filter(|v| include_removable || !v.is_removable)
            .cloned()
            .collect())
    }

    fn stream_mft_chunks(
        &self,
        volume_guid: &str,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(Vec<PackedMftRecord>) -> io::Result<()>,
    ) -> io::Result<MftStreamSummary> {
        let key = volume_guid.to_ascii_lowercase();
        let (chunks, summary) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.mft_chunks.get(&key).cloned().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("unknown mock volume: {volume_guid}"),
                )
            })?
        };
        for chunk in chunks {
            if cancel.load(Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "mock MFT stream cancelled",
                ));
            }
            on_chunk(chunk)?;
        }
        Ok(summary)
    }

    fn poll_usn_batch(
        &self,
        volume_guid: &str,
        _journal_id: u64,
        _start_usn: Usn,
        cancel: &AtomicBool,
    ) -> UsnPollOutcome {
        let key = volume_guid.to_ascii_lowercase();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ev) = st.usn_queues.get_mut(&key).and_then(VecDeque::pop_front) {
            return ev;
        }
        if cancel.load(Ordering::Acquire) || st.all_cancelled {
            return UsnPollOutcome::Idle;
        }
        let (mut st, _) = self
            .cv
            .wait_timeout(st, Duration::from_millis(20))
            .unwrap_or_else(|e| e.into_inner());
        if cancel.load(Ordering::Acquire) || st.all_cancelled {
            return UsnPollOutcome::Idle;
        }
        st.usn_queues
            .get_mut(&key)
            .and_then(VecDeque::pop_front)
            .unwrap_or(UsnPollOutcome::Idle)
    }

    fn cancel_volume(&self, volume_guid: &str) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cancelled_volumes.push(volume_guid.to_string());
        self.cv.notify_all();
    }

    fn cancel_all(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.all_cancelled = true;
        self.cv.notify_all();
    }
}
