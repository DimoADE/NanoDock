//! Unit tests for safe uninstall runner, Restart Manager lock check, two-stage leftover scanner,
//! UTF-16LE `.reg` export/restore, and reversible quarantine lifecycle.

mod quarantine;
mod security;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{
    AppKind, AppMgrError, AppRecord, LeftoverConfidence, LeftoverItem, LeftoverKind, UninstallMode,
};
use crate::uninstall::lock_check::is_filtered_locking_process;
use crate::uninstall::runner::{extract_msi_product_guid, interpret_uninstall_exit_code};
use crate::uninstall::{
    LeftoverCandidate, classify_leftover_candidates, decode_reg_utf16le_bom,
    detect_locking_processes, detect_locking_processes_in_dir, empty_quarantine_in,
    encode_reg_utf16le_bom, is_protected_registry_path, is_protected_system_path,
    list_quarantine_batches_in, parse_registry_path, prepare_uninstall_plan,
    prune_expired_batches_in, purge_quarantine_batch_in, quarantine_items_in,
    resolve_uninstall_invocation, restore_quarantine_batch_in, score_leftover_candidate,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appmgr_uninstall_ut_{}_{}_{label}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sample_app() -> AppRecord {
    AppRecord {
        id: "acme-studio".into(),
        name: "Acme Studio".into(),
        publisher: "Acme Corp".into(),
        version: "2.4.0".into(),
        kind: AppKind::Win32Registry,
        registry_key_path: Some(r"HKEY_CURRENT_USER\Software\Acme Studio".into()),
        install_dir: Some(PathBuf::from(r"C:\Program Files\Acme Studio")),
        uninstall_command: Some(r#""C:\Program Files\Acme Studio\unins000.exe" /VERYSILENT"#.into()),
        ..Default::default()
    }
}

#[test]
fn protected_system_path_whitelist_blocks_all_critical_roots_and_allows_app_dirs() {
    let protected_cases = [
        r"",
        r"relative\path",
        r"C:\",
        r"C:\Windows",
        r"C:\Windows\System32",
        r"C:\Windows\System32\drivers\etc",
        r"C:\Windows\SysWOW64",
        r"C:\Program Files",
        r"C:\Program Files\",
        r"C:\Program Files (x86)",
        r"C:\Program Files\Common Files",
        r"C:\Program Files\WindowsApps\Foo",
        r"C:\ProgramData",
        r"C:\ProgramData\Microsoft",
        r"C:\Users",
        r"C:\Users\Alice",
        r"C:\Users\Alice\AppData",
        r"C:\Users\Alice\AppData\Roaming",
        r"C:\Users\Alice\AppData\Local",
        r"C:\Users\Alice\AppData\Local\Temp",
        r"C:\Users\Alice\Desktop",
        r"C:\Users\Alice\Documents",
        r"C:\Users\Alice\AppData\Local\NanoDock",
        r"C:\Apps\NanoDock\config.json",
        r"C:\Drivers\Audio",
        r"C:\Windows\WinSxS\amd64_pkg",
    ];
    for case in protected_cases {
        assert!(
            is_protected_system_path(Path::new(case)),
            "expected protected system path to be blocked: {case}"
        );
    }

    let safe_app_cases = [
        r"C:\Program Files\Acme Studio",
        r"C:\Program Files (x86)\Acme Studio\plugins",
        r"C:\Users\Alice\AppData\Roaming\Acme Studio",
        r"C:\Users\Alice\AppData\Local\Acme Studio",
        r"C:\Users\Alice\AppData\Local\Temp\Acme Studio",
        r"C:\ProgramData\Acme Studio",
        r"C:\Users\Alice\Desktop\Acme Studio.lnk",
    ];
    for case in safe_app_cases {
        assert!(
            !is_protected_system_path(Path::new(case)),
            "expected normal app path to be allowed: {case}"
        );
    }
}

#[test]
fn protected_registry_whitelist_blocks_core_hives_and_allows_app_keys() {
    assert!(is_protected_registry_path(r"HKCU\Software"));
    assert!(is_protected_registry_path(r"HKCU\Software\Microsoft"));
    assert!(is_protected_registry_path(
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"
    ));
    assert!(is_protected_registry_path(r"HKLM\SYSTEM\CurrentControlSet"));
    assert!(is_protected_registry_path(r"HKCU\Software\NanoDock"));

    assert!(!is_protected_registry_path(r"HKCU\Software\Acme Studio"));
    assert!(!is_protected_registry_path(
        r"HKEY_CURRENT_USER\Software\Acme Corp\Acme Studio"
    ));
    assert!(parse_registry_path(r"HKCU\Software\Acme Studio").is_ok());
}

#[test]
fn two_stage_confidence_scorer_assigns_high_medium_low_and_auto_skip() {
    let app = sample_app();

    // High: original install dir -> default_selected = true, auto_skipped = false
    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"C:\Program Files\Acme Studio",
        LeftoverKind::Directory,
        true,
    );
    assert_eq!(conf, LeftoverConfidence::High);
    assert!(sel);
    assert!(!skip);

    // High: exact app data dir
    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"C:\Users\Alice\AppData\Roaming\Acme Studio",
        LeftoverKind::Directory,
        false,
    );
    assert_eq!(conf, LeftoverConfidence::High);
    assert!(sel);
    assert!(!skip);

    // High: exact registry key
    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"HKEY_CURRENT_USER\Software\Acme Studio",
        LeftoverKind::RegistryKey,
        false,
    );
    assert_eq!(conf, LeftoverConfidence::High);
    assert!(sel);
    assert!(!skip);

    // Medium: publisher directory or user documents -> default_selected = false, auto_skipped = false
    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"C:\Users\Alice\AppData\Roaming\Acme Corp",
        LeftoverKind::Directory,
        false,
    );
    assert_eq!(conf, LeftoverConfidence::Medium);
    assert!(!sel);
    assert!(!skip);

    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"C:\Users\Alice\Documents\Acme Studio",
        LeftoverKind::Directory,
        false,
    );
    assert_eq!(conf, LeftoverConfidence::Medium);
    assert!(!sel);
    assert!(!skip);

    // Low + auto_skipped: shared runtime/framework (.NET, VC++, WebView2)
    for shared in [
        r"C:\Program Files\dotnet\shared",
        r"C:\Users\Alice\AppData\Local\Microsoft\EdgeWebView\WebView2",
        r"C:\Program Files\VC++ Redistributable",
    ] {
        let (conf, sel, skip, _) =
            score_leftover_candidate(&app, shared, LeftoverKind::Directory, false);
        assert_eq!(conf, LeftoverConfidence::Low, "shared path: {shared}");
        assert!(!sel);
        assert!(skip, "shared runtime must be auto_skipped: {shared}");
    }

    // Low + auto_skipped: protected system path
    let (conf, sel, skip, _) = score_leftover_candidate(
        &app,
        r"C:\Windows\System32",
        LeftoverKind::Directory,
        false,
    );
    assert_eq!(conf, LeftoverConfidence::Low);
    assert!(!sel);
    assert!(skip);
}

