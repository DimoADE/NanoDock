//! Bounded strongly-typed [`AppCommandBus`] for non-blocking main-loop command draining.
//!
//! Backed by [`crossbeam_channel::bounded`] with a finite queue capacity (default `1024`) so
//! background OS pollers, UI callbacks, and microkernel plugins cannot cause unbounded memory
//! growth under bursty workloads.

use std::fmt;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError, bounded};
use nano_shell_api::{
    AppCommand, CommandDispatchFn, CommandHandled, FeatureError, FeatureRegistry, FeatureRuntimeCtx,
};

/// Default bounded channel capacity for [`AppCommandBus`].
pub const DEFAULT_COMMAND_BUS_CAPACITY: usize = 1024;

/// Controlled error returned when enqueuing onto [`AppCommandSender`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandBusError {
    /// The bounded command queue is currently full (backpressure applied).
    Full,
    /// The receiving [`AppCommandBus`] has been dropped and can no longer drain commands.
    Disconnected,
}

impl fmt::Display for CommandBusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => f.write_str("app command bus queue is full"),
            Self::Disconnected => f.write_str("app command bus receiver disconnected"),
        }
    }
}

impl std::error::Error for CommandBusError {}

/// Per-frame non-blocking drain telemetry returned by [`AppCommandBus::drain_into`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrainReport {
    /// Total commands dequeued and dispatched in this batch.
    pub processed: usize,
    /// Commands short-circuited with [`CommandHandled::Handled`].
    pub handled: usize,
    /// Commands that fell through all features with [`CommandHandled::Ignored`].
    pub unhandled: usize,
    /// Commands still queued after hitting `max_batch` (deferred to the next frame).
    pub remaining: usize,
}

/// Cloneable producer handle for submitting [`AppCommand`]s to [`AppCommandBus`].
#[derive(Clone, Debug)]
pub struct AppCommandSender {
    tx: Sender<AppCommand>,
}

impl AppCommandSender {
    /// Non-blocking enqueue preferred by UI callbacks and hot-path pollers.
    pub fn try_send(&self, cmd: AppCommand) -> Result<(), CommandBusError> {
        self.tx.try_send(cmd).map_err(|err| match err {
            TrySendError::Full(_) => CommandBusError::Full,
            TrySendError::Disconnected(_) => CommandBusError::Disconnected,
        })
    }

    /// Blocking enqueue for dedicated background worker threads that accept backpressure.
    pub fn send(&self, cmd: AppCommand) -> Result<(), CommandBusError> {
        self.tx.send(cmd).map_err(|_| CommandBusError::Disconnected)
    }

    /// Returns `true` when the underlying bounded queue is at capacity.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.tx.is_full()
    }

    /// Adapts this sender into a [`CommandDispatchFn`] suitable for attaching to
    /// [`nano_shell_api::FeatureInitCtx`] and [`FeatureRuntimeCtx`].
    #[must_use]
    pub fn into_dispatch_fn(self) -> CommandDispatchFn {
        Arc::new(move |cmd| {
            self.try_send(cmd)
                .map_err(|err| FeatureError::Unavailable(err.to_string()))
        })
    }
}

/// Host-owned bounded command bus drained on the main UI/event loop.
#[derive(Debug)]
pub struct AppCommandBus {
    tx: Sender<AppCommand>,
    rx: Receiver<AppCommand>,
    capacity: usize,
}

impl Default for AppCommandBus {
    fn default() -> Self {
        Self::new()
    }
}

