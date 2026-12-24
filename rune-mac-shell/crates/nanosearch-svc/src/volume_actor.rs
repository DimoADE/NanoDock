//! Volume source abstraction (`ServiceVolumeSource`) for `nanosearch-svc`.
//!
//! Decouples the Named Pipe server from direct Win32 volume handles so:
//! - Loopback integration tests can inject deterministic [`MockVolumeSource`] streams
//!   (MFT chunks, USN batches, journal invalidation, volume hot-unplug).
//! - Production service mode uses [`StubLiveVolumeSource`] (ready for single-line Wave 3
//!   wiring to `shell_search::usn::VolumeHandle`).

use std::collections::HashMap;
#[cfg(test)]
use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::Condvar;
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;

use shell_search::ipc::{IpcVolumeInfo, PackedMftRecord, PackedUsnRecord};
use shell_search::usn::{Usn, VolumeFsKind, VolumeHandle, list_local_volumes, usn_error};

use crate::volume_whitelist::{LocalVolumeWhitelist, canonical_volume_key};
#[cfg(test)]
use crate::volume_whitelist::validate_strict_volume_guid;

const DEFAULT_JOURNAL_MAX_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_JOURNAL_ALLOC_DELTA: u64 = 4 * 1024 * 1024;
const MFT_STREAM_CHUNK_SIZE: usize = 2_048;

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PATH_NOT_FOUND: i32 = 3;
const ERROR_INVALID_HANDLE: i32 = 6;
const ERROR_BAD_UNIT: i32 = 20;
const ERROR_NOT_READY: i32 = 21;
const ERROR_OPERATION_ABORTED: i32 = 995;
const ERROR_NO_MEDIA_IN_DRIVE: i32 = 1112;
const ERROR_DEVICE_NOT_CONNECTED: i32 = 1167;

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

const ERROR_ACCESS_DENIED_CODE: u32 = 5;
const ERROR_INVALID_PARAMETER_CODE: u32 = 87;

fn auth_error_code(err: &io::Error) -> u32 {
    match err.kind() {
        io::ErrorKind::InvalidInput => ERROR_INVALID_PARAMETER_CODE,
        io::ErrorKind::PermissionDenied => ERROR_ACCESS_DENIED_CODE,
        _ => err.raw_os_error().unwrap_or(1) as u32,
    }
}

/// Strictly read-only volume access interface consumed by [`crate::pipe_server::PipeServer`].
pub trait ServiceVolumeSource: Send + Sync {
    /// Strictly validates `volume_guid` format (`\\?\Volume{GUID}`) and checks membership in
    /// the server's authorized volume whitelist, returning the canonical device path without
    /// a trailing backslash.
    fn authorize_volume(&self, volume_guid: &str) -> io::Result<String>;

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

struct ActiveVolumeOp {
    cancel: Arc<AtomicBool>,
    handle: Arc<VolumeHandle>,
}

/// Production read-only live volume source backed by `shell_search::usn::VolumeHandle`.
///
/// Enforces a local fixed (`DRIVE_FIXED`) NTFS/ReFS volume whitelist and tracks per-volume
/// active handles and cancellation tokens so `SERVICE_CONTROL_DEVICEEVENT`
/// (`DBT_DEVICEQUERYREMOVE`) and service shutdown immediately cancel in-flight overlapped
/// `DeviceIoControl` calls and release handles in <1ms.
pub struct LiveVolumeSource {
    all_cancelled: AtomicBool,
    active_ops: Mutex<HashMap<String, Vec<ActiveVolumeOp>>>,
    usn_handles: Mutex<HashMap<String, Arc<VolumeHandle>>>,
    whitelist: LocalVolumeWhitelist,
}

impl Default for LiveVolumeSource {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveVolumeSource {
    /// Creates a new production live volume source with a local fixed NTFS/ReFS whitelist.
    pub fn new() -> Self {
        Self {
            all_cancelled: AtomicBool::new(false),
            active_ops: Mutex::new(HashMap::new()),
            usn_handles: Mutex::new(HashMap::new()),
            whitelist: LocalVolumeWhitelist::new_live(),
        }
    }

