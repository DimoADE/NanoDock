//! Thread-safe [`TelemetrySnapshot`] publishing bus for lock-free / read-mostly consumption
//! by MenuBar, Control Center, and Desktop Widgets.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use nano_shell_api::TelemetrySnapshot;
use shell_sysmon::SystemSnapshot;

/// Callback invoked whenever a fresh [`TelemetrySnapshot`] is published onto [`TelemetryBus`].
pub type TelemetrySubscriber = Arc<dyn Fn(&Arc<TelemetrySnapshot>) + Send + Sync>;

/// Shared latest-value telemetry publisher backed by `RwLock<Arc<TelemetrySnapshot>>` and an
/// atomic monotonic revision counter so readers never clone snapshot payloads or block sampling.
pub struct TelemetryBus {
    revision: AtomicU64,
    latest: RwLock<Arc<TelemetrySnapshot>>,
    subscribers: Mutex<Vec<TelemetrySubscriber>>,
}

impl Default for TelemetryBus {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryBus {
    /// Creates an empty [`TelemetryBus`] at revision `0` (unpopulated).
    #[must_use]
    pub fn new() -> Self {
        Self {
            revision: AtomicU64::new(0),
            latest: RwLock::new(Arc::new(TelemetrySnapshot::default())),
            subscribers: Mutex::new(Vec::new()),
        }
    }

    /// Publishes `snapshot`, stamps a strictly monotonic `revision >= 1`, updates the shared
    /// latest snapshot, and notifies all registered subscribers outside internal locks.
    pub fn publish(&self, mut snapshot: TelemetrySnapshot) -> Arc<TelemetrySnapshot> {
        let next_rev = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        snapshot.revision = next_rev;
        let published = Arc::new(snapshot);
        *self.latest.write().unwrap_or_else(PoisonError::into_inner) = Arc::clone(&published);
        let listeners = self
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for listener in listeners {
            listener(&published);
        }
        published
    }

    /// Returns a cheap `Arc` clone of the most recently published [`TelemetrySnapshot`].
    #[must_use]
    pub fn latest(&self) -> Arc<TelemetrySnapshot> {
        Arc::clone(&self.latest.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Returns the monotonic sample revision (`0` before any sample has been published).
    #[inline]
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Registers a subscriber invoked on every subsequent [`Self::publish`] call.
    pub fn subscribe(&self, listener: TelemetrySubscriber) {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(listener);
    }
}

/// Projects a live `shell-sysmon` [`SystemSnapshot`] into a Layer 2 [`TelemetrySnapshot`].
#[must_use]
pub fn telemetry_snapshot_from_system(snap: &SystemSnapshot) -> TelemetrySnapshot {
    let mem_pct = if snap.memory.usage_percent.is_finite() && snap.memory.usage_percent > 0.0 {
        snap.memory.usage_percent.clamp(0.0, 100.0)
    } else if snap.memory.total_bytes > 0 {
        ((snap.memory.used_bytes as f64 / snap.memory.total_bytes as f64) * 100.0)
            .clamp(0.0, 100.0) as f32
    } else {
        0.0
    };
    let cpu_pct = if snap.cpu.total_percent.is_finite() {
        snap.cpu.total_percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let gpu_percent = (snap.gpu.available && snap.gpu.usage_percent.is_finite())
        .then(|| snap.gpu.usage_percent.clamp(0.0, 100.0));
    TelemetrySnapshot {
        revision: 0,
        cpu_percent: cpu_pct,
        memory_percent: mem_pct,
        memory_used_bytes: snap.memory.used_bytes,
        memory_total_bytes: snap.memory.total_bytes,
        net_rx_bytes_per_sec: snap.network.rx_bytes_per_sec,
        net_tx_bytes_per_sec: snap.network.tx_bytes_per_sec,
        gpu_percent,
        timestamp_ms: snap.timestamp_ms,
    }
}
