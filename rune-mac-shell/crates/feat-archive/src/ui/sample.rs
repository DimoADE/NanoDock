//! Deterministic sample states for offline `--snap` verification and unit tests across
//! Light, Dark, and Reduce Transparency modes.

use nano_i18n::UiLocale;
use rune::TextEdit;

use super::model::{
    ArchiveCodepageOption, ArchiveDialogState, ArchiveEntryKind, ArchiveEntryRow,
    ArchiveFormatPreset, ArchiveHubTab, ArchiveQueueCard, ArchiveQuickFilter, ArchiveSortDir,
    ArchiveSortField, ArchiveSplitPreset, ArchiveTabState, ArchiveTaskStatus, ArchiveTreeNode,
    ArchiveWindowMode, CompressWizardState, CompressWizardWindowState, ProgressHudKind,
    ProgressHudState, ProgressHudStatus, RecentArchiveCard, TempEditBannerState, VaultPasswordItem,
    WizardSourceItem,
};
use super::state::NanoArchiveState;

/// Realistic Explorer sample with two open archive tabs, folder tree, mixed compression ratios,
/// AES-256 encrypted entries, and a temp-edit notification banner.
pub fn sample_explorer_state(dark: bool, reduce_transparency: bool) -> NanoArchiveState {
    let tab_7z = ArchiveTabState {
        id: 1,
        title: "project-release.7z".into(),
        archive_path: r"C:\Users\Alex\Downloads\project-release.7z".into(),
        format_badge: "7Z".into(),
        encryption_badge: Some("AES-256".into()),
        current_dir: String::new(),
        codepage: ArchiveCodepageOption::Auto,
        detected_codepage_label: "UTF-8".into(),
        entries: sample_entries(),
        tree_nodes: sample_tree_nodes(),
        selected_ids: vec!["e2".into()],
        focused_index: Some(1),
        quick_filter: ArchiveQuickFilter::All,
        sort_field: ArchiveSortField::Name,
        sort_dir: ArchiveSortDir::Asc,
        scroll_offset: 0.0,
        total_uncompressed: 134_217_728,
        total_packed: 32_505_856,
        is_readonly: false,
        missing_volume: None,
    };

    let tab_zip = ArchiveTabState {
        id: 2,
        title: "assets_gbk.zip".into(),
        archive_path: r"C:\Users\Alex\Downloads\assets_gbk.zip".into(),
        format_badge: "ZIP".into(),
        encryption_badge: None,
        current_dir: String::new(),
        codepage: ArchiveCodepageOption::Gbk,
        detected_codepage_label: "GBK".into(),
        entries: vec![ArchiveEntryRow {
            id: "z1".into(),
            name: "中文设计规范.pdf".into(),
            full_path: "中文设计规范.pdf".into(),
            parent_dir: String::new(),
            is_dir: false,
            size_bytes: 4_820_992,
            packed_bytes: 3_615_744,
            modified_epoch: 1_797_300_000,
            modified_label: "2026/12/15".into(),
            encrypted: false,
            kind: ArchiveEntryKind::Document,
            crc32: Some(0xA1B2_C3D4),
        }],
        tree_nodes: vec![ArchiveTreeNode {
            path: String::new(),
            name: "assets_gbk.zip".into(),
            depth: 0,
            expanded: true,
            has_children: false,
            item_count: 1,
        }],
        selected_ids: Vec::new(),
        focused_index: None,
        quick_filter: ArchiveQuickFilter::All,
        sort_field: ArchiveSortField::Name,
        sort_dir: ArchiveSortDir::Asc,
        scroll_offset: 0.0,
        total_uncompressed: 4_820_992,
        total_packed: 3_615_744,
        is_readonly: false,
        missing_volume: None,
    };

    NanoArchiveState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        mode: ArchiveWindowMode::Explorer,
        prev_mode: ArchiveWindowMode::Hub,
        sidebar_visible: true,
        tabs: vec![tab_7z, tab_zip],
        active_tab: 0,
        temp_edit_banner: Some(TempEditBannerState {
            archive_path: r"C:\Users\Alex\Downloads\project-release.7z".into(),
            archive_name: "project-release.7z".into(),
            file_name: "README.md".into(),
            entry_path: "README.md".into(),
            temp_path: r"C:\Temp\NanoArchive\sess1\README.md".into(),
        }),
        recents: sample_recents(),
        queue: sample_queue_cards(),
        vault_items: sample_vault_items(),
        ..Default::default()
    }
}

