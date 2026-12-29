//! Multi-client, reconnectable Named Pipe server for `nanosearch-svc`.
//!
//! Enforces strict local-only SDDL ACLs (`PIPE_SDDL` + `PIPE_REJECT_REMOTE_CLIENTS`) and
//! dispatches `Hello`, `ListVolumes`, `EnumMft`, `SubscribeUsn`, `Unsubscribe`, and
//! `VolumeRemoved` broadcasts across connected clients.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use shell_search::ipc::{
    ClientFrame, PROTOCOL_VERSION, PackedMftRecord, PackedUsnRecord, ServerFrame,
};
use shell_search::usn::types::{Fid, Usn, file_attr};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_NOT_CONNECTED, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::IO::CancelIoEx;
use windows::Win32::System::Pipes::DisconnectNamedPipe;
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

use crate::pipe_io::{
    AcceptOutcome, DEFAULT_IO_POLL_MS, PipeWriter, accept_client, read_client_frame_overlapped,
};
use crate::security::{
    MAX_PIPE_INSTANCES, OwnedHandle, PipeClientIdentity, PipeSecurityDescriptor,
    authenticate_pipe_client, create_manual_reset_event, create_secure_pipe_instance,
    is_path_allowed_for_client, is_users_child_allowed_for_client, signal_event,
    verify_user_profile_isolation,
};
use crate::volume_actor::{ServiceVolumeSource, UsnPollOutcome};
use crate::volume_whitelist::canonical_volume_key;

/// Maximum concurrent USN subscriptions permitted per connected client session.
pub const MAX_USN_SUBSCRIPTIONS_PER_CLIENT: usize = 32;

/// Server error code returned when a client exceeds [`MAX_USN_SUBSCRIPTIONS_PER_CLIENT`]
/// (matches Win32 `ERROR_NOT_ENOUGH_QUOTA`).
pub const ERROR_SUBSCRIPTION_LIMIT_CODE: u32 = 1816;

const ERROR_ACCESS_DENIED_CODE: u32 = 5;
const ERROR_INVALID_PARAMETER_CODE: u32 = 87;
const BUSY_BACKOFF_INITIAL_MS: u32 = 5;
const BUSY_BACKOFF_MAX_MS: u32 = 50;
const PERMIT_WAIT_SLICE_MS: u64 = 25;

/// Bounded concurrency limiter protecting Named Pipe instance allocation from exceeding
/// `MAX_PIPE_INSTANCES` and waking immediately on permit release or server stop.
pub(crate) struct ConnectionLimiter {
    max_connections: usize,
    active: Mutex<usize>,
    cv: Condvar,
}

pub(crate) struct ConnectionPermit {
    limiter: Arc<ConnectionLimiter>,
}

impl ConnectionLimiter {
    pub(crate) fn new(max_connections: usize) -> Arc<Self> {
        Arc::new(Self {
            max_connections: max_connections.max(1),
            active: Mutex::new(0),
            cv: Condvar::new(),
        })
    }

    pub(crate) fn acquire(self: &Arc<Self>, stop: &AtomicBool) -> Option<ConnectionPermit> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.max_connections {
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(active, Duration::from_millis(PERMIT_WAIT_SLICE_MS))
                .unwrap_or_else(|e| e.into_inner());
            active = guard;
        }
        if stop.load(Ordering::Acquire) {
            return None;
        }
        *active += 1;
        Some(ConnectionPermit {
            limiter: Arc::clone(self),
        })
    }

    pub(crate) fn notify_all(&self) {
        let _guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        self.cv.notify_all();
    }

    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        *self.active.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for ConnectionPermit {
    fn drop(&mut self) {
        let mut active = self.limiter.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.limiter.cv.notify_one();
    }
}