    fn register_op(
        &self,
        key: &str,
        op_cancel: Arc<AtomicBool>,
        handle: Arc<VolumeHandle>,
    ) -> ActiveOpGuard<'_> {
        let mut map = self.active_ops.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key.to_owned()).or_default().push(ActiveVolumeOp {
            cancel: Arc::clone(&op_cancel),
            handle: Arc::clone(&handle),
        });
        ActiveOpGuard {
            source: self,
            key: key.to_owned(),
            op_cancel,
        }
    }

    fn get_or_open_usn_handle(&self, key: &str, volume_guid: &str) -> io::Result<Arc<VolumeHandle>> {
        if let Some(existing) = self
            .usn_handles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
        {
            return Ok(existing);
        }
        let opened = Arc::new(VolumeHandle::open_read_only(volume_guid)?);
        let mut map = self.usn_handles.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map
            .entry(key.to_owned())
            .or_insert_with(|| Arc::clone(&opened));
        Ok(Arc::clone(entry))
    }

    fn drop_usn_handle(&self, key: &str) {
        if let Some(handle) = self
            .usn_handles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key)
        {
            let _ = handle.cancel_io();
        }
    }
}

struct ActiveOpGuard<'a> {
    source: &'a LiveVolumeSource,
    key: String,
    op_cancel: Arc<AtomicBool>,
}

impl Drop for ActiveOpGuard<'_> {
    fn drop(&mut self) {
        let mut map = self
            .source
            .active_ops
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(list) = map.get_mut(&self.key) {
            list.retain(|op| !Arc::ptr_eq(&op.cancel, &self.op_cancel));
            if list.is_empty() {
                map.remove(&self.key);
            }
        }
    }
}

fn query_or_create_usn_journal(
    handle: &VolumeHandle,
) -> io::Result<shell_search::usn::UsnJournalInfo> {
    match handle.query_usn_journal() {
        Ok(info) => Ok(info),
        Err(err) if err.raw_os_error() == Some(usn_error::JOURNAL_NOT_ACTIVE) => {
            handle.create_usn_journal(DEFAULT_JOURNAL_MAX_BYTES, DEFAULT_JOURNAL_ALLOC_DELTA)?;
            handle.query_usn_journal()
        }
        Err(err) => Err(err),
    }
}

fn is_volume_removed_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(
            ERROR_FILE_NOT_FOUND
                | ERROR_PATH_NOT_FOUND
                | ERROR_INVALID_HANDLE
                | ERROR_BAD_UNIT
                | ERROR_NOT_READY
                | ERROR_NO_MEDIA_IN_DRIVE
                | ERROR_DEVICE_NOT_CONNECTED
        )
    )
}

fn is_journal_invalidated_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(
            usn_error::JOURNAL_ENTRY_DELETED
                | usn_error::JOURNAL_NOT_ACTIVE
                | usn_error::JOURNAL_DELETE_IN_PROGRESS
        )
    )
}

impl ServiceVolumeSource for LiveVolumeSource {
    fn authorize_volume(&self, volume_guid: &str) -> io::Result<String> {
        self.whitelist.authorize_volume(volume_guid)
    }

    fn list_volumes(&self, _include_removable: bool) -> io::Result<Vec<IpcVolumeInfo>> {
        // Only advertise local fixed NTFS/ReFS volumes that satisfy the server whitelist.
        let descriptors = list_local_volumes(false)?;
        let mut out = Vec::new();
        for desc in descriptors {
            if !matches!(desc.fs_kind, VolumeFsKind::Ntfs | VolumeFsKind::Refs) {
                continue;
            }
            let Ok(canonical_path) = self.authorize_volume(&desc.volume_guid) else {
                continue;
            };
            let Ok(handle) = VolumeHandle::open_read_only(&canonical_path) else {
                continue;
            };
            let (journal_id, lowest_valid_usn, next_usn) = match query_or_create_usn_journal(&handle)
            {
                Ok(info) => (info.usn_journal_id, info.lowest_valid_usn, info.next_usn),
                Err(_) => (0, 0, 0),
            };
            out.push(IpcVolumeInfo {
                mount_point: desc.mount_point,
                volume_guid: desc.volume_guid,
                label: desc.label,
                fs_kind: desc.fs_kind,
                is_removable: desc.is_removable,
                usn_journal_id: journal_id,
                lowest_valid_usn,
                next_usn,
            });
        }
        Ok(out)
    }