#[test]
fn classify_leftover_candidates_dedups_and_sorts_by_confidence_then_size() {
    let app = sample_app();
    let classified = classify_leftover_candidates(
        &app,
        vec![
            LeftoverCandidate {
                kind: LeftoverKind::Directory,
                path: r"C:\Users\Alice\AppData\Local\WebView2\Cache".into(),
                size_bytes: 9_000,
                is_install_dir: false,
            },
            LeftoverCandidate {
                kind: LeftoverKind::Directory,
                path: r"C:\Users\Alice\AppData\Roaming\Acme Corp".into(),
                size_bytes: 5_000,
                is_install_dir: false,
            },
            LeftoverCandidate {
                kind: LeftoverKind::Directory,
                path: r"C:\Users\Alice\AppData\Roaming\Acme Studio".into(),
                size_bytes: 2_000,
                is_install_dir: false,
            },
            LeftoverCandidate {
                kind: LeftoverKind::Directory,
                path: r"C:\Program Files\Acme Studio".into(),
                size_bytes: 10_000,
                is_install_dir: true,
            },
            // Duplicate of install dir with different casing
            LeftoverCandidate {
                kind: LeftoverKind::Directory,
                path: r"c:\program files\acme studio".into(),
                size_bytes: 10_000,
                is_install_dir: true,
            },
        ],
    );

    assert_eq!(classified.len(), 4);
    assert_eq!(classified[0].confidence, LeftoverConfidence::High);
    assert_eq!(classified[0].size_bytes, 10_000);
    assert_eq!(classified[1].confidence, LeftoverConfidence::High);
    assert_eq!(classified[1].size_bytes, 2_000);
    assert_eq!(classified[2].confidence, LeftoverConfidence::Medium);
    assert_eq!(classified[3].confidence, LeftoverConfidence::Low);
    assert!(classified[3].auto_skipped);
}

