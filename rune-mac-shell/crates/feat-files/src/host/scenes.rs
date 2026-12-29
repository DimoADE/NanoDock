//! Deterministic `--snap` offline visual verification scenes for NanoFiles.

use rune::Pixels;
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    FilesBreadcrumbItem, FilesCloudState, FilesContextMenuState, FilesDialogState,
    FilesEntryIconKind, FilesEntryItem, FilesLoadErrorBanner, FilesOpenWithApp,
    FilesPaletteMode, FilesQuickLookState, FilesShelfItem, FilesSidebarEntry, FilesSidebarIcon,
    FilesSidebarSectionKind, FilesSmartFolderItem, FilesTabState, FilesToolbarMenu,
    FilesTransferFailureItem, FilesTransferStatus, FilesVcsStatus, FilesViewMode,
    FolderCompareCounts, FolderCompareRow, FolderCompareView, FolderDiffKind, HOME_PATH, HomeItem,
    LockingProcessInfo, NanoFilesState, OpToastItem, OpToastKind, PropertiesAttributes,
    PropertiesHashAlgorithm, PropertiesHashView, PropertiesModalView, PropertiesTargetKind,
    QuickLookPreviewKind, SearchCategoryFilter, SearchFilterToken, SearchScope, SearchTokenKind,
    UacContinuationView, build_default_palette_entries,
};