    fn stream_mft_chunks(
        &self,
        volume_guid: &str,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(Vec<PackedMftRecord>) -> io::Result<()>,
    ) -> io::Result<MftStreamSummary> {
        if cancel.load(Ordering::Acquire) || self.all_cancelled.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "volume MFT stream cancelled",
            ));
        }

        let canonical_path = self.authorize_volume(volume_guid)?;
        let key = canonical_path.to_ascii_lowercase();
        let handle = Arc::new(VolumeHandle::open_read_only(&canonical_path)?);
        let op_cancel = Arc::new(AtomicBool::new(false));
        let _guard = self.register_op(&key, Arc::clone(&op_cancel), Arc::clone(&handle));

        let journal_id = query_or_create_usn_journal(&handle)
            .map(|info| info.usn_journal_id)
            .unwrap_or(0);

        let mut batch = Vec::<PackedMftRecord>::with_capacity(MFT_STREAM_CHUNK_SIZE);
        let mut chunk_err: Option<io::Error> = None;

        let enum_res = handle.for_each_mft_record(&op_cancel, |rec| {
            if chunk_err.is_some() {
                return;
            }
            if cancel.load(Ordering::Acquire) || self.all_cancelled.load(Ordering::Acquire) {
                op_cancel.store(true, Ordering::Release);
                return;
            }
            let name = String::from_utf16_lossy(rec.name_utf16);
            if name.is_empty() {
                return;
            }
            batch.push(PackedMftRecord {
                fid: rec.fid,
                parent_fid: rec.parent_fid,
                usn: rec.usn,
                file_attributes: rec.file_attributes,
                name,
            });
            if batch.len() >= MFT_STREAM_CHUNK_SIZE {
                let to_send = std::mem::replace(
                    &mut batch,
                    Vec::with_capacity(MFT_STREAM_CHUNK_SIZE),
                );
                if let Err(err) = on_chunk(to_send) {
                    chunk_err = Some(err);
                    op_cancel.store(true, Ordering::Release);
                    let _ = handle.cancel_io();
                }
            }
        });

        if let Some(err) = chunk_err {
            return Err(err);
        }
        let next_usn = enum_res?;
        if !batch.is_empty() {
            on_chunk(batch)?;
        }
        Ok(MftStreamSummary {
            journal_id,
            next_usn,
        })
    }

    fn poll_usn_batch(
        &self,
        volume_guid: &str,
        journal_id: u64,
        start_usn: Usn,
        cancel: &AtomicBool,
    ) -> UsnPollOutcome {
        if cancel.load(Ordering::Acquire) || self.all_cancelled.load(Ordering::Acquire) {
            return UsnPollOutcome::Idle;
        }
        let canonical_path = match self.authorize_volume(volume_guid) {
            Ok(path) => path,
            Err(err) => {
                return UsnPollOutcome::Error {
                    code: auth_error_code(&err),
                    message: err.to_string(),
                };
            }
        };
        let key = canonical_path.to_ascii_lowercase();
        let handle = match self.get_or_open_usn_handle(&key, &canonical_path) {
            Ok(h) => h,
            Err(err) if is_volume_removed_error(&err) => return UsnPollOutcome::VolumeRemoved,
            Err(err) => {
                return UsnPollOutcome::Error {
                    code: err.raw_os_error().unwrap_or(1) as u32,
                    message: err.to_string(),
                };
            }
        };

        let op_cancel = Arc::new(AtomicBool::new(false));
        let _guard = self.register_op(&key, Arc::clone(&op_cancel), Arc::clone(&handle));

        let mut cursor = start_usn;
        let mut records = Vec::<PackedUsnRecord>::with_capacity(128);
        loop {
            if cancel.load(Ordering::Acquire)
                || op_cancel.load(Ordering::Acquire)
                || self.all_cancelled.load(Ordering::Acquire)
            {
                return UsnPollOutcome::Idle;
            }
            records.clear();
            let res = handle.read_usn_journal_batch(
                journal_id,
                cursor,
                true,
                cancel,
                |rec| {
                    let name = String::from_utf16_lossy(rec.name_utf16);
                    records.push(PackedUsnRecord {
                        fid: rec.fid,
                        parent_fid: rec.parent_fid,
                        usn: rec.usn,
                        timestamp_100ns: rec.timestamp_100ns,
                        reason: rec.reason,
                        file_attributes: rec.file_attributes,
                        name,
                    });
                },
            );
            match res {
                Ok(next_usn) => {
                    if !records.is_empty() {
                        return UsnPollOutcome::Batch { next_usn, records };
                    }
                    if next_usn > cursor {
                        cursor = next_usn;
                        continue;
                    }
                    return UsnPollOutcome::Idle;
                }
                Err(err) if is_journal_invalidated_error(&err) => {
                    self.drop_usn_handle(&key);
                    return UsnPollOutcome::JournalInvalidated {
                        reason: err.to_string(),
                    };
                }
                Err(err) if is_volume_removed_error(&err) => {
                    self.drop_usn_handle(&key);
                    return UsnPollOutcome::VolumeRemoved;
                }
                Err(err)
                    if err.kind() == io::ErrorKind::Interrupted
                        || err.raw_os_error() == Some(ERROR_OPERATION_ABORTED) =>
                {
                    return UsnPollOutcome::Idle;
                }
                Err(err) => {
                    self.drop_usn_handle(&key);
                    return UsnPollOutcome::Error {
                        code: err.raw_os_error().unwrap_or(1) as u32,
                        message: err.to_string(),
                    };
                }
            }
        }
    }

    fn cancel_volume(&self, volume_guid: &str) {
        let key = canonical_volume_key(volume_guid);
        let ops: Vec<(Arc<AtomicBool>, Arc<VolumeHandle>)> = {
            let map = self.active_ops.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&key)
                .map(|list| {
                    list.iter()
                        .map(|op| (Arc::clone(&op.cancel), Arc::clone(&op.handle)))
                        .collect()
                })
                .unwrap_or_default()
        };
        for (flag, handle) in ops {
            flag.store(true, Ordering::Release);
            let _ = handle.cancel_io();
        }
        self.drop_usn_handle(&key);
    }

    fn cancel_all(&self) {
        self.all_cancelled.store(true, Ordering::Release);
        let ops: Vec<(Arc<AtomicBool>, Arc<VolumeHandle>)> = {
            let map = self.active_ops.lock().unwrap_or_else(|e| e.into_inner());
            map.values()
                .flat_map(|list| {
                    list.iter()
                        .map(|op| (Arc::clone(&op.cancel), Arc::clone(&op.handle)))
                })
                .collect()
        };
        for (flag, handle) in ops {
            flag.store(true, Ordering::Release);
            let _ = handle.cancel_io();
        }
        let handles: Vec<Arc<VolumeHandle>> = {
            let mut map = self.usn_handles.lock().unwrap_or_else(|e| e.into_inner());
            map.drain().map(|(_, h)| h).collect()
        };
        for h in handles {
            let _ = h.cancel_io();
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
    whitelist: HashSet<String>,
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
        if let Ok(canonical) = validate_strict_volume_guid(&vol.volume_guid) {
            st.whitelist.insert(canonical.to_ascii_lowercase());
        }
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
            .insert(canonical_volume_key(volume_guid), (chunks, summary));
    }

    pub fn push_usn_event(&self, volume_guid: &str, outcome: UsnPollOutcome) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.usn_queues
            .entry(canonical_volume_key(volume_guid))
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
    fn authorize_volume(&self, volume_guid: &str) -> io::Result<String> {
        let canonical = validate_strict_volume_guid(volume_guid)?;
        let key = canonical.to_ascii_lowercase();
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.whitelist.contains(&key) {
            Ok(canonical)
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("volume is not in local fixed volume whitelist: {canonical}"),
            ))
        }
    }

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
        let canonical = self.authorize_volume(volume_guid)?;
        let key = canonical.to_ascii_lowercase();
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
        let canonical = match self.authorize_volume(volume_guid) {
            Ok(p) => p,
            Err(err) => {
                return UsnPollOutcome::Error {
                    code: auth_error_code(&err),
                    message: err.to_string(),
                };
            }
        };
        let key = canonical.to_ascii_lowercase();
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
