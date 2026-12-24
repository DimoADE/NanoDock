//! Unit tests for NanoArchive filtering, sorting, codepage switching, keyboard shortcuts,
//! and headless rendering across Light, Dark, and Reduce Transparency modes.

use std::sync::{Arc, Mutex};

use nano_i18n::UiLocale;
use rune::{Env, Key, Mods, Runtime, TextEdit};

use super::compress_wizard::compress_wizard_window_view;
use super::model::{
    ArchiveAction, ArchiveCodepageOption, ArchiveDialogState, ArchiveHubTab, ArchiveQuickFilter,
    ArchiveSortDir, ArchiveSortField, NANOARCHIVE_DEFAULT_SIZE, NANOARCHIVE_HUD_SIZE,
    NANOARCHIVE_WIZARD_EXPANDED_SIZE, NANOARCHIVE_WIZARD_SIZE, ProgressHudStatus,
};
use super::progress_hud::progress_hud_view;
use super::sample::{
    sample_bomb_alert_state, sample_explorer_state, sample_hub_state, sample_hud_state,
    sample_smart_extract_state, sample_wizard_state, sample_wizard_window_state,
};
use super::state::handle_archive_key_shortcut;
use super::view::archive_view;

#[test]
fn explorer_filtering_and_quick_filter_counts_work() {
    let mut state = sample_explorer_state(false, false);
    assert_eq!(state.filter_counts(), (5, 3, 2, 3));

    // Root directory initially shows 2 dirs + 3 root files = 5 rows.
    let root_rows = state.filtered_entries();
    assert_eq!(root_rows.len(), 5);
    assert!(root_rows[0].is_dir);
    assert!(root_rows[1].is_dir);

    // QuickFilter::Images searches globally across files and returns both PNG entries.
    state.active_tab_mut().unwrap().quick_filter = ArchiveQuickFilter::Images;
    let img_rows = state.filtered_entries();
    assert_eq!(img_rows.len(), 2);
    assert!(img_rows.iter().all(|r| r.name.ends_with(".png")));

    // QuickFilter::Encrypted returns encrypted files only.
    state.active_tab_mut().unwrap().quick_filter = ArchiveQuickFilter::Encrypted;
    let enc_rows = state.filtered_entries();
    assert_eq!(enc_rows.len(), 3);
    assert!(enc_rows.iter().all(|r| r.encrypted));

    // Search query narrows results across subfolders.
    state.active_tab_mut().unwrap().quick_filter = ArchiveQuickFilter::All;
    state.search = TextEdit::new("engine".to_owned());
    let hits = state.filtered_entries();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].full_path, "src/engine.rs");

    // Tree folder navigation filters strictly to that folder.
    state.search = TextEdit::default();
    state.select_tree_dir("src".into());
    let src_rows = state.filtered_entries();
    assert_eq!(src_rows.len(), 1);
    assert_eq!(src_rows[0].name, "engine.rs");
}

#[test]
fn explorer_sorting_keeps_directories_first_and_toggles_direction() {
    let mut state = sample_explorer_state(true, false);

    // Sort by Size -> defaults to Desc, dirs still first.
    state.toggle_sort(ArchiveSortField::Size);
    let tab = state.active_tab().unwrap();
    assert_eq!(tab.sort_field, ArchiveSortField::Size);
    assert_eq!(tab.sort_dir, ArchiveSortDir::Desc);
    let rows = state.filtered_entries();
    assert!(rows[0].is_dir && rows[1].is_dir);
    assert_eq!(rows[2].name, "banner.png");
    assert_eq!(rows[4].name, "README.md");

    // Second click flips to Asc.
    state.toggle_sort(ArchiveSortField::Size);
    assert_eq!(state.active_tab().unwrap().sort_dir, ArchiveSortDir::Asc);
    let rows_asc = state.filtered_entries();
    assert_eq!(rows_asc[2].name, "README.md");
    assert_eq!(rows_asc[4].name, "banner.png");

    // Sort by Ratio Desc puts highest compression ratio file first among files.
    state.toggle_sort(ArchiveSortField::Ratio);
    let rows_ratio = state.filtered_entries();
    assert_eq!(rows_ratio[2].name, "main.rs");
    assert_eq!(rows_ratio[4].name, "banner.png");
}

