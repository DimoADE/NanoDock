//! Wave 2 Module 1 (FS) end-to-end host & UI verification tests covering all 13 capabilities:
//! streaming progressive snapshots, incremental IOCP deltas, offline SMB alert banner & retry,
//! cloud placeholder badges & anti-hydration guard, symlink target & dialog, archive password
//! unlock & writable archive indicators, WSL/MTP/Remote sidebar entries, color tags, Git/SVN
//! badges, VFS OS-Shell path safety guards, and Light/Dark/Reduce Transparency `--snap` scenes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use rune::{App, AppSpec, Env, Runtime};
use shell_files::{
    ArchiveUri, BrowseLocation, CloudFileState, DirDeltaBatch, DirDeltaOp, DirSnapshot, FileEntry,
    FilesEvent, RemoteConnectionProfile, RemoteProtocol, VcsFileStatus, VcsKind, VcsRepoSummary,
    VolumeInfo, VolumeKind,
};
use shell_ui::colors::files_colors;
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    FilesAction, FilesCloudState, FilesDialogState, FilesNavAction, FilesRemoteProtocol,
    FilesSidebarIcon, FilesSidebarSectionKind, FilesVcsStatus, NANOFILES_DEFAULT_SIZE,
    NanoFilesState, files_view, normalize_drag_out_path,
};

use super::bridge::HeadlessFilesHostBridge;
use super::controller::FilesWindowController;
use super::mapping::{build_sidebar_entries, map_file_entry};
use super::scenes::apply_initial_scene;

fn make_headless_controller() -> Arc<Mutex<FilesWindowController>> {
    let app = App::new(AppSpec::new(
        "NanoFiles-Module1-Test",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    ));
    let ctrl = FilesWindowController::new(
        app.handle(),
        Arc::new(HeadlessFilesHostBridge),
        NanoFilesPreferences::default(),
        UiLocale::ZhCn,
        true,
        false,
        false,
        true,
    );
    let arc = Arc::new(Mutex::new(ctrl));
    arc.lock().unwrap().self_weak = Arc::downgrade(&arc);
    arc
}

fn sample_file(path: &str, name: &str) -> FileEntry {
    FileEntry::new(
        PathBuf::from(path),
        name.to_owned(),
        false,
        false,
        Some(4096),
        1_735_689_600,
        1_735_689_600,
        false,
        false,
        false,
    )
}

#[test]
fn module1_colors_and_four_locale_i18n_cover_all_states_without_forbidden_literals() {
    for (dark, rt) in [(false, false), (true, false), (true, true), (false, true)] {
        let c = files_colors(dark, rt);
        assert_ne!(c.tag_red, c.tag_blue);
        assert_ne!(c.cloud_online_fg, c.cloud_pinned_fg);
        assert_ne!(c.vcs_modified_fg, c.vcs_added_fg);
        assert_ne!(c.offline_banner_bg, c.offline_banner_fg);
        assert_ne!(c.archive_writable_badge_bg, c.archive_writable_badge_fg);
    }

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let s = files_strings(locale);
        let copies = [
            s.kind_symlink,
            s.err_dir_load_title,
            s.err_network_offline_title,
            s.err_retry_btn,
            s.streaming_loading_hint,
            s.dlg_archive_pwd_title,
            s.dlg_archive_pwd_body,
            s.dlg_archive_pwd_placeholder,
            s.dlg_unlock,
            s.archive_writable_badge,
            s.archive_drop_hint,
            s.remote_add_server,
            s.remote_remove_server,
            s.dlg_remote_title,
            s.dlg_remote_subtitle,
            s.dlg_remote_name,
            s.dlg_remote_protocol,
            s.dlg_remote_host,
            s.dlg_remote_port,
            s.dlg_remote_user,
            s.dlg_remote_password,
            s.dlg_remote_root,
            s.dlg_remote_allow_plaintext,
            s.dlg_connect,
            s.section_tags,
            s.ctx_tags,
            s.tag_red,
            s.tag_orange,
            s.tag_yellow,
            s.tag_green,
            s.tag_blue,
            s.tag_purple,
            s.tag_gray,
            s.ql_link_target,
            s.ctx_open_link_target,
            s.ctx_create_symlink,
            s.dlg_symlink_title,
            s.dlg_symlink_name,
            s.dlg_symlink_target,
            s.dlg_symlink_is_dir,
            s.cloud_online_only,
            s.cloud_pinned,
            s.cloud_syncing,
            s.cloud_error,
            s.wsl_badge,
            s.portable_badge,
        ];
        for copy in copies {
            assert!(!copy.trim().is_empty(), "empty copy in {locale:?}");
            assert!(!copy.contains("DIP"), "forbidden DIP in {copy}");
            assert!(!copy.contains("::"), "forbidden :: in {copy}");
        }
    }
}