struct ActiveSubscription {
    volume_guid: String,
    cancel: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct VolumeProfileFilter {
    users_dir_fids: HashSet<Fid>,
    blocked_dir_fids: HashSet<Fid>,
}

struct ClientRegistryEntry {
    pipe: Arc<OwnedHandle>,
    writer: Arc<PipeWriter>,
    client_cancel: Arc<AtomicBool>,
    owner_sid: Option<String>,
    subscriptions: HashMap<String, ActiveSubscription>,
    profile_filters: HashMap<String, Arc<Mutex<VolumeProfileFilter>>>,
}

type ClientRegistry = Arc<Mutex<HashMap<u64, ClientRegistryEntry>>>;

/// Multi-client Named Pipe server with millisecond cancellation and device-removal broadcast.
pub struct PipeServer {
    pipe_name: String,
    source: Arc<dyn ServiceVolumeSource>,
    stop: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
    accept_poll_ms: u32,
    limiter: Arc<ConnectionLimiter>,
    clients: ClientRegistry,
    next_client_id: AtomicU64,
}

impl PipeServer {
    /// Creates a Named Pipe server bound to `pipe_name` using `source` and `stop`.
    pub fn new(
        pipe_name: impl Into<String>,
        source: Arc<dyn ServiceVolumeSource>,
        stop: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        Ok(Self {
            pipe_name: pipe_name.into(),
            source,
            stop,
            stop_event: Arc::new(create_manual_reset_event()?),
            accept_poll_ms: DEFAULT_IO_POLL_MS,
            limiter: ConnectionLimiter::new(MAX_PIPE_INSTANCES as usize),
            clients: Arc::new(Mutex::new(HashMap::new())),
            next_client_id: AtomicU64::new(1),
        })
    }

    /// Overrides the bounded concurrent session limit (tests only, e.g. to exercise real
    /// kernel `ERROR_PIPE_BUSY` retry recovery).
    #[cfg(test)]
    pub fn with_max_concurrent_sessions(mut self, max: usize) -> Self {
        self.limiter = ConnectionLimiter::new(max);
        self
    }

    /// Configures the accept loop to sleep indefinitely on kernel events (0.0% idle CPU)
    /// until a client connects or [`Self::request_stop`] signals the internal stop event.
    pub fn with_production_idle_wait(mut self) -> Self {
        self.accept_poll_ms = INFINITE;
        self
    }

    /// Signals the server to stop, cancelling all active volume I/O and client pipes immediately.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        signal_event(self.stop_event.raw());
        self.limiter.notify_all();
        self.cancel_all_clients();
        self.source.cancel_all();
    }

    /// Cancels I/O for `volume_guid` and broadcasts [`ServerFrame::VolumeRemoved`] to every
    /// client currently subscribed to that volume.
    pub fn notify_volume_removed(&self, volume_guid: &str) {
        self.source.cancel_volume(volume_guid);
        let key = canonical_volume_key(volume_guid);
        let targets: Vec<(Arc<PipeWriter>, String)> = {
            let mut reg = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            let mut out = Vec::new();
            for entry in reg.values_mut() {
                if let Some(sub) = entry.subscriptions.remove(&key) {
                    sub.cancel.store(true, Ordering::Release);
                    out.push((Arc::clone(&entry.writer), sub.volume_guid));
                }
            }
            out
        };
        for (writer, original_guid) in targets {
            let _ = writer.send_frame(&ServerFrame::VolumeRemoved {
                volume_guid: original_guid,
            });
        }
    }

    /// Cancels all active volume I/O and notifies all active subscribers when Windows reports
    /// a volume removal event without an exact GUID match.
    pub fn notify_all_volumes_removed(&self) {
        self.source.cancel_all();
        let targets: Vec<(Arc<PipeWriter>, String)> = {
            let mut reg = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            let mut out = Vec::new();
            for entry in reg.values_mut() {
                for (_, sub) in entry.subscriptions.drain() {
                    sub.cancel.store(true, Ordering::Release);
                    out.push((Arc::clone(&entry.writer), sub.volume_guid));
                }
            }
            out
        };
        for (writer, guid) in targets {
            let _ = writer.send_frame(&ServerFrame::VolumeRemoved { volume_guid: guid });
        }
    }