/// Archive Hub sample with dropzone, recent archive cards, active task queue, vault, and assoc chips.
pub fn sample_hub_state(dark: bool, reduce_transparency: bool) -> NanoArchiveState {
    NanoArchiveState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        mode: ArchiveWindowMode::Hub,
        hub_tab: ArchiveHubTab::Workspace,
        recents: sample_recents(),
        queue: sample_queue_cards(),
        convert_sources: vec![
            r"C:\Users\Alex\Downloads\legacy_pack.zip".into(),
            r"C:\Users\Alex\Downloads\media_raw.rar".into(),
        ],
        convert_target: ArchiveFormatPreset::SevenZ,
        vault_items: sample_vault_items(),
        ..Default::default()
    }
}

/// Compress Wizard sample prefilled with staged files/folders, ready for one-click packing.
pub fn sample_wizard_state(dark: bool, reduce_transparency: bool) -> NanoArchiveState {
    NanoArchiveState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        mode: ArchiveWindowMode::CompressWizard,
        prev_mode: ArchiveWindowMode::Hub,
        wizard: sample_wizard_data(false),
        ..Default::default()
    }
}

/// Standalone New Archive Wizard window sample (`advanced_open = false` for beginner simple mode,
/// `advanced_open = true` with right-side Advanced Settings drawer expanded).
pub fn sample_wizard_window_state(
    dark: bool,
    reduce_transparency: bool,
    advanced_open: bool,
) -> CompressWizardWindowState {
    CompressWizardWindowState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        window_active: true,
        drag_over_active: false,
        wizard: sample_wizard_data(advanced_open),
        on_action: None,
        on_window_control: None,
    }
}

fn sample_wizard_data(advanced_open: bool) -> CompressWizardState {
    let preview_items = vec![
        WizardSourceItem {
            path: r"C:\Projects\NanoDock\crates".into(),
            name: "crates".into(),
            is_dir: true,
            size_bytes: 0,
        },
        WizardSourceItem {
            path: r"C:\Projects\NanoDock\assets".into(),
            name: "assets".into(),
            is_dir: true,
            size_bytes: 0,
        },
        WizardSourceItem {
            path: r"C:\Projects\NanoDock\NanoDock.exe".into(),
            name: "NanoDock.exe".into(),
            is_dir: false,
            size_bytes: 18_420_000,
        },
        WizardSourceItem {
            path: r"C:\Projects\NanoDock\README.md".into(),
            name: "README.md".into(),
            is_dir: false,
            size_bytes: 14_280,
        },
        WizardSourceItem {
            path: r"C:\Projects\NanoDock\CHANGELOG.md".into(),
            name: "CHANGELOG.md".into(),
            is_dir: false,
            size_bytes: 28_640,
        },
    ];
    CompressWizardState {
        source_paths: preview_items.iter().map(|i| i.path.clone()).collect(),
        preview_items,
        source_total_bytes: 46_820_920,
        output_name: TextEdit::new("NanoDock-v2.4-release".to_owned()),
        output_dir: r"C:\Users\Alex\Desktop".into(),
        format: if advanced_open {
            ArchiveFormatPreset::SevenZ
        } else {
            ArchiveFormatPreset::Zip
        },
        level: if advanced_open { 3 } else { 2 },
        password: TextEdit::new(if advanced_open {
            "Nano#2026!Safe".to_owned()
        } else {
            String::new()
        }),
        show_password: false,
        encrypt_names: true,
        split_preset: ArchiveSplitPreset::None,
        exclude_junk: true,
        exclude_dev: advanced_open,
        delete_sources: false,
        advanced_open,
    }
}

/// Standalone top-right Liquid Glass Silent Operation HUD sample at 68% running extraction.
pub fn sample_hud_state(dark: bool, reduce_transparency: bool) -> ProgressHudState {
    ProgressHudState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        window_active: true,
        task_id: 42,
        kind: ProgressHudKind::Extract,
        operation_title: "智能解压中…".into(),
        archive_name: "project-release.7z".into(),
        current_file: "src/compositor/liquid_glass_pipeline.wgsl".into(),
        progress: 0.68,
        speed_label: "148.4 MB/s".into(),
        eta_label: "剩余 00:04".into(),
        processed_items: 12,
        total_items: 18,
        processed_bytes_label: "42.6 MB".into(),
        status: ProgressHudStatus::Running,
        output_dir: r"C:\Users\Alex\Downloads\project-release".into(),
        error_message: None,
        on_action: None,
    }
}

