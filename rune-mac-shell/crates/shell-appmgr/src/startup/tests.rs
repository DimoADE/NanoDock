use std::path::PathBuf;

use crate::model::{
    AppKind, AppMgrError, AppRecord, StartupEntry, StartupEntryScope, StartupEntrySource,
};
use crate::startup::approval::{
    decode_startup_approved_enabled, decode_startup_approved_filetime,
    encode_startup_approved_bytes,
};
use crate::startup::matching::{associate_startup_entry_to_app, is_protected_service_or_task};
use crate::startup::tasks_services::{parse_task_xml, set_startup_entry_enabled};

#[test]
fn startup_approved_codec_matches_windows_12_byte_spec() {
    assert!(decode_startup_approved_enabled(&[]));
    assert!(decode_startup_approved_enabled(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert!(decode_startup_approved_enabled(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert!(!decode_startup_approved_enabled(&[0x03, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]));
    assert!(!decode_startup_approved_enabled(&[0x07, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]));

    let sample_ft: u64 = 133_700_000_000_000_000;
    let disabled_bytes = encode_startup_approved_bytes(false, sample_ft);
    assert_eq!(disabled_bytes.len(), 12);
    assert_eq!(disabled_bytes[0], 0x03);
    assert_eq!(&disabled_bytes[1..4], &[0, 0, 0]);
    assert!(!decode_startup_approved_enabled(&disabled_bytes));
    assert_eq!(decode_startup_approved_filetime(&disabled_bytes), Some(sample_ft));

    let enabled_bytes = encode_startup_approved_bytes(true, 0);
    assert_eq!(enabled_bytes[0], 0x02);
    assert!(decode_startup_approved_enabled(&enabled_bytes));
    assert_eq!(decode_startup_approved_filetime(&enabled_bytes), Some(0));
    assert_eq!(decode_startup_approved_filetime(&[0x02, 0, 0, 0]), None);
}

#[test]
fn associates_startup_entries_to_installed_apps_by_exe_dir_and_name() {
    let apps = vec![
        AppRecord {
            id: "reg:hkcu:discord".to_owned(),
            name: "Discord".to_owned(),
            publisher: "Discord Inc.".to_owned(),
            kind: AppKind::Win32Registry,
            install_dir: Some(PathBuf::from(r"C:\Users\Me\AppData\Local\Discord")),
            executable_path: Some(PathBuf::from(
                r"C:\Users\Me\AppData\Local\Discord\Update.exe",
            )),
            ..AppRecord::default()
        },
        AppRecord {
            id: "reg:hklm64:steam".to_owned(),
            name: "Steam".to_owned(),
            publisher: "Valve".to_owned(),
            kind: AppKind::Win32Registry,
            install_dir: Some(PathBuf::from(r"C:\Program Files (x86)\Steam")),
            executable_path: Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")),
            ..AppRecord::default()
        },
    ];

    let by_exe = StartupEntry {
        name: "SteamClient".to_owned(),
        executable_path: Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")),
        ..StartupEntry::default()
    };
    assert_eq!(
        associate_startup_entry_to_app(&by_exe, &apps).as_deref(),
        Some("reg:hklm64:steam")
    );

    let by_dir = StartupEntry {
        name: "DiscordAutoStart".to_owned(),
        executable_path: Some(PathBuf::from(
            r"C:\Users\Me\AppData\Local\Discord\app-1.0.9165\Discord.exe",
        )),
        ..StartupEntry::default()
    };
    assert_eq!(
        associate_startup_entry_to_app(&by_dir, &apps).as_deref(),
        Some("reg:hkcu:discord")
    );

    let by_name = StartupEntry {
        name: "Discord".to_owned(),
        executable_path: None,
        ..StartupEntry::default()
    };
    assert_eq!(
        associate_startup_entry_to_app(&by_name, &apps).as_deref(),
        Some("reg:hkcu:discord")
    );
}

#[test]
fn rejects_protected_system_services_and_windows_tasks() {
    let defender_svc = StartupEntry {
        id: "service:WinDefend".to_owned(),
        name: "Microsoft Defender Antivirus Service".to_owned(),
        source: StartupEntrySource::WindowsService,
        scope: StartupEntryScope::Machine,
        backing_location: "service:WinDefend".to_owned(),
        ..StartupEntry::default()
    };
    assert!(is_protected_service_or_task(&defender_svc));
    assert!(matches!(
        set_startup_entry_enabled(&defender_svc, false),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    let svchost_svc = StartupEntry {
        id: "service:CustomHost".to_owned(),
        name: "System Host Service".to_owned(),
        executable_path: Some(PathBuf::from(r"C:\Windows\System32\svchost.exe")),
        source: StartupEntrySource::WindowsService,
        scope: StartupEntryScope::Machine,
        backing_location: "service:CustomHost".to_owned(),
        ..StartupEntry::default()
    };
    assert!(is_protected_service_or_task(&svchost_svc));

    let builtin_task = StartupEntry {
        id: r"task:\Microsoft\Windows\UpdateOrchestrator\Schedule Scan".to_owned(),
        name: "Schedule Scan".to_owned(),
        source: StartupEntrySource::ScheduledTask,
        scope: StartupEntryScope::Machine,
        backing_location: r"task:\Microsoft\Windows\UpdateOrchestrator\Schedule Scan".to_owned(),
        ..StartupEntry::default()
    };
    assert!(is_protected_service_or_task(&builtin_task));
    assert!(matches!(
        set_startup_entry_enabled(&builtin_task, false),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    let third_party_svc = StartupEntry {
        id: "service:AcmeSyncSvc".to_owned(),
        name: "Acme Sync Service".to_owned(),
        executable_path: Some(PathBuf::from(r"C:\Program Files\Acme\sync.exe")),
        source: StartupEntrySource::WindowsService,
        scope: StartupEntryScope::Machine,
        backing_location: "service:AcmeSyncSvc".to_owned(),
        ..StartupEntry::default()
    };
    assert!(!is_protected_service_or_task(&third_party_svc));
}

#[test]
fn parses_task_scheduler_xml_for_logon_trigger_and_enabled_state() {
    let xml = r#"<?xml version="1.0" encoding="UTF-16"?>
    <Task>
      <RegistrationInfo><Author>Acme Corp</Author></RegistrationInfo>
      <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>
      <Settings><Enabled>false</Enabled></Settings>
      <Actions><Exec><Command>C:\Program Files\Acme\agent.exe</Command><Arguments>--tray</Arguments></Exec></Actions>
    </Task>"#;
    let parsed = parse_task_xml(xml).expect("valid task xml");
    assert!(parsed.has_logon_or_boot_trigger);
    assert!(!parsed.enabled);
    assert_eq!(parsed.author.as_deref(), Some("Acme Corp"));
    assert_eq!(
        parsed.command.as_deref(),
        Some(r"C:\Program Files\Acme\agent.exe")
    );
    assert_eq!(parsed.arguments.as_deref(), Some("--tray"));
}