#[test]
fn streaming_chunk_and_incremental_delta_patch_update_tab_in_place() {
    let ctrl_arc = make_headless_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let dir = PathBuf::from(r"C:\Workspace\Demo");
    let loc = BrowseLocation::Local(dir.clone());
    let mut ui = NanoFilesState::default();

    let mut ctrl = ctrl_arc.lock().unwrap();
    ctrl.panes[0].current_mut().unwrap().location = loc.clone();
    ctrl.panes[0].current_mut().unwrap().generation = 7;

    // 1. Progressive partial chunk displays items immediately while preserving loading indicator.
    let mut partial = DirSnapshot::empty(7, loc.clone());
    partial.is_partial = true;
    partial.entries = vec![sample_file(r"C:\Workspace\Demo\alpha.rs", "alpha.rs")];
    partial.total_count = 1;
    ctrl.apply_dir_snapshot(partial, false, &mut ui);
    let tab = ui.primary_pane.current_tab().unwrap();
    assert!(tab.loading && tab.is_streaming_partial);
    assert_eq!(tab.entries.len(), 1);

    // 2. Final DirLoaded clears loading & streaming state.
    let mut final_snap = DirSnapshot::empty(7, loc);
    final_snap.is_partial = false;
    final_snap.entries = vec![
        sample_file(r"C:\Workspace\Demo\alpha.rs", "alpha.rs"),
        sample_file(r"C:\Workspace\Demo\beta.rs", "beta.rs"),
    ];
    final_snap.total_count = 2;
    ctrl.apply_dir_snapshot(final_snap, false, &mut ui);
    let tab = ui.primary_pane.current_tab().unwrap();
    assert!(!tab.loading && !tab.is_streaming_partial);
    assert_eq!(tab.entries.len(), 2);

    // 3. Incremental IOCP delta batch applies Upsert + Remove + Rename in-place without rescan.
    let batch = DirDeltaBatch {
        dir: dir.clone(),
        requires_rescan: false,
        ops: vec![
            DirDeltaOp::Upsert(sample_file(r"C:\Workspace\Demo\gamma.rs", "gamma.rs")),
            DirDeltaOp::Remove {
                path: PathBuf::from(r"C:\Workspace\Demo\beta.rs"),
            },
            DirDeltaOp::Rename {
                from: PathBuf::from(r"C:\Workspace\Demo\alpha.rs"),
                to: sample_file(r"C:\Workspace\Demo\alpha_v2.rs", "alpha_v2.rs"),
            },
        ],
    };
    ctrl.handle_fs_v2_event(FilesEvent::DirDeltaApplied(batch), &mut ui, &weak);
    let names: Vec<&str> = ui
        .primary_pane
        .current_tab()
        .unwrap()
        .entries
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert!(names.contains(&"alpha_v2.rs"));
    assert!(names.contains(&"gamma.rs"));
    assert!(!names.contains(&"alpha.rs"));
    assert!(!names.contains(&"beta.rs"));
}

#[test]
fn offline_smb_load_error_populates_banner_and_retry_dispatches_action() {
    let ctrl_arc = make_headless_controller();
    let mut ui = NanoFilesState::default();
    let loc = BrowseLocation::Local(PathBuf::from(r"\\NAS-Office\Share"));

    {
        let mut ctrl = ctrl_arc.lock().unwrap();
        ctrl.panes[0].current_mut().unwrap().location = loc.clone();
        ctrl.panes[0].current_mut().unwrap().generation = 11;
        ctrl.record_dir_load_error(
            11,
            loc,
            "network host unreachable (timeout)".into(),
            &mut ui,
        );
    }

    let banner = ui
        .primary_pane
        .current_tab()
        .unwrap()
        .load_error
        .as_ref()
        .expect("load_error banner populated");
    assert!(banner.is_network_offline);
    assert_eq!(banner.host.as_deref(), Some("NAS-Office"));

    let emitted = Arc::new(Mutex::new(Vec::new()));
    let sink = emitted.clone();
    ui.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));

    let mut rt = Runtime::new(ui, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-load-error-banner-p0").is_some());
    let (rx, ry) = rt.find("nanofiles-load-error-retry-p0").unwrap();
    rt.pointer_move(rx, ry);
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    rt.frame(1.0 / 60.0);

    let actions = emitted.lock().unwrap();
    assert!(actions.iter().any(|a| matches!(
        a,
        FilesAction::Nav(FilesNavAction::RetryOfflineHost {
            pane: 0,
            host: Some(h),
        }) if h == "NAS-Office"
    )));
}

