//! Pure-data system telemetry snapshot published by system monitoring features
//! (e.g. `feat-sysmon`) for lock-free consumption by the MenuBar, Control Center,
//! and Desktop Widgets without coupling those surfaces to `feat-sysmon`.

/// Immutable point-in-time host telemetry metrics published across Layer 2.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelemetrySnapshot {
    /// Monotonically increasing sample revision (`0` indicates no sample published yet).
    pub revision: u64,
    /// Aggregate CPU utilization percentage (`0.0..=100.0`).
    pub cpu_percent: f32,
    /// Aggregate physical memory utilization percentage (`0.0..=100.0`).
    pub memory_percent: f32,
    /// Used physical memory in bytes.
    pub memory_used_bytes: u64,
    /// Total installed physical memory in bytes.
    pub memory_total_bytes: u64,
    /// Aggregate network receive throughput in bytes/sec.
    pub net_rx_bytes_per_sec: u64,
    /// Aggregate network transmit throughput in bytes/sec.
    pub net_tx_bytes_per_sec: u64,
    /// Aggregate GPU utilization percentage (`0.0..=100.0`), when available.
    pub gpu_percent: Option<f32>,
    /// Unix epoch timestamp in milliseconds when this snapshot was sampled.
    pub timestamp_ms: u64,
}

impl TelemetrySnapshot {
    /// Returns `true` once at least one live sample has been published.
    #[inline]
    #[must_use]
    pub const fn is_populated(&self) -> bool {
        self.revision > 0
    }
}
