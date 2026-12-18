use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::inventory::appx::{parse_appx_manifest_xml, parse_appx_package_full_name};
use crate::inventory::dedup::{deduplicate_apps, filter_apps, normalize_app_key, sort_apps};
use crate::inventory::portable::scan_portable_dir;
use crate::inventory::registry::{
    ParsedUninstallCommand, is_install_broken_with_exists, parse_display_icon_path,
    parse_uninstall_command_line,
};
use crate::inventory::scanner::discover_app_data_paths;
use crate::model::{
    AppDataPathKind, AppFilterKind, AppHealthFlags, AppKind, AppRecord, AppSortField,
    AppStorageBreakdown,
};

fn sample_app(id: &str, name: &str, publisher: &str, kind: AppKind) -> AppRecord {
    AppRecord {
        id: id.to_owned(),
        name: name.to_owned(),
        publisher: publisher.to_owned(),
        kind,
        ..AppRecord::default()
    }
}

#[test]
fn parses_quoted_unquoted_and_msi_uninstall_commands() {
    let quoted = parse_uninstall_command_line(r#""C:\Program Files\My App\unins000.exe" /VERYSILENT"#)
        .expect("quoted command");
    assert_eq!(quoted.executable, r"C:\Program Files\My App\unins000.exe");
    assert_eq!(quoted.arguments.as_deref(), Some("/VERYSILENT"));
    assert!(!quoted.is_msiexec);
    assert_eq!(quoted.msi_product_code, None);

    let unquoted =
        parse_uninstall_command_line(r"C:\Program Files\Demo Tool\Uninstall.exe /S /AllUsers")
            .expect("unquoted with spaces");
    assert_eq!(unquoted.executable, r"C:\Program Files\Demo Tool\Uninstall.exe");
    assert_eq!(unquoted.arguments.as_deref(), Some("/S /AllUsers"));

    let msi =
        parse_uninstall_command_line(r"MsiExec.exe /X{12345678-1234-1234-1234-1234567890AB} /qn")
            .expect("msi command");
    assert_eq!(msi.executable, "MsiExec.exe");
    assert!(msi.is_msiexec);
    assert_eq!(
        msi.msi_product_code.as_deref(),
        Some("{12345678-1234-1234-1234-1234567890AB}")
    );

    assert_eq!(parse_uninstall_command_line("   "), None);
}

#[test]
fn parses_display_icon_and_strips_icon_index() {
    assert_eq!(
        parse_display_icon_path(r#""C:\Apps\Demo\demo.exe",0"#),
        Some(PathBuf::from(r"C:\Apps\Demo\demo.exe"))
    );
    assert_eq!(
        parse_display_icon_path(r"C:\Apps\Demo\demo.exe,-101"),
        Some(PathBuf::from(r"C:\Apps\Demo\demo.exe"))
    );
    assert_eq!(parse_display_icon_path("   "), None);
}

#[test]
fn detects_broken_installations_accurately() {
    let missing_dir = Path::new(r"C:\Missing\App");
    let valid_dir = Path::new(r"C:\Valid\App");
    let missing_exe = Path::new(r"C:\Missing\App\app.exe");
    let valid_exe = Path::new(r"C:\Valid\App\app.exe");
    let exists = |p: &Path| p == valid_dir || p == valid_exe;

    assert!(is_install_broken_with_exists(
        Some(missing_dir),
        Some(missing_exe),
        None,
        exists
    ));
    assert!(is_install_broken_with_exists(
        None,
        Some(missing_exe),
        None,
        exists
    ));
    assert!(!is_install_broken_with_exists(
        Some(valid_dir),
        Some(valid_exe),
        None,
        exists
    ));
    let missing_uninstaller = ParsedUninstallCommand {
        executable: r"C:\Missing\App\unins000.exe".to_owned(),
        arguments: None,
        is_msiexec: false,
        msi_product_code: None,
    };
    assert!(is_install_broken_with_exists(
        None,
        None,
        Some(&missing_uninstaller),
        exists
    ));
    let msi_cmd = ParsedUninstallCommand {
        executable: "MsiExec.exe".to_owned(),
        arguments: Some("/X{12345678-1234-1234-1234-1234567890AB}".to_owned()),
        is_msiexec: true,
        msi_product_code: Some("{12345678-1234-1234-1234-1234567890AB}".to_owned()),
    };
    assert!(!is_install_broken_with_exists(
        None,
        None,
        Some(&msi_cmd),
        exists
    ));
}

#[test]
fn deduplicates_multi_source_records_and_preserves_richest_metadata() {
    let mut reg = sample_app("reg:hklm64:code", "Visual Studio Code", "Microsoft Corporation", AppKind::Win32Registry);
    reg.install_dir = Some(PathBuf::from(r"C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code"));
    reg.uninstall_command = Some(r#""C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code\unins000.exe""#.to_owned());
    reg.version = "1.96.0".to_owned();
    reg.storage.program_bytes = 420_000_000;

    let mut portable = sample_app("portable:abc", "Code", "", AppKind::Portable);
    portable.install_dir = Some(PathBuf::from(r"C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code"));
    portable.executable_path = Some(PathBuf::from(r"C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code\Code.exe"));
    portable.storage.program_bytes = 180_000_000;

    let mut reg32_dup = sample_app("reg:hklm32:code", "Visual Studio Code (x64)", "Microsoft Corp.", AppKind::Win32Registry);
    reg32_dup.quiet_uninstall_command = Some(r#""C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code\unins000.exe" /SILENT"#.to_owned());
    reg32_dup.install_date = Some("20250115".to_owned());

    let mut distinct = sample_app("reg:hkcu:obsidian", "Obsidian", "Dynalist Inc.", AppKind::Win32Registry);
    distinct.install_dir = Some(PathBuf::from(r"C:\Users\Dev\AppData\Local\Programs\Obsidian"));

    let merged = deduplicate_apps(vec![portable, reg, reg32_dup, distinct]);
    assert_eq!(merged.len(), 2);

    let vscode = merged.iter().find(|a| a.name.contains("Visual Studio Code")).expect("merged vscode");
    assert_eq!(vscode.kind, AppKind::Win32Registry);
    assert!(vscode.uninstall_command.is_some());
    assert!(vscode.quiet_uninstall_command.is_some());
    assert_eq!(
        vscode.executable_path.as_deref(),
        Some(Path::new(r"C:\Users\Dev\AppData\Local\Programs\Microsoft VS Code\Code.exe"))
    );
    assert_eq!(vscode.install_date.as_deref(), Some("20250115"));
    assert_eq!(vscode.storage.program_bytes, 420_000_000);
    assert_eq!(normalize_app_key("Visual Studio Code (x64)"), "visualstudiocode");
}

#[test]
fn filters_all_five_app_filter_kinds_and_search_query() {
    let mut app_running = sample_app("app:running", "Chrome", "Google LLC", AppKind::Win32Registry);
    app_running.storage.program_bytes = 250_000_000;

    let mut app_large = sample_app("app:large", "Blender", "Blender Foundation", AppKind::Msi);
    app_large.storage.program_bytes = 1_500_000_000;

    let mut app_startup = sample_app("app:startup", "Discord", "Discord Inc.", AppKind::Win32Registry);
    app_startup.storage.cache_bytes = 500_000_000;

    let mut app_broken = sample_app("app:broken", "Old Game", "Retro Studio", AppKind::Broken);
    app_broken.health = AppHealthFlags {
        broken_install: true,
        ..AppHealthFlags::default()
    };

    let mut app_privacy = sample_app("app:privacy", "Zoom", "Zoom Video", AppKind::Win32Registry);
    app_privacy.health = AppHealthFlags {
        live_privacy_access: true,
        ..AppHealthFlags::default()
    };

    let all = vec![app_running, app_large, app_startup, app_broken, app_privacy];
    let running: HashSet<String> = ["app:running".to_owned()].into_iter().collect();
    let startup: HashSet<String> = ["app:startup".to_owned()].into_iter().collect();

    assert_eq!(filter_apps(&all, AppFilterKind::All, "", &running, &startup).len(), 5);

    let r = filter_apps(&all, AppFilterKind::Running, "", &running, &startup);
    assert_eq!(r.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["app:running"]);

    let l = filter_apps(&all, AppFilterKind::Large, "", &running, &startup);
    assert_eq!(l.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["app:large"]);

    let s = filter_apps(&all, AppFilterKind::Startup, "", &running, &startup);
    assert_eq!(s.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["app:startup"]);

    let na = filter_apps(&all, AppFilterKind::NeedsAttention, "", &running, &startup);
    let na_ids: Vec<&str> = na.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(na_ids, vec!["app:broken", "app:privacy"]);

    let q = filter_apps(&all, AppFilterKind::All, "google", &running, &startup);
    assert_eq!(q.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["app:running"]);
}

#[test]
fn sorts_by_size_cache_name_and_install_date() {
    let mut a = sample_app("1", "Zeta", "Pub", AppKind::Win32Registry);
    a.storage = AppStorageBreakdown { program_bytes: 100, user_data_bytes: 0, cache_bytes: 500 };
    a.install_date = Some("20240101".to_owned());

    let mut b = sample_app("2", "Alpha", "Pub", AppKind::Win32Registry);
    b.storage = AppStorageBreakdown { program_bytes: 900, user_data_bytes: 100, cache_bytes: 50 };
    b.install_date = Some("20250615".to_owned());

    let mut c = sample_app("3", "Middle", "Pub", AppKind::Win32Registry);
    c.storage = AppStorageBreakdown { program_bytes: 300, user_data_bytes: 0, cache_bytes: 200 };
    c.install_date = None;

    let mut list = vec![a, b, c];

    sort_apps(&mut list, AppSortField::SizeDesc);
    assert_eq!(list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "3"]);

    sort_apps(&mut list, AppSortField::CacheDesc);
    assert_eq!(list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["1", "3", "2"]);

    sort_apps(&mut list, AppSortField::NameAsc);
    assert_eq!(list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1"]);

    sort_apps(&mut list, AppSortField::InstallDateDesc);
    assert_eq!(list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "3"]);
}

#[test]
fn parses_appx_package_identity_and_manifest_xml() {
    let parsed = parse_appx_package_full_name("Microsoft.WindowsTerminal_1.21.2911.0_x64__8wekyb3d8bbwe")
        .expect("valid full name");
    assert_eq!(parsed.name, "Microsoft.WindowsTerminal");
    assert_eq!(parsed.version, "1.21.2911.0");
    assert_eq!(parsed.architecture, "x64");
    assert_eq!(parsed.publisher_id, "8wekyb3d8bbwe");
    assert_eq!(parsed.family_name, "Microsoft.WindowsTerminal_8wekyb3d8bbwe");

    let xml = r#"<Package>
      <Identity Name="Acme.Editor" Publisher="CN=Acme" Version="2.3.4.0" />
      <Properties>
        <DisplayName>Acme Editor</DisplayName>
        <PublisherDisplayName>Acme Corp</PublisherDisplayName>
        <Logo>Assets\Logo.png</Logo>
      </Properties>
      <Applications>
        <Application Id="App" Executable="AcmeEditor.exe" />
      </Applications>
    </Package>"#;
    let meta = parse_appx_manifest_xml(xml);
    assert_eq!(meta.display_name.as_deref(), Some("Acme Editor"));
    assert_eq!(meta.publisher_display_name.as_deref(), Some("Acme Corp"));
    assert_eq!(meta.version.as_deref(), Some("2.3.4.0"));
    assert_eq!(meta.logo_rel.as_deref(), Some(r"Assets\Logo.png"));
    assert_eq!(meta.executable_rel.as_deref(), Some("AcmeEditor.exe"));
    assert!(!meta.is_framework);
}

#[test]
fn portable_dir_scan_and_data_path_discovery_work_on_temp_tree() {
    let base = std::env::temp_dir().join(format!("appmgr-inv-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let tool_dir = base.join("CoolTool");
    std::fs::create_dir_all(&tool_dir).expect("mkdir");
    std::fs::write(tool_dir.join("cool_tool.exe"), b"MZ").expect("write exe");
    std::fs::write(tool_dir.join("unins000.exe"), b"MZ").expect("write unins");

    let mut seen = HashSet::new();
    let mut found = Vec::new();
    scan_portable_dir(&base, 2, &mut seen, &mut found);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Cool Tool");
    assert_eq!(found[0].kind, AppKind::Portable);

    let paths = discover_app_data_paths(&found[0]);
    assert!(paths.iter().any(|p| p.kind == AppDataPathKind::InstallDir && p.path == tool_dir));

    let _ = std::fs::remove_dir_all(&base);
}