#[test]
fn codepage_switch_updates_tab_and_emits_action() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = sample_explorer_state(false, false);
    state.on_action = Some(Arc::new(move |act| log.lock().unwrap().push(act)));

    state.switch_codepage(ArchiveCodepageOption::Gbk);
    assert_eq!(
        state.active_tab().unwrap().codepage,
        ArchiveCodepageOption::Gbk
    );
    state.switch_codepage(ArchiveCodepageOption::ShiftJis);
    assert_eq!(
        state.active_tab().unwrap().codepage,
        ArchiveCodepageOption::ShiftJis
    );

    let fired = events.lock().unwrap();
    assert_eq!(
        *fired,
        vec![
            ArchiveAction::SwitchCodepage(ArchiveCodepageOption::Gbk),
            ArchiveAction::SwitchCodepage(ArchiveCodepageOption::ShiftJis),
        ]
    );
}

#[test]
fn keyboard_shortcuts_dispatch_expected_actions_and_navigation() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let mut state = sample_explorer_state(true, false);
    state.on_action = Some(Arc::new(move |act| log.lock().unwrap().push(act)));

    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    let none = Mods::default();

    assert!(handle_archive_key_shortcut(&mut state, &Key::Command('e'), ctrl));
    assert!(handle_archive_key_shortcut(&mut state, &Key::Command('t'), ctrl));
    assert!(handle_archive_key_shortcut(&mut state, &Key::Command('f'), ctrl));
    assert!(state.search_focus_requested);

    // Space triggers QuickLook for selected entry ("main.rs").
    assert!(handle_archive_key_shortcut(
        &mut state,
        &Key::Text(" ".into()),
        none
    ));
    // Delete emits DeleteSelected.
    assert!(handle_archive_key_shortcut(&mut state, &Key::Delete, none));
    // F2 opens RenameEntry dialog.
    assert!(handle_archive_key_shortcut(&mut state, &Key::Function(2), none));
    assert!(matches!(state.dialog, ArchiveDialogState::RenameEntry { .. }));
    // Escape dismisses RenameEntry dialog.
    assert!(handle_archive_key_shortcut(&mut state, &Key::Escape, none));
    assert_eq!(state.dialog, ArchiveDialogState::None);

    // Arrow navigation moves selection cleanly.
    assert!(handle_archive_key_shortcut(&mut state, &Key::Down, none));
    assert_eq!(state.active_tab().unwrap().focused_index, Some(2));
    assert!(handle_archive_key_shortcut(&mut state, &Key::Up, none));
    assert_eq!(state.active_tab().unwrap().focused_index, Some(1));

    let fired = events.lock().unwrap();
    assert!(fired.contains(&ArchiveAction::SmartExtract));
    assert!(fired.contains(&ArchiveAction::TestArchive));
    assert!(fired.contains(&ArchiveAction::FocusSearch));
    assert!(fired.contains(&ArchiveAction::QuickLook("main.rs".into())));
    assert!(fired.contains(&ArchiveAction::DeleteSelected));
    assert!(fired.contains(&ArchiveAction::BeginRename("main.rs".into())));
    assert!(fired.contains(&ArchiveAction::DialogDismiss));
}