/// Standalone top-right Liquid Glass Silent Operation HUD sample in the compact completed state.
pub fn sample_hud_completed_state(dark: bool, reduce_transparency: bool) -> ProgressHudState {
    ProgressHudState {
        archive_name: "gemini-cookie-copy.zip".into(),
        current_file: "README.md".into(),
        progress: 1.0,
        processed_items: 18,
        total_items: 18,
        processed_bytes_label: "42.6 MB".into(),
        status: ProgressHudStatus::Completed,
        output_dir: r"C:\Users\Alex\Downloads\gemini-cookie-copy".into(),
        ..sample_hud_state(dark, reduce_transparency)
    }
}

/// Explorer sample opened via NanoFiles "Smart Extract" with the right-side Smart Extract drawer
/// open and showing live extraction progress alongside archive contents.
pub fn sample_smart_extract_state(dark: bool, reduce_transparency: bool) -> NanoArchiveState {
    let mut state = sample_explorer_state(dark, reduce_transparency);
    state.temp_edit_banner = None;
    state.sidebar_visible = false;
    state.extract_panel = super::model::ExtractPanelState {
        open: true,
        dest_dir: r"C:\Users\Alex\Downloads\project-release".into(),
        mode: super::model::ExtractModeOption::Smart,
        conflict: super::model::ExtractConflictOption::AutoRename,
        only_selected: false,
        open_after: true,
        active_task_id: Some(101),
        progress: 0.64,
        current_file: "src/compositor/liquid_glass.wgsl".into(),
        speed_label: "148.4 MB/s".into(),
        eta_label: "剩余 00:04".into(),
        status: Some(ProgressHudStatus::Running),
        output_dir: r"C:\Users\Alex\Downloads\project-release".into(),
        error_message: None,
    };
    state
}

/// Explorer sample with the Zip Bomb security guard modal sheet active.
pub fn sample_bomb_alert_state(dark: bool, reduce_transparency: bool) -> NanoArchiveState {
    let mut state = sample_explorer_state(dark, reduce_transparency);
    state.temp_edit_banner = None;
    state.dialog = ArchiveDialogState::ZipBombAlert {
        archive_name: "42_suspicious.zip".into(),
        uncompressed_label: "4.50 TB".into(),
        packed_label: "42.1 KB".into(),
        ratio_label: "106,888 : 1".into(),
        reason: "解压体积超过安全熔断阈值（> 10 GB 且平均压缩比 > 100:1），继续解压可能耗尽磁盘空间。".into(),
    };
    state
}

fn sample_entries() -> Vec<ArchiveEntryRow> {
    vec![
        ArchiveEntryRow {
            id: "d1".into(),
            name: "src".into(),
            full_path: "src".into(),
            parent_dir: String::new(),
            is_dir: true,
            size_bytes: 0,
            packed_bytes: 0,
            modified_epoch: 1_797_400_000,
            modified_label: "2026/12/16".into(),
            encrypted: true,
            kind: ArchiveEntryKind::Folder,
            crc32: None,
        },
        ArchiveEntryRow {
            id: "d2".into(),
            name: "assets".into(),
            full_path: "assets".into(),
            parent_dir: String::new(),
            is_dir: true,
            size_bytes: 0,
            packed_bytes: 0,
            modified_epoch: 1_797_380_000,
            modified_label: "2026/12/15".into(),
            encrypted: false,
            kind: ArchiveEntryKind::Folder,
            crc32: None,
        },
        ArchiveEntryRow {
            id: "e1".into(),
            name: "README.md".into(),
            full_path: "README.md".into(),
            parent_dir: String::new(),
            is_dir: false,
            size_bytes: 10_035,
            packed_bytes: 3_512,
            modified_epoch: 1_797_350_000,
            modified_label: "2026/12/15".into(),
            encrypted: true,
            kind: ArchiveEntryKind::Document,
            crc32: Some(0x1122_3344),
        },
        ArchiveEntryRow {
            id: "e2".into(),
            name: "main.rs".into(),
            full_path: "main.rs".into(),
            parent_dir: String::new(),
            is_dir: false,
            size_bytes: 43_622,
            packed_bytes: 11_468,
            modified_epoch: 1_797_402_000,
            modified_label: "2026/12/16".into(),
            encrypted: true,
            kind: ArchiveEntryKind::Code,
            crc32: Some(0x5566_7788),
        },
        ArchiveEntryRow {
            id: "e3".into(),
            name: "banner.png".into(),
            full_path: "banner.png".into(),
            parent_dir: String::new(),
            is_dir: false,
            size_bytes: 1_887_436,
            packed_bytes: 1_793_064,
            modified_epoch: 1_797_100_000,
            modified_label: "2026/12/12".into(),
            encrypted: false,
            kind: ArchiveEntryKind::Image,
            crc32: Some(0x99AA_BBCC),
        },
        ArchiveEntryRow {
            id: "e4".into(),
            name: "engine.rs".into(),
            full_path: "src/engine.rs".into(),
            parent_dir: "src".into(),
            is_dir: false,
            size_bytes: 68_400,
            packed_bytes: 15_200,
            modified_epoch: 1_797_410_000,
            modified_label: "2026/12/16".into(),
            encrypted: true,
            kind: ArchiveEntryKind::Code,
            crc32: Some(0xDEAD_BEEF),
        },
        ArchiveEntryRow {
            id: "e5".into(),
            name: "hero_dark.png".into(),
            full_path: "assets/hero_dark.png".into(),
            parent_dir: "assets".into(),
            is_dir: false,
            size_bytes: 2_450_000,
            packed_bytes: 2_210_000,
            modified_epoch: 1_797_200_000,
            modified_label: "2026/12/14".into(),
            encrypted: false,
            kind: ArchiveEntryKind::Image,
            crc32: Some(0xCAFE_BABE),
        },
    ]
}