    /// Runs the accept loop until `stop` is triggered, then drains and joins all client sessions.
    pub fn run(&self) -> io::Result<()> {
        let security = PipeSecurityDescriptor::default_pipe_acl()?;
        let connect_event = create_manual_reset_event()?;
        let mut client_threads: Vec<JoinHandle<()>> = Vec::new();
        let mut first_instance = true;
        let mut busy_backoff_ms = BUSY_BACKOFF_INITIAL_MS;

        while !self.stop.load(Ordering::Acquire) {
            reap_finished_threads(&mut client_threads);
            let Some(permit) = self.limiter.acquire(&self.stop) else {
                break;
            };

            let pipe = match create_secure_pipe_instance(&self.pipe_name, &security, first_instance)
            {
                Ok(handle) => {
                    first_instance = false;
                    busy_backoff_ms = BUSY_BACKOFF_INITIAL_MS;
                    Arc::new(handle)
                }
                Err(err) if !first_instance && is_pipe_busy_error(&err) => {
                    drop(permit);
                    if wait_stop_or_backoff(self.stop_event.raw(), &self.stop, busy_backoff_ms) {
                        break;
                    }
                    busy_backoff_ms = next_busy_backoff_ms(busy_backoff_ms);
                    continue;
                }
                Err(err) => {
                    drop(permit);
                    return Err(err);
                }
            };

            match accept_client(
                pipe.raw(),
                connect_event.raw(),
                self.stop_event.raw(),
                &self.stop,
                self.accept_poll_ms,
            ) {
                Ok(AcceptOutcome::Stopped) => {
                    drop(pipe);
                    drop(permit);
                    break;
                }
                Ok(AcceptOutcome::Connected) => {
                    if let Ok(handle) = self.spawn_client_session(pipe, permit) {
                        client_threads.push(handle);
                    }
                }
                Err(err) => {
                    drop(pipe);
                    drop(permit);
                    if self.stop.load(Ordering::Acquire) {
                        break;
                    }
                    if is_transient_accept_error(&err) {
                        if wait_stop_or_backoff(
                            self.stop_event.raw(),
                            &self.stop,
                            BUSY_BACKOFF_INITIAL_MS,
                        ) {
                            break;
                        }
                        continue;
                    }
                    return Err(err);
                }
            }
        }

        self.cancel_all_clients();
        self.source.cancel_all();
        for join_handle in client_threads {
            let _ = join_handle.join();
        }
        Ok(())
    }

    fn spawn_client_session(
        &self,
        pipe: Arc<OwnedHandle>,
        permit: ConnectionPermit,
    ) -> io::Result<JoinHandle<()>> {
        let client_id = self.next_client_id.fetch_add(1, Ordering::Relaxed);
        let writer = match PipeWriter::new(Arc::clone(&pipe)) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                drop(pipe);
                drop(permit);
                return Err(err);
            }
        };
        let client_cancel = Arc::new(AtomicBool::new(false));

        {
            let mut reg = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            reg.insert(
                client_id,
                ClientRegistryEntry {
                    pipe: Arc::clone(&pipe),
                    writer: Arc::clone(&writer),
                    client_cancel: Arc::clone(&client_cancel),
                    owner_sid: None,
                    subscriptions: HashMap::new(),
                    profile_filters: HashMap::new(),
                },
            );
        }

        let ctx = ClientSessionCtx {
            client_id,
            pipe,
            writer,
            client_cancel,
            client_identity: None,
            source: Arc::clone(&self.source),
            clients: Arc::clone(&self.clients),
            stop: Arc::clone(&self.stop),
            stop_event: Arc::clone(&self.stop_event),
        };
        Ok(thread::spawn(move || run_client_session(ctx, permit)))
    }

    fn cancel_all_clients(&self) {
        let reg = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        for entry in reg.values() {
            entry.client_cancel.store(true, Ordering::Release);
            for sub in entry.subscriptions.values() {
                sub.cancel.store(true, Ordering::Release);
            }
            // SAFETY: `entry.pipe` is kept alive by `Arc<OwnedHandle>`.
            let _ = unsafe { CancelIoEx(entry.pipe.raw(), None) };
        }
    }
}

struct ClientSessionCtx {
    client_id: u64,
    pipe: Arc<OwnedHandle>,
    writer: Arc<PipeWriter>,
    client_cancel: Arc<AtomicBool>,
    client_identity: Option<PipeClientIdentity>,
    source: Arc<dyn ServiceVolumeSource>,
    clients: ClientRegistry,
    stop: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
}

