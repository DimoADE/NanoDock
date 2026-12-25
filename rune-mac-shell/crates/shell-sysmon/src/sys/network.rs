//! IP Helper API network adapter throughput (`GetIfTable2`) and TCP/UDP IPv4/IPv6 port tables.

use std::collections::HashMap;
use std::ffi::c_void;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use shell_win32::utf16_slice_to_string;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetExtendedTcpTable, GetExtendedUdpTable,
    GetIfTable2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2, MIB_TCP_STATE_CLOSE_WAIT,
    MIB_TCP_STATE_CLOSED, MIB_TCP_STATE_CLOSING, MIB_TCP_STATE_DELETE_TCB, MIB_TCP_STATE_ESTAB,
    MIB_TCP_STATE_FIN_WAIT1, MIB_TCP_STATE_FIN_WAIT2, MIB_TCP_STATE_LAST_ACK,
    MIB_TCP_STATE_LISTEN, MIB_TCP_STATE_SYN_RCVD, MIB_TCP_STATE_SYN_SENT,
    MIB_TCP_STATE_TIME_WAIT, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID, MIB_UDPROW_OWNER_PID,
    MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::NetworkManagement::Ndis::{IF_OPER_STATUS, IfOperStatusUp};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN};

use crate::model::{NetworkAdapterSummary, NetworkMetrics, PortBinding, PortProtocol};

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_TUNNEL: u32 = 131;
const IPV4_CACHE_TTL: Duration = Duration::from_secs(10);

struct MibTableGuard(*mut MIB_IF_TABLE2);

impl Drop for MibTableGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { FreeMibTable(self.0.cast::<c_void>()) };
            self.0 = std::ptr::null_mut();
        }
    }
}

struct AdapterSampleBatch {
    adapters: Vec<NetworkAdapterSummary>,
    total_rx: u64,
    total_tx: u64,
    next_octets: HashMap<u64, (u64, u64)>,
}

/// Stateful network adapter throughput probe tracking per-interface byte deltas.
#[derive(Default)]
pub struct NetworkProbe {
    prev_octets: HashMap<u64, (u64, u64)>,
    prev_time: Option<Instant>,
    cached_ipv4: HashMap<u64, String>,
    last_ipv4_refresh: Option<Instant>,
}

impl NetworkProbe {
    pub fn new() -> Self {
        Self::default()
    }

    /// Samples physical network adapter throughput and optionally appends TCP/UDP port bindings.
    pub fn sample(
        &mut self,
        include_ports: bool,
        pid_names: &HashMap<u32, String>,
    ) -> NetworkMetrics {
        let now = Instant::now();
        let elapsed_secs = self
            .prev_time
            .map(|prev| now.duration_since(prev).as_secs_f64())
            .unwrap_or(0.0);

        if self
            .last_ipv4_refresh
            .is_none_or(|prev| now.duration_since(prev) >= IPV4_CACHE_TTL)
        {
            self.cached_ipv4 = query_adapter_ipv4_map();
            self.last_ipv4_refresh = Some(now);
        }

        let batch = self.sample_adapters(elapsed_secs);
        self.prev_octets = batch.next_octets;
        self.prev_time = Some(now);

        let ports = if include_ports {
            query_port_bindings(pid_names)
        } else {
            Vec::new()
        };

        NetworkMetrics {
            rx_bytes_per_sec: batch.total_rx,
            tx_bytes_per_sec: batch.total_tx,
            adapters: batch.adapters,
            ports,
        }
    }

