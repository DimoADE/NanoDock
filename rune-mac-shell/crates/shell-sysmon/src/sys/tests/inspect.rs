use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use windows::Win32::System::Diagnostics::Debug::{
    WAITCHAIN_NODE_INFO, WctMutexType, WctStatusOwned, WctStatusRunning, WctThreadType,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, MEM_RESERVE, PAGE_EXECUTE,
    PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
    PAGE_NOCACHE, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
};

use super::*;

#[test]
fn memory_state_type_and_protection_labels_cover_all_windows_flags() {
    let state_cases = [
        (MEM_COMMIT.0, "Commit"),
        (MEM_RESERVE.0, "Reserve"),
        (MEM_FREE.0, "Free"),
        (0xFFFF_FFFF, "Free"),
    ];
    for (raw, expected) in state_cases {
        assert_eq!(mem_state_label(raw), expected, "state={raw:#x}");
    }

    let type_cases = [
        (MEM_IMAGE.0, "Image"),
        (MEM_MAPPED.0, "Mapped"),
        (MEM_PRIVATE.0, "Private"),
        (0, "Other"),
        (0xDEAD_BEEF, "Other"),
    ];
    for (raw, expected) in type_cases {
        assert_eq!(mem_type_label(raw), expected, "type={raw:#x}");
    }

    let protect_cases = [
        (PAGE_NOACCESS.0, "---"),
        (PAGE_READONLY.0, "R--"),
        (PAGE_READWRITE.0, "RW-"),
        (PAGE_WRITECOPY.0, "WC-"),
        (PAGE_EXECUTE.0, "--X"),
        (PAGE_EXECUTE_READ.0, "R-X"),
        (PAGE_EXECUTE_READWRITE.0, "RWX"),
        (PAGE_EXECUTE_WRITECOPY.0, "WCX"),
        (0, "---"),
        (PAGE_READWRITE.0 | PAGE_GUARD.0, "RW-+G"),
        (PAGE_EXECUTE_READ.0 | PAGE_GUARD.0, "R-X+G"),
        (PAGE_NOACCESS.0 | PAGE_GUARD.0, "---+G"),
        // Non-guard high bits (e.g., PAGE_NOCACHE) are ignored by base mask `& 0xFF`.
        (PAGE_READONLY.0 | PAGE_NOCACHE.0, "R--"),
    ];
    for (raw, expected) in protect_cases {
        assert_eq!(mem_protect_label(raw), expected, "protect={raw:#x}");
    }
}

#[test]
fn timeout_placeholder_initializes_restricted_timeout_degradation_state() {
    let started = Instant::now();
    let placeholder = timeout_placeholder(4242, 999_888, started);

    assert_eq!(placeholder.pid, 4242);
    assert_eq!(placeholder.creation_time_100ns, 999_888);
    assert_eq!(placeholder.name, "pid:4242");
    assert_eq!(placeholder.exe_path, None);
    assert_eq!(placeholder.command_line, None);
    assert_eq!(placeholder.access_level, ProcessAccessLevel::Restricted);
    assert!(!placeholder.is_deadlocked);
    assert_eq!(placeholder.threads, InspectorField::Timeout);
    assert_eq!(placeholder.modules, InspectorField::Timeout);
    assert_eq!(placeholder.handles, InspectorField::Timeout);
    assert_eq!(placeholder.memory_regions, InspectorField::Timeout);
    assert_eq!(placeholder.services, InspectorField::Timeout);
    assert_eq!(placeholder.wait_chain, InspectorField::Timeout);
}

#[test]
fn handle_type_resolution_skips_blocking_masks_uses_cache_and_degrades_without_dup_handle() {
    let mut type_buf = [0u8; 512];
    let mut cache: HashMap<u16, String> = HashMap::new();

    // Blocking pipe/IPC access masks must bypass DuplicateHandle and never poison cache.
    for mask in [0x0012_019F, 0x001A_019F, 0x0010_0000] {
        let name = resolve_cached_handle_type(None, 0x40, 17, mask, &mut type_buf, &mut cache);
        assert_eq!(name, "Type#17");
        assert!(!cache.contains_key(&17));
    }

    // Without dup_proc handle, degrades cleanly to `Type#<index>` without caching fallback.
    let fallback = resolve_cached_handle_type(None, 0x80, 29, 0x001F_0003, &mut type_buf, &mut cache);
    assert_eq!(fallback, "Type#29");
    assert!(!cache.contains_key(&29));

    // Pre-populated cache entry is returned directly without touching OS handles.
    cache.insert(29, "File".to_string());
    let cached = resolve_cached_handle_type(None, 0x80, 29, 0x001F_0003, &mut type_buf, &mut cache);
    assert_eq!(cached, "File");
}

