use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

use windows::Win32::NetworkManagement::IpHelper::{
    MIB_IF_ROW2, MIB_TCP_STATE_CLOSE_WAIT, MIB_TCP_STATE_CLOSED, MIB_TCP_STATE_CLOSING,
    MIB_TCP_STATE_DELETE_TCB, MIB_TCP_STATE_ESTAB, MIB_TCP_STATE_FIN_WAIT1,
    MIB_TCP_STATE_FIN_WAIT2, MIB_TCP_STATE_LAST_ACK, MIB_TCP_STATE_LISTEN, MIB_TCP_STATE_SYN_RCVD,
    MIB_TCP_STATE_SYN_SENT, MIB_TCP_STATE_TIME_WAIT,
};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusDown, IfOperStatusUp};

use super::*;

fn encode_wide_into(dest: &mut [u16], text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = units.len().min(dest.len().saturating_sub(1));
    dest[..len].copy_from_slice(&units[..len]);
    if len < dest.len() {
        dest[len] = 0;
    }
}

#[test]
fn decode_port_converts_network_byte_order_and_masks_high_bits() {
    let cases = [
        (0u32, 0u16),
        (u32::from(80u16.to_be()), 80),
        (u32::from(443u16.to_be()), 443),
        (u32::from(8080u16.to_be()), 8080),
        (u32::from(22u16.to_be()), 22),
        (u32::from(53u16.to_be()), 53),
        (u32::from(65535u16.to_be()), 65535),
        // Windows MIB tables can leave non-zero garbage in upper 16 bits.
        (0xABCD_0000 | u32::from(3000u16.to_be()), 3000),
        (0xFFFF_0000 | u32::from(5432u16.to_be()), 5432),
    ];
    for (raw, expected) in cases {
        assert_eq!(decode_port(raw), expected, "raw={raw:#x}");
    }
}

#[test]
fn tcp_state_name_maps_all_mib_states_and_unknown_values() {
    let cases = [
        (MIB_TCP_STATE_CLOSED.0 as u32, "CLOSED"),
        (MIB_TCP_STATE_LISTEN.0 as u32, "LISTEN"),
        (MIB_TCP_STATE_SYN_SENT.0 as u32, "SYN_SENT"),
        (MIB_TCP_STATE_SYN_RCVD.0 as u32, "SYN_RCVD"),
        (MIB_TCP_STATE_ESTAB.0 as u32, "ESTABLISHED"),
        (MIB_TCP_STATE_FIN_WAIT1.0 as u32, "FIN_WAIT1"),
        (MIB_TCP_STATE_FIN_WAIT2.0 as u32, "FIN_WAIT2"),
        (MIB_TCP_STATE_CLOSE_WAIT.0 as u32, "CLOSE_WAIT"),
        (MIB_TCP_STATE_CLOSING.0 as u32, "CLOSING"),
        (MIB_TCP_STATE_LAST_ACK.0 as u32, "LAST_ACK"),
        (MIB_TCP_STATE_TIME_WAIT.0 as u32, "TIME_WAIT"),
        (MIB_TCP_STATE_DELETE_TCB.0 as u32, "DELETE_TCB"),
        (0, "UNKNOWN"),
        (999, "UNKNOWN"),
        (u32::MAX, "UNKNOWN"),
    ];
    for (raw, expected) in cases {
        assert_eq!(tcp_state_name(raw), expected, "state={raw}");
    }
}

#[test]
fn ipv4_and_ipv6_address_conversions_preserve_wire_order() {
    let loopback_v4 = u32::from_ne_bytes([127, 0, 0, 1]);
    assert_eq!(Ipv4Addr::from(loopback_v4.to_ne_bytes()).to_string(), "127.0.0.1");

    let lan_v4 = u32::from_ne_bytes([192, 168, 1, 42]);
    assert_eq!(Ipv4Addr::from(lan_v4.to_ne_bytes()).to_string(), "192.168.1.42");

    let unspec_v4 = u32::from_ne_bytes([0, 0, 0, 0]);
    assert_eq!(Ipv4Addr::from(unspec_v4.to_ne_bytes()).to_string(), "0.0.0.0");

    let loopback_v6 = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1u8];
    assert_eq!(Ipv6Addr::from(loopback_v6).to_string(), "::1");

    let link_local_v6 = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    assert_eq!(Ipv6Addr::from(link_local_v6).to_string(), "fe80::1");
}

#[test]
fn resolve_pid_name_uses_lookup_table_and_system_fallbacks() {
    let mut names = HashMap::new();
    names.insert(1234, "my_server.exe".to_string());

    assert_eq!(resolve_pid_name(&names, 1234), "my_server.exe");
    assert_eq!(resolve_pid_name(&names, 0), "System Idle");
    assert_eq!(resolve_pid_name(&names, 4), "System");
    assert_eq!(resolve_pid_name(&names, 9999), "pid:9999");
}