    fn sample_adapters(&self, elapsed_secs: f64) -> AdapterSampleBatch {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let mut adapters = Vec::new();
        let mut total_rx = 0u64;
        let mut total_tx = 0u64;
        let mut next_octets = HashMap::new();

        if unsafe { GetIfTable2(&mut table_ptr) }.is_ok() && !table_ptr.is_null() {
            let _guard = MibTableGuard(table_ptr);
            let rows = unsafe {
                let count = (*table_ptr).NumEntries as usize;
                std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count)
            };
            for row in rows {
                if !is_physical_candidate(row) {
                    continue;
                }
                let luid = unsafe { row.InterfaceLuid.Value };
                let in_oct = row.InOctets;
                let out_oct = row.OutOctets;
                next_octets.insert(luid, (in_oct, out_oct));

                let (rx_rate, tx_rate) = self.compute_rate(luid, in_oct, out_oct, elapsed_secs);
                total_rx = total_rx.saturating_add(rx_rate);
                total_tx = total_tx.saturating_add(tx_rate);
                adapters.push(self.build_adapter_summary(row, luid, rx_rate, tx_rate));
            }
        }
        AdapterSampleBatch {
            adapters,
            total_rx,
            total_tx,
            next_octets,
        }
    }

    fn compute_rate(&self, luid: u64, in_oct: u64, out_oct: u64, elapsed_secs: f64) -> (u64, u64) {
        if elapsed_secs <= 0.05 {
            return (0, 0);
        }
        let Some(&(prev_in, prev_out)) = self.prev_octets.get(&luid) else {
            return (0, 0);
        };
        let rx = ((in_oct.saturating_sub(prev_in)) as f64 / elapsed_secs) as u64;
        let tx = ((out_oct.saturating_sub(prev_out)) as f64 / elapsed_secs) as u64;
        (rx, tx)
    }

    fn build_adapter_summary(
        &self,
        row: &MIB_IF_ROW2,
        luid: u64,
        rx_rate: u64,
        tx_rate: u64,
    ) -> NetworkAdapterSummary {
        let alias = utf16_slice_to_string(&row.Alias);
        let tx_spd = if row.TransmitLinkSpeed == u64::MAX {
            0
        } else {
            row.TransmitLinkSpeed
        };
        let rx_spd = if row.ReceiveLinkSpeed == u64::MAX {
            0
        } else {
            row.ReceiveLinkSpeed
        };
        let link_speed_bps = tx_spd.max(rx_spd);
        let is_up = row.OperStatus == IfOperStatusUp;
        NetworkAdapterSummary {
            name: if alias.trim().is_empty() {
                utf16_slice_to_string(&row.Description)
            } else {
                alias
            },
            rx_bytes_per_sec: rx_rate,
            tx_bytes_per_sec: tx_rate,
            link_speed_bps,
            is_up,
            ipv4: self.cached_ipv4.get(&luid).cloned().unwrap_or_default(),
            link_speed_mbps: link_speed_bps / 1_000_000,
            total_rx_bytes: row.InOctets,
            total_tx_bytes: row.OutOctets,
            is_connected: is_up,
        }
    }
}

fn query_adapter_ipv4_map() -> HashMap<u64, String> {
    let flags = GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER
        | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut size = 16 * 1024u32;
    let mut buf = vec![0u8; size as usize];
    let mut err = unsafe {
        GetAdaptersAddresses(
            u32::from(AF_INET.0),
            flags,
            None,
            Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
            &mut size,
        )
    };
    if err == ERROR_BUFFER_OVERFLOW.0 && size > 0 {
        buf.resize(size as usize + 4096, 0);
        size = buf.len() as u32;
        err = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET.0),
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
    }
    let mut out = HashMap::new();
    if err != NO_ERROR.0 {
        return out;
    }

    let mut cursor = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !cursor.is_null() {
        let adapter = unsafe { &*cursor };
        let luid = unsafe { adapter.Luid.Value };
        if let Some(ip) = first_unicast_ipv4(adapter) {
            out.insert(luid, ip);
        }
        cursor = adapter.Next;
    }
    out
}

fn first_unicast_ipv4(adapter: &IP_ADAPTER_ADDRESSES_LH) -> Option<String> {
    let mut uni = adapter.FirstUnicastAddress;
    while !uni.is_null() {
        let entry = unsafe { &*uni };
        let sa = entry.Address.lpSockaddr;
        if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
            let sin = unsafe { &*sa.cast::<SOCKADDR_IN>() };
            let raw = unsafe { sin.sin_addr.S_un.S_addr };
            let ip = Ipv4Addr::from(raw.to_ne_bytes());
            if !ip.is_loopback() && !ip.is_unspecified() {
                return Some(ip.to_string());
            }
        }
        uni = entry.Next;
    }
    None
}