#[test]
fn utf16le_reg_export_format_has_bom_and_roundtrips_unicode() {
    let reg_text = "Windows Registry Editor Version 5.00\r\n\r\n\
        [HKEY_CURRENT_USER\\Software\\Acme Studio]\r\n\
        \"DisplayName\"=\"Acme Studio 中文\"\r\n\
        \"Version\"=dword:0000002a\r\n\r\n";

    let encoded = encode_reg_utf16le_bom(reg_text);
    assert!(encoded.len() >= 2);
    assert_eq!(encoded[0], 0xFF);
    assert_eq!(encoded[1], 0xFE);
    assert_eq!((encoded.len() - 2) % 2, 0);

    let decoded = decode_reg_utf16le_bom(&encoded).expect("decode UTF-16LE BOM .reg");
    assert_eq!(decoded, reg_text);
    assert!(decoded.starts_with("Windows Registry Editor Version 5.00"));

    // Reject missing BOM
    assert!(decode_reg_utf16le_bom(b"Windows Registry Editor").is_err());
}

#[test]
fn quarantine_manifest_restore_purge_and_expiration_full_lifecycle() {
    let scratch = ScratchDir::new("quarantine_lifecycle");
    let quarantine_root = scratch.0.join("quarantine_store");
    let app_dir = scratch.0.join("AcmeStudio");
    let nested_dir = app_dir.join("plugins");
    let loose_file = scratch.0.join("acme_config.ini");

    std::fs::create_dir_all(&nested_dir).expect("create nested dir");
    std::fs::write(nested_dir.join("core.bin"), b"binary-payload-12345").expect("write core.bin");
    std::fs::write(&loose_file, b"theme=dark\n").expect("write loose file");

    let items = vec![
        LeftoverItem {
            id: "item_dir".into(),
            kind: LeftoverKind::Directory,
            path: app_dir.to_string_lossy().into_owned(),
            size_bytes: 20,
            confidence: LeftoverConfidence::High,
            reason: "Install directory".into(),
            default_selected: true,
            auto_skipped: false,
        },
        LeftoverItem {
            id: "item_file".into(),
            kind: LeftoverKind::File,
            path: loose_file.to_string_lossy().into_owned(),
            size_bytes: 11,
            confidence: LeftoverConfidence::High,
            reason: "Config file".into(),
            default_selected: true,
            auto_skipped: false,
        },
        // Auto-skipped item should not be touched
        LeftoverItem {
            id: "item_skipped".into(),
            kind: LeftoverKind::Directory,
            path: r"C:\Windows\System32".into(),
            size_bytes: 0,
            confidence: LeftoverConfidence::Low,
            reason: "Protected".into(),
            default_selected: false,
            auto_skipped: true,
        },
    ];

    let batch = quarantine_items_in(&quarantine_root, "acme-studio", "Acme Studio", &items, 30)
        .expect("quarantine items");
    assert_eq!(batch.file_count, 2);
    assert_eq!(batch.total_size_bytes, 31);
    assert!(!app_dir.exists(), "original dir should be moved into quarantine");
    assert!(!loose_file.exists(), "original file should be moved into quarantine");

    // Verify manifest listing
    let listed = list_quarantine_batches_in(&quarantine_root);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, batch.id);
    assert_eq!(listed[0].app_name, "Acme Studio");

    // Restore losslessly
    let restored =
        restore_quarantine_batch_in(&quarantine_root, &batch.id).expect("restore quarantine");
    assert_eq!(restored.restored_files, 2);
    assert!(restored.warnings.is_empty(), "warnings: {:?}", restored.warnings);
    assert_eq!(
        std::fs::read(nested_dir.join("core.bin")).expect("read restored nested file"),
        b"binary-payload-12345"
    );
    assert_eq!(
        std::fs::read(&loose_file).expect("read restored loose file"),
        b"theme=dark\n"
    );
    assert!(
        list_quarantine_batches_in(&quarantine_root).is_empty(),
        "batch dir should be removed after clean restore"
    );

    // Re-quarantine to test expiration pruning and empty/purge
    let batch2 = quarantine_items_in(&quarantine_root, "acme-studio", "Acme Studio", &items, 7)
        .expect("re-quarantine");
    let not_expired = prune_expired_batches_in(&quarantine_root, batch2.created_unix_secs + 6 * 86_400);
    assert_eq!(not_expired, 0);
    assert_eq!(list_quarantine_batches_in(&quarantine_root).len(), 1);

    let expired = prune_expired_batches_in(&quarantine_root, batch2.created_unix_secs + 8 * 86_400);
    assert_eq!(expired, 1);
    assert!(list_quarantine_batches_in(&quarantine_root).is_empty());

    // Verify empty_quarantine_in and purge error on missing batch
    assert_eq!(empty_quarantine_in(&quarantine_root).expect("empty"), 0);
    assert!(matches!(
        purge_quarantine_batch_in(&quarantine_root, "nonexistent"),
        Err(AppMgrError::NotFound(_))
    ));
}

