//! Integration tests for `FS-P1-03` (encrypted archive password session, atomic in-place ZIP
//! add/delete/rename, split-volume discovery, MOTW Zone.Identifier propagation) and `FS-P1-05`
//! (unified VFS trait router, OS Shell path-isolation guard, and WSL distro discovery/routing).

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use shell_archive::codecs::create_archive as sa_create_archive;
use shell_archive::ops::queue::{
    CancelToken as ArchiveCancelToken, PauseFlag, ProgressReporter,
};
use shell_archive::{
    CompressFormat, CompressLevel, CompressSpec, EncryptionSpec, SplitPreset, TaskKind,
};
use shell_files::archive::{
    ArchiveListResult, Codepage, ExtractMode, add_paths_to_archive, cached_archive_password,
    clear_archive_password, create_zip_from_paths, delete_archive_entries,
    detect_archive_volume_set, extract_archive, is_archive_writable, is_password_required_error,
    is_split_archive_first_volume, is_split_archive_member, list_archive_dir,
    list_archive_dir_checked, parse_archive_penetration_path, propagate_motw_to_file,
    read_archive_entry_bytes, read_motw_zone_identifier, rename_archive_entry,
    set_archive_password, smart_extract_archive,
};
use shell_files::vfs::{
    VfsBackend, VfsRouteError, VfsRouter, build_wsl_volume_info, discover_wsl_distros,
    discover_wsl_volumes, ensure_os_shell_safe, ensure_os_shell_safe_path, extract_wsl_distro_name,
    inspect_route, is_case_sensitive_wsl_path, is_wsl_unc_path, preserves_trailing_dots_and_spaces,
    requires_streaming_io, route_location_site, should_use_streaming_io_for_path,
    slugify_wsl_distro_name, wsl_distro_root_path, wsl_legacy_root_path,
};
use shell_files::{
    ArchiveUri, BrowseLocation, CancelToken, DirSnapshot, FilterSpec, PortableUri, RemoteProtocol,
    RemoteUri, SiteKind, SortSpec, VolumeKind,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-vfs-arch-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn create_archive_fixture(
    sources: Vec<PathBuf>,
    output_path: PathBuf,
    format: CompressFormat,
    encryption: Option<EncryptionSpec>,
    split: SplitPreset,
) -> Vec<PathBuf> {
    let spec = CompressSpec {
        sources,
        output_path,
        format,
        level: CompressLevel::Normal,
        encryption,
        split,
        exclude_os_junk: false,
        exclude_dev_build_dirs: false,
        comment: None,
        flatten_roots: false,
    };
    let cancel = ArchiveCancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Compress);
    sa_create_archive(&spec, &cancel, &pause, &mut reporter).expect("create fixture archive")
}

// ---------------------------------------------------------------------------
// FS-P1-03: Encrypted archive session password & unlock flow
// ---------------------------------------------------------------------------