fn run_client_session(mut ctx: ClientSessionCtx, permit: ConnectionPermit) {
    if let Ok(read_event) = create_manual_reset_event() {
        while !ctx.stop.load(Ordering::Acquire) && !ctx.client_cancel.load(Ordering::Acquire) {
            let frame = match read_client_frame_overlapped(
                ctx.pipe.raw(),
                read_event.raw(),
                ctx.stop_event.raw(),
                &ctx.stop,
            ) {
                Ok(f) => f,
                Err(_) => break,
            };
            if ctx.client_identity.is_none() {
                match authenticate_pipe_client(ctx.pipe.raw()) {
                    Ok(identity) => {
                        let mut reg = ctx.clients.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(entry) = reg.get_mut(&ctx.client_id) {
                            entry.owner_sid = Some(identity.sid.clone());
                        }
                        drop(reg);
                        ctx.client_identity = Some(identity);
                    }
                    Err(err) => {
                        let _ = send_io_error(&ctx.writer, &err);
                        break;
                    }
                }
            }
            if dispatch_client_frame(&ctx, frame).is_err() {
                break;
            }
        }
    }

    ctx.client_cancel.store(true, Ordering::Release);
    let sub_handles = remove_client_and_cancel_subs(&ctx.clients, ctx.client_id);
    for join_handle in sub_handles {
        let _ = join_handle.join();
    }
    // SAFETY: Detach server pipe instance cleanly before closing our `Arc<OwnedHandle>`.
    let _ = unsafe { DisconnectNamedPipe(ctx.pipe.raw()) };
    // Close the Win32 pipe handle BEFORE releasing the concurrency permit so the accept loop
    // does not race against kernel handle teardown.
    drop(ctx);
    drop(permit);
}

fn dispatch_client_frame(ctx: &ClientSessionCtx, frame: ClientFrame) -> io::Result<()> {
    match frame {
        ClientFrame::Hello { version } => {
            if version != PROTOCOL_VERSION {
                return ctx.writer.send_frame(&ServerFrame::Error {
                    code: 1,
                    message: format!(
                        "unsupported protocol version {version} (server={PROTOCOL_VERSION})"
                    ),
                });
            }
            ctx.writer.send_frame(&ServerFrame::HelloAck {
                version: PROTOCOL_VERSION,
                service_pid: std::process::id(),
            })
        }
        ClientFrame::ListVolumes { include_removable } => {
            match ctx.source.list_volumes(include_removable) {
                Ok(vols) => ctx.writer.send_frame(&ServerFrame::VolumeList(vols)),
                Err(err) => send_io_error(&ctx.writer, &err),
            }
        }
        ClientFrame::EnumMft { volume_guid } => handle_enum_mft(ctx, &volume_guid),
        ClientFrame::SubscribeUsn {
            volume_guid,
            journal_id,
            start_usn,
        } => handle_subscribe_usn(ctx, volume_guid, journal_id, start_usn),
        ClientFrame::Unsubscribe { volume_guid } => {
            if let Some(identity) = ctx.client_identity.as_ref() {
                cancel_single_subscription(&ctx.clients, ctx.client_id, identity, &volume_guid);
            }
            Ok(())
        }
    }
}

fn get_or_create_profile_filter(
    clients: &ClientRegistry,
    client_id: u64,
    canonical_key: &str,
) -> Arc<Mutex<VolumeProfileFilter>> {
    let mut reg = clients.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = reg.get_mut(&client_id) {
        Arc::clone(
            entry
                .profile_filters
                .entry(canonical_key.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(VolumeProfileFilter::default()))),
        )
    } else {
        Arc::new(Mutex::new(VolumeProfileFilter::default()))
    }
}

fn filter_mft_chunks_for_client(
    chunks: Vec<Vec<PackedMftRecord>>,
    identity: &PipeClientIdentity,
    filter: &mut VolumeProfileFilter,
) -> Vec<Vec<PackedMftRecord>> {
    if identity.is_elevated_or_system() {
        return chunks;
    }
    let mut dirs: HashMap<Fid, (Fid, &str)> = HashMap::new();
    for chunk in &chunks {
        for rec in chunk {
            if (rec.file_attributes & file_attr::DIRECTORY) != 0 {
                dirs.insert(rec.fid, (rec.parent_fid, rec.name.as_str()));
            }
        }
    }
    filter.users_dir_fids.clear();
    filter.blocked_dir_fids.clear();
    for (&fid, &(parent_fid, name)) in &dirs {
        if name.eq_ignore_ascii_case("users")
            && (parent_fid == fid
                || !dirs.contains_key(&parent_fid)
                || dirs.get(&parent_fid).is_some_and(|&(gp, gn)| gp == parent_fid || gn == "\\" || gn == "."))
        {
            filter.users_dir_fids.insert(fid);
        }
    }
    for (&fid, &(parent_fid, name)) in &dirs {
        if filter.users_dir_fids.contains(&parent_fid) && !is_users_child_allowed_for_client(identity, name) {
            filter.blocked_dir_fids.insert(fid);
        }
    }
    for &fid in dirs.keys() {
        if filter.blocked_dir_fids.contains(&fid) {
            continue;
        }
        let (mut cur, mut chain) = (fid, Vec::new());
        for _ in 0..256 {
            let Some(&(parent_fid, _)) = dirs.get(&cur) else { break };
            if parent_fid == cur { break; }
            chain.push(cur);
            if filter.blocked_dir_fids.contains(&parent_fid) {
                filter.blocked_dir_fids.extend(chain);
                break;
            }
            cur = parent_fid;
        }
    }
    chunks
        .into_iter()
        .filter_map(|mut chunk| {
            chunk.retain(|rec| {
                !filter.blocked_dir_fids.contains(&rec.fid)
                    && !filter.blocked_dir_fids.contains(&rec.parent_fid)
                    && !(filter.users_dir_fids.contains(&rec.parent_fid)
                        && !is_users_child_allowed_for_client(identity, &rec.name))
                    && is_path_allowed_for_client(identity, &rec.name)
            });
            (!chunk.is_empty()).then_some(chunk)
        })
        .collect()
}

