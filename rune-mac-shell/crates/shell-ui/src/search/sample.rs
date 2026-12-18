//! Deterministic bilingual sample fixture for `--snap` visual regression (Light Glass, Dark
//! Glass, and Reduce Transparency) and headless unit tests.

use crate::i18n::UiLocale;

use super::model::{
    NanoSearchCategory, NanoSearchRowItem, NanoSearchSortColumn, NanoSearchSpan, NanoSearchTier,
};
use super::state::NanoSearchState;

/// Builds a rich deterministic [`NanoSearchState`] featuring mixed Chinese/English filenames,
/// multi-span match highlights, category hit badges, open right inspector pane, and live NTFS USN
/// status bar telemetry — ready for `--snap` visual inspection across Light, Dark, and Reduce
/// Transparency modes.
pub fn sample_nanosearch_state(
    dark: bool,
    reduce_transparency: bool,
    locale: UiLocale,
) -> NanoSearchState {
    let rows = sample_rows(matches!(locale, UiLocale::EnUs));
    let mut state = NanoSearchState {
        category: NanoSearchCategory::All,
        category_counts: [
            Some(42),
            Some(6),
            Some(18),
            Some(5),
            Some(2),
            Some(1),
            Some(4),
            Some(6),
        ],
        match_case: false,
        match_path: false,
        use_regex: false,
        sort_by: NanoSearchSortColumn::Modified,
        sort_asc: false,
        rows,
        selected_index: Some(1),
        scroll_offset: 0.0,
        total_matched: 42,
        elapsed_ms: 3.2,
        tier: NanoSearchTier::NtfsService,
        volume_count: 3,
        total_indexed: 1_248_920,
        memory_mb: 78.4,
        is_scanning: false,
        inspector_open: true,
        syntax_popover_open: false,
        quicklook_open: false,
        quicklook_preview_text: Some(
            "# NanoSearch Liquid Glass Integration\n\n- Tier A: NTFS USN Live Service\n- Latency: < 4 ms over 1.2M entries\n- Chinese Pinyin initials: xmjh -> 项目计划_2026Q4.xlsx"
                .into(),
        ),
        compact_rows: true,
        dark,
        reduce_transparency,
        locale,
        dpi_scale: 1.0,
        active: true,
        ..NanoSearchState::default()
    };
    state.set_query("nanosearch");
    state
}

fn sample_rows(is_en: bool) -> Vec<NanoSearchRowItem> {
    let today = if is_en { "Today 14:30" } else { "今天 14:30" };
    let just_now = if is_en { "Just now" } else { "刚刚" };
    let yesterday = if is_en { "Yesterday 19:12" } else { "昨天 19:12" };

    vec![
        NanoSearchRowItem {
            node_id: 101,
            name: "nanofiles-integration-plan.md".into(),
            parent_path: r"C:\Users\Alex\Projects\NanoDock\docs".into(),
            full_path: r"C:\Users\Alex\Projects\NanoDock\docs\nanofiles-integration-plan.md".into(),
            extension: "md".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(28_672),
            modified_label: today.into(),
            run_count: 9,
            name_spans: vec![NanoSearchSpan::new(0, 4), NanoSearchSpan::new(10, 21)],
            path_spans: vec![NanoSearchSpan::new(23, 27)],
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 102,
            name: "nanosearch-integration-plan.md".into(),
            parent_path: r"C:\Users\Alex\Projects\NanoDock\docs".into(),
            full_path: r"C:\Users\Alex\Projects\NanoDock\docs\nanosearch-integration-plan.md".into(),
            extension: "md".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(35_840),
            modified_label: just_now.into(),
            run_count: 24,
            name_spans: vec![NanoSearchSpan::new(0, 10), NanoSearchSpan::new(11, 22)],
            path_spans: vec![NanoSearchSpan::new(23, 27)],
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 103,
            name: "项目计划_2026Q4.xlsx".into(),
            parent_path: r"D:\Workspaces\规划文档\2026".into(),
            full_path: r"D:\Workspaces\规划文档\2026\项目计划_2026Q4.xlsx".into(),
            extension: "xlsx".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(1_482_240),
            modified_label: today.into(),
            run_count: 15,
            name_spans: vec![NanoSearchSpan::new(0, "项目计划".len())],
            path_spans: Vec::new(),
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 104,
            name: "shell-search".into(),
            parent_path: r"C:\Users\Alex\Projects\NanoDock\rune-mac-shell\crates".into(),
            full_path: r"C:\Users\Alex\Projects\NanoDock\rune-mac-shell\crates\shell-search".into(),
            extension: String::new(),
            is_dir: true,
            is_hidden: false,
            size_bytes: None,
            modified_label: just_now.into(),
            run_count: 18,
            name_spans: vec![NanoSearchSpan::new(6, 12)],
            path_spans: vec![NanoSearchSpan::new(23, 27)],
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 105,
            name: "liquid-glass-hero.png".into(),
            parent_path: r"C:\Users\Alex\Pictures\NanoDock\Design".into(),
            full_path: r"C:\Users\Alex\Pictures\NanoDock\Design\liquid-glass-hero.png".into(),
            extension: "png".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(4_320_180),
            modified_label: yesterday.into(),
            run_count: 6,
            name_spans: vec![NanoSearchSpan::new(7, 12)],
            path_spans: vec![NanoSearchSpan::new(23, 27)],
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 106,
            name: "usn_journal_reader.rs".into(),
            parent_path: r"C:\Users\Alex\Projects\NanoDock\crates\shell-search\src\usn".into(),
            full_path: r"C:\Users\Alex\Projects\NanoDock\crates\shell-search\src\usn\usn_journal_reader.rs".into(),
            extension: "rs".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(14_920),
            modified_label: today.into(),
            run_count: 11,
            name_spans: vec![NanoSearchSpan::new(0, 11)],
            path_spans: vec![NanoSearchSpan::new(45, 51)],
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 107,
            name: "NanoDock-v2.4-release.zip".into(),
            parent_path: r"C:\Users\Alex\Downloads\Releases".into(),
            full_path: r"C:\Users\Alex\Downloads\Releases\NanoDock-v2.4-release.zip".into(),
            extension: "zip".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(58_720_256),
            modified_label: yesterday.into(),
            run_count: 3,
            name_spans: vec![NanoSearchSpan::new(0, 8)],
            path_spans: Vec::new(),
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 108,
            name: "demo-recording-60fps.mp4".into(),
            parent_path: r"D:\Media\Captures\2026-12".into(),
            full_path: r"D:\Media\Captures\2026-12\demo-recording-60fps.mp4".into(),
            extension: "mp4".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(186_420_000),
            modified_label: "2026-12-15 21:08".into(),
            run_count: 2,
            name_spans: Vec::new(),
            path_spans: Vec::new(),
            icon: None,
        },
        NanoSearchRowItem {
            node_id: 109,
            name: "nanosearch-svc.exe".into(),
            parent_path: r"C:\Program Files\NanoDock\bin".into(),
            full_path: r"C:\Program Files\NanoDock\bin\nanosearch-svc.exe".into(),
            extension: "exe".into(),
            is_dir: false,
            is_hidden: false,
            size_bytes: Some(1_648_640),
            modified_label: just_now.into(),
            run_count: 4,
            name_spans: vec![NanoSearchSpan::new(0, 10)],
            path_spans: vec![NanoSearchSpan::new(17, 25)],
            icon: None,
        },
    ]
}
