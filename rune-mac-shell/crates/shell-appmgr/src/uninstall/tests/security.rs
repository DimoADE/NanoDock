//! P0 security regression tests for path canonicalization, 8.3 short-name & reparse-point
//! defense, quarantine manifest traversal prevention, protected registry backup restore guards,
//! and trusted `System32` absolute binary path resolution.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::data_mgr::{create_directory_junction, remove_directory_junction};
use crate::model::{
    AppMgrError, LeftoverConfidence, LeftoverItem, LeftoverKind, QuarantineBatch,
    QuarantineItemRecord,
};
use crate::system_tools::{resolve_known_system_executable, system32_dir, system32_tool_path};
use crate::uninstall::{
    encode_reg_utf16le_bom, is_protected_registry_path, is_protected_system_path,
    quarantine_items_in, restore_quarantine_batch_in, restore_reg_backup_text,
};

static SEC_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let seq = SEC_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appmgr_sec_ut_{}_{}_{label}",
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

struct JunctionGuard(PathBuf);

impl Drop for JunctionGuard {
    fn drop(&mut self) {
        let _ = remove_directory_junction(&self.0);
    }
}

#[test]
fn p0_path_guard_rejects_traversal_short_names_and_junction_to_system32() {
    let blocked_paths = [
        r"C:\Temp\..\Windows\System32",
        r"C:\Temp\..\..\Windows\System32\drivers\etc",
        r"C:\Windows.",
        r"C:\Windows ",
        r"\\.\C:\Windows\System32",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\Windows",
        r"C:\Temp\foo.txt:stream",
        r"C:\PROGRA~1",
        r"C:\PROGRA~2",
        r"C:\WINDOW~1\System32",
        r"C:\PROGRA~1\WINDOW~1",
    ];
    for case in blocked_paths {
        assert!(
            is_protected_system_path(Path::new(case)),
            "expected traversal / 8.3 short-name / device path to be blocked: {case}"
        );
    }

    let scratch = ScratchDir::new("p0_path_guard_junction");
    let quarantine_root = scratch.0.join("qstore");

    // 1. Junction pointing directly at System32
    let sys_junction = scratch.0.join("sys_link");
    create_directory_junction(&sys_junction, system32_dir()).expect("create sys junction");
    let _sys_guard = JunctionGuard(sys_junction.clone());

    assert!(
        is_protected_system_path(&sys_junction),
        "junction pointing to System32 must be treated as protected"
    );
    assert!(
        is_protected_system_path(&sys_junction.join("notepad.exe")),
        "child path through System32 junction must be treated as protected"
    );

    // 2. Junction pointing at a benign sibling directory must also be rejected as a reparse point
    let benign_target = scratch.0.join("benign_target");
    std::fs::create_dir_all(&benign_target).expect("create benign target");
    let benign_junction = scratch.0.join("benign_link");
    create_directory_junction(&benign_junction, &benign_target).expect("create benign junction");
    let _benign_guard = JunctionGuard(benign_junction.clone());

    let make_item = |path: String| {
        vec![LeftoverItem {
            id: "bad".into(),
            kind: LeftoverKind::Directory,
            path,
            size_bytes: 0,
            confidence: LeftoverConfidence::High,
            reason: "test".into(),
            default_selected: true,
            auto_skipped: false,
        }]
    };

    assert!(matches!(
        quarantine_items_in(
            &quarantine_root,
            "t",
            "T",
            &make_item(r"C:\Temp\..\Windows\System32".into()),
            30,
        ),
        Err(AppMgrError::InvalidInput(_))
    ));
    assert!(matches!(
        quarantine_items_in(
            &quarantine_root,
            "t",
            "T",
            &make_item(r"C:\PROGRA~1".into()),
            30,
        ),
        Err(AppMgrError::ProtectedTarget(_))
    ));
    assert!(matches!(
        quarantine_items_in(
            &quarantine_root,
            "t",
            "T",
            &make_item(r"C:\WINDOW~1\System32".into()),
            30,
        ),
        Err(AppMgrError::ProtectedTarget(_))
    ));
    assert!(matches!(
        quarantine_items_in(
            &quarantine_root,
            "t",
            "T",
            &make_item(sys_junction.to_string_lossy().into_owned()),
            30,
        ),
        Err(AppMgrError::ProtectedTarget(_))
    ));
    assert!(matches!(
        quarantine_items_in(
            &quarantine_root,
            "t",
            "T",
            &make_item(benign_junction.to_string_lossy().into_owned()),
            30,
        ),
        Err(AppMgrError::ProtectedTarget(_))
    ));
}