fn filter_usn_records_for_client(
    records: Vec<PackedUsnRecord>,
    identity: &PipeClientIdentity,
    filter: &mut VolumeProfileFilter,
) -> Vec<PackedUsnRecord> {
    if identity.is_elevated_or_system() {
        return records;
    }
    records
        .into_iter()
        .filter(|rec| {
            let is_dir = (rec.file_attributes & file_attr::DIRECTORY) != 0;
            let denied_profile_root = filter.users_dir_fids.contains(&rec.parent_fid)
                && !is_users_child_allowed_for_client(identity, &rec.name);
            if denied_profile_root
                || filter.blocked_dir_fids.contains(&rec.fid)
                || filter.blocked_dir_fids.contains(&rec.parent_fid)
            {
                if is_dir {
                    filter.blocked_dir_fids.insert(rec.fid);
                }
                return false;
            }
            is_path_allowed_for_client(identity, &rec.name)
        })
        .collect()
}

fn handle_enum_mft(ctx: &ClientSessionCtx, volume_guid: &str) -> io::Result<()> {
    let Some(identity) = ctx.client_identity.as_ref() else {
        return send_io_error(
            &ctx.writer,
            &io::Error::new(io::ErrorKind::PermissionDenied, "unauthenticated pipe client"),
        );
    };
    if identity.client_pid == 0 {
        return send_io_error(
            &ctx.writer,
            &io::Error::new(io::ErrorKind::PermissionDenied, "invalid client PID"),
        );
    }
    let canonical_path = match ctx.source.authorize_volume(volume_guid) {
        Ok(path) => path,
        Err(err) => return send_io_error(&ctx.writer, &err),
    };
    let canonical_key = canonical_path.to_ascii_lowercase();
    let mut send_err: Option<io::Error> = None;

    if identity.is_elevated_or_system() {
        let res = ctx
            .source
            .stream_mft_chunks(volume_guid, &ctx.client_cancel, &mut |records| {
                if records.is_empty() {
                    return Ok(());
                }
                if let Err(err) = ctx.writer.send_frame(&ServerFrame::MftChunk {
                    volume_guid: volume_guid.to_string(),
                    records,
                }) {
                    send_err = Some(err);
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "client disconnected during MFT chunk",
                    ));
                }
                Ok(())
            });
        if let Some(err) = send_err {
            return Err(err);
        }
        return match res {
            Ok(summary) => ctx.writer.send_frame(&ServerFrame::MftDone {
                volume_guid: volume_guid.to_string(),
                journal_id: summary.journal_id,
                next_usn: summary.next_usn,
            }),
            Err(err) => send_io_error(&ctx.writer, &err),
        };
    }

    // Standard non-elevated client: collect MFT chunks to resolve full `C:\Users\<OtherUser>`
    // subtree FIDs and strip other users' profiles before streaming chunks to the client.
    let mut buffered_chunks: Vec<Vec<PackedMftRecord>> = Vec::new();
    let res = ctx
        .source
        .stream_mft_chunks(volume_guid, &ctx.client_cancel, &mut |records| {
            if !records.is_empty() {
                buffered_chunks.push(records);
            }
            Ok(())
        });

    let summary = match res {
        Ok(summary) => summary,
        Err(err) => return send_io_error(&ctx.writer, &err),
    };

    let filter_arc = get_or_create_profile_filter(&ctx.clients, ctx.client_id, &canonical_key);
    let filtered_chunks = {
        let mut filter = filter_arc.lock().unwrap_or_else(|e| e.into_inner());
        filter_mft_chunks_for_client(buffered_chunks, identity, &mut filter)
    };
    for records in filtered_chunks {
        ctx.writer.send_frame(&ServerFrame::MftChunk {
            volume_guid: volume_guid.to_string(),
            records,
        })?;
    }
    ctx.writer.send_frame(&ServerFrame::MftDone {
        volume_guid: volume_guid.to_string(),
        journal_id: summary.journal_id,
        next_usn: summary.next_usn,
    })
}