#[test]
fn encrypted_sevenz_header_password_session_unlock_and_clear() {
    let tmp = TempDir::new("enc-7z");
    let secret_file = tmp.path().join("top_secret.txt");
    fs::write(&secret_file, b"classified payload").unwrap();

    let archive_path = tmp.path().join("vault.7z");
    create_archive_fixture(
        vec![secret_file],
        archive_path.clone(),
        CompressFormat::SevenZ,
        Some(EncryptionSpec {
            password: "correct-7z-password".to_string(),
            use_aes256: true,
            encrypt_file_names: true,
        }),
        SplitPreset::None,
    );

    clear_archive_password(&archive_path);
    let uri = ArchiveUri::new(archive_path.clone(), "");

    // 1. Without a cached password, checked listing returns `PasswordRequired` and plain listing
    // returns an error classified by `is_password_required_error`.
    let checked = list_archive_dir_checked(
        &uri,
        Codepage::Auto,
        SortSpec::default(),
        &FilterSpec::default(),
        1,
    )
    .expect("checked listing should surface PasswordRequired cleanly");
    assert!(matches!(checked, ArchiveListResult::PasswordRequired { .. }));

    let plain_err = list_archive_dir(&uri, SortSpec::default(), &FilterSpec::default(), 2)
        .expect_err("plain listing without password must fail");
    assert!(is_password_required_error(&plain_err));

    // 2. Wrong password still reports `PasswordRequired`.
    set_archive_password(&archive_path, "wrong-pass");
    assert_eq!(
        cached_archive_password(&archive_path).as_deref(),
        Some("wrong-pass")
    );
    let wrong = list_archive_dir_checked(
        &uri,
        Codepage::Auto,
        SortSpec::default(),
        &FilterSpec::default(),
        3,
    )
    .expect("checked listing with wrong password should prompt again");
    assert!(matches!(wrong, ArchiveListResult::PasswordRequired { .. }));

    // 3. Correct session password unlocks listing and entry reads.
    set_archive_password(&archive_path, "correct-7z-password");
    let unlocked = list_archive_dir_checked(
        &uri,
        Codepage::Auto,
        SortSpec::default(),
        &FilterSpec::default(),
        4,
    )
    .expect("checked listing with valid password");
    let ArchiveListResult::Ok(snap) = unlocked else {
        panic!("expected unlocked DirSnapshot");
    };
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].name, "top_secret.txt");

    let bytes = read_archive_entry_bytes(&archive_path, "top_secret.txt", Codepage::Auto, 1024)
        .expect("read unlocked 7z entry");
    assert_eq!(bytes, b"classified payload");

    // 4. Clearing the session password re-locks the archive and invalidates its cached index.
    clear_archive_password(&archive_path);
    assert_eq!(cached_archive_password(&archive_path), None);
    let relocked = list_archive_dir_checked(
        &uri,
        Codepage::Auto,
        SortSpec::default(),
        &FilterSpec::default(),
        5,
    )
    .expect("checked listing after clear");
    assert!(matches!(relocked, ArchiveListResult::PasswordRequired { .. }));
}

#[test]
fn encrypted_zip_session_password_unlocks_read_and_extract() {
    let tmp = TempDir::new("enc-zip");
    let src = tmp.path().join("memo.txt");
    fs::write(&src, b"aes256 zip content").unwrap();

    let zip_path = tmp.path().join("protected.zip");
    create_archive_fixture(
        vec![src],
        zip_path.clone(),
        CompressFormat::Zip,
        Some(EncryptionSpec {
            password: "zip-secret-pass".to_string(),
            use_aes256: true,
            encrypt_file_names: false,
        }),
        SplitPreset::None,
    );
    clear_archive_password(&zip_path);

    // Without password, reading the encrypted entry fails with password-required error.
    let err_missing = read_archive_entry_bytes(&zip_path, "memo.txt", Codepage::Auto, 1024)
        .expect_err("encrypted ZIP read must fail without password");
    assert!(is_password_required_error(&err_missing));

    // Wrong password also triggers `is_password_required_error`.
    set_archive_password(&zip_path, "not-the-right-one");
    let err_wrong = read_archive_entry_bytes(&zip_path, "memo.txt", Codepage::Auto, 1024)
        .expect_err("encrypted ZIP read must fail with wrong password");
    assert!(is_password_required_error(&err_wrong));

    // Valid session password unlocks both zero-disk read and `extract_archive`.
    set_archive_password(&zip_path, "zip-secret-pass");
    let bytes = read_archive_entry_bytes(&zip_path, "memo.txt", Codepage::Auto, 1024)
        .expect("read encrypted ZIP with session password");
    assert_eq!(bytes, b"aes256 zip content");

    let out_dir = tmp.path().join("extracted");
    extract_archive(&zip_path, &out_dir, 10, &CancelToken::new(), |_| {})
        .expect("extract encrypted ZIP using session password");
    assert_eq!(
        fs::read_to_string(out_dir.join("memo.txt")).unwrap(),
        "aes256 zip content"
    );
    clear_archive_password(&zip_path);
}

// ---------------------------------------------------------------------------
// FS-P1-03: In-place ZIP add / rename / delete & writability reflection
// ---------------------------------------------------------------------------