#[test]
fn quarantine_rejects_non_skipped_protected_system_path() {
    let scratch = ScratchDir::new("quarantine_protect");
    let quarantine_root = scratch.0.join("store");
    let bad_items = vec![LeftoverItem {
        id: "bad".into(),
        kind: LeftoverKind::Directory,
        path: r"C:\Windows\System32".into(),
        size_bytes: 0,
        confidence: LeftoverConfidence::High,
        reason: "malicious".into(),
        default_selected: true,
        auto_skipped: false,
    }];
    let res = quarantine_items_in(&quarantine_root, "bad", "Bad", &bad_items, 30);
    assert!(matches!(res, Err(AppMgrError::ProtectedTarget(_))));
}

#[test]
fn runner_resolves_standard_quiet_msi_and_appx_invocations() {
    let mut app = sample_app();
    let plan = prepare_uninstall_plan(&app, UninstallMode::Quiet, true, true);
    assert_eq!(plan.app_id, "acme-studio");
    assert_eq!(plan.mode, UninstallMode::Quiet);
    assert!(plan.scan_leftovers);
    assert!(plan.use_quarantine);

    // MSI quiet synthesis from /I {GUID}
    app.uninstall_command = Some("MsiExec.exe /I{12345678-1234-1234-1234-1234567890AB}".into());
    app.quiet_uninstall_command = None;
    assert_eq!(
        extract_msi_product_guid(app.uninstall_command.as_deref().unwrap()),
        Some("{12345678-1234-1234-1234-1234567890AB}".into())
    );
    let inv = resolve_uninstall_invocation(&app, UninstallMode::Quiet)
        .expect("resolve quiet msi")
        .expect("invocation present");
    assert!(
        Path::new(&inv.executable).is_absolute()
            && inv
                .executable
                .to_ascii_lowercase()
                .ends_with(r"\system32\msiexec.exe"),
        "expected absolute System32 msiexec.exe path, got: {}",
        inv.executable
    );
    assert_eq!(
        inv.arguments.as_deref(),
        Some("/x {12345678-1234-1234-1234-1234567890AB} /qn /norestart")
    );
    assert!(inv.hide_window);

    // AppX safe package vs injection rejection
    let mut appx = AppRecord {
        id: "store-app".into(),
        name: "Store App".into(),
        kind: AppKind::AppxStore,
        package_full_name: Some("Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe".into()),
        ..Default::default()
    };
    let appx_inv = resolve_uninstall_invocation(&appx, UninstallMode::Standard)
        .expect("resolve appx")
        .expect("appx invocation");
    assert!(
        Path::new(&appx_inv.executable).is_absolute()
            && appx_inv
                .executable
                .to_ascii_lowercase()
                .ends_with(r"\system32\windowspowershell\v1.0\powershell.exe"),
        "expected absolute System32 powershell.exe path, got: {}",
        appx_inv.executable
    );
    assert!(
        appx_inv
            .arguments
            .as_deref()
            .unwrap()
            .contains("Remove-AppxPackage -Package 'Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe'")
    );

    appx.package_full_name = Some("Bad'; calc.exe; '".into());
    assert!(matches!(
        resolve_uninstall_invocation(&appx, UninstallMode::Standard),
        Err(AppMgrError::InvalidInput(_))
    ));

    // Exit code interpretation
    assert!(interpret_uninstall_exit_code(0, "setup.exe").is_ok());
    assert!(interpret_uninstall_exit_code(3010, "msiexec.exe").is_ok());
    assert!(matches!(
        interpret_uninstall_exit_code(1602, "msiexec.exe"),
        Err(AppMgrError::Cancelled)
    ));
}

