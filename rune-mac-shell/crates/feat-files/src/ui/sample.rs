//! Deterministic sample state fixtures for `--snap` visual verification and unit tests.

use shell_ui::UiLocale;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{
    FilesBreadcrumbItem, FilesColumnLevel, FilesDiskUsage, FilesEntryIconKind, FilesEntryItem,
    FilesPaneState, FilesQuickLookState, FilesSidebarEntry, FilesSidebarIcon,
    FilesSidebarSectionKind, FilesSortDir, FilesSortField, FilesTabState, FilesViewMode,
    QuickLookPreviewKind,
};
use super::state::NanoFilesState;

impl NanoFilesState {
    /// Builds a realistic deterministic sample state matching the reference Finder/NanoFiles
    /// screenshot (Downloads folder with disk images, YAML config, expandable folder with child
    /// entries, Drop Shelf, bookmarks, cloud, locations, and network) for `--snap` verification
    /// and unit tests.
    pub fn sample_state(dark: bool, reduce_transparency: bool, with_quick_look: bool) -> Self {
        let locale = UiLocale::ZhCn;
        let s = files_strings(locale);
        let entries = sample_downloads_entries(s);
        let breadcrumbs = vec![
            FilesBreadcrumbItem {
                label: "C:".into(),
                path: r"C:\".into(),
                is_archive_root: false,
            },
            FilesBreadcrumbItem {
                label: "Users".into(),
                path: r"C:\Users".into(),
                is_archive_root: false,
            },
            FilesBreadcrumbItem {
                label: "Alex".into(),
                path: r"C:\Users\Alex".into(),
                is_archive_root: false,
            },
            FilesBreadcrumbItem {
                label: s.folder_downloads.into(),
                path: r"C:\Users\Alex\Downloads".into(),
                is_archive_root: false,
            },
        ];

        let column_levels = vec![
            FilesColumnLevel {
                title: s.folder_home.into(),
                path: r"C:\Users\Alex".into(),
                entries: vec![
                    make_sample_dir(
                        "col-desktop",
                        r"C:\Users\Alex\Desktop",
                        s.folder_desktop,
                        s.kind_folder,
                    ),
                    make_sample_dir(
                        "col-downloads",
                        r"C:\Users\Alex\Downloads",
                        s.folder_downloads,
                        s.kind_folder,
                    ),
                    make_sample_dir(
                        "col-docs",
                        r"C:\Users\Alex\Documents",
                        s.folder_documents,
                        s.kind_folder,
                    ),
                ],
                selected_path: Some(r"C:\Users\Alex\Downloads".into()),
            },
            FilesColumnLevel {
                title: s.folder_downloads.into(),
                path: r"C:\Users\Alex\Downloads".into(),
                entries: entries.clone(),
                selected_path: Some(r"C:\Users\Alex\Downloads\profile-config.yaml".into()),
            },
        ];

        let primary_tab = FilesTabState {
            id: 1,
            title: s.folder_downloads.into(),
            path: r"C:\Users\Alex\Downloads".into(),
            breadcrumbs,
            entries,
            selected_ids: vec!["dl-yaml".into()],
            filter: Default::default(),
            focused_index: Some(1),
            can_go_back: true,
            can_go_forward: false,
            can_go_up: true,
            scroll_offset: 0.0,
            pending_reveal: None,
            pending_scroll_to: None,
            loading: false,
            status_text: format!("9 {} · 1 {}", s.items_unit, s.selected_unit),
            is_home: false,
            is_archive_view: false,
            is_archive_writable: false,
            is_streaming_partial: false,
            load_error: None,
            vcs_branch: None,
            column_levels,
            column_preview: None,
            ..Default::default()
        };

        let quick_look = if with_quick_look {
            FilesQuickLookState {
                visible: true,
                title: "profile-config.yaml".into(),
                path: r"C:\Users\Alex\Downloads\profile-config.yaml".into(),
                kind_label: "YAML".into(),
                size_label: "501 KB".into(),
                modified_label: "2026/12/01 18:42".into(),
                preview_kind: QuickLookPreviewKind::Text {
                    content: "version: 2\nworkspace: NanoDock\nfiles:\n  view: list\n  folders_first: true\n  quick_look: enabled\n  drop_shelf: true\n".into(),
                    language: "yaml".into(),
                    truncated: false,
                },
                ..Default::default()
            }
        } else {
            FilesQuickLookState::default()
        };

        Self {
            locale,
            dark,
            reduce_transparency,
            tiled_sidebar: false,
            window_active: true,
            view_mode: FilesViewMode::List,
            sort_field: FilesSortField::Modified,
            sort_dir: FilesSortDir::Desc,
            folders_first: true,
            primary_pane: FilesPaneState {
                tabs: vec![primary_tab],
                active_tab: 0,
            },
            sidebar_items: sample_sidebar_items(s),
            quick_access: vec![r"C:\Users\Alex\Downloads".into(), r"C:\Users\Alex\Projects".into()],
            quick_look,
            ..Self::default()
        }
    }
}