#[test]
fn all_archive_views_render_cleanly_in_light_dark_and_reduce_transparency() {
    let modes = [(false, false), (true, false), (false, true), (true, true)];

    for (dark, rt_mode) in modes {
        // 1. Explorer (both floating and tiled sidebar)
        let exp = sample_explorer_state(dark, rt_mode);
        let mut rt = Runtime::new(exp, archive_view, NANOARCHIVE_DEFAULT_SIZE, Env::new(dark, 1.0));
        rt.frame(0.0);
        assert!(rt.find("archive-entry-table").is_some());
        assert!(rt.find("archive-bottom-bar").is_some());
        rt.update(|s, _| s.tiled_sidebar = true);
        rt.frame(1.0);

        // 1b. Explorer with Smart Extract Drawer + live progress
        let mut ext_rt = Runtime::new(
            sample_smart_extract_state(dark, rt_mode),
            archive_view,
            NANOARCHIVE_DEFAULT_SIZE,
            Env::new(dark, 1.0),
        );
        ext_rt.frame(0.0);
        assert!(ext_rt.find("archive-extract-drawer").is_some());
        assert!(ext_rt.find("archive-extract-progress-card").is_some());

        // 2. Hub across all 6 tabs
        let mut hub_rt = Runtime::new(
            sample_hub_state(dark, rt_mode),
            archive_view,
            NANOARCHIVE_DEFAULT_SIZE,
            Env::new(dark, 1.0),
        );
        for tab in [
            ArchiveHubTab::Workspace,
            ArchiveHubTab::Recents,
            ArchiveHubTab::Queue,
            ArchiveHubTab::Convert,
            ArchiveHubTab::Vault,
            ArchiveHubTab::Associations,
        ] {
            hub_rt.update(|s, _| s.hub_tab = tab);
            hub_rt.frame(0.0);
        }

        // 3. Standalone Compress Wizard (Simple + Advanced Drawer) & embedded fallback
        let mut wiz_simple_rt = Runtime::new(
            sample_wizard_window_state(dark, rt_mode, false),
            compress_wizard_window_view,
            NANOARCHIVE_WIZARD_SIZE,
            Env::new(dark, 1.0),
        );
        wiz_simple_rt.frame(0.0);
        assert!(wiz_simple_rt.find("archive-wizard-standalone-shell").is_some());
        assert!(wiz_simple_rt.find("archive-wiz-quick-format-bar").is_some());
        assert!(wiz_simple_rt.find("archive-wiz-quick-fmt-ZIP").is_some());
        assert!(wiz_simple_rt.find("archive-wiz-quick-fmt-7Z").is_some());
        assert!(wiz_simple_rt.find("archive-wiz-drawer-sep").is_none());

        let mut wiz_adv_rt = Runtime::new(
            sample_wizard_window_state(dark, rt_mode, true),
            compress_wizard_window_view,
            NANOARCHIVE_WIZARD_EXPANDED_SIZE,
            Env::new(dark, 1.0),
        );
        wiz_adv_rt.frame(0.0);
        assert!(wiz_adv_rt.find("archive-wizard-standalone-shell").is_some());
        assert!(wiz_adv_rt.find("archive-wiz-drawer-sep").is_some());

        let mut wiz_rt = Runtime::new(
            sample_wizard_state(dark, rt_mode),
            archive_view,
            NANOARCHIVE_DEFAULT_SIZE,
            Env::new(dark, 1.0),
        );
        wiz_rt.frame(0.0);
        assert!(wiz_rt.find("archive-wizard-embedded").is_some());

        // 4. Zip Bomb Alert + Password + TestReport + QuickLook dialogs
        let mut dlg_rt = Runtime::new(
            sample_bomb_alert_state(dark, rt_mode),
            archive_view,
            NANOARCHIVE_DEFAULT_SIZE,
            Env::new(dark, 1.0),
        );
        dlg_rt.frame(0.0);
        assert!(dlg_rt.find("archive-zip-bomb-sheet").is_some());

        dlg_rt.update(|s, _| {
            s.dialog = ArchiveDialogState::PasswordPrompt {
                archive_name: "secret.7z".into(),
                error: Some("密码错误".into()),
            };
        });
        dlg_rt.frame(0.0);
        assert!(dlg_rt.find("archive-password-sheet").is_some());

        dlg_rt.update(|s, _| {
            s.dialog = ArchiveDialogState::TestReport {
                archive_name: "project-release.7z".into(),
                passed: true,
                checked_entries: 1284,
                total_bytes_label: "128.0 MB".into(),
                corrupted_items: Vec::new(),
                elapsed_ms: 412,
            };
        });
        dlg_rt.frame(0.0);
        assert!(dlg_rt.find("archive-test-report-sheet").is_some());

        dlg_rt.update(|s, _| {
            s.dialog = ArchiveDialogState::QuickLook {
                entry_name: "main.rs".into(),
                entry_path: "main.rs".into(),
                size_label: "42.6 KB".into(),
                mime_label: "Rust Source".into(),
                text_preview: "fn main() { println!(\"hello\"); }".into(),
                is_image: false,
                truncated: false,
            };
        });
        dlg_rt.frame(0.0);
        assert!(dlg_rt.find("archive-quick-look-sheet").is_some());

        // 5. Silent Operation HUD across Running / Paused / Completed / Failed
        let mut hud_rt = Runtime::new(
            sample_hud_state(dark, rt_mode),
            progress_hud_view,
            NANOARCHIVE_HUD_SIZE,
            Env::new(dark, 1.0),
        );
        for st in [
            ProgressHudStatus::Running,
            ProgressHudStatus::Paused,
            ProgressHudStatus::Completed,
            ProgressHudStatus::Failed,
        ] {
            hud_rt.update(|h, _| {
                h.status = st;
                if st == ProgressHudStatus::Failed {
                    h.error_message = Some("磁盘空间不足".into());
                }
            });
            hud_rt.frame(0.0);
            let card_rect = hud_rt
                .presented("archive-hud-card")
                .expect("archive-hud-card rect")
                .0;
            assert!(
                card_rect[1] >= super::model::NANOARCHIVE_HUD_SHADOW_MARGIN_DIP - 0.5
                    && card_rect[1] + card_rect[3]
                        <= NANOARCHIVE_HUD_SIZE.1 - super::model::NANOARCHIVE_HUD_SHADOW_MARGIN_DIP + 0.5,
                "HUD card must stay strictly inside shadow margins without bottom clipping (status={st:?}, rect={card_rect:?})"
            );
            if st == ProgressHudStatus::Completed {
                assert!(hud_rt.find("archive-hud-progress").is_none());
                assert!(hud_rt.find("archive-hud-reveal-btn").is_some());
            }
        }

        // Prevent unused warning on `exp` binding shape check
        let _ = dark;
    }
}