fn is_physical_candidate(row: &MIB_IF_ROW2) -> bool {
    if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
        return false;
    }
    if row.InterfaceAndOperStatusFlags._bitfield & 0x01 == 0 {
        return false;
    }
    let up: IF_OPER_STATUS = IfOperStatusUp;
    row.OperStatus == up || row.InOctets > 0 || row.OutOctets > 0
}

/// Enumerates active IPv4 & IPv6 TCP and UDP bindings with owning process PID and name.
pub fn query_port_bindings(pid_names: &HashMap<u32, String>) -> Vec<PortBinding> {
    let mut out = Vec::with_capacity(128);
    append_tcp4_ports(pid_names, &mut out);
    append_tcp6_ports(pid_names, &mut out);
    append_udp4_ports(pid_names, &mut out);
    append_udp6_ports(pid_names, &mut out);
    out
}

fn resolve_pid_name(pid_names: &HashMap<u32, String>, pid: u32) -> String {
    pid_names
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| match pid {
            0 => "System Idle".to_string(),
            4 => "System".to_string(),
            _ => format!("pid:{pid}"),
        })
}

#[inline]
fn decode_port(network_dword: u32) -> u16 {
    u16::from_be((network_dword & 0xFFFF) as u16)
}

fn tcp_state_name(state: u32) -> &'static str {
    match state as i32 {
        x if x == MIB_TCP_STATE_CLOSED.0 => "CLOSED",
        x if x == MIB_TCP_STATE_LISTEN.0 => "LISTEN",
        x if x == MIB_TCP_STATE_SYN_SENT.0 => "SYN_SENT",
        x if x == MIB_TCP_STATE_SYN_RCVD.0 => "SYN_RCVD",
        x if x == MIB_TCP_STATE_ESTAB.0 => "ESTABLISHED",
        x if x == MIB_TCP_STATE_FIN_WAIT1.0 => "FIN_WAIT1",
        x if x == MIB_TCP_STATE_FIN_WAIT2.0 => "FIN_WAIT2",
        x if x == MIB_TCP_STATE_CLOSE_WAIT.0 => "CLOSE_WAIT",
        x if x == MIB_TCP_STATE_CLOSING.0 => "CLOSING",
        x if x == MIB_TCP_STATE_LAST_ACK.0 => "LAST_ACK",
        x if x == MIB_TCP_STATE_TIME_WAIT.0 => "TIME_WAIT",
        x if x == MIB_TCP_STATE_DELETE_TCB.0 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

fn fetch_tcp_table_buf(af: u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let err = unsafe {
        GetExtendedTcpTable(None, &mut size, false, af, TCP_TABLE_OWNER_PID_ALL, 0)
    };
    if err != ERROR_INSUFFICIENT_BUFFER.0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 4096];
    let mut cap = buf.len() as u32;
    let err2 = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut cap,
            false,
            af,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    (err2 == NO_ERROR.0).then_some(buf)
}

fn fetch_udp_table_buf(af: u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let err = unsafe { GetExtendedUdpTable(None, &mut size, false, af, UDP_TABLE_OWNER_PID, 0) };
    if err != ERROR_INSUFFICIENT_BUFFER.0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 4096];
    let mut cap = buf.len() as u32;
    let err2 = unsafe {
        GetExtendedUdpTable(
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut cap,
            false,
            af,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    (err2 == NO_ERROR.0).then_some(buf)
}

fn append_tcp4_ports(pid_names: &HashMap<u32, String>, out: &mut Vec<PortBinding>) {
    let Some(buf) = fetch_tcp_table_buf(u32::from(AF_INET.0)) else {
        return;
    };
    let table = unsafe { &*buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>() };
    let rows = unsafe {
        std::slice::from_raw_parts(
            table.table.as_ptr().cast::<MIB_TCPROW_OWNER_PID>(),
            table.dwNumEntries as usize,
        )
    };
    for row in rows {
        let local_ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
        let remote_ip = Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).to_string();
        let remote_port = decode_port(row.dwRemotePort);
        out.push(PortBinding {
            protocol: PortProtocol::Tcp4,
            local_addr: local_ip,
            local_port: decode_port(row.dwLocalPort),
            remote_addr: Some(remote_ip),
            remote_port: Some(remote_port),
            state: tcp_state_name(row.dwState).to_string(),
            pid: row.dwOwningPid,
            process_name: resolve_pid_name(pid_names, row.dwOwningPid),
        });
    }
}