struct UsnPumpArgs {
    source: Arc<dyn ServiceVolumeSource>,
    writer: Arc<PipeWriter>,
    clients: ClientRegistry,
    client_id: u64,
    client_identity: PipeClientIdentity,
    profile_filter: Arc<Mutex<VolumeProfileFilter>>,
    volume_guid: String,
    canonical_key: String,
    journal_id: u64,
    start_usn: Usn,
    sub_cancel: Arc<AtomicBool>,
    client_cancel: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

fn handle_subscribe_usn(
    ctx: &ClientSessionCtx,
    volume_guid: String,
    journal_id: u64,
    start_usn: Usn,
) -> io::Result<()> {
    let Some(identity) = ctx.client_identity.as_ref() else {
        return send_io_error(
            &ctx.writer,
            &io::Error::new(io::ErrorKind::PermissionDenied, "unauthenticated pipe client"),
        );
    };
    let canonical_path = match ctx.source.authorize_volume(&volume_guid) {
        Ok(path) => path,
        Err(err) => return send_io_error(&ctx.writer, &err),
    };
    let canonical_key = canonical_path.to_ascii_lowercase();

    // Deduplicate same-volume subscriptions without consuming extra quota, and enforce the
    // per-client cap before spawning any new pump thread.
    let previous = {
        let mut reg = ctx.clients.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = reg.get_mut(&ctx.client_id) else {
            return Ok(());
        };
        if let Some(owner_sid) = entry.owner_sid.as_deref()
            && let Err(err) = verify_user_profile_isolation(identity, owner_sid)
        {
            drop(reg);
            return send_io_error(&ctx.writer, &err);
        }
        if let Some(prev) = entry.subscriptions.remove(&canonical_key) {
            Some(prev)
        } else if entry.subscriptions.len() >= MAX_USN_SUBSCRIPTIONS_PER_CLIENT {
            drop(reg);
            return ctx.writer.send_frame(&ServerFrame::Error {
                code: ERROR_SUBSCRIPTION_LIMIT_CODE,
                message: format!(
                    "USN subscription limit exceeded: maximum {MAX_USN_SUBSCRIPTIONS_PER_CLIENT} per client"
                ),
            });
        } else {
            None
        }
    };

    if let Some(mut prev) = previous {
        prev.cancel.store(true, Ordering::Release);
        if let Some(join_handle) = prev.join_handle.take() {
            let _ = join_handle.join();
        }
    }

    let profile_filter = get_or_create_profile_filter(&ctx.clients, ctx.client_id, &canonical_key);
    let sub_cancel = Arc::new(AtomicBool::new(false));
    let args = UsnPumpArgs {
        source: Arc::clone(&ctx.source),
        writer: Arc::clone(&ctx.writer),
        clients: Arc::clone(&ctx.clients),
        client_id: ctx.client_id,
        client_identity: identity.clone(),
        profile_filter,
        volume_guid: volume_guid.clone(),
        canonical_key: canonical_key.clone(),
        journal_id,
        start_usn,
        sub_cancel: Arc::clone(&sub_cancel),
        client_cancel: Arc::clone(&ctx.client_cancel),
        stop: Arc::clone(&ctx.stop),
    };
    let join_handle = thread::spawn(move || run_usn_pump(args));

    let mut reg = ctx.clients.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = reg.get_mut(&ctx.client_id) {
        entry.subscriptions.insert(
            canonical_key,
            ActiveSubscription {
                volume_guid,
                cancel: sub_cancel,
                join_handle: Some(join_handle),
            },
        );
    } else {
        drop(reg);
        sub_cancel.store(true, Ordering::Release);
        let _ = join_handle.join();
    }
    Ok(())
}

fn run_usn_pump(args: UsnPumpArgs) {
    let mut current_usn = args.start_usn;
    while !args.sub_cancel.load(Ordering::Acquire)
        && !args.client_cancel.load(Ordering::Acquire)
        && !args.stop.load(Ordering::Acquire)
    {
        match args.source.poll_usn_batch(
            &args.volume_guid,
            args.journal_id,
            current_usn,
            &args.sub_cancel,
        ) {
            UsnPollOutcome::Idle => {}
            UsnPollOutcome::Batch { next_usn, records } => {
                current_usn = next_usn;
                let records = if args.client_identity.is_elevated_or_system() {
                    records
                } else {
                    let mut filter = args.profile_filter.lock().unwrap_or_else(|e| e.into_inner());
                    filter_usn_records_for_client(records, &args.client_identity, &mut filter)
                };
                if records.is_empty() {
                    continue;
                }
                if args
                    .writer
                    .send_frame(&ServerFrame::UsnBatch {
                        volume_guid: args.volume_guid.clone(),
                        next_usn,
                        records,
                    })
                    .is_err()
                {
                    break;
                }
            }
            UsnPollOutcome::JournalInvalidated { reason } => {
                let _ = args.writer.send_frame(&ServerFrame::JournalInvalidated {
                    volume_guid: args.volume_guid.clone(),
                    reason,
                });
                break;
            }
            UsnPollOutcome::VolumeRemoved => {
                let _ = args.writer.send_frame(&ServerFrame::VolumeRemoved {
                    volume_guid: args.volume_guid.clone(),
                });
                break;
            }
            UsnPollOutcome::Error { code, message } => {
                let _ = args.writer.send_frame(&ServerFrame::Error { code, message });
                break;
            }
        }
    }

    let mut reg = args.clients.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = reg.get_mut(&args.client_id)
        && let Some(sub) = entry.subscriptions.get(&args.canonical_key)
        && Arc::ptr_eq(&sub.cancel, &args.sub_cancel)
    {
        entry.subscriptions.remove(&args.canonical_key);
    }
}

fn cancel_single_subscription(
    clients: &ClientRegistry,
    client_id: u64,
    identity: &PipeClientIdentity,
    volume_guid: &str,
) {
    let key = canonical_volume_key(volume_guid);
    let removed = {
        let mut reg = clients.lock().unwrap_or_else(|e| e.into_inner());
        reg.get_mut(&client_id).and_then(|entry| {
            if let Some(owner_sid) = entry.owner_sid.as_deref()
                && verify_user_profile_isolation(identity, owner_sid).is_err()
            {
                return None;
            }
            entry.subscriptions.remove(&key)
        })
    };
    if let Some(mut sub) = removed {
        sub.cancel.store(true, Ordering::Release);
        if let Some(join_handle) = sub.join_handle.take() {
            let _ = join_handle.join();
        }
    }
}

fn remove_client_and_cancel_subs(clients: &ClientRegistry, client_id: u64) -> Vec<JoinHandle<()>> {
    let removed = {
        let mut reg = clients.lock().unwrap_or_else(|e| e.into_inner());
        reg.remove(&client_id)
    };
    let mut handles = Vec::new();
    if let Some(mut entry) = removed {
        for (_, mut sub) in entry.subscriptions.drain() {
            sub.cancel.store(true, Ordering::Release);
            if let Some(h) = sub.join_handle.take() {
                handles.push(h);
            }
        }
    }
    handles
}

fn send_io_error(writer: &PipeWriter, err: &io::Error) -> io::Result<()> {
    let code = match err.kind() {
        io::ErrorKind::InvalidInput => ERROR_INVALID_PARAMETER_CODE,
        io::ErrorKind::PermissionDenied => ERROR_ACCESS_DENIED_CODE,
        _ => err.raw_os_error().unwrap_or(1) as u32,
    };
    writer.send_frame(&ServerFrame::Error {
        code,
        message: err.to_string(),
    })
}

pub(crate) fn is_pipe_busy_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(code) if code == ERROR_PIPE_BUSY.0 as i32 || code == ERROR_PIPE_BUSY.to_hresult().0
    )
}