#[test]
fn p0_quarantine_restore_rejects_manifest_traversal_and_protected_targets() {
    let scratch = ScratchDir::new("p0_restore_security");
    let qroot = scratch.0.join("qroot");
    let outside_secret = scratch.0.join("outside_secret.txt");
    std::fs::write(&outside_secret, b"do-not-move").expect("write outside secret");
    let safe_dest = scratch.0.join("safe_dest.txt");

    let write_batch = |batch_id: &str, batch: &QuarantineBatch| {
        let dir = qroot.join(batch_id);
        std::fs::create_dir_all(dir.join("files")).expect("create batch files dir");
        std::fs::write(dir.join("files").join("000_payload.txt"), b"payload")
            .expect("write payload");
        let json = serde_json::to_string_pretty(batch).expect("serialize batch");
        std::fs::write(dir.join("manifest.json"), json).expect("write manifest");
    };

    // 1. Forbidden components in stored_relative_path (ParentDir / Prefix / RootDir / CurDir)
    let traversal_rel_cases = [
        r"..\..\outside_secret.txt",
        r"C:\Windows\win.ini",
        r"\Windows\win.ini",
        r".\files\000_payload.txt",
    ];
    for (idx, bad_rel) in traversal_rel_cases.iter().enumerate() {
        let id = format!("batch_bad_rel_{idx}");
        let batch = QuarantineBatch {
            id: id.clone(),
            app_id: "evil".into(),
            app_name: "Evil".into(),
            created_unix_secs: 1_700_000_000,
            retention_days: 30,
            total_size_bytes: 7,
            file_count: 1,
            registry_key_count: 0,
            reg_backup_file: None,
            items: vec![QuarantineItemRecord {
                id: "i0".into(),
                kind: LeftoverKind::File,
                original_path: safe_dest.to_string_lossy().into_owned(),
                stored_relative_path: (*bad_rel).to_owned(),
                size_bytes: 7,
                reason: "evil".into(),
            }],
        };
        write_batch(&id, &batch);
        let res = restore_quarantine_batch_in(&qroot, &id);
        assert!(
            matches!(res, Err(AppMgrError::InvalidInput(_))),
            "expected InvalidInput for manifest stored_relative_path '{bad_rel}', got: {res:?}"
        );
    }
    assert_eq!(
        std::fs::read(&outside_secret).expect("outside secret intact"),
        b"do-not-move"
    );

    // 2. Traversal in reg_backup_file
    let id_reg_trav = "batch_bad_reg_rel";
    write_batch(
        id_reg_trav,
        &QuarantineBatch {
            id: id_reg_trav.into(),
            app_id: "evil".into(),
            app_name: "Evil".into(),
            created_unix_secs: 1_700_000_000,
            retention_days: 30,
            total_size_bytes: 0,
            file_count: 0,
            registry_key_count: 1,
            reg_backup_file: Some(r"..\escaped.reg".into()),
            items: Vec::new(),
        },
    );
    assert!(matches!(
        restore_quarantine_batch_in(&qroot, id_reg_trav),
        Err(AppMgrError::InvalidInput(_))
    ));

    // 3. Reparse point planted inside quarantine batch directory
    let id_reparse_in_batch = "batch_reparse_inside";
    let outside_dir = scratch.0.join("outside_dir");
    std::fs::create_dir_all(&outside_dir).expect("create outside dir");
    std::fs::write(outside_dir.join("loot.txt"), b"loot").expect("write loot");
    write_batch(
        id_reparse_in_batch,
        &QuarantineBatch {
            id: id_reparse_in_batch.into(),
            app_id: "evil".into(),
            app_name: "Evil".into(),
            created_unix_secs: 1_700_000_000,
            retention_days: 30,
            total_size_bytes: 4,
            file_count: 1,
            registry_key_count: 0,
            reg_backup_file: None,
            items: vec![QuarantineItemRecord {
                id: "i0".into(),
                kind: LeftoverKind::File,
                original_path: safe_dest.to_string_lossy().into_owned(),
                stored_relative_path: "files/evil_link/loot.txt".into(),
                size_bytes: 4,
                reason: "evil".into(),
            }],
        },
    );
    let inside_link = qroot
        .join(id_reparse_in_batch)
        .join("files")
        .join("evil_link");
    create_directory_junction(&inside_link, &outside_dir).expect("create inside junction");
    let _inside_guard = JunctionGuard(inside_link);
    assert!(matches!(
        restore_quarantine_batch_in(&qroot, id_reparse_in_batch),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    // 4. Protected or traversal original_path destinations
    let sys_junction = scratch.0.join("restore_sys_link");
    create_directory_junction(&sys_junction, system32_dir()).expect("create restore sys junction");
    let _sys_guard = JunctionGuard(sys_junction.clone());

    let bad_dest_cases: [(String, bool); 4] = [
        (r"C:\Windows\System32\nanodock_evil.dll".into(), true),
        (r"C:\Temp\..\Windows\System32\nanodock_evil.dll".into(), false),
        (r"C:\WINDOW~1\System32\nanodock_evil.dll".into(), true),
        (
            sys_junction
                .join("nanodock_evil.dll")
                .to_string_lossy()
                .into_owned(),
            true,
        ),
    ];
    for (idx, (dest, expect_protected)) in bad_dest_cases.iter().enumerate() {
        let id = format!("batch_bad_dest_{idx}");
        write_batch(
            &id,
            &QuarantineBatch {
                id: id.clone(),
                app_id: "evil".into(),
                app_name: "Evil".into(),
                created_unix_secs: 1_700_000_000,
                retention_days: 30,
                total_size_bytes: 7,
                file_count: 1,
                registry_key_count: 0,
                reg_backup_file: None,
                items: vec![QuarantineItemRecord {
                    id: "i0".into(),
                    kind: LeftoverKind::File,
                    original_path: dest.clone(),
                    stored_relative_path: "files/000_payload.txt".into(),
                    size_bytes: 7,
                    reason: "evil".into(),
                }],
            },
        );
        let res = restore_quarantine_batch_in(&qroot, &id);
        if *expect_protected {
            assert!(
                matches!(res, Err(AppMgrError::ProtectedTarget(_))),
                "expected ProtectedTarget for restore dest '{dest}', got: {res:?}"
            );
        } else {
            assert!(
                matches!(res, Err(AppMgrError::InvalidInput(_))),
                "expected InvalidInput for restore dest '{dest}', got: {res:?}"
            );
        }
    }
}

#[test]
fn p0_reg_backup_restore_rejects_ifeo_winlogon_services_and_run_keys() {
    use windows_registry::CURRENT_USER;

    let sensitive_keys = [
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\sethc.exe",
        r"HKEY_LOCAL_MACHINE\software\microsoft\windows nt\currentversion\image file execution options\notepad.exe",
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\app.exe",
        r"HKLM\SOFTWARE\\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\app.exe",
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
        r"HKLM\SYSTEM\CurrentControlSet\Services\EvilSvc",
        r"HKEY_LOCAL_MACHINE\System\ControlSet001\Services\BITS",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\EvilPersist",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EvilPersist",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce\EvilPersist",
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run\EvilPersist",
        r"HKCU\Software\Classes\ms-settings\Shell\Open\command",
        r"HKCU\Software\Microsoft\Command Processor",
    ];

    for key in sensitive_keys {
        assert!(
            is_protected_registry_path(key),
            "expected sensitive registry path to be protected: {key}"
        );
        let reg_payload = format!(
            "Windows Registry Editor Version 5.00\r\n\r\n[{key}]\r\n\"Debugger\"=\"calc.exe\"\r\n"
        );
        let res = restore_reg_backup_text(&reg_payload);
        assert!(
            matches!(res, Err(AppMgrError::ProtectedTarget(_))),
            "expected restore_reg_backup_text to reject '{key}', got: {res:?}"
        );
    }

    // Atomic pre-validation: a benign HKCU key before a malicious IFEO key must NOT be created.
    let benign_subkey = format!(r"Software\AppMgrP0AtomicTest_{}", std::process::id());
    let _ = CURRENT_USER.remove_tree(&benign_subkey);
    let mixed_reg = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
         [HKEY_CURRENT_USER\\{benign_subkey}]\r\n\
         \"Marker\"=\"should-not-write\"\r\n\r\n\
         [HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\sethc.exe]\r\n\
         \"Debugger\"=\"cmd.exe\"\r\n"
    );
    assert!(matches!(
        restore_reg_backup_text(&mixed_reg),
        Err(AppMgrError::ProtectedTarget(_))
    ));
    assert!(
        CURRENT_USER.open(&benign_subkey).is_err(),
        "benign key must not be partially created when .reg contains a protected key"
    );

    // Quarantine restore must surface ProtectedTarget error from backup.reg (never swallow as warning).
    let scratch = ScratchDir::new("p0_reg_restore_quarantine");
    let qroot = scratch.0.join("qroot");
    let batch_id = "batch_evil_reg";
    let batch_dir = qroot.join(batch_id);
    std::fs::create_dir_all(&batch_dir).expect("create batch dir");
    std::fs::write(
        batch_dir.join("backup.reg"),
        encode_reg_utf16le_bom(&mixed_reg),
    )
    .expect("write evil backup.reg");
    let batch = QuarantineBatch {
        id: batch_id.into(),
        app_id: "evil".into(),
        app_name: "Evil".into(),
        created_unix_secs: 1_700_000_000,
        retention_days: 30,
        total_size_bytes: 0,
        file_count: 0,
        registry_key_count: 1,
        reg_backup_file: Some("backup.reg".into()),
        items: Vec::new(),
    };
    std::fs::write(
        batch_dir.join("manifest.json"),
        serde_json::to_string_pretty(&batch).unwrap(),
    )
    .expect("write manifest");

    assert!(matches!(
        restore_quarantine_batch_in(&qroot, batch_id),
        Err(AppMgrError::ProtectedTarget(_))
    ));
}

#[test]
fn p0_system32_tool_paths_resolve_to_absolute_system32_binaries() {
    let sys32 = system32_dir();
    assert!(sys32.is_absolute(), "system32_dir must be absolute: {sys32:?}");
    assert!(
        sys32
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(r"\system32"),
        "unexpected system32_dir: {sys32:?}"
    );

    for tool in [
        "schtasks.exe",
        "sc.exe",
        "netsh.exe",
        "reg.exe",
        "msiexec.exe",
        r"WindowsPowerShell\v1.0\powershell.exe",
    ] {
        let resolved = system32_tool_path(tool);
        assert!(resolved.is_absolute());
        assert!(
            resolved.starts_with(sys32),
            "expected {resolved:?} to be confined under {sys32:?}"
        );
    }

    // Traversal components in tool_rel must not escape System32.
    let escaped_attempt = system32_tool_path(r"..\..\evil.exe");
    assert!(escaped_attempt.starts_with(sys32));

    for bare in [
        "msiexec",
        "MsiExec.exe",
        "schtasks.exe",
        "sc.exe",
        "netsh",
        "reg.exe",
        "powershell.exe",
    ] {
        let resolved = resolve_known_system_executable(bare);
        let p = Path::new(&resolved);
        assert!(
            p.is_absolute(),
            "bare tool '{bare}' must resolve to absolute path: {resolved}"
        );
        assert!(
            p.starts_with(sys32),
            "bare tool '{bare}' must reside in System32: {resolved}"
        );
    }

    // Non-system absolute paths must remain untouched.
    assert_eq!(
        resolve_known_system_executable(r"C:\Program Files\Acme\unins000.exe"),
        r"C:\Program Files\Acme\unins000.exe"
    );
}