pub type FilesSceneEntry = (&'static str, fn(&mut NanoFilesState));

/// Named offline snapshot scenes registered on the `"files"` Rune `AppSpec`.
pub const FILES_SCENES: &[FilesSceneEntry] = &[
    ("files-home-light", |st| scene_home(st, false, false)),
    ("files-home-dark", |st| scene_home(st, true, false)),
    ("files-home-rt", |st| scene_home(st, true, true)),
    ("files-light", scene_files_light),
    ("files-dark", scene_files_dark),
    ("files-rt", scene_files_rt),
    ("files-context-light", |state| scene_context(state, false, false)),
    ("files-context-dark", |state| scene_context(state, true, false)),
    ("files-context-rt", |state| scene_context(state, true, true)),
    ("files-context-archive-enabled", |state| {
        scene_context_archive(state, false, true);
    }),
    ("files-context-archive-disabled", |state| {
        scene_context_archive(state, false, false);
    }),
    ("files-sidebar-right", |state| {
        scene_files_dark(state);
        state.sidebar_on_right = true;
        state.open_toolbar_menu = Some(FilesToolbarMenu::SidebarMore);
    }),
    ("files-quicklook-dark", scene_files_quicklook_dark),
    ("files-columns-light", |state| {
        scene_files_columns_image(state, false, false)
    }),
    ("files-columns-dark", |state| {
        scene_files_columns_image(state, true, false)
    }),
    ("files-columns-rt", |state| {
        scene_files_columns_image(state, true, true)
    }),
    ("files-columns-text-dark", scene_files_columns_text_dark),
    ("files-multitab-dark", scene_files_multitab_dark),
    ("files-ux-light", |state| scene_ux_showcase(state, false, false)),
    ("files-ux-dark", |state| scene_ux_showcase(state, true, false)),
    ("files-ux-rt", |state| scene_ux_showcase(state, true, true)),
    ("files-delete-confirm-dark", scene_delete_confirm_dark),
    ("files-fs-v2-light", |state| scene_fs_v2_showcase(state, false, false)),
    ("files-fs-v2-dark", |state| scene_fs_v2_showcase(state, true, false)),
    ("files-fs-v2-rt", |state| scene_fs_v2_showcase(state, true, true)),
    ("files-sr-v2-light", |state| scene_sr_v2_showcase(state, false, false)),
    ("files-sr-v2-dark", |state| scene_sr_v2_showcase(state, true, false)),
    ("files-sr-v2-rt", |state| scene_sr_v2_showcase(state, true, true)),
    ("files-palette-dark", scene_palette_dark),
    ("files-op-v3-light", |state| scene_op_v3_showcase(state, false, false)),
    ("files-op-v3-dark", |state| scene_op_v3_showcase(state, true, false)),
    ("files-op-v3-rt", |state| scene_op_v3_showcase(state, true, true)),
    ("files-props-dark", scene_props_dark),
    ("files-ql-v4-light", super::scenes_ql::scene_ql_v4_light),
    ("files-ql-v4-dark", super::scenes_ql::scene_ql_v4_dark),
    ("files-ql-v4-rt", super::scenes_ql::scene_ql_v4_rt),
    ("files-photos-dark", super::scenes_ql::scene_photos_dark),
];

/// Applies a named `--scene` preset when starting in headless single-window mode.
pub fn apply_initial_scene(state: &mut NanoFilesState, scene_name: &str) {
    for &(name, apply) in FILES_SCENES {
        if name == scene_name {
            apply(state);
            return;
        }
    }
}

fn seed_sample_shelf(state: &mut NanoFilesState) {
    state.show_drop_shelf = true;
    state.shelf_items = vec![
        FilesShelfItem {
            path: r"C:\Users\Alex\Downloads\profile-config.yaml".into(),
            name: "profile-config.yaml".into(),
            is_dir: false,
            icon: FilesEntryIconKind::Code,
        },
        FilesShelfItem {
            path: r"C:\Users\Alex\Downloads\2026综合测评资料".into(),
            name: "2026综合测评资料".into(),
            is_dir: true,
            icon: FilesEntryIconKind::Folder,
        },
    ];
}

fn scene_context_archive(state: &mut NanoFilesState, dark: bool, archive_enabled: bool) {
    *state = NanoFilesState::sample_state(dark, false, false);
    state.archive_enabled = archive_enabled;
    seed_sample_shelf(state);
    state.context_menu = FilesContextMenuState {
        open: true,
        x_dip: 320.0,
        y_dip: 90.0,
        target_paths: vec![r"C:\Users\Alex\Downloads\project-release.zip".into()],
        extra_shell_items: vec![
            (901, "7-Zip -> 解压到当前文件夹".into()),
            (902, "7-Zip -> 添加到压缩包…".into()),
        ],
        ..Default::default()
    };
}

fn scene_context(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    seed_sample_shelf(state);
    state.context_menu = FilesContextMenuState {
        open: true,
        x_dip: 156.0,
        y_dip: 58.0,
        target_paths: vec![state.shelf_items[0].path.clone()],
        from_shelf: true,
        ..Default::default()
    };
}

fn build_procedural_gradient_pixels(width: u32, height: u32) -> Pixels {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    let w_f = width.max(1) as f32;
    let h_f = height.max(1) as f32;
    for y in 0..height {
        let ty = y as f32 / h_f;
        for x in 0..width {
            let tx = x as f32 / w_f;
            let dx = tx - 0.68;
            let dy = ty - 0.32;
            let glow = (1.0 - ((dx * dx + dy * dy).sqrt() * 2.1)).clamp(0.0, 1.0);
            let r = (28.0 + 185.0 * tx + 52.0 * (1.0 - ty) + 70.0 * glow).clamp(0.0, 255.0) as u8;
            let g = (42.0 + 96.0 * (1.0 - ty) + 64.0 * tx * (1.0 - ty) + 58.0 * glow)
                .clamp(0.0, 255.0) as u8;
            let b = (118.0 + 115.0 * (1.0 - tx) + 54.0 * ty + 35.0 * glow).clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Pixels::from_rgba(width, height, rgba)
}

struct ExtraTabSpec<'a> {
    id: u64,
    title: &'a str,
    path: &'a str,
    item_unit: &'a str,
    item_name: &'a str,
    kind_label: &'a str,
    size_label: &'a str,
    icon_kind: FilesEntryIconKind,
}

fn make_extra_tab(spec: ExtraTabSpec<'_>) -> FilesTabState {
    let item_path = format!(r"{}\{}", spec.path, spec.item_name);
    FilesTabState {
        id: spec.id,
        title: spec.title.to_owned(),
        path: spec.path.to_owned(),
        breadcrumbs: vec![
            FilesBreadcrumbItem {
                label: "C:".into(),
                path: r"C:\".into(),
                is_archive_root: false,
            },
            FilesBreadcrumbItem {
                label: spec.title.to_owned(),
                path: spec.path.to_owned(),
                is_archive_root: false,
            },
        ],
        entries: vec![FilesEntryItem {
            id: format!("tab-{}-item-0", spec.id),
            path: item_path,
            name: spec.item_name.to_owned(),
            display_name: spec.item_name.to_owned(),
            kind_label: spec.kind_label.to_owned(),
            size_label: spec.size_label.to_owned(),
            modified_label: "2026/12/15 16:40".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: spec.icon_kind,
            thumbnail: None,
            cloud_state: FilesCloudState::Local,
            link_target: None,
            vcs_status: FilesVcsStatus::None,
            tag_ids: Vec::new(),
            match_spans: Vec::new(),
            content_snippet: None,
            parent_location: None,
        }],
        selected_ids: Vec::new(),
        filter: Default::default(),
        focused_index: None,
        can_go_back: true,
        can_go_forward: false,
        can_go_up: true,
        scroll_offset: 0.0,
        pending_reveal: None,
        pending_scroll_to: None,
        loading: false,
        status_text: format!("1 {}", spec.item_unit),
        is_home: false,
        is_archive_view: false,
        is_archive_writable: false,
        is_streaming_partial: false,
        load_error: None,
        vcs_branch: None,
        column_levels: Vec::new(),
        column_preview: None,
        ..Default::default()
    }
}

fn scene_files_light(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(false, false, false);
    seed_sample_shelf(state);
}

fn scene_files_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    seed_sample_shelf(state);
}

fn scene_files_rt(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, true, false);
    seed_sample_shelf(state);
}