#[test]
fn zip_in_place_add_rename_delete_invalidates_cache_and_preserves_untouched_entries() {
    let tmp = TempDir::new("zip-rw");
    let keep = tmp.path().join("keep.txt");
    let old_file = tmp.path().join("draft.txt");
    let added_file = tmp.path().join("extra.txt");
    fs::write(&keep, b"untouched content").unwrap();
    fs::write(&old_file, b"draft v1").unwrap();
    fs::write(&added_file, b"newly added file").unwrap();

    let zip_path = tmp.path().join("editable.zip");
    create_zip_from_paths(&[keep, old_file], &zip_path, 1, &CancelToken::new(), |_| {})
        .expect("create initial zip");

    // Writable ZIP reports `is_archive_writable == true` and entries have `is_readonly == false`.
    assert!(is_archive_writable(&zip_path));
    assert!(!is_archive_writable(Path::new(r"C:\dummy\readonly.rar")));

    let root_uri = ArchiveUri::new(zip_path.clone(), "");
    let snap0 = list_archive_dir(&root_uri, SortSpec::default(), &FilterSpec::default(), 1)
        .expect("initial list");
    assert_eq!(snap0.entries.len(), 2);
    assert!(snap0.entries.iter().all(|e| !e.is_readonly));

    // 1. Add `extra.txt` inside subfolder `docs`.
    add_paths_to_archive(&zip_path, "docs", &[added_file], &CancelToken::new())
        .expect("add file to zip");
    let snap1 = list_archive_dir(&root_uri, SortSpec::default(), &FilterSpec::default(), 2)
        .expect("list after add");
    let names1: Vec<&str> = snap1.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names1, vec!["docs", "draft.txt", "keep.txt"]);

    let added_bytes =
        read_archive_entry_bytes(&zip_path, "docs/extra.txt", Codepage::Auto, 1024)
            .expect("read added entry");
    assert_eq!(added_bytes, b"newly added file");

    // 2. Rename `draft.txt` -> `final.txt`.
    rename_archive_entry(&zip_path, "draft.txt", "final.txt", &CancelToken::new())
        .expect("rename zip entry");
    let snap2 = list_archive_dir(&root_uri, SortSpec::default(), &FilterSpec::default(), 3)
        .expect("list after rename");
    let names2: Vec<&str> = snap2.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names2, vec!["docs", "final.txt", "keep.txt"]);
    assert_eq!(
        read_archive_entry_bytes(&zip_path, "final.txt", Codepage::Auto, 1024).unwrap(),
        b"draft v1"
    );

    // 3. Delete `docs/extra.txt` and verify untouched `keep.txt` remains intact.
    delete_archive_entries(
        &zip_path,
        &["docs/extra.txt".to_string()],
        &CancelToken::new(),
    )
    .expect("delete zip entry");
    assert!(read_archive_entry_bytes(&zip_path, "docs/extra.txt", Codepage::Auto, 1024).is_err());
    assert_eq!(
        read_archive_entry_bytes(&zip_path, "keep.txt", Codepage::Auto, 1024).unwrap(),
        b"untouched content"
    );

    // 4. Pre-cancelled token immediately aborts without corrupting the archive.
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let cancel_err = delete_archive_entries(&zip_path, &["keep.txt".to_string()], &cancelled)
        .expect_err("cancelled edit must fail");
    assert_eq!(cancel_err.kind(), ErrorKind::Interrupted);
    assert_eq!(
        read_archive_entry_bytes(&zip_path, "keep.txt", Codepage::Auto, 1024).unwrap(),
        b"untouched content"
    );

    // 5. Path traversal on rename is rejected before mutating the archive.
    let traversal_err =
        rename_archive_entry(&zip_path, "keep.txt", "../escape.txt", &CancelToken::new())
            .expect_err("traversal rename must be rejected");
    assert_eq!(traversal_err.kind(), ErrorKind::PermissionDenied);
}

// ---------------------------------------------------------------------------
// FS-P1-03: Split-volume detection & penetration parsing
// ---------------------------------------------------------------------------