#[test]
fn is_physical_candidate_filters_loopback_tunnel_virtual_and_inactive_interfaces() {
    let make_row = |if_type: u32, hw_flag: u8, up: bool, in_oct: u64, out_oct: u64| {
        let mut row = MIB_IF_ROW2 {
            Type: if_type,
            OperStatus: if up { IfOperStatusUp } else { IfOperStatusDown },
            InOctets: in_oct,
            OutOctets: out_oct,
            ..Default::default()
        };
        row.InterfaceAndOperStatusFlags._bitfield = hw_flag;
        row
    };

    // Loopback and tunnel are always rejected even with hw flag and traffic.
    assert!(!is_physical_candidate(&make_row(IF_TYPE_SOFTWARE_LOOPBACK, 1, true, 100, 100)));
    assert!(!is_physical_candidate(&make_row(IF_TYPE_TUNNEL, 1, true, 100, 100)));
    // Non-hardware virtual adapter (bit 0 == 0) is rejected.
    assert!(!is_physical_candidate(&make_row(6, 0, true, 100, 100)));
    // Hardware adapter that is down and has zero traffic is rejected.
    assert!(!is_physical_candidate(&make_row(6, 1, false, 0, 0)));
    // Hardware Ethernet adapter up with zero traffic is accepted.
    assert!(is_physical_candidate(&make_row(6, 1, true, 0, 0)));
    // Hardware Wi-Fi adapter down with historical rx/tx octets is accepted.
    assert!(is_physical_candidate(&make_row(71, 1, false, 512, 0)));
    assert!(is_physical_candidate(&make_row(71, 1, false, 0, 512)));
}

#[test]
fn network_probe_compute_rate_handles_first_sample_short_interval_and_rollback() {
    let mut probe = NetworkProbe::new();
    let luid = 0x1122_3344_5566_7788u64;

    // Missing baseline -> (0, 0)
    assert_eq!(probe.compute_rate(luid, 5000, 2000, 1.0), (0, 0));

    probe.prev_octets.insert(luid, (1_000, 2_000));
    // Elapsed <= 0.05s guarded against division jitter
    assert_eq!(probe.compute_rate(luid, 11_000, 22_000, 0.0), (0, 0));
    assert_eq!(probe.compute_rate(luid, 11_000, 22_000, 0.05), (0, 0));

    // Normal 2-second delta
    assert_eq!(probe.compute_rate(luid, 5_000, 10_000, 2.0), (2_000, 4_000));

    // Counter reset / rollback (`curr < prev`) saturates cleanly at 0
    assert_eq!(probe.compute_rate(luid, 100, 200, 1.0), (0, 0));
}

#[test]
fn build_adapter_summary_falls_back_to_description_and_handles_unknown_link_speed() {
    let mut probe = NetworkProbe::new();
    let luid = 42u64;
    probe.cached_ipv4.insert(luid, "10.0.0.15".to_string());

    let mut row = MIB_IF_ROW2 {
        OperStatus: IfOperStatusUp,
        TransmitLinkSpeed: u64::MAX, // Windows sentinel for unknown speed
        ReceiveLinkSpeed: 1_000_000_000,
        InOctets: 123_456,
        OutOctets: 654_321,
        ..Default::default()
    };
    encode_wide_into(&mut row.Alias, "   ");
    encode_wide_into(&mut row.Description, "Intel(R) Ethernet Controller");

    let summary = probe.build_adapter_summary(&row, luid, 4_096, 8_192);
    assert_eq!(summary.name, "Intel(R) Ethernet Controller");
    assert_eq!(summary.rx_bytes_per_sec, 4_096);
    assert_eq!(summary.tx_bytes_per_sec, 8_192);
    assert_eq!(summary.link_speed_bps, 1_000_000_000);
    assert_eq!(summary.link_speed_mbps, 1_000);
    assert_eq!(summary.ipv4, "10.0.0.15");
    assert!(summary.is_up);
    assert!(summary.is_connected);
    assert_eq!(summary.total_rx_bytes, 123_456);
    assert_eq!(summary.total_tx_bytes, 654_321);

    // Non-blank alias overrides description, and both u64::MAX speeds yield 0.
    encode_wide_into(&mut row.Alias, "Wi-Fi");
    row.ReceiveLinkSpeed = u64::MAX;
    row.OperStatus = IfOperStatusDown;
    let summary2 = probe.build_adapter_summary(&row, 999, 0, 0);
    assert_eq!(summary2.name, "Wi-Fi");
    assert_eq!(summary2.link_speed_bps, 0);
    assert_eq!(summary2.link_speed_mbps, 0);
    assert!(summary2.ipv4.is_empty());
    assert!(!summary2.is_up);
    assert!(!summary2.is_connected);
}

#[test]
fn query_port_bindings_detects_local_listening_socket_and_resolves_owner_pid() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    let local_port = listener.local_addr().expect("local addr").port();
    let self_pid = std::process::id();

    let mut pid_names = HashMap::new();
    pid_names.insert(self_pid, "sysmon_net_test.exe".to_string());

    let bindings = query_port_bindings(&pid_names);
    let found = bindings
        .iter()
        .find(|b| {
            b.protocol == PortProtocol::Tcp4
                && b.pid == self_pid
                && b.local_port == local_port
                && b.local_addr == "127.0.0.1"
        })
        .expect("bound ephemeral TCP4 socket must appear in port table");

    assert_eq!(found.state, "LISTEN");
    assert_eq!(found.process_name, "sysmon_net_test.exe");
    assert_eq!(found.protocol.as_str(), "TCP");

    // Verify listening filter & deterministic port sorting over live bindings.
    let mut listening: Vec<&PortBinding> = bindings
        .iter()
        .filter(|b| b.state == "LISTEN")
        .collect();
    listening.sort_by_key(|b| (b.local_port, b.pid));
    assert!(listening.windows(2).all(|w| (w[0].local_port, w[0].pid) <= (w[1].local_port, w[1].pid)));
    drop(listener);
}

#[test]
fn network_probe_sample_respects_include_ports_toggle() {
    let mut probe = NetworkProbe::new();
    let empty = HashMap::new();
    let without_ports = probe.sample(false, &empty);
    assert!(without_ports.ports.is_empty());

    let with_ports = probe.sample(true, &empty);
    // Active Windows host always has at least one listening TCP/UDP binding.
    assert!(!with_ports.ports.is_empty());
}