fn scene_files_quicklook_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    seed_sample_shelf(state);
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.selected_ids = vec!["dl-img".into()];
    }
    let px = build_procedural_gradient_pixels(480, 320);
    state.quick_look = FilesQuickLookState {
        visible: true,
        title: "wallpaper-tahoe.png".into(),
        path: r"C:\Users\Alex\Downloads\wallpaper-tahoe.png".into(),
        kind_label: "PNG".into(),
        size_label: "1.6 MB".into(),
        modified_label: "2026/08/21 08:30".into(),
        preview_kind: QuickLookPreviewKind::Image(Some(px), 1536, 1024),
        ..Default::default()
    };
}

fn scene_files_multitab_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    seed_sample_shelf(state);
    let s = files_strings(state.locale);
    state.active_pane = 0;
    state.primary_pane.tabs.push(make_extra_tab(ExtraTabSpec {
        id: 10,
        title: s.folder_desktop,
        path: r"C:\Users\Alex\Desktop",
        item_unit: s.items_unit,
        item_name: "release-notes.md",
        kind_label: "Markdown",
        size_label: "18 KB",
        icon_kind: FilesEntryIconKind::Document,
    }));
    state.primary_pane.active_tab = 0;
}

fn scene_home(state: &mut NanoFilesState, dark: bool, reduced: bool) {
    *state = NanoFilesState::sample_state(dark, reduced, false);
    // Home scenes cover an installation with no cloud drives mounted.
    state
        .sidebar_items
        .retain(|item| item.section != FilesSidebarSectionKind::Cloud);
    let title = files_strings(state.locale).home_folder;
    let tab = state.active_tab_mut().unwrap();
    let recent_files = tab
        .entries
        .iter()
        .filter(|item| !item.is_dir)
        .map(|item| HomeItem {
            path: item.path.clone(),
            name: item.name.clone(),
            accessed: item.modified_label.clone(),
            icon: item.icon_kind,
        })
        .collect();
    *tab = FilesTabState {
        title: title.into(),
        path: HOME_PATH.into(),
        is_home: true,
        ..Default::default()
    };
    state.recent_files = recent_files;
}

fn scene_ux_showcase(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    state.show_drop_shelf = false;
    state.sidebar_items.retain(|item| {
        matches!(
            item.section,
            FilesSidebarSectionKind::Locations | FilesSidebarSectionKind::Network
        ) || item.id == "qa-home"
            || item.id == "qa-downloads"
    });
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.path = r"C:\".into();
    }
    state.cut_paths = vec![r"C:\Users\Alex\Downloads\orca-macos-26.2-arm64.dmg".into()];
    state.open_context_submenu = Some("open-with");
    state.context_menu = FilesContextMenuState {
        open: true,
        x_dip: 320.0,
        y_dip: 92.0,
        target_paths: vec![r"C:\Users\Alex\Downloads\profile-config.yaml".into()],
        open_with_apps: vec![
            FilesOpenWithApp {
                id: r"C:\Apps\Code.exe".into(),
                name: "Visual Studio Code".into(),
                icon: Some(build_procedural_gradient_pixels(32, 32)),
            },
            FilesOpenWithApp {
                id: r"C:\Windows\notepad.exe".into(),
                name: "记事本".into(),
                icon: Some(build_procedural_gradient_pixels(32, 32)),
            },
        ],
        ..Default::default()
    };
}