fn sample_tree_nodes() -> Vec<ArchiveTreeNode> {
    vec![
        ArchiveTreeNode {
            path: String::new(),
            name: "project-release.7z".into(),
            depth: 0,
            expanded: true,
            has_children: true,
            item_count: 5,
        },
        ArchiveTreeNode {
            path: "src".into(),
            name: "src".into(),
            depth: 1,
            expanded: false,
            has_children: false,
            item_count: 1,
        },
        ArchiveTreeNode {
            path: "assets".into(),
            name: "assets".into(),
            depth: 1,
            expanded: false,
            has_children: false,
            item_count: 1,
        },
    ]
}

fn sample_recents() -> Vec<RecentArchiveCard> {
    vec![
        RecentArchiveCard {
            path: r"C:\Users\Alex\Downloads\project-release.7z".into(),
            name: "project-release.7z".into(),
            format_badge: "7Z · AES".into(),
            size_label: "128.0 MB".into(),
            ratio_label: "75.8%".into(),
            meta_label: "刚刚".into(),
            encrypted: true,
        },
        RecentArchiveCard {
            path: r"C:\Users\Alex\Downloads\assets_gbk.zip".into(),
            name: "assets_gbk.zip".into(),
            format_badge: "ZIP · GBK".into(),
            size_label: "46.2 MB".into(),
            ratio_label: "34.2%".into(),
            meta_label: "昨天".into(),
            encrypted: false,
        },
        RecentArchiveCard {
            path: r"C:\Users\Alex\Downloads\linux-headers.tar.xz".into(),
            name: "linux-headers.tar.xz".into(),
            format_badge: "TAR.XZ".into(),
            size_label: "19.8 MB".into(),
            ratio_label: "82.1%".into(),
            meta_label: "3 天前".into(),
            encrypted: false,
        },
        RecentArchiveCard {
            path: r"C:\Users\Alex\Downloads\design_kit.rar".into(),
            name: "design_kit.rar".into(),
            format_badge: "RAR5".into(),
            size_label: "312.5 MB".into(),
            ratio_label: "18.4%".into(),
            meta_label: "本周".into(),
            encrypted: false,
        },
    ]
}

fn sample_queue_cards() -> Vec<ArchiveQueueCard> {
    vec![
        ArchiveQueueCard {
            task_id: 1,
            title: "智能解压 · project-release.7z".into(),
            detail: "src/compositor/liquid_glass_pipeline.wgsl".into(),
            progress: 0.68,
            speed_label: "148.4 MB/s".into(),
            eta_label: "00:04".into(),
            status: ArchiveTaskStatus::Running,
            output_dir: r"C:\Users\Alex\Downloads\project-release".into(),
            error_message: None,
        },
        ArchiveQueueCard {
            task_id: 2,
            title: "压缩 · backup_docs.zip".into(),
            detail: "已完成 248 项".into(),
            progress: 1.0,
            speed_label: "212.0 MB/s".into(),
            eta_label: "已完成".into(),
            status: ArchiveTaskStatus::Completed,
            output_dir: r"C:\Users\Alex\Desktop".into(),
            error_message: None,
        },
    ]
}

fn sample_vault_items() -> Vec<VaultPasswordItem> {
    vec![
        VaultPasswordItem {
            id: "v1".into(),
            label: "公司发版包默认密码".into(),
            masked_preview: "••••••••••••".into(),
            secret_preview: "Release#2026".into(),
            revealed: false,
            use_count: 14,
        },
        VaultPasswordItem {
            id: "v2".into(),
            label: "素材站常用密码".into(),
            masked_preview: "••••••••".into(),
            secret_preview: "design88".into(),
            revealed: false,
            use_count: 6,
        },
    ]
}