#[test]
fn decode_wct_node_handles_thread_and_lock_variants_safely() {
    let mut thread_node = WAITCHAIN_NODE_INFO {
        ObjectType: WctThreadType,
        ObjectStatus: WctStatusRunning,
        ..Default::default()
    };
    thread_node.Anonymous.ThreadObject.ProcessId = 1234;
    thread_node.Anonymous.ThreadObject.ThreadId = 5678;
    thread_node.Anonymous.ThreadObject.WaitTime = 450;
    thread_node.Anonymous.ThreadObject.ContextSwitches = 99;

    let decoded_thread = decode_wct_node(&thread_node);
    assert!(decoded_thread.object_type.contains("Thread"));
    assert_eq!(decoded_thread.pid, 1234);
    assert_eq!(decoded_thread.tid, 5678);
    assert_eq!(decoded_thread.wait_time_ms, 450);
    assert_eq!(decoded_thread.context_switches, 99);
    assert!(decoded_thread.object_name.is_empty());

    let mut lock_node = WAITCHAIN_NODE_INFO {
        ObjectType: WctMutexType,
        ObjectStatus: WctStatusOwned,
        ..Default::default()
    };
    let wide: Vec<u16> = r"\Sessions\1\BaseNamedObjects\NanoDockMutex"
        .encode_utf16()
        .collect();
    unsafe {
        let dest = &mut lock_node.Anonymous.LockObject.ObjectName;
        let copy_len = wide.len().min(dest.len() - 1);
        dest[..copy_len].copy_from_slice(&wide[..copy_len]);
        dest[copy_len] = 0;
    }

    let decoded_lock = decode_wct_node(&lock_node);
    assert!(!decoded_lock.object_type.contains("Thread"));
    assert_eq!(decoded_lock.pid, 0);
    assert_eq!(decoded_lock.tid, 0);
    assert_eq!(
        decoded_lock.object_name,
        r"\Sessions\1\BaseNamedObjects\NanoDockMutex"
    );
}

#[test]
fn cancelled_token_short_circuits_memory_handles_and_wait_chain() {
    let cancelled = AtomicBool::new(true);
    let self_pid = std::process::id();

    assert_eq!(
        query_memory_regions(self_pid, &cancelled),
        InspectorField::Timeout
    );
    assert_eq!(query_handles(self_pid, &cancelled), InspectorField::Timeout);
    assert_eq!(
        query_wait_chain(&[1, 2, 3], &cancelled),
        (InspectorField::Timeout, false)
    );
    // Empty thread list returns Ok([]) immediately even if cancelled.
    assert_eq!(
        query_wait_chain(&[], &cancelled),
        (InspectorField::Ok(Vec::new()), false)
    );
}

static INSPECT_WORKER_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn inspect_process_degrades_gracefully_for_protected_and_nonexistent_pids() {
    let _guard = INSPECT_WORKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // Non-existent high PID must never panic and must degrade to Restricted/AccessDenied.
    let missing_pid = u32::MAX - 7;
    let missing = inspect_process(missing_pid, 0, 2_000);
    assert_eq!(missing.pid, missing_pid);
    assert_eq!(missing.access_level, ProcessAccessLevel::Restricted);
    assert_eq!(missing.exe_path, None);
    assert_eq!(missing.modules, InspectorField::AccessDenied);
    assert_eq!(missing.memory_regions, InspectorField::AccessDenied);

    // Kernel System process (PID 4) is protected and must degrade without panicking.
    let sys = inspect_process(4, 0, 2_000);
    assert_eq!(sys.pid, 4);
    assert_eq!(sys.access_level, ProcessAccessLevel::Restricted);
    assert!(!sys.is_deadlocked);
}

#[test]
fn inspect_process_collects_self_diagnostics_read_only() {
    let _guard = INSPECT_WORKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let self_pid = std::process::id();
    let data = inspect_process(self_pid, 12345, 1_500);

    assert_eq!(data.pid, self_pid);
    assert_eq!(data.creation_time_100ns, 12345);
    assert!(!data.name.is_empty());
    assert!(data.exe_path.is_some());
    assert!(data.threads.as_ok().is_some_and(|t| !t.is_empty()));
    assert!(data.modules.as_ok().is_some_and(|m| !m.is_empty()));
    assert!(data.memory_regions.as_ok().is_some_and(|r| !r.is_empty()));
    assert!(matches!(
        data.services,
        InspectorField::Ok(_) | InspectorField::AccessDenied
    ));
    assert!(matches!(
        data.handles,
        InspectorField::Ok(_) | InspectorField::AccessDenied | InspectorField::Timeout
    ));
}