fn scene_delete_confirm_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.path = r"C:\".into();
    }
    state.dialog = FilesDialogState::ConfirmDelete {
        paths: vec![
            r"C:\Users\Alex\Downloads\profile-config.yaml".into(),
            r"C:\Users\Alex\Downloads\nanodock-assets.zip".into(),
        ],
        permanent: true,
        dont_ask_again: true,
    };
}

fn scene_files_columns_image(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    state.view_mode = FilesViewMode::Columns;
    let img_path = r"C:\Users\Alex\Downloads\wallpaper-tahoe-sunrise.png".to_owned();
    let preview_px = build_procedural_gradient_pixels(640, 400);
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.column_levels.clear();
        tab.entries.insert(
            0,
            FilesEntryItem {
                id: "dl-photo".into(),
                path: img_path.clone(),
                name: "wallpaper-tahoe-sunrise.png".into(),
                display_name: "wallpaper-tahoe-sunrise.png".into(),
                kind_label: "PNG 图像".into(),
                size_label: "2.4 MB".into(),
                modified_label: "2026/12/18 09:15".into(),
                is_dir: false,
                is_archive: false,
                is_hidden: false,
                icon_kind: FilesEntryIconKind::Image,
                thumbnail: Some(preview_px.clone()),
                cloud_state: FilesCloudState::Local,
                link_target: None,
                vcs_status: FilesVcsStatus::None,
                tag_ids: Vec::new(),
                match_spans: Vec::new(),
                content_snippet: None,
                parent_location: None,
                depth: 0,
                expanded: false,
                has_children: false,
            },
        );
        tab.selected_ids = vec!["dl-photo".into()];
        tab.focused_index = Some(0);
    }
    state.inline_preview = Some((
        img_path,
        QuickLookPreviewKind::Image(Some(preview_px), 1920, 1200),
    ));
}

fn scene_files_columns_text_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    state.view_mode = FilesViewMode::Columns;
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.column_levels.clear();
        tab.selected_ids = vec!["dl-yaml".into()];
        tab.focused_index = Some(1);
    }
    state.inline_preview = Some((
        r"C:\Users\Alex\Downloads\profile-config.yaml".into(),
        QuickLookPreviewKind::Text {
            content: "version: 2\nworkspace: NanoDock\nwindow_open_behavior: prefer_existing\nfiles:\n  view: columns\n  column_width: 380\n  inline_quick_look: true\n  folders_first: true\n  drop_shelf: enabled\n".into(),
            language: "yaml".into(),
            truncated: false,
        },
    ));
}

