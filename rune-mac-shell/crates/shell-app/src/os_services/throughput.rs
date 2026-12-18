use crate::os_services::ethernet::{
    RawEthernetAdapterCandidate, is_excluded_virtual_or_tunnel_adapter,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

const MAX_LUID_CACHE_ENTRIES: usize = 256;

struct NetThroughputMeter {
    last_at: Instant,
    counters: HashMap<u64, (u64, u64)>,
    scratch_counters: HashMap<u64, (u64, u64)>,
    luid_included_cache: HashMap<u64, bool>,
    cached_kbps: (u32, u32),
}

impl NetThroughputMeter {
    fn new(last_at: Instant) -> Self {
        Self {
            last_at,
            counters: HashMap::new(),
            scratch_counters: HashMap::new(),
            luid_included_cache: HashMap::new(),
            cached_kbps: (0, 0),
        }
    }

    fn is_luid_included(&mut self, luid: u64, row: &MIB_IF_ROW2) -> bool {
        if let Some(&included) = self.luid_included_cache.get(&luid) {
            return included;
        }
        let candidate = RawEthernetAdapterCandidate {
            interface_index: row.InterfaceIndex,
            luid,
            if_type: row.Type,
            friendly_name: decode_utf16_nul(&row.Alias),
            description: decode_utf16_nul(&row.Description),
            oper_up: true,
            admin_enabled: true,
            link_speed_bps: row.ReceiveLinkSpeed,
            ipv4_addresses: Vec::new(),
            default_gateway: None,
            dns_servers: Vec::new(),
            dhcp_enabled: false,
        };
        let included = !is_excluded_virtual_or_tunnel_adapter(&candidate);
        self.record_luid_decision(luid, included);
        included
    }

    fn record_luid_decision(&mut self, luid: u64, included: bool) {
        if self.luid_included_cache.len() >= MAX_LUID_CACHE_ENTRIES {
            self.luid_included_cache.clear();
        }
        self.luid_included_cache.insert(luid, included);
    }

    fn collect_physical_rows_into_scratch(&mut self, rows: &[MIB_IF_ROW2]) {
        self.scratch_counters.clear();
        for row in rows {
            if row.OperStatus != IfOperStatusUp {
                continue;
            }
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hardware = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if !is_hardware || is_filter {
                continue;
            }
            // SAFETY: `MIB_IF_ROW2` returned by `GetIfTable2` has an initialized `NET_LUID_LH` union.
            let luid = unsafe { row.InterfaceLuid.Value };
            if !self.is_luid_included(luid, row) {
                continue;
            }
            self.scratch_counters
                .insert(luid, (row.InOctets, row.OutOctets));
        }
    }

    fn finish_scratch_update(&mut self, now: Instant) -> (u32, u32) {
        let elapsed = now.saturating_duration_since(self.last_at).as_millis() as u64;
        if elapsed < 250 {
            return self.cached_kbps;
        }
        let mut rx = 0u64;
        let mut tx = 0u64;
        for (luid, &(received, sent)) in &self.scratch_counters {
            if let Some(&(previous_rx, previous_tx)) = self.counters.get(luid) {
                rx = rx.saturating_add(received.saturating_sub(previous_rx));
                tx = tx.saturating_add(sent.saturating_sub(previous_tx));
            }
        }
        let rate = |bytes: u64| {
            (bytes.saturating_mul(1000) / elapsed / 1024).min(u64::from(u32::MAX)) as u32
        };
        self.last_at = now;
        std::mem::swap(&mut self.counters, &mut self.scratch_counters);
        self.cached_kbps = (rate(rx), rate(tx));
        self.cached_kbps
    }

    #[cfg(test)]
    fn update(&mut self, now: Instant, counters: HashMap<u64, (u64, u64)>) -> (u32, u32) {
        self.scratch_counters = counters;
        self.finish_scratch_update(now)
    }
}

struct MibTableGuard(*mut MIB_IF_TABLE2);

impl Drop for MibTableGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `GetIfTable2`.
            unsafe {
                FreeMibTable(self.0 as *const _);
            }
        }
    }
}

static NET_THROUGHPUT_METER: OnceLock<Mutex<Option<NetThroughputMeter>>> = OnceLock::new();

fn decode_utf16_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Samples live physical network download/upload throughput `(down_kbps, up_kbps)` via
/// `GetIfTable2`, strictly excluding loopback, tunnel, and virtual/Clash TUN interfaces so
/// proxy traffic is never double-counted.
pub fn sample_physical_network_kbps() -> (u32, u32) {
    let now = Instant::now();
    let slot = NET_THROUGHPUT_METER.get_or_init(|| Mutex::new(None));
    if let Some(prev) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && now.saturating_duration_since(prev.last_at).as_millis() < 250
    {
        return prev.cached_kbps;
    }
    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `GetIfTable2` allocates a `MIB_IF_TABLE2` freed via `MibTableGuard` below.
    let status = unsafe { GetIfTable2(&mut table_ptr) };
    if status.is_err() || table_ptr.is_null() {
        return (0, 0);
    }
    let _table_guard = MibTableGuard(table_ptr);
    // SAFETY: `table_ptr` is non-null and remains valid until `_table_guard` drops after `guard`.
    let rows: &[MIB_IF_ROW2] = unsafe {
        let count = (*table_ptr).NumEntries as usize;
        std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count)
    };

    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = guard.as_mut() {
        if now.saturating_duration_since(prev.last_at).as_millis() < 250 {
            return prev.cached_kbps;
        }
        prev.collect_physical_rows_into_scratch(rows);
        prev.finish_scratch_update(now)
    } else {
        let mut meter = NetThroughputMeter::new(now);
        meter.collect_physical_rows_into_scratch(rows);
        std::mem::swap(&mut meter.counters, &mut meter.scratch_counters);
        *guard = Some(meter);
        (0, 0)
    }
}

#[test]
fn network_totals_ignore_new_adapters_resets_and_late_samples() {
    let start = Instant::now();
    let mut meter = NetThroughputMeter {
        last_at: start,
        counters: HashMap::from([(1, (1024, 8192)), (2, (99_000, 0))]),
        scratch_counters: HashMap::new(),
        luid_included_cache: HashMap::new(),
        cached_kbps: (0, 0),
    };
    let next = HashMap::from([(1, (3072, 0)), (3, (5_000_000, 9_000_000))]);
    assert_eq!(
        meter.update(start + std::time::Duration::from_secs(1), next),
        (2, 0)
    );
    assert_eq!(meter.update(start, HashMap::new()), (2, 0));
    assert!(meter.counters.contains_key(&3));
}

#[test]
fn luid_cache_caps_entries_without_unbounded_growth() {
    let mut meter = NetThroughputMeter::new(Instant::now());
    for luid in 0..(MAX_LUID_CACHE_ENTRIES as u64 + 16) {
        meter.record_luid_decision(luid, luid.is_multiple_of(2));
    }
    assert!(meter.luid_included_cache.len() <= MAX_LUID_CACHE_ENTRIES);
    assert_eq!(
        meter
            .luid_included_cache
            .get(&(MAX_LUID_CACHE_ENTRIES as u64 + 15)),
        Some(&false)
    );
}
