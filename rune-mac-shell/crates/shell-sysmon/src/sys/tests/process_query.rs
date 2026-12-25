use super::*;

#[test]
fn system_process_info_layout_matches_windows_abi() {
    #[cfg(target_pointer_width = "64")]
    assert_eq!(size_of::<SystemProcessInformation>(), 256);

    let mut buf = Vec::new();
    let rows = query_raw_processes(&mut buf).expect("NtQuerySystemInformation(5) succeeds");
    assert!(rows.len() > 5, "expected multiple live processes");
    let self_pid = std::process::id();
    let me = rows
        .iter()
        .find(|r| r.pid == self_pid)
        .expect("current test process present");
    assert!(me.thread_count >= 1);
    assert!(me.working_set_bytes > 0);
    assert!(me.creation_time_100ns > 0);
}

#[test]
fn decode_unicode_string_handles_null_empty_ascii_and_cjk() {
    let null_us = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: std::ptr::null(),
    };
    assert_eq!(decode_unicode_string(&null_us, 0), "System Idle Process");
    assert_eq!(decode_unicode_string(&null_us, 4), "System");
    assert_eq!(decode_unicode_string(&null_us, 4321), "pid:4321");

    let ascii: Vec<u16> = "NanoDock.exe".encode_utf16().collect();
    let ascii_us = UnicodeString {
        length: (ascii.len() * 2) as u16,
        maximum_length: (ascii.len() * 2) as u16,
        buffer: ascii.as_ptr(),
    };
    assert_eq!(decode_unicode_string(&ascii_us, 100), "NanoDock.exe");

    let cjk: Vec<u16> = "系统监控.exe".encode_utf16().collect();
    let cjk_us = UnicodeString {
        length: (cjk.len() * 2) as u16,
        maximum_length: (cjk.len() * 2) as u16,
        buffer: cjk.as_ptr(),
    };
    assert_eq!(decode_unicode_string(&cjk_us, 200), "系统监控.exe");

    // Non-null buffer with zero length still falls back to pid label.
    let zero_len_us = UnicodeString {
        length: 0,
        maximum_length: 16,
        buffer: ascii.as_ptr(),
    };
    assert_eq!(decode_unicode_string(&zero_len_us, 77), "pid:77");
}

fn zeroed_spi() -> SystemProcessInformation {
    SystemProcessInformation {
        next_entry_offset: 0,
        number_of_threads: 0,
        working_set_private_size: 0,
        hard_fault_count: 0,
        number_of_threads_high_watermark: 0,
        cycle_time: 0,
        create_time: 0,
        user_time: 0,
        kernel_time: 0,
        image_name: UnicodeString {
            length: 0,
            maximum_length: 0,
            buffer: std::ptr::null(),
        },
        base_priority: 0,
        unique_process_id: 0,
        inherited_from_unique_process_id: 0,
        handle_count: 0,
        session_id: 0,
        unique_process_key: 0,
        peak_virtual_size: 0,
        virtual_size: 0,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
        private_page_count: 0,
        read_operation_count: 0,
        write_operation_count: 0,
        other_operation_count: 0,
        read_transfer_count: 0,
        write_transfer_count: 0,
        other_transfer_count: 0,
    }
}

#[test]
fn decode_process_entry_clamps_negative_counters_and_resolves_private_bytes_fallback() {
    let wide: Vec<u16> = "worker.exe".encode_utf16().collect();
    let mut entry = zeroed_spi();
    entry.unique_process_id = 888;
    entry.inherited_from_unique_process_id = 444;
    entry.image_name = UnicodeString {
        length: (wide.len() * 2) as u16,
        maximum_length: (wide.len() * 2) as u16,
        buffer: wide.as_ptr(),
    };
    entry.create_time = -50;
    entry.kernel_time = -10;
    entry.user_time = -20;
    entry.read_transfer_count = -100;
    entry.write_transfer_count = -200;
    entry.working_set_size = 4096;
    entry.private_page_count = 1024;
    entry.working_set_private_size = 2048;
    entry.pagefile_usage = 3072;
    entry.handle_count = 12;
    entry.number_of_threads = 3;
    entry.session_id = 1;

    let sample = decode_process_entry(&entry);
    assert_eq!(sample.pid, 888);
    assert_eq!(sample.parent_pid, 444);
    assert_eq!(sample.name, "worker.exe");
    assert_eq!(sample.creation_time_100ns, 0);
    assert_eq!(sample.kernel_time_100ns, 0);
    assert_eq!(sample.user_time_100ns, 0);
    assert_eq!(sample.read_transfer_bytes, 0);
    assert_eq!(sample.write_transfer_bytes, 0);
    assert_eq!(sample.working_set_bytes, 4096);
    assert_eq!(sample.private_bytes, 1024);

    // Fallback tier 2: private_page_count == 0 -> working_set_private_size
    entry.private_page_count = 0;
    assert_eq!(decode_process_entry(&entry).private_bytes, 2048);

    // Fallback tier 3: both 0 or negative -> pagefile_usage
    entry.working_set_private_size = -1;
    assert_eq!(decode_process_entry(&entry).private_bytes, 3072);
}

#[test]
fn query_process_static_meta_degrades_system_and_missing_pids_and_queries_self() {
    let sys = query_process_static_meta(4, "System", true);
    assert!(sys.is_protected);
    assert_eq!(sys.access_level, ProcessAccessLevel::Restricted);
    assert!(sys.cmdline_queried);
    assert_eq!(sys.exe_path, None);

    let missing = query_process_static_meta(u32::MAX - 3, "ghost.exe", true);
    assert_eq!(missing.access_level, ProcessAccessLevel::Restricted);
    assert!(missing.cmdline_queried);
    assert_eq!(missing.app_group_name, "Ghost");

    let self_pid = std::process::id();
    let me_no_cmd = query_process_static_meta(self_pid, "sysmon_test.exe", false);
    assert!(!me_no_cmd.is_protected);
    assert_eq!(me_no_cmd.access_level, ProcessAccessLevel::Limited);
    assert!(!me_no_cmd.cmdline_queried);
    assert!(me_no_cmd.exe_path.is_some());
    assert_ne!(me_no_cmd.priority, ProcessPriority::Unknown);

    let me_with_cmd = query_process_static_meta(self_pid, "sysmon_test.exe", true);
    assert!(me_with_cmd.cmdline_queried);
    assert!(me_with_cmd.command_line.is_some());
}