fn make_sample_dir(id: &str, path: &str, name: &str, kind: &str) -> FilesEntryItem {
    FilesEntryItem {
        id: id.into(),
        path: path.into(),
        name: name.into(),
        display_name: name.into(),
        kind_label: kind.into(),
        size_label: "--".into(),
        modified_label: "2026/12/10 09:15".into(),
        is_dir: true,
        is_archive: false,
        is_hidden: false,
        depth: 0,
        expanded: false,
        has_children: true,
        icon_kind: FilesEntryIconKind::Folder,
        thumbnail: None,
        cloud_state: super::model::FilesCloudState::Local,
        link_target: None,
        vcs_status: super::model::FilesVcsStatus::None,
        tag_ids: Vec::new(),
        match_spans: Vec::new(),
        content_snippet: None,
        parent_location: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_sample_file(
    id: &str,
    path: &str,
    name: &str,
    kind: &str,
    size: &str,
    modified: &str,
    depth: u8,
    is_archive: bool,
    icon_kind: FilesEntryIconKind,
) -> FilesEntryItem {
    FilesEntryItem {
        id: id.into(),
        path: path.into(),
        name: name.into(),
        display_name: name.into(),
        kind_label: kind.into(),
        size_label: size.into(),
        modified_label: modified.into(),
        is_dir: false,
        is_archive,
        is_hidden: false,
        depth,
        expanded: false,
        has_children: false,
        icon_kind,
        thumbnail: None,
        cloud_state: super::model::FilesCloudState::Local,
        link_target: None,
        vcs_status: super::model::FilesVcsStatus::None,
        tag_ids: Vec::new(),
        match_spans: Vec::new(),
        content_snippet: None,
        parent_location: None,
    }
}

fn sample_downloads_entries(s: &FilesStrings) -> Vec<FilesEntryItem> {
    let mut expanded_dir = make_sample_dir(
        "dl-folder",
        r"C:\Users\Alex\Downloads\2026综合测评资料",
        "2026综合测评资料",
        s.kind_folder,
    );
    expanded_dir.expanded = true;
    expanded_dir.modified_label = "2026/09/13 11:05".into();

    vec![
        make_sample_file(
            "dl-dmg",
            r"C:\Users\Alex\Downloads\orca-macos-26.2-arm64.dmg",
            "orca-macos-26.2-arm64.dmg",
            s.kind_disk_image,
            "254 MB",
            "2026/12/09 14:22",
            0,
            true,
            FilesEntryIconKind::DiskImage,
        ),
        make_sample_file(
            "dl-yaml",
            r"C:\Users\Alex\Downloads\profile-config.yaml",
            "profile-config.yaml",
            "YAML",
            "501 KB",
            "2026/12/01 18:42",
            0,
            false,
            FilesEntryIconKind::Config,
        ),
        expanded_dir,
        make_sample_file(
            "dl-folder-child-1",
            r"C:\Users\Alex\Downloads\2026综合测评资料\评分细则.pdf",
            "评分细则.pdf",
            "PDF",
            "3.4 MB",
            "2026/09/12 20:10",
            1,
            false,
            FilesEntryIconKind::Pdf,
        ),
        make_sample_file(
            "dl-folder-child-2",
            r"C:\Users\Alex\Downloads\2026综合测评资料\汇总表.xlsx",
            "汇总表.xlsx",
            "XLSX",
            "128 KB",
            "2026/09/13 09:40",
            1,
            false,
            FilesEntryIconKind::Spreadsheet,
        ),
        make_sample_file(
            "dl-zip",
            r"C:\Users\Alex\Downloads\nanodock-assets.zip",
            "nanodock-assets.zip",
            s.kind_archive,
            "18.6 MB",
            "2026/08/29 16:50",
            0,
            true,
            FilesEntryIconKind::Archive,
        ),
        make_sample_file(
            "dl-img",
            r"C:\Users\Alex\Downloads\wallpaper-tahoe.png",
            "wallpaper-tahoe.png",
            s.kind_image,
            "6.8 MB",
            "2026/08/21 08:30",
            0,
            false,
            FilesEntryIconKind::Image,
        ),
        make_sample_file(
            "dl-audio",
            r"C:\Users\Alex\Downloads\studio-ambient.flac",
            "studio-ambient.flac",
            "FLAC",
            "31.2 MB",
            "2026/08/15 22:14",
            0,
            false,
            FilesEntryIconKind::Audio,
        ),
        make_sample_file(
            "dl-video",
            r"C:\Users\Alex\Downloads\release-demo.mp4",
            "release-demo.mp4",
            "MP4",
            "84.5 MB",
            "2026/08/03 13:02",
            0,
            false,
            FilesEntryIconKind::Video,
        ),
    ]
}

fn sb(
    id: &str,
    path: &str,
    label: &str,
    icon: FilesSidebarIcon,
    section: FilesSidebarSectionKind,
) -> FilesSidebarEntry {
    FilesSidebarEntry {
        id: id.into(),
        path: path.into(),
        label: label.into(),
        icon,
        section,
        badge: None,
        disk_usage: None,
    }
}

fn sb_disk(
    id: &str,
    path: &str,
    label: &str,
    free_badge: &str,
    total_gb: u64,
    free_gb: u64,
    s: &FilesStrings,
) -> FilesSidebarEntry {
    let gb = 1024u64 * 1024 * 1024;
    let used_gb = total_gb.saturating_sub(free_gb);
    FilesSidebarEntry {
        id: id.into(),
        path: path.into(),
        label: label.into(),
        icon: FilesSidebarIcon::HardDrive,
        section: FilesSidebarSectionKind::Locations,
        badge: Some(free_badge.into()),
        disk_usage: Some(FilesDiskUsage {
            total_bytes: total_gb * gb,
            free_bytes: free_gb * gb,
            summary_label: format!("{} {used_gb} GB / {total_gb} GB", s.disk_used),
            free_label: format!("{} {free_gb} GB", s.disk_free),
        }),
    }
}

fn sample_sidebar_items(s: &FilesStrings) -> Vec<FilesSidebarEntry> {
    use FilesSidebarIcon as I;
    use FilesSidebarSectionKind as Sec;
    vec![
        sb("bm-desktop", r"C:\Users\Alex\Desktop", s.folder_desktop, I::Desktop, Sec::Bookmarks),
        sb("bm-downloads", r"C:\Users\Alex\Downloads", s.folder_downloads, I::Downloads, Sec::Bookmarks),
        sb("bm-documents", r"C:\Users\Alex\Documents", s.folder_documents, I::Documents, Sec::Bookmarks),
        sb("bm-pictures", r"C:\Users\Alex\Pictures", s.folder_pictures, I::Pictures, Sec::Bookmarks),
        sb("bm-music", r"C:\Users\Alex\Music", s.folder_music, I::Music, Sec::Bookmarks),
        sb("bm-videos", r"C:\Users\Alex\Videos", s.folder_videos, I::Videos, Sec::Bookmarks),
        sb("bm-home", r"C:\Users\Alex", s.folder_home, I::Home, Sec::Bookmarks),
        sb("bm-trash", "shell:RecycleBinFolder", s.folder_trash, I::Trash, Sec::Bookmarks),
        sb("cloud-onedrive", r"C:\Users\Alex\OneDrive", "OneDrive", I::Cloud, Sec::Cloud),
        sb("cloud-quark", r"Q:\", "夸克网盘", I::Cloud, Sec::Cloud),
        sb("cloud-baidu", r"D:\BaiduSyncdisk", "百度网盘", I::Cloud, Sec::Cloud),
        sb_disk("loc-c", r"C:\", "Local Disk (C:)", "172 GB", 512, 172, s),
        sb_disk("loc-d", r"D:\", "Data (D:)", "320 GB", 1024, 320, s),
        sb("net-root", "nanofiles:network", s.section_network, I::Network, Sec::Network),
        sb("net-nas", r"\\NAS\Media", "NAS-Media", I::Network, Sec::Network),
    ]
}