fn scene_fs_v2_showcase(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    seed_sample_shelf(state);
    let s = files_strings(state.locale);
    state.sidebar_items.push(FilesSidebarEntry {
        id: "vol-wsl-ubuntu".into(),
        path: r"\\wsl.localhost\Ubuntu-24.04".into(),
        label: "Ubuntu-24.04".into(),
        icon: FilesSidebarIcon::WslLinux,
        section: FilesSidebarSectionKind::Locations,
        badge: Some(s.wsl_badge.into()),
        disk_usage: None,
    });
    state.sidebar_items.push(FilesSidebarEntry {
        id: "vol-mtp-pixel".into(),
        path: "mtp://Pixel 9 Pro/".into(),
        label: "Pixel 9 Pro".into(),
        icon: FilesSidebarIcon::PortableDevice,
        section: FilesSidebarSectionKind::Locations,
        badge: Some(s.portable_badge.into()),
        disk_usage: None,
    });
    state.sidebar_items.push(FilesSidebarEntry {
        id: "remote-nas-dav".into(),
        path: "nanofiles:remote/nas-dav".into(),
        label: "NAS WebDAV".into(),
        icon: FilesSidebarIcon::RemoteServer,
        section: FilesSidebarSectionKind::Network,
        badge: Some("WebDAV".into()),
        disk_usage: None,
    });
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.load_error = Some(FilesLoadErrorBanner {
            location: r"\\NAS-Backup\Archive".into(),
            host: Some("NAS-Backup".into()),
            message: "SMB host unreachable (timed out after 1500ms)".into(),
            is_network_offline: true,
        });
        tab.vcs_branch = Some("main".into());
        if let Some(first) = tab.entries.get_mut(0) {
            first.cloud_state = FilesCloudState::OnlineOnly;
            first.tag_ids = vec!["blue".into(), "purple".into()];
        }
        if let Some(second) = tab.entries.get_mut(1) {
            second.cloud_state = FilesCloudState::Pinned;
            second.vcs_status = FilesVcsStatus::Modified;
            second.tag_ids = vec!["red".into(), "orange".into(), "green".into()];
        }
        if let Some(third) = tab.entries.get_mut(2) {
            third.cloud_state = FilesCloudState::Syncing;
            third.vcs_status = FilesVcsStatus::Added;
            third.tag_ids = vec!["green".into()];
        }
        if let Some(fourth) = tab.entries.get_mut(3) {
            fourth.vcs_status = FilesVcsStatus::Untracked;
            fourth.tag_ids = vec!["yellow".into()];
        }
        if let Some(fifth) = tab.entries.get_mut(4) {
            fifth.cloud_state = FilesCloudState::Error;
            fifth.vcs_status = FilesVcsStatus::Conflict;
            fifth.link_target = Some(r"D:\Workspace\NanoDock\specs\summary.xlsx".into());
        }
    }
}

fn make_sr_v2_sample_entries() -> Vec<FilesEntryItem> {
    vec![
        FilesEntryItem {
            id: "sr-1".into(),
            path: r"C:\Projects\NanoDock\crates\feat-files\src\host\search_v2.rs".into(),
            name: "search_v2.rs".into(),
            display_name: "search_v2.rs".into(),
            kind_label: "RS".into(),
            size_label: "21 KB".into(),
            modified_label: "2026/12/29 01:15".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Code,
            thumbnail: None,
            cloud_state: FilesCloudState::Local,
            link_target: None,
            vcs_status: FilesVcsStatus::Modified,
            tag_ids: vec!["blue".into()],
            match_spans: vec![(0, 6)],
            content_snippet: Some("L142: // TODO: wire streaming search chunk".into()),
            parent_location: Some(r"C:\Projects\NanoDock\crates\feat-files\src\host".into()),
        },
        FilesEntryItem {
            id: "sr-2".into(),
            path: r"C:\Projects\NanoDock\crates\shell-files\src\fs_listing\search.rs".into(),
            name: "search.rs".into(),
            display_name: "search.rs".into(),
            kind_label: "RS".into(),
            size_label: "34 KB".into(),
            modified_label: "2026/12/29 00:58".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Code,
            thumbnail: None,
            cloud_state: FilesCloudState::Local,
            link_target: None,
            vcs_status: FilesVcsStatus::Added,
            tag_ids: Vec::new(),
            match_spans: vec![(0, 6)],
            content_snippet: Some("L289: // TODO: tune fuzzy candidate cutoff".into()),
            parent_location: Some(
                r"C:\Projects\NanoDock\crates\shell-files\src\fs_listing".into(),
            ),
        },
        FilesEntryItem {
            id: "sr-3".into(),
            path: r"C:\Projects\NanoDock\crates\feat-files\src\ui\search_bar.rs".into(),
            name: "search_bar.rs".into(),
            display_name: "search_bar.rs".into(),
            kind_label: "RS".into(),
            size_label: "29 KB".into(),
            modified_label: "2026/12/28 23:40".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Code,
            thumbnail: None,
            cloud_state: FilesCloudState::Local,
            link_target: None,
            vcs_status: FilesVcsStatus::None,
            tag_ids: vec!["green".into()],
            match_spans: vec![(0, 6)],
            content_snippet: Some("L76: // TODO: expose category shortcuts".into()),
            parent_location: Some(r"C:\Projects\NanoDock\crates\feat-files\src\ui".into()),
        },
        FilesEntryItem {
            id: "sr-4".into(),
            path: r"C:\Projects\NanoDock\docs\搜索架构方案.md".into(),
            name: "搜索架构方案.md".into(),
            display_name: "搜索架构方案.md".into(),
            kind_label: "Markdown".into(),
            size_label: "14 KB".into(),
            modified_label: "2026/12/28 21:10".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Markdown,
            thumbnail: None,
            cloud_state: FilesCloudState::Pinned,
            link_target: None,
            vcs_status: FilesVcsStatus::None,
            tag_ids: vec!["purple".into()],
            match_spans: vec![(0, 6)],
            content_snippet: None,
            parent_location: Some(r"C:\Projects\NanoDock\docs".into()),
        },
    ]
}