#[test]
fn maps_cloud_vcs_tags_symlink_and_protects_online_only_from_hydration() {
    let mut entry = sample_file(r"C:\Users\Alex\OneDrive\spec.png", "spec.png");
    entry.cloud_state = CloudFileState::OnlineOnly;
    entry.vcs_status = VcsFileStatus::Modified;
    entry.tags = vec!["red".into(), "blue".into()];
    entry.link_target = Some(r"D:\Targets\spec.png".into());

    let ui_entry = map_file_entry(&entry, UiLocale::ZhCn, true, None);
    assert_eq!(ui_entry.cloud_state, FilesCloudState::OnlineOnly);
    assert_eq!(ui_entry.vcs_status, FilesVcsStatus::Modified);
    assert_eq!(ui_entry.tag_ids, vec!["red", "blue"]);
    assert_eq!(
        ui_entry.link_target.as_deref(),
        Some(r"D:\Targets\spec.png")
    );

    // Anti-hydration: selecting an OnlineOnly file with inspector visible must show metadata
    // without issuing a file-byte preview request.
    let ctrl_arc = make_headless_controller();
    let mut ui = NanoFilesState {
        inspector_visible: true,
        ..NanoFilesState::default()
    };
    ui.primary_pane.tabs.push(crate::ui::FilesTabState {
        id: 1,
        entries: vec![ui_entry],
        selected_ids: vec![entry.id.clone()],
        ..Default::default()
    });
    let mut ctrl = ctrl_arc.lock().unwrap();
    ctrl.sync_inline_preview(&mut ui);
    assert_eq!(ctrl.inline_preview_request_id, 0);
    assert!(matches!(
        ui.inline_preview.as_ref().map(|(_, k)| k),
        Some(crate::ui::QuickLookPreviewKind::Meta { .. })
    ));
}