fn append_tcp6_ports(pid_names: &HashMap<u32, String>, out: &mut Vec<PortBinding>) {
    let Some(buf) = fetch_tcp_table_buf(u32::from(AF_INET6.0)) else {
        return;
    };
    let table = unsafe { &*buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>() };
    let rows = unsafe {
        std::slice::from_raw_parts(
            table.table.as_ptr().cast::<MIB_TCP6ROW_OWNER_PID>(),
            table.dwNumEntries as usize,
        )
    };
    for row in rows {
        let local_ip = Ipv6Addr::from(row.ucLocalAddr).to_string();
        let remote_ip = Ipv6Addr::from(row.ucRemoteAddr).to_string();
        out.push(PortBinding {
            protocol: PortProtocol::Tcp6,
            local_addr: local_ip,
            local_port: decode_port(row.dwLocalPort),
            remote_addr: Some(remote_ip),
            remote_port: Some(decode_port(row.dwRemotePort)),
            state: tcp_state_name(row.dwState).to_string(),
            pid: row.dwOwningPid,
            process_name: resolve_pid_name(pid_names, row.dwOwningPid),
        });
    }
}

fn append_udp4_ports(pid_names: &HashMap<u32, String>, out: &mut Vec<PortBinding>) {
    let Some(buf) = fetch_udp_table_buf(u32::from(AF_INET.0)) else {
        return;
    };
    let table = unsafe { &*buf.as_ptr().cast::<MIB_UDPTABLE_OWNER_PID>() };
    let rows = unsafe {
        std::slice::from_raw_parts(
            table.table.as_ptr().cast::<MIB_UDPROW_OWNER_PID>(),
            table.dwNumEntries as usize,
        )
    };
    for row in rows {
        let local_ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
        out.push(PortBinding {
            protocol: PortProtocol::Udp4,
            local_addr: local_ip,
            local_port: decode_port(row.dwLocalPort),
            remote_addr: None,
            remote_port: None,
            state: "BOUND".to_string(),
            pid: row.dwOwningPid,
            process_name: resolve_pid_name(pid_names, row.dwOwningPid),
        });
    }
}

fn append_udp6_ports(pid_names: &HashMap<u32, String>, out: &mut Vec<PortBinding>) {
    let Some(buf) = fetch_udp_table_buf(u32::from(AF_INET6.0)) else {
        return;
    };
    let table = unsafe { &*buf.as_ptr().cast::<MIB_UDP6TABLE_OWNER_PID>() };
    let rows = unsafe {
        std::slice::from_raw_parts(
            table.table.as_ptr().cast::<MIB_UDP6ROW_OWNER_PID>(),
            table.dwNumEntries as usize,
        )
    };
    for row in rows {
        let local_ip = Ipv6Addr::from(row.ucLocalAddr).to_string();
        out.push(PortBinding {
            protocol: PortProtocol::Udp6,
            local_addr: local_ip,
            local_port: decode_port(row.dwLocalPort),
            remote_addr: None,
            remote_port: None,
            state: "BOUND".to_string(),
            pid: row.dwOwningPid,
            process_name: resolve_pid_name(pid_names, row.dwOwningPid),
        });
    }
}

#[cfg(test)]
#[path = "tests/network.rs"]
mod tests;