#[test]
fn lock_check_handles_empty_dir_and_filters_protected_processes() {
    let scratch = ScratchDir::new("lock_check_empty");
    assert!(detect_locking_processes(&[]).is_empty());
    assert!(detect_locking_processes_in_dir(&scratch.0).is_empty());
    assert!(detect_locking_processes_in_dir(&scratch.0.join("does_not_exist")).is_empty());

    assert!(is_filtered_locking_process(0, "System Idle Process", ""));
    assert!(is_filtered_locking_process(4, "System", ""));
    assert!(is_filtered_locking_process(std::process::id(), "self.exe", ""));
    assert!(is_filtered_locking_process(1234, "explorer.exe", ""));
    assert!(is_filtered_locking_process(1234, "Windows Explorer", ""));
    assert!(is_filtered_locking_process(1234, "csrss.exe", ""));
    assert!(!is_filtered_locking_process(99999, "AcmeStudio.exe", ""));
}

#[test]
fn quarantine_exports_utf16_reg_backup_and_restores_hkcu_key_losslessly() {
    use windows_registry::CURRENT_USER;

    struct RegCleanup(String);
    impl Drop for RegCleanup {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    let subkey = format!(r"Software\AppMgrUnitTest_{}", std::process::id());
    let _cleanup = RegCleanup(subkey.clone());
    let _ = CURRENT_USER.remove_tree(&subkey);

    let root_key = CURRENT_USER.create(&subkey).expect("create test HKCU key");
    root_key
        .set_string("DisplayName", "Acme 测试 \"Quoted\" \\Path")
        .expect("set string");
    root_key.set_u32("BuildNumber", 42).expect("set u32");
    let child_key = CURRENT_USER
        .create(format!(r"{subkey}\Profile"))
        .expect("create child key");
    child_key.set_string("Theme", "Dark").expect("set child string");
    drop(child_key);
    drop(root_key);

    let full_reg_path = format!(r"HKEY_CURRENT_USER\{subkey}");
    let scratch = ScratchDir::new("reg_quarantine_roundtrip");
    let quarantine_root = scratch.0.join("qstore");
    let items = vec![LeftoverItem {
        id: "reg_0".into(),
        kind: LeftoverKind::RegistryKey,
        path: full_reg_path.clone(),
        size_bytes: 0,
        confidence: LeftoverConfidence::High,
        reason: "Exact HKCU key".into(),
        default_selected: true,
        auto_skipped: false,
    }];

    let batch = quarantine_items_in(&quarantine_root, "reg-test", "Reg Test", &items, 30)
        .expect("quarantine registry key");
    assert_eq!(batch.registry_key_count, 1);
    assert_eq!(batch.reg_backup_file.as_deref(), Some("backup.reg"));
    assert!(
        CURRENT_USER.open(&subkey).is_err(),
        "original HKCU key should be removed after quarantine"
    );

    let backup_bytes =
        std::fs::read(quarantine_root.join(&batch.id).join("backup.reg")).expect("read backup.reg");
    assert_eq!(&backup_bytes[..2], &[0xFF, 0xFE]);
    let decoded = decode_reg_utf16le_bom(&backup_bytes).expect("decode backup.reg");
    assert!(decoded.starts_with("Windows Registry Editor Version 5.00"));
    assert!(decoded.contains(&full_reg_path));
    assert!(decoded.contains("dword:0000002a"));

    let restored =
        restore_quarantine_batch_in(&quarantine_root, &batch.id).expect("restore registry batch");
    assert_eq!(restored.restored_registry_keys, 2);
    assert!(restored.warnings.is_empty());

    let reopened = CURRENT_USER.open(&subkey).expect("reopen restored HKCU key");
    assert_eq!(
        reopened.get_string("DisplayName").expect("DisplayName"),
        "Acme 测试 \"Quoted\" \\Path"
    );
    assert_eq!(reopened.get_u32("BuildNumber").expect("BuildNumber"), 42);
    let reopened_child = CURRENT_USER
        .open(format!(r"{subkey}\Profile"))
        .expect("reopen restored child key");
    assert_eq!(reopened_child.get_string("Theme").expect("Theme"), "Dark");
}

#[cfg(windows)]
#[test]
fn p1_01_partial_quarantine_failure_persists_manifest_and_allows_recovery() {
    use std::os::windows::fs::OpenOptionsExt;

    let scratch = ScratchDir::new("p1_01_partial_quarantine");
    let quarantine_root = scratch.0.join("quarantine_store");
    let first_file = scratch.0.join("first_ok.dat");
    let second_file = scratch.0.join("second_locked.dat");
    std::fs::write(&first_file, b"first-payload").unwrap();
    std::fs::write(&second_file, b"second-locked-payload").unwrap();

    // Hold an exclusive lock on the second item so moving it fails mid-batch.
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&second_file)
        .expect("exclusively lock second file");

    let items = vec![
        LeftoverItem {
            id: "item-1".into(),
            kind: LeftoverKind::File,
            path: first_file.to_string_lossy().into_owned(),
            size_bytes: 13,
            confidence: LeftoverConfidence::High,
            default_selected: true,
            auto_skipped: false,
            reason: "first".into(),
        },
        LeftoverItem {
            id: "item-2".into(),
            kind: LeftoverKind::File,
            path: second_file.to_string_lossy().into_owned(),
            size_bytes: 21,
            confidence: LeftoverConfidence::High,
            default_selected: true,
            auto_skipped: false,
            reason: "second".into(),
        },
    ];

    let err = quarantine_items_in(&quarantine_root, "partial-app", "Partial App", &items, 30);
    assert!(err.is_err(), "locked second item must fail quarantine");
    drop(_lock);

    // Second item must remain untouched; first item moved and MUST be visible and restorable via UI list.
    assert_eq!(std::fs::read(&second_file).unwrap(), b"second-locked-payload");
    assert!(!first_file.exists());

    let batches = list_quarantine_batches_in(&quarantine_root);
    assert_eq!(batches.len(), 1, "partial batch must have persisted manifest");
    assert_eq!(batches[0].file_count, 1);
    assert_eq!(batches[0].items.len(), 1);
    assert_eq!(batches[0].items[0].id, "item-1");

    let restored = restore_quarantine_batch_in(&quarantine_root, &batches[0].id)
        .expect("restore partial quarantine batch");
    assert_eq!(restored.restored_files, 1);
    assert!(restored.warnings.is_empty());
    assert_eq!(std::fs::read(&first_file).unwrap(), b"first-payload");
}