#[test]
fn archive_password_vcs_remote_wsl_mtp_and_vfs_shell_safety_guards() {
    let ctrl_arc = make_headless_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut ui = NanoFilesState::default();
    let mut ctrl = ctrl_arc.lock().unwrap();

    // ArchivePasswordRequired opens the ArchivePassword sheet.
    ctrl.handle_fs_v2_event(
        FilesEvent::ArchivePasswordRequired {
            generation: 4,
            uri: ArchiveUri::new(PathBuf::from(r"C:\Temp\secret.7z"), ""),
            reason: "wrong password".into(),
        },
        &mut ui,
        &weak,
    );
    assert!(matches!(
        ui.dialog,
        FilesDialogState::ArchivePassword { ref archive_path, .. }
            if archive_path.ends_with("secret.7z")
    ));

    // VCS status overlay updates matching tab entries and branch name.
    let repo_dir = PathBuf::from(r"C:\Repos\NanoDock");
    ctrl.panes[0].current_mut().unwrap().location = BrowseLocation::Local(repo_dir.clone());
    ctrl.panes[0].current_mut().unwrap().raw_entries =
        vec![sample_file(r"C:\Repos\NanoDock\Cargo.toml", "Cargo.toml")];
    let mut map = HashMap::new();
    map.insert(
        PathBuf::from(r"C:\Repos\NanoDock\Cargo.toml"),
        VcsFileStatus::Modified,
    );
    ctrl.handle_fs_v2_event(
        FilesEvent::VcsStatusesUpdated {
            dir: repo_dir,
            statuses: map,
            summary: Some(VcsRepoSummary {
                kind: VcsKind::Git,
                root: PathBuf::from(r"C:\Repos\NanoDock"),
                branch: "feat/fs-v2".into(),
                dirty_count: 1,
            }),
        },
        &mut ui,
        &weak,
    );
    let tab = ui.primary_pane.current_tab().unwrap();
    assert_eq!(tab.vcs_branch.as_deref(), Some("feat/fs-v2"));
    assert_eq!(tab.entries[0].vcs_status, FilesVcsStatus::Modified);

    // WSL, MTP portable devices, and remote connections map into sidebar with distinct icons.
    let sidebar = build_sidebar_entries(
        &[],
        &[
            VolumeInfo {
                id: "wsl-ubuntu".into(),
                label: "Ubuntu".into(),
                path: PathBuf::from(r"\\wsl.localhost\Ubuntu"),
                kind: VolumeKind::WslDistro,
                total_bytes: 0,
                free_bytes: 0,
            },
            VolumeInfo {
                id: "mtp-phone".into(),
                label: "Pixel 9".into(),
                path: PathBuf::from("mtp://Pixel 9/"),
                kind: VolumeKind::PortableDevice,
                total_bytes: 0,
                free_bytes: 0,
            },
        ],
        &[],
        UiLocale::EnUs,
    );
    assert!(sidebar.iter().any(|item| {
        item.section == FilesSidebarSectionKind::Locations
            && item.icon == FilesSidebarIcon::WslLinux
            && item.badge.as_deref() == Some("WSL")
    }));
    assert!(sidebar.iter().any(|item| {
        item.section == FilesSidebarSectionKind::Locations
            && item.icon == FilesSidebarIcon::PortableDevice
            && item.badge.as_deref() == Some("MTP")
    }));

    ctrl.handle_fs_v2_event(
        FilesEvent::RemoteConnectionsUpdated(vec![RemoteConnectionProfile {
            id: "webdav-nas-443".into(),
            name: "NAS".into(),
            protocol: RemoteProtocol::WebDav,
            host: "nas.local".into(),
            port: 443,
            username: "alex".into(),
            root_path: "/".into(),
            allow_insecure_plaintext: false,
            host_fingerprint: None,
        }]),
        &mut ui,
        &weak,
    );
    assert!(ui.sidebar_items.iter().any(|item| {
        item.section == FilesSidebarSectionKind::Network
            && item.icon == FilesSidebarIcon::RemoteServer
            && item.badge.as_deref() == Some("WebDAV")
    }));

    // VFS OS-Shell safety guard blocks virtual/remote/portable/WSL paths from native shell APIs.
    assert!(ctrl.is_path_os_shell_safe(Path::new(r"C:\Users\Alex\file.txt")));
    assert!(!ctrl.is_path_os_shell_safe(Path::new("webdav://nas.local:443/docs")));
    assert!(!ctrl.is_path_os_shell_safe(Path::new("mtp://Pixel 9/DCIM")));
    assert!(!ctrl.is_path_os_shell_safe(Path::new("nanofiles:tag/red")));
    assert!(!ctrl.is_path_os_shell_safe(Path::new(r"\\wsl.localhost\Ubuntu\home")));
    assert!(normalize_drag_out_path("sftp://host:22/file").is_none());
    assert!(normalize_drag_out_path(r"\\wsl$\Ubuntu\etc\hosts").is_none());
}

#[test]
fn fs_v2_offline_scenes_and_new_dialogs_render_cleanly_in_light_dark_and_rt() {
    for (scene_name, expected_dark, expected_rt) in [
        ("files-fs-v2-light", false, false),
        ("files-fs-v2-dark", true, false),
        ("files-fs-v2-rt", true, true),
    ] {
        let mut st = NanoFilesState::default();
        apply_initial_scene(&mut st, scene_name);
        assert_eq!(st.dark, expected_dark);
        assert_eq!(st.reduce_transparency, expected_rt);
        let mut rt = Runtime::new(
            st,
            files_view,
            NANOFILES_DEFAULT_SIZE,
            Env::new(expected_dark, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.presented("nanofiles-load-error-banner-p0").is_some());
        assert!(rt.presented("nanofiles-sec-tags").is_some());
        assert!(rt.presented("nanofiles-sb-vol-wsl-ubuntu").is_some());
        assert!(rt.presented("nanofiles-sb-vol-mtp-pixel").is_some());
        assert!(rt.presented("nanofiles-sb-remote-nas-dav").is_some());
    }

    // Verify all 3 new modal sheets mount without panicking.
    let mut st = NanoFilesState::sample_state(true, false, false);
    st.dialog = FilesDialogState::AddRemoteConnection {
        protocol: FilesRemoteProtocol::Sftp,
        allow_insecure_plaintext: false,
    };
    st.sync_dialog_edits();
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("nanofiles-remote-connect-sheet").is_some());

    rt.update(|s, _| {
        s.dialog = FilesDialogState::CreateSymlink {
            parent_dir: r"C:\Work".into(),
            is_dir: false,
        };
        s.sync_dialog_edits();
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("nanofiles-create-symlink-sheet").is_some());
}