#[test]
fn sidebars_preserve_top_breathing_room_and_balanced_window_ratio() {
    let ratio = NANOARCHIVE_DEFAULT_SIZE.0 / NANOARCHIVE_DEFAULT_SIZE.1;
    assert!(
        (1.30..=1.50).contains(&ratio),
        "expected balanced aspect ratio near 1.41, got {ratio:.3} ({NANOARCHIVE_DEFAULT_SIZE:?})"
    );

    for tiled in [false, true] {
        let mut hub = sample_hub_state(false, false);
        hub.tiled_sidebar = tiled;
        let mut hub_rt = Runtime::new(hub, archive_view, NANOARCHIVE_DEFAULT_SIZE, Env::new(false, 1.0));
        hub_rt.frame(0.0);
        assert!(hub_rt.find("archive-hub-sidebar-top-drag").is_some());
        let ws_rect = hub_rt
            .presented("archive-hub-nav-workspace")
            .expect("workspace nav item rect")
            .0;
        let min_y = if tiled { 14.0 } else { 22.0 };
        assert!(
            ws_rect[1] >= min_y,
            "hub workspace item must keep top breathing room (tiled={tiled}, y={})",
            ws_rect[1]
        );

        let mut exp = sample_explorer_state(false, false);
        exp.tiled_sidebar = tiled;
        let mut exp_rt = Runtime::new(exp, archive_view, NANOARCHIVE_DEFAULT_SIZE, Env::new(false, 1.0));
        exp_rt.frame(0.0);
        assert!(exp_rt.find("archive-explorer-sidebar-top-drag").is_some());
        let tree_rect = exp_rt
            .presented("archive-tree-section")
            .expect("tree section rect")
            .0;
        assert!(
            tree_rect[1] >= min_y,
            "explorer tree section must keep top breathing room (tiled={tiled}, y={})",
            tree_rect[1]
        );
    }
}

#[test]
fn progress_hud_title_reflects_status_and_completed_summary_formats_cleanly() {
    let s = shell_ui::i18n::archive::archive_strings(UiLocale::ZhCn);
    let mut hud = sample_hud_state(false, false);
    assert_eq!(hud.resolved_title(s), "智能解压中…");

    hud.status = ProgressHudStatus::Paused;
    assert_eq!(hud.resolved_title(s), "已暂停解压");

    hud.status = ProgressHudStatus::Completed;
    assert_eq!(hud.resolved_title(s), "解压完成");
    assert_eq!(hud.completed_summary(s), "已解压 18 项 · 42.6 MB");

    hud.status = ProgressHudStatus::Failed;
    assert_eq!(hud.resolved_title(s), "解压失败");

    hud.kind = super::model::ProgressHudKind::Compress;
    hud.operation_title = "正在压缩…".into();
    hud.status = ProgressHudStatus::Running;
    assert_eq!(hud.resolved_title(s), "正在压缩…");
    hud.status = ProgressHudStatus::Completed;
    assert_eq!(hud.resolved_title(s), "压缩完成");
    assert_eq!(hud.completed_summary(s), "已压缩 18 项 · 42.6 MB");
}