fn scene_sr_v2_showcase(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    seed_sample_shelf(state);

    let query = r#"ext:rs content:"TODO" search"#.to_owned();
    state.search_active = true;
    state.search_query = query.clone();
    state.search_edit = rune::TextEdit::new(query.clone());
    state.smart_folders = vec![
        FilesSmartFolderItem {
            id: "sf-rust-todo".into(),
            name: "近期 Rust 待办".into(),
            query: query.clone(),
            root: Some(r"C:\Projects\NanoDock".into()),
            scope: SearchScope::ThisPc,
            category: SearchCategoryFilter::Documents,
            use_regex: false,
            match_case: false,
        },
        FilesSmartFolderItem {
            id: "sf-large-design".into(),
            name: "大体积设计稿".into(),
            query: "ext:psd;fig size:>20mb".into(),
            root: None,
            scope: SearchScope::ThisPc,
            category: SearchCategoryFilter::Images,
            use_regex: false,
            match_case: false,
        },
    ];

    let entries = make_sr_v2_sample_entries();
    if let Some(tab) = state.primary_pane.current_tab_mut() {
        tab.entries = entries;
        tab.selected_ids = vec!["sr-1".into()];
        tab.focused_index = Some(0);
        tab.search_active = true;
        tab.search_query = query;
        tab.search_scope = SearchScope::ThisPc;
        tab.search_category = SearchCategoryFilter::Documents;
        tab.search_is_similar = true;
        tab.search_streaming = true;
        tab.search_tokens = vec![
            SearchFilterToken {
                id: "ext:rs".into(),
                kind: SearchTokenKind::Extension,
                label: "Ext: rs".into(),
                raw_fragment: "ext:rs".into(),
            },
            SearchFilterToken {
                id: r#"content:"TODO""#.into(),
                kind: SearchTokenKind::Content,
                label: "Content: TODO".into(),
                raw_fragment: r#"content:"TODO""#.into(),
            },
        ];
        tab.status_text = format!(
            "4 {} · 1 {}",
            files_strings(state.locale).items_unit,
            files_strings(state.locale).selected_unit
        );
    }
}

fn scene_palette_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    seed_sample_shelf(state);
    state.smart_folders = vec![FilesSmartFolderItem {
        id: "sf-rust-todo".into(),
        name: "近期 Rust 待办".into(),
        query: r#"ext:rs content:"TODO""#.into(),
        root: Some(r"C:\Projects\NanoDock".into()),
        scope: SearchScope::ThisPc,
        category: SearchCategoryFilter::Documents,
        use_regex: false,
        match_case: false,
    }];
    let entries = build_default_palette_entries(state);
    state.palette.open_with(FilesPaletteMode::Command, entries);
}