impl AppCommandBus {
    /// Creates an [`AppCommandBus`] with [`DEFAULT_COMMAND_BUS_CAPACITY`] (`1024`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_COMMAND_BUS_CAPACITY)
    }

    /// Creates an [`AppCommandBus`] with an explicit bounded capacity (clamped to `>= 1`).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        let (tx, rx) = bounded(cap);
        Self {
            tx,
            rx,
            capacity: cap,
        }
    }

    /// Returns a cloneable [`AppCommandSender`] linked to this bus.
    #[must_use]
    pub fn sender(&self) -> AppCommandSender {
        AppCommandSender {
            tx: self.tx.clone(),
        }
    }

    /// Returns the bounded queue capacity.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the number of commands currently buffered in the queue.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.rx.len()
    }

    /// Returns `true` when no commands are pending.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }

    /// Non-blocking batch drain dispatching up to `max_batch` commands into `registry`.
    ///
    /// Caps per-frame work to prevent UI starvation under command bursts and reports how many
    /// commands remain queued for the subsequent frame tick.
    pub fn drain_into(
        &self,
        registry: &FeatureRegistry,
        ctx: &FeatureRuntimeCtx,
        max_batch: usize,
    ) -> DrainReport {
        self.drain_with(max_batch, |cmd| registry.dispatch_command(&cmd, ctx))
    }

    /// Non-blocking batch drain invoking `handler` for up to `max_batch` queued commands.
    pub fn drain_with<F>(&self, max_batch: usize, mut handler: F) -> DrainReport
    where
        F: FnMut(AppCommand) -> CommandHandled,
    {
        let mut report = DrainReport::default();
        while report.processed < max_batch {
            match self.rx.try_recv() {
                Ok(cmd) => {
                    report.processed += 1;
                    if handler(cmd).is_handled() {
                        report.handled += 1;
                    } else {
                        report.unhandled += 1;
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        report.remaining = self.rx.len();
        report
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use nano_config::ShellSettings;
    use nano_i18n::UiLocale;
    use nano_shell_api::{
        AppCommand, CommandHandled, DisplayTopology, FeatureId, FeatureRegistry, FeatureRuntimeCtx,
        ShellFeature, WindowSurfaceKind,
    };

    use super::{AppCommandBus, CommandBusError, DEFAULT_COMMAND_BUS_CAPACITY, DrainReport};

    struct TestCommandFeature {
        id: FeatureId,
        handled_count: Arc<AtomicUsize>,
    }

    impl ShellFeature for TestCommandFeature {
        fn id(&self) -> FeatureId {
            self.id
        }

        fn handle_command(&self, cmd: &AppCommand, ctx: &FeatureRuntimeCtx) -> CommandHandled {
            match cmd {
                AppCommand::OpenWindow(WindowSurfaceKind::Spotlight) => {
                    self.handled_count.fetch_add(1, Ordering::SeqCst);
                    CommandHandled::Handled
                }
                AppCommand::Custom { verb, .. } if verb == "chain" => {
                    self.handled_count.fetch_add(1, Ordering::SeqCst);
                    let _ = ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Spotlight));
                    CommandHandled::Handled
                }
                _ => CommandHandled::Ignored,
            }
        }
    }

    fn runtime_ctx(bus: &AppCommandBus) -> FeatureRuntimeCtx {
        FeatureRuntimeCtx::new(
            Arc::new(ShellSettings::default()),
            UiLocale::ZhCn,
            Arc::new(DisplayTopology::default()),
        )
        .with_dispatcher(bus.sender().into_dispatch_fn())
    }

    #[test]
    fn multithreaded_concurrent_send_and_full_drain() {
        let bus = AppCommandBus::new();
        assert_eq!(bus.capacity(), DEFAULT_COMMAND_BUS_CAPACITY);

        let mut joins = Vec::new();
        for worker in 0..4usize {
            let sender = bus.sender();
            joins.push(thread::spawn(move || {
                for seq in 0..32usize {
                    let cmd = if (seq & 1) == 0 {
                        AppCommand::OpenWindow(WindowSurfaceKind::Spotlight)
                    } else {
                        AppCommand::Custom {
                            feature: FeatureId::new("worker"),
                            verb: format!("w{worker}:{seq}"),
                            payload: String::new(),
                        }
                    };
                    sender.send(cmd).unwrap();
                }
            }));
        }
        for handle in joins {
            handle.join().unwrap();
        }
        assert_eq!(bus.pending_len(), 128);

        let registry = FeatureRegistry::new();
        let handled = Arc::new(AtomicUsize::new(0));
        registry
            .register_feature(Arc::new(TestCommandFeature {
                id: FeatureId::new("test.spotlight"),
                handled_count: Arc::clone(&handled),
            }))
            .unwrap();

        let report = bus.drain_into(&registry, &runtime_ctx(&bus), 256);
        assert_eq!(
            report,
            DrainReport {
                processed: 128,
                handled: 64,
                unhandled: 64,
                remaining: 0
            }
        );
        assert_eq!(handled.load(Ordering::SeqCst), 64);
        assert!(bus.is_empty());
    }

    #[test]
    fn batch_limit_bounds_single_frame_work_and_reports_remaining() {
        let bus = AppCommandBus::with_capacity(16);
        let sender = bus.sender();
        for _ in 0..10 {
            sender
                .try_send(AppCommand::OpenWindow(WindowSurfaceKind::Spotlight))
                .unwrap();
        }

        let registry = FeatureRegistry::new();
        let handled = Arc::new(AtomicUsize::new(0));
        registry
            .register_feature(Arc::new(TestCommandFeature {
                id: FeatureId::new("test.batch"),
                handled_count: Arc::clone(&handled),
            }))
            .unwrap();

        let ctx = runtime_ctx(&bus);
        assert_eq!(
            bus.drain_into(&registry, &ctx, 4),
            DrainReport {
                processed: 4,
                handled: 4,
                unhandled: 0,
                remaining: 6
            }
        );
        assert_eq!(
            bus.drain_into(&registry, &ctx, 10),
            DrainReport {
                processed: 6,
                handled: 6,
                unhandled: 0,
                remaining: 0
            }
        );
        assert_eq!(handled.load(Ordering::SeqCst), 10);
    }

    #[test]
    fn registry_dispatch_chain_and_bounded_backpressure() {
        let bus = AppCommandBus::with_capacity(2);
        let sender = bus.sender();
        sender
            .try_send(AppCommand::Custom {
                feature: FeatureId::new("test.chain"),
                verb: "chain".to_string(),
                payload: String::new(),
            })
            .unwrap();
        sender.try_send(AppCommand::DismissPopover).unwrap();
        assert!(sender.is_full());
        assert_eq!(
            sender.try_send(AppCommand::ToggleDarkTheme),
            Err(CommandBusError::Full)
        );

        let registry = FeatureRegistry::new();
        let handled = Arc::new(AtomicUsize::new(0));
        registry
            .register_feature(Arc::new(TestCommandFeature {
                id: FeatureId::new("test.chain"),
                handled_count: Arc::clone(&handled),
            }))
            .unwrap();

        let ctx = runtime_ctx(&bus);
        assert_eq!(
            bus.drain_into(&registry, &ctx, 2),
            DrainReport {
                processed: 2,
                handled: 1,
                unhandled: 1,
                remaining: 1
            }
        );
        assert_eq!(
            bus.drain_into(&registry, &ctx, 4),
            DrainReport {
                processed: 1,
                handled: 1,
                unhandled: 0,
                remaining: 0
            }
        );
        assert_eq!(handled.load(Ordering::SeqCst), 2);

        drop(bus);
        assert_eq!(
            sender.try_send(AppCommand::DismissPopover),
            Err(CommandBusError::Disconnected)
        );
    }
}