pub(crate) fn next_busy_backoff_ms(current_ms: u32) -> u32 {
    current_ms
        .saturating_mul(2)
        .clamp(BUSY_BACKOFF_INITIAL_MS, BUSY_BACKOFF_MAX_MS)
}

fn is_transient_accept_error(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
    ) {
        return true;
    }
    matches!(
        err.raw_os_error(),
        Some(code)
            if code == ERROR_PIPE_BUSY.0 as i32
                || code == ERROR_PIPE_BUSY.to_hresult().0
                || code == ERROR_NO_DATA.0 as i32
                || code == ERROR_NO_DATA.to_hresult().0
                || code == ERROR_BROKEN_PIPE.0 as i32
                || code == ERROR_BROKEN_PIPE.to_hresult().0
                || code == ERROR_PIPE_NOT_CONNECTED.0 as i32
                || code == ERROR_PIPE_NOT_CONNECTED.to_hresult().0
                || code == ERROR_OPERATION_ABORTED.0 as i32
                || code == ERROR_OPERATION_ABORTED.to_hresult().0
    )
}

fn wait_stop_or_backoff(stop_event: HANDLE, stop: &AtomicBool, backoff_ms: u32) -> bool {
    if stop.load(Ordering::Acquire) {
        return true;
    }
    // SAFETY: `stop_event` is a valid manual-reset event owned by `PipeServer`.
    let rc = unsafe { WaitForSingleObject(stop_event, backoff_ms) };
    rc == WAIT_OBJECT_0 || stop.load(Ordering::Acquire)
}

