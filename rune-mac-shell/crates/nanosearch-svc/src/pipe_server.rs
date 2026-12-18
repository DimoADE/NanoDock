//! Multi-client, reconnectable Named Pipe server for `nanosearch-svc`.
//!
//! Enforces strict local-only SDDL ACLs (`PIPE_SDDL` + `PIPE_REJECT_REMOTE_CLIENTS`) and
//! dispatches `Hello`, `ListVolumes`, `EnumMft`, `SubscribeUsn`, `Unsubscribe`, and
//! `VolumeRemoved` broadcasts across connected clients.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use shell_search::ipc::{ClientFrame, PROTOCOL_VERSION, ServerFrame};
use shell_search::usn::Usn;
use windows::Win32::System::IO::CancelIoEx;
use windows::Win32::System::Pipes::DisconnectNamedPipe;
use windows::Win32::System::Threading::INFINITE;

use crate::pipe_io::{
    AcceptOutcome, DEFAULT_IO_POLL_MS, PipeWriter, accept_client, read_client_frame_overlapped,
};
use crate::security::{
    OwnedHandle, PipeSecurityDescriptor, create_manual_reset_event, create_secure_pipe_instance,
    signal_event,
};
use crate::volume_actor::{ServiceVolumeSource, UsnPollOutcome};

struct ActiveSubscription {
    volume_guid: String,
    cancel: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

struct ClientRegistryEntry {
    pipe: Arc<OwnedHandle>,
    writer: Arc<PipeWriter>,
    client_cancel: Arc<AtomicBool>,
    subscriptions: HashMap<String, ActiveSubscription>,
}

type ClientRegistry = Arc<Mutex<HashMap<u64, ClientRegistryEntry>>>;

/// Multi-client Named Pipe server with millisecond cancellation and device-removal broadcast.
pub struct PipeServer {
    pipe_name: String,
    source: Arc<dyn ServiceVolumeSource>,
    stop: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
    accept_poll_ms: u32,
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
            clients: Arc::new(Mutex::new(HashMap::new())),
            next_client_id: AtomicU64::new(1),
        })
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
        self.cancel_all_clients();
        self.source.cancel_all();
    }

    /// Cancels I/O for `volume_guid` and broadcasts [`ServerFrame::VolumeRemoved`] to every
    /// client currently subscribed to that volume.
    pub fn notify_volume_removed(&self, volume_guid: &str) {
        self.source.cancel_volume(volume_guid);
        let key = volume_guid.to_ascii_lowercase();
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

        while !self.stop.load(Ordering::Acquire) {
            reap_finished_threads(&mut client_threads);
            let pipe = Arc::new(create_secure_pipe_instance(
                &self.pipe_name,
                &security,
                first_instance,
            )?);
            first_instance = false;

            match accept_client(
                pipe.raw(),
                connect_event.raw(),
                self.stop_event.raw(),
                &self.stop,
                self.accept_poll_ms,
            )? {
                AcceptOutcome::Stopped => break,
                AcceptOutcome::Connected => {
                    if let Ok(handle) = self.spawn_client_session(pipe) {
                        client_threads.push(handle);
                    }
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

    fn spawn_client_session(&self, pipe: Arc<OwnedHandle>) -> io::Result<JoinHandle<()>> {
        let client_id = self.next_client_id.fetch_add(1, Ordering::Relaxed);
        let writer = Arc::new(PipeWriter::new(Arc::clone(&pipe))?);
        let client_cancel = Arc::new(AtomicBool::new(false));

        {
            let mut reg = self.clients.lock().unwrap_or_else(|e| e.into_inner());
            reg.insert(
                client_id,
                ClientRegistryEntry {
                    pipe: Arc::clone(&pipe),
                    writer: Arc::clone(&writer),
                    client_cancel: Arc::clone(&client_cancel),
                    subscriptions: HashMap::new(),
                },
            );
        }

        let ctx = ClientSessionCtx {
            client_id,
            pipe,
            writer,
            client_cancel,
            source: Arc::clone(&self.source),
            clients: Arc::clone(&self.clients),
            stop: Arc::clone(&self.stop),
            stop_event: Arc::clone(&self.stop_event),
        };
        Ok(thread::spawn(move || run_client_session(ctx)))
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
    source: Arc<dyn ServiceVolumeSource>,
    clients: ClientRegistry,
    stop: Arc<AtomicBool>,
    stop_event: Arc<OwnedHandle>,
}

fn run_client_session(ctx: ClientSessionCtx) {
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
    // SAFETY: Detach server pipe instance cleanly before dropping our `Arc<OwnedHandle>`.
    let _ = unsafe { DisconnectNamedPipe(ctx.pipe.raw()) };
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
        } => {
            start_usn_subscription(ctx, volume_guid, journal_id, start_usn);
            Ok(())
        }
        ClientFrame::Unsubscribe { volume_guid } => {
            cancel_single_subscription(&ctx.clients, ctx.client_id, &volume_guid);
            Ok(())
        }
    }
}

fn handle_enum_mft(ctx: &ClientSessionCtx, volume_guid: &str) -> io::Result<()> {
    let mut send_err: Option<io::Error> = None;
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
    match res {
        Ok(summary) => ctx.writer.send_frame(&ServerFrame::MftDone {
            volume_guid: volume_guid.to_string(),
            journal_id: summary.journal_id,
            next_usn: summary.next_usn,
        }),
        Err(err) => send_io_error(&ctx.writer, &err),
    }
}

struct UsnPumpArgs {
    source: Arc<dyn ServiceVolumeSource>,
    writer: Arc<PipeWriter>,
    clients: ClientRegistry,
    client_id: u64,
    volume_guid: String,
    journal_id: u64,
    start_usn: Usn,
    sub_cancel: Arc<AtomicBool>,
    client_cancel: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

fn start_usn_subscription(
    ctx: &ClientSessionCtx,
    volume_guid: String,
    journal_id: u64,
    start_usn: Usn,
) {
    cancel_single_subscription(&ctx.clients, ctx.client_id, &volume_guid);

    let sub_cancel = Arc::new(AtomicBool::new(false));
    let key = volume_guid.to_ascii_lowercase();
    let args = UsnPumpArgs {
        source: Arc::clone(&ctx.source),
        writer: Arc::clone(&ctx.writer),
        clients: Arc::clone(&ctx.clients),
        client_id: ctx.client_id,
        volume_guid: volume_guid.clone(),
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
            key,
            ActiveSubscription {
                volume_guid,
                cancel: sub_cancel,
                join_handle: Some(join_handle),
            },
        );
    } else {
        sub_cancel.store(true, Ordering::Release);
        let _ = join_handle.join();
    }
}

fn run_usn_pump(args: UsnPumpArgs) {
    let key = args.volume_guid.to_ascii_lowercase();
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
        && let Some(sub) = entry.subscriptions.get(&key)
        && Arc::ptr_eq(&sub.cancel, &args.sub_cancel)
    {
        entry.subscriptions.remove(&key);
    }
}

fn cancel_single_subscription(clients: &ClientRegistry, client_id: u64, volume_guid: &str) {
    let key = volume_guid.to_ascii_lowercase();
    let removed = {
        let mut reg = clients.lock().unwrap_or_else(|e| e.into_inner());
        reg.get_mut(&client_id)
            .and_then(|entry| entry.subscriptions.remove(&key))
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
    let code = err.raw_os_error().unwrap_or(1) as u32;
    writer.send_frame(&ServerFrame::Error {
        code,
        message: err.to_string(),
    })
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