#[test]
fn split_volume_detection_penetration_browsing_and_missing_part_error() {
    let tmp = TempDir::new("split-vol");
    let payload_file = tmp.path().join("blob.bin");
    // Pseudo-random incompressible bytes so a 1 KiB split produces multiple volumes.
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let payload: Vec<u8> = (0..4096)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state & 0xFF) as u8
        })
        .collect();
    fs::write(&payload_file, &payload).unwrap();

    let base_zip = tmp.path().join("splitpack.zip");
    let parts = create_archive_fixture(
        vec![payload_file],
        base_zip,
        CompressFormat::Zip,
        None,
        SplitPreset::CustomBytes(1024),
    );
    assert!(parts.len() >= 3, "expected at least 3 split parts, got {}", parts.len());
    let part1 = &parts[0];
    let part2 = &parts[1];

    // First-volume & split-member detection.
    assert!(is_split_archive_first_volume(part1));
    assert!(!is_split_archive_first_volume(part2));
    assert!(is_split_archive_member(part1));
    assert!(is_split_archive_member(part2));
    assert!(is_split_archive_first_volume(Path::new(r"C:\data\backup.7z.001")));
    assert!(is_split_archive_first_volume(Path::new(r"C:\data\movie.part01.rar")));
    assert!(!is_split_archive_first_volume(Path::new(r"C:\data\movie.part02.rar")));
    assert!(!is_archive_writable(part1));

    // Penetration parsing supports `.zip.001` and `.7z.001` roots and nested subpaths.
    let pen = part1.join("nested").join("dir");
    let uri = parse_archive_penetration_path(&pen).expect("parse split archive penetration path");
    assert_eq!(uri.archive_path, *part1);
    assert_eq!(uri.inner_path, "nested/dir");

    let sevenz_uri =
        parse_archive_penetration_path(Path::new(r"D:\packs\dump.7z.001\sub\file.txt"))
            .expect("parse .7z.001 penetration path");
    assert_eq!(sevenz_uri.archive_path, PathBuf::from(r"D:\packs\dump.7z.001"));
    assert_eq!(sevenz_uri.inner_path, "sub/file.txt");

    // `detect_archive_volume_set` discovers all contiguous parts.
    let vol_set = detect_archive_volume_set(part1).expect("discover split volumes");
    assert!(vol_set.is_multi_volume);
    assert_eq!(vol_set.first_volume, *part1);
    assert_eq!(vol_set.volumes, parts);

    // Virtual browsing via `.zip.001` works and marks entries as read-only.
    let snap = list_archive_dir(
        &ArchiveUri::new(part1.clone(), ""),
        SortSpec::default(),
        &FilterSpec::default(),
        1,
    )
    .expect("browse split zip");
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].name, "blob.bin");
    assert!(snap.entries[0].is_readonly);

    // Removing an intermediate part causes `detect_archive_volume_set` to fail with `NotFound`.
    fs::remove_file(part2).unwrap();
    let missing_err = detect_archive_volume_set(part1)
        .expect_err("missing intermediate split volume must error");
    assert_eq!(missing_err.kind(), ErrorKind::NotFound);
}

// ---------------------------------------------------------------------------
// FS-P1-03: MOTW (:Zone.Identifier) security propagation
// ---------------------------------------------------------------------------

#[test]
fn motw_zone_identifier_propagates_to_all_extracted_files() {
    let tmp = TempDir::new("motw");
    let src_dir = tmp.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let doc_src = src_dir.join("readme.txt");
    let script_src = src_dir.join("run.ps1");
    fs::write(&doc_src, b"downloaded note").unwrap();
    fs::write(&script_src, b"Write-Host 'hi'").unwrap();

    let zip_path = tmp.path().join("downloaded.zip");
    create_zip_from_paths(
        &[doc_src, script_src],
        &zip_path,
        1,
        &CancelToken::new(),
        |_| {},
    )
    .expect("create zip");

    // Clean archive without MOTW produces no `:Zone.Identifier`.
    assert_eq!(read_motw_zone_identifier(&zip_path), None);
    let clean_out = tmp.path().join("clean_out");
    extract_archive(&zip_path, &clean_out, 2, &CancelToken::new(), |_| {})
        .expect("extract clean zip");
    assert_eq!(read_motw_zone_identifier(&clean_out.join("readme.txt")), None);

    // Attach Windows NTFS `:Zone.Identifier` ADS to the source archive and re-extract.
    #[cfg(windows)]
    {
        let motw_payload = b"[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.invalid/dl.zip\r\n";
        let mut zip_ads = zip_path.as_os_str().to_os_string();
        zip_ads.push(":Zone.Identifier");
        if fs::write(Path::new(&zip_ads), motw_payload).is_ok()
            && read_motw_zone_identifier(&zip_path).is_some()
        {
            // Direct single-file helper.
            let standalone = tmp.path().join("standalone.txt");
            fs::write(&standalone, b"x").unwrap();
            assert!(propagate_motw_to_file(&zip_path, &standalone));
            assert_eq!(
                read_motw_zone_identifier(&standalone).as_deref(),
                Some(motw_payload.as_slice())
            );

            // `extract_archive` propagates MOTW to both `.txt` and `.ps1` extracted files,
            // while leaving unrelated pre-existing files untouched.
            let out_here = tmp.path().join("motw_here");
            fs::create_dir_all(&out_here).unwrap();
            let preexisting = out_here.join("existing_local.txt");
            fs::write(&preexisting, b"local").unwrap();

            extract_archive(&zip_path, &out_here, 3, &CancelToken::new(), |_| {})
                .expect("extract MOTW zip");
            assert_eq!(
                read_motw_zone_identifier(&out_here.join("readme.txt")).as_deref(),
                Some(motw_payload.as_slice())
            );
            assert_eq!(
                read_motw_zone_identifier(&out_here.join("run.ps1")).as_deref(),
                Some(motw_payload.as_slice())
            );
            assert_eq!(read_motw_zone_identifier(&preexisting), None);

            // `smart_extract_archive` also propagates MOTW to extracted files.
            let smart_parent = tmp.path().join("motw_smart");
            let summary = smart_extract_archive(
                &zip_path,
                &smart_parent,
                ExtractMode::Smart,
                None,
                4,
                &CancelToken::new(),
                |_| {},
            )
            .expect("smart extract MOTW zip");
            assert_eq!(
                read_motw_zone_identifier(&summary.output_dir.join("readme.txt")).as_deref(),
                Some(motw_payload.as_slice())
            );
            assert_eq!(
                read_motw_zone_identifier(&summary.output_dir.join("run.ps1")).as_deref(),
                Some(motw_payload.as_slice())
            );
        }
    }
}