fn reap_finished_threads(threads: &mut Vec<JoinHandle<()>>) {
    let mut i = 0;
    while i < threads.len() {
        if threads[i].is_finished() {
            let join_handle = threads.swap_remove(i);
            let _ = join_handle.join();
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod profile_isolation_tests {
    use super::*;
    use crate::security::user_profile_prefix_for_account;

    #[test]
    fn mft_and_usn_filter_isolates_other_users_profiles_for_standard_clients() {
        let mft = |fid, parent, dir, name: &str| PackedMftRecord {
            fid: Fid::from_ntfs(fid), parent_fid: Fid::from_ntfs(parent), usn: fid as i64,
            file_attributes: if dir { file_attr::DIRECTORY } else { 0 }, name: name.into(),
        };
        let alice = PipeClientIdentity {
            sid: "S-1-5-21-100-200-300-1001".into(), client_pid: 1001, is_system_or_admin: false,
            account_name: Some("Alice".into()), allowed_user_profile_prefix: user_profile_prefix_for_account("Alice"),
        };
        let chunks = vec![vec![
            mft(10, 5, true, "Users"), mft(11, 10, true, "Alice"), mft(12, 10, true, "Bob"),
            mft(13, 10, true, "Public"), mft(20, 11, false, "alice_notes.txt"),
            mft(21, 12, true, "Documents"), mft(22, 21, false, "bob_secret.docx"), mft(23, 13, false, "shared.txt"),
        ]];
        let mut filter = VolumeProfileFilter::default();
        let filtered = filter_mft_chunks_for_client(chunks.clone(), &alice, &mut filter);
        let names: Vec<&str> = filtered.iter().flatten().map(|r| r.name.as_str()).collect();
        assert!(names.contains(&"Alice") && names.contains(&"alice_notes.txt") && names.contains(&"shared.txt"));
        assert!(!names.contains(&"Bob") && !names.contains(&"Documents") && !names.contains(&"bob_secret.docx"));

        let usn = vec![
            PackedUsnRecord { fid: Fid::from_ntfs(30), parent_fid: Fid::from_ntfs(21), usn: 9, timestamp_100ns: 0, reason: 0, file_attributes: 0, name: "bob_new.txt".into() },
            PackedUsnRecord { fid: Fid::from_ntfs(31), parent_fid: Fid::from_ntfs(11), usn: 10, timestamp_100ns: 0, reason: 0, file_attributes: 0, name: "alice_new.txt".into() },
        ];
        let usn_kept = filter_usn_records_for_client(usn, &alice, &mut filter);
        assert_eq!(usn_kept.len(), 1);
        assert_eq!(usn_kept[0].name, "alice_new.txt");

        let system = PipeClientIdentity {
            sid: "S-1-5-18".into(), client_pid: 4, is_system_or_admin: true,
            account_name: Some("SYSTEM".into()), allowed_user_profile_prefix: None,
        };
        assert_eq!(filter_mft_chunks_for_client(chunks, &system, &mut VolumeProfileFilter::default()).iter().flatten().count(), 8);
    }
}