fn scene_op_v3_showcase(state: &mut NanoFilesState, dark: bool, reduce: bool) {
    *state = NanoFilesState::sample_state(dark, reduce, false);
    seed_sample_shelf(state);
    let lock_proc = LockingProcessInfo {
        name: "Code.exe".into(),
        pid: 8412,
    };
    state.verify_after_copy = true;
    state.show_transfer_popover = true;
    state.transfers = vec![FilesTransferStatus {
        task_id: 42,
        label: "正在复制到 D:\\Backup".into(),
        current_item: "orca-macos-26.2-arm64.dmg".into(),
        items_done: 7,
        items_total: 12,
        progress: 0.64,
        finished: false,
        error: None,
        bytes_per_sec: 193_147_699, // 184.2 MB/s
        eta_secs: Some(14),
        paused: false,
        verify_after_copy: true,
        failed_items: vec![FilesTransferFailureItem {
            path: r"C:\Users\Alex\Downloads\report-2026.xlsx".into(),
            name: "report-2026.xlsx".into(),
            reason: "共享冲突，无法覆盖目标文件".into(),
            locking_processes: vec![lock_proc.clone()],
            needs_elevation: false,
        }],
    }];
    state.op_toasts = vec![OpToastItem {
        id: 1,
        kind: OpToastKind::LockingProcess,
        title: "无法覆盖 report-2026.xlsx".into(),
        detail: Some("目标文件正被 Code.exe (PID 8412) 占用，关闭后可点击重试。".into()),
        locking_processes: vec![lock_proc],
        can_retry: true,
    }];
    state.uac_continuation = Some(UacContinuationView {
        visible: true,
        pending_items: 2,
        summary: Some("2 个项目位于受保护目录，需要管理员权限后继续完成。".into()),
        elevating: false,
    });
}

fn scene_props_dark(state: &mut NanoFilesState) {
    *state = NanoFilesState::sample_state(true, false, false);
    seed_sample_shelf(state);
    let rows = vec![
        FolderCompareRow {
            relative_path: "src/host/ops_v3.rs".into(),
            is_dir: false,
            kind: FolderDiffKind::NewerLeft,
            left_size: Some("28.4 KB".into()),
            left_modified: Some("2026/12/29 02:15".into()),
            right_size: Some("24.1 KB".into()),
            right_modified: Some("2026/12/28 21:40".into()),
            selected: true,
        },
        FolderCompareRow {
            relative_path: "assets/release-bundle.zip".into(),
            is_dir: false,
            kind: FolderDiffKind::OnlyLeft,
            left_size: Some("18.6 MB".into()),
            left_modified: Some("2026/12/29 01:05".into()),
            right_size: None,
            right_modified: None,
            selected: true,
        },
        FolderCompareRow {
            relative_path: "docs/legacy-notes.md".into(),
            is_dir: false,
            kind: FolderDiffKind::OnlyRight,
            left_size: None,
            left_modified: None,
            right_size: Some("6.2 KB".into()),
            right_modified: Some("2026/12/20 14:10".into()),
            selected: false,
        },
        FolderCompareRow {
            relative_path: "README.md".into(),
            is_dir: false,
            kind: FolderDiffKind::Identical,
            left_size: Some("9.8 KB".into()),
            left_modified: Some("2026/12/15 10:00".into()),
            right_size: Some("9.8 KB".into()),
            right_modified: Some("2026/12/15 10:00".into()),
            selected: false,
        },
    ];
    let counts = FolderCompareCounts::from_rows(&rows);
    state.folder_compare = Some(FolderCompareView {
        active: true,
        left_root: r"C:\Work\NanoDock\Release".into(),
        right_root: r"D:\Backup\NanoDock\Release".into(),
        show_diffs_only: false,
        counts,
        rows,
    });

    let digest = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_owned();
    state.properties_expected_hash_input = rune::TextEdit::new(digest.clone());
    state.properties_modal = Some(PropertiesModalView {
        visible: true,
        target_kind: PropertiesTargetKind::Multiple,
        display_name: "NanoDock-Release-v3 (4 项)".into(),
        kind_label: "多种类型".into(),
        location: r"C:\Users\Alex\Downloads".into(),
        file_count: 3,
        folder_count: 1,
        total_size_label: "273.1 MB".into(),
        size_on_disk_label: "273.4 MB".into(),
        link_target: None,
        created_label: "2026/12/01 10:15".into(),
        modified_label: "2026/12/29 02:10".into(),
        accessed_label: "2026/12/29 02:18".into(),
        attributes: PropertiesAttributes {
            read_only: true,
            hidden: false,
            system: false,
        },
        is_online_only: false,
        hash: PropertiesHashView {
            algorithm: PropertiesHashAlgorithm::Sha256,
            computing: false,
            progress: 1.0,
            digest: Some(digest.clone()),
            expected_hash: digest,
            copied_feedback: false,
            error: None,
        },
    });
}