// ---------------------------------------------------------------------------
// FS-P1-05: OS Shell path isolation guard, WSL path semantics & VfsRouter
// ---------------------------------------------------------------------------

#[test]
fn os_shell_safety_guard_blocks_all_virtual_remote_archive_portable_and_wsl_locations() {
    let local_ok = BrowseLocation::Local(PathBuf::from(r"C:\Users\Demo\Documents"));
    assert_eq!(route_location_site(&local_ok), SiteKind::Local);
    assert_eq!(
        ensure_os_shell_safe(&local_ok).expect("local path is OS Shell safe"),
        Path::new(r"C:\Users\Demo\Documents")
    );

    let smb_ok = BrowseLocation::Local(PathBuf::from(r"\\nas-box\shared"));
    assert_eq!(route_location_site(&smb_ok), SiteKind::Network);
    assert_eq!(
        ensure_os_shell_safe(&smb_ok).expect("SMB UNC share is OS Shell safe"),
        Path::new(r"\\nas-box\shared")
    );

    let blocked_locations = [
        BrowseLocation::Home,
        BrowseLocation::Network,
        BrowseLocation::Local(PathBuf::from(r"\\wsl.localhost\Ubuntu\home\dev")),
        BrowseLocation::Local(PathBuf::from(r"\\wsl$\Debian\etc")),
        BrowseLocation::Local(PathBuf::from(r"\\?\UNC\wsl.localhost\Ubuntu-24.04\tmp")),
        BrowseLocation::Archive(ArchiveUri::new(PathBuf::from(r"C:\a.zip"), "sub")),
        BrowseLocation::Remote(RemoteUri::new(
            "conn-1",
            RemoteProtocol::WebDav,
            "nas.local",
            443,
            "/docs",
        )),
        BrowseLocation::Portable(PortableUri::device_root("dev-1", "Pixel")),
        BrowseLocation::TagFilter {
            tag_id: "red".to_string(),
        },
        BrowseLocation::SearchResults {
            root: PathBuf::from(r"C:\Users\Demo"),
            query: "report".to_string(),
        },
    ];

    for loc in &blocked_locations {
        let err = ensure_os_shell_safe(loc)
            .expect_err(&format!("location `{loc}` MUST be blocked from OS Shell"));
        assert_eq!(
            err.kind(),
            ErrorKind::InvalidInput,
            "expected InvalidInput for blocked location `{loc}`"
        );
        assert!(
            !inspect_route(loc).os_shell_safe,
            "inspect_route must also mark `{loc}` as not OS Shell safe"
        );
    }

    // Raw path guard blocks virtual URIs, WSL paths, empty paths, and penetrated archive subpaths,
    // while allowing a top-level local `.zip` file itself (e.g. for Properties / Open With).
    assert!(ensure_os_shell_safe_path(Path::new(r"C:\data\pack.zip")).is_ok());
    assert_eq!(
        ensure_os_shell_safe_path(Path::new(r"C:\data\pack.zip\inner\a.txt"))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    for raw in [
        "",
        r"\\wsl.localhost\Ubuntu\home",
        r"\\wsl$\Ubuntu",
        "nanofiles:network",
        "nanofiles:tag/blue",
        "webdav://nas.local:443/docs",
        "sftp://host:22/var",
        "mtp://Phone/DCIM",
        "shell:RecycleBinFolder",
    ] {
        assert_eq!(
            ensure_os_shell_safe_path(Path::new(raw)).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "raw path `{raw}` must be rejected"
        );
    }
}

#[test]
fn wsl_path_detection_volume_construction_and_streaming_io_policy() {
    assert!(is_wsl_unc_path(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me")));
    assert!(is_wsl_unc_path(Path::new(r"\\WSL$\Debian\usr\bin")));
    assert!(is_wsl_unc_path(Path::new(r"\\?\UNC\wsl.localhost\Arch\root")));
    assert!(!is_wsl_unc_path(Path::new(r"C:\Users\me")));
    assert!(!is_wsl_unc_path(Path::new(r"\\fileserver\share")));

    assert_eq!(
        extract_wsl_distro_name(Path::new(r"\\wsl.localhost\Ubuntu-24.04\home\me")).as_deref(),
        Some("Ubuntu-24.04")
    );
    assert_eq!(
        extract_wsl_distro_name(Path::new(r"\\wsl$\Debian")).as_deref(),
        Some("Debian")
    );
    assert_eq!(
        extract_wsl_distro_name(Path::new(r"\\?\UNC\wsl.localhost\Fedora\etc")).as_deref(),
        Some("Fedora")
    );
    assert_eq!(extract_wsl_distro_name(Path::new(r"\\wsl.localhost")), None);
    assert_eq!(extract_wsl_distro_name(Path::new(r"C:\Windows")), None);

    assert_eq!(slugify_wsl_distro_name("Ubuntu-24.04"), "ubuntu-24-04");
    assert_eq!(slugify_wsl_distro_name("Debian GNU/Linux"), "debian-gnu-linux");
    assert_eq!(
        wsl_distro_root_path("Ubuntu-24.04"),
        PathBuf::from(r"\\wsl.localhost\Ubuntu-24.04\")
    );
    assert_eq!(
        wsl_legacy_root_path("Ubuntu-24.04"),
        PathBuf::from(r"\\wsl$\Ubuntu-24.04\")
    );

    let vol = build_wsl_volume_info("Ubuntu-24.04");
    assert_eq!(vol.id, "wsl-ubuntu-24-04");
    assert_eq!(vol.label, "WSL: Ubuntu-24.04");
    assert_eq!(vol.path, PathBuf::from(r"\\wsl.localhost\Ubuntu-24.04\"));
    assert_eq!(vol.kind, VolumeKind::WslDistro);
    assert_eq!(vol.total_bytes, 0);
    assert_eq!(vol.free_bytes, 0);

    // WSL paths require streaming I/O, case sensitivity, and trailing-dot/space preservation.
    let wsl_file = Path::new(r"\\wsl.localhost\Ubuntu\home\dev\README.");
    assert!(requires_streaming_io(wsl_file));
    assert!(should_use_streaming_io_for_path(wsl_file));
    assert!(is_case_sensitive_wsl_path(wsl_file));
    assert!(preserves_trailing_dots_and_spaces(wsl_file));

    // Trailing-dot/space local paths also force streaming I/O, whereas ordinary local paths do not.
    assert!(should_use_streaming_io_for_path(Path::new(r"C:\tmp\trailing.")));
    assert!(should_use_streaming_io_for_path(Path::new(r"C:\tmp\pack.zip\inner.txt")));
    assert!(!should_use_streaming_io_for_path(Path::new(r"C:\tmp\normal.txt")));

    // Non-blocking registry discovery returns only `WslDistro` volumes with valid root paths.
    let distros = discover_wsl_distros();
    let wsl_vols = discover_wsl_volumes();
    assert_eq!(distros.len(), wsl_vols.len());
    for vol in &wsl_vols {
        assert_eq!(vol.kind, VolumeKind::WslDistro);
        assert!(vol.id.starts_with("wsl-"));
        assert!(vol.label.starts_with("WSL: "));
        assert!(is_wsl_unc_path(&vol.path));
    }
}

struct StubRemoteBackend;

impl VfsBackend for StubRemoteBackend {
    fn site_kind(&self) -> SiteKind {
        SiteKind::Remote
    }

    fn supports_write(&self, _location: &BrowseLocation) -> bool {
        true
    }

    fn list_dir(
        &self,
        location: &BrowseLocation,
        _sort: SortSpec,
        _filter: &FilterSpec,
        generation: u64,
        _cancel: Option<&CancelToken>,
    ) -> io::Result<DirSnapshot> {
        Ok(DirSnapshot::empty(generation, location.clone()))
    }

    fn read_file_bytes(
        &self,
        _location: &BrowseLocation,
        entry_rel_path: &str,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let mut bytes = format!("remote:{entry_rel_path}").into_bytes();
        bytes.truncate(max_bytes);
        Ok(bytes)
    }

    fn delete_entries(
        &self,
        _location: &BrowseLocation,
        _entry_paths: &[PathBuf],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        Ok(())
    }

    fn rename_entry(
        &self,
        _location: &BrowseLocation,
        _from: &Path,
        new_name: &str,
        _cancel: &CancelToken,
    ) -> io::Result<PathBuf> {
        Ok(PathBuf::from(new_name))
    }
}

#[test]
fn vfs_router_dispatches_local_archive_and_custom_remote_backends() {
    let tmp = TempDir::new("router");
    let local_file = tmp.path().join("hello.txt");
    fs::write(&local_file, b"hello vfs local").unwrap();

    let mut router = VfsRouter::new();
    let local_loc = BrowseLocation::Local(tmp.path().to_path_buf());

    // Local backend list, read, rename, delete.
    assert!(router.supports_write(&local_loc));
    let local_snap = router
        .list_dir(&local_loc, SortSpec::default(), &FilterSpec::default(), 1, None)
        .expect("router local list_dir");
    assert_eq!(local_snap.entries.len(), 1);
    assert_eq!(local_snap.entries[0].name, "hello.txt");

    let local_bytes = router
        .read_file_bytes(&local_loc, "hello.txt", 64)
        .expect("router local read");
    assert_eq!(local_bytes, b"hello vfs local");

    let renamed = router
        .rename_entry(&local_loc, &local_file, "renamed.txt", &CancelToken::new())
        .expect("router local rename");
    assert_eq!(renamed, tmp.path().join("renamed.txt"));

    // Archive backend list, read, rename, delete through VfsRouter.
    let zip_path = tmp.path().join("routed.zip");
    create_zip_from_paths(std::slice::from_ref(&renamed), &zip_path, 1, &CancelToken::new(), |_| {})
        .expect("create zip");
    let arch_loc = BrowseLocation::Archive(ArchiveUri::new(zip_path.clone(), ""));
    assert!(router.supports_write(&arch_loc));

    let arch_bytes = router
        .read_file_bytes(&arch_loc, "renamed.txt", 64)
        .expect("router archive read");
    assert_eq!(arch_bytes, b"hello vfs local");

    let new_arch_path = router
        .rename_entry(
            &arch_loc,
            &zip_path.join("renamed.txt"),
            "inside.txt",
            &CancelToken::new(),
        )
        .expect("router archive rename");
    assert_eq!(new_arch_path, zip_path.join("inside.txt"));

    router
        .delete_entries(&arch_loc, &[zip_path.join("inside.txt")], &CancelToken::new())
        .expect("router archive delete");
    let empty_arch = router
        .list_dir(&arch_loc, SortSpec::default(), &FilterSpec::default(), 2, None)
        .expect("router archive list after delete");
    assert!(empty_arch.entries.is_empty());

    // Local delete through router.
    router
        .delete_entries(&local_loc, &[renamed], &CancelToken::new())
        .expect("router local delete");
    assert!(!tmp.path().join("renamed.txt").exists());

    // Unregistered Remote site returns `UnsupportedSite(SiteKind::Remote)` until registered.
    let remote_loc = BrowseLocation::Remote(RemoteUri::new(
        "r1",
        RemoteProtocol::Sftp,
        "example.org",
        22,
        "/home",
    ));
    let err = router
        .list_dir(&remote_loc, SortSpec::default(), &FilterSpec::default(), 3, None)
        .expect_err("unregistered remote backend should fail");
    assert!(matches!(err, VfsRouteError::UnsupportedSite(SiteKind::Remote)));

    router.register(Arc::new(StubRemoteBackend));
    let remote_bytes = router
        .read_file_bytes(&remote_loc, "note.md", 64)
        .expect("registered remote backend read");
    assert_eq!(remote_bytes, b"remote:note.md");
}
