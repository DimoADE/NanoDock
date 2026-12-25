//! Unit tests for NanoSearch UI state, UTF-8-safe highlight segmentation, keyboard navigation,
//! category hotkeys, 3-state color contrast, and headless Rune tree construction.

use std::sync::{Arc, Mutex};

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use nano_i18n::UiLocale;
use shell_ui::colors::search_colors;

use super::{
    HighlightSegment, NANOSEARCH_DEFAULT_HEIGHT_DIP, NANOSEARCH_DEFAULT_WIDTH_DIP,
    NanoSearchCategory, NanoSearchSpan, NanoSearchTier, format_elapsed_ms, format_file_size,
    format_thousands, handle_search_key_preview, nanosearch_view, sample_nanosearch_state,
    split_highlight_segments,
};

#[test]
fn highlight_segments_handle_empty_unsorted_overlapping_and_oob_spans() {
    assert!(split_highlight_segments("", &[NanoSearchSpan::new(0, 3)]).is_empty());

    let plain = split_highlight_segments("readme.md", &[]);
    assert_eq!(
        plain,
        vec![HighlightSegment {
            text: "readme.md",
            highlighted: false
        }]
    );

    // Unsorted + overlapping + out-of-bounds spans merge cleanly.
    let segs = split_highlight_segments(
        "nanosearch-integration-plan.md",
        &[
            NanoSearchSpan::new(11, 22),
            NanoSearchSpan::new(0, 6),
            NanoSearchSpan::new(4, 10),
            NanoSearchSpan::new(26, 999),
        ],
    );
    assert_eq!(
        segs,
        vec![
            HighlightSegment {
                text: "nanosearch",
                highlighted: true
            },
            HighlightSegment {
                text: "-",
                highlighted: false
            },
            HighlightSegment {
                text: "integration",
                highlighted: true
            },
            HighlightSegment {
                text: "-pla",
                highlighted: false
            },
            HighlightSegment {
                text: "n.md",
                highlighted: true
            },
        ]
    );
}

#[test]
fn highlight_segments_are_utf8_multibyte_safe_on_chinese_filenames() {
    let name = "项目计划_2026Q4.xlsx";
    // Intentionally pass mid-UTF-8 byte offsets (inside '项' 0..3 and '划' 9..12).
    let segs = split_highlight_segments(name, &[NanoSearchSpan::new(1, 10)]);
    let reconstructed: String = segs.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, name);
    assert_eq!(
        segs,
        vec![
            HighlightSegment {
                text: "项目计划",
                highlighted: true
            },
            HighlightSegment {
                text: "_2026Q4.xlsx",
                highlighted: false
            },
        ]
    );
}

#[test]
fn keyboard_navigation_and_category_hotkeys_clamp_cleanly() {
    let mut state = sample_nanosearch_state(false, false, UiLocale::ZhCn);
    let last_idx = state.rows.len() - 1;

    state.selected_index = Some(0);
    assert_eq!(state.select_prev(), Some(0));
    assert_eq!(state.select_next(), Some(1));

    state.selected_index = Some(last_idx);
    assert_eq!(state.select_next(), Some(last_idx));
    assert_eq!(state.select_prev(), Some(last_idx - 1));

    assert_eq!(
        state.select_category_by_hotkey(1),
        Some(NanoSearchCategory::All)
    );
    assert_eq!(
        state.select_category_by_hotkey(2),
        Some(NanoSearchCategory::Folder)
    );
    assert_eq!(
        state.select_category_by_hotkey(8),
        Some(NanoSearchCategory::Application)
    );
    assert_eq!(state.select_category_by_hotkey(0), None);
    assert_eq!(state.select_category_by_hotkey(9), None);
    assert_eq!(state.category, NanoSearchCategory::Application);
}

#[test]
fn formatters_render_sizes_thousands_and_latency_consistently() {
    assert_eq!(format_file_size(None, true), "--");
    assert_eq!(format_file_size(Some(512), false), "512 B");
    assert_eq!(format_file_size(Some(28_672), false), "28.0 KB");
    assert_eq!(format_file_size(Some(5 * 1024 * 1024), false), "5.0 MB");
    assert_eq!(format_thousands(42), "42");
    assert_eq!(format_thousands(1_248_920), "1,248,920");
    assert_eq!(format_elapsed_ms(3.24), "3.2 ms");
    assert_eq!(format_elapsed_ms(18.6), "19 ms");
}

#[test]
fn search_colors_satisfy_three_state_opacity_and_contrast_invariants() {
    let light_glass = search_colors(false, false);
    let dark_glass = search_colors(true, false);
    let light_rt = search_colors(false, true);
    let dark_rt = search_colors(true, true);

    // Reduce Transparency guarantees solid matte surfaces and stronger border contrast.
    assert!((light_rt.window_bg.a - 1.0).abs() < 1e-4);
    assert!((dark_rt.window_bg.a - 1.0).abs() < 1e-4);
    assert!((light_rt.popover_bg.a - 1.0).abs() < 1e-4);
    assert!((dark_rt.popover_bg.a - 1.0).abs() < 1e-4);
    assert!(light_rt.search_capsule_border.a > light_glass.search_capsule_border.a);
    assert!(dark_rt.search_capsule_border.a > dark_glass.search_capsule_border.a);

    // Light highlight fg is dark blue; dark highlight fg is bright sky blue for WCAG AA.
    let luma = |c: rune::Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    assert!(luma(light_glass.match_highlight_fg) < 0.25);
    assert!(luma(dark_glass.match_highlight_fg) > 0.35);
}

#[test]
fn nanosearch_view_builds_cleanly_across_all_three_visual_states_and_overlays() {
    let states = [
        (false, false, UiLocale::ZhCn, false, false, false, NanoSearchTier::NtfsService),
        (true, false, UiLocale::EnUs, true, false, false, NanoSearchTier::PortableFallback),
        (false, true, UiLocale::ZhTw, false, true, false, NanoSearchTier::DirectUsn),
        (true, true, UiLocale::ZhCn, false, false, true, NanoSearchTier::NtfsService),
    ];

    for (dark, rt_mode, locale, syntax_open, ql_open, ctx_open, tier) in states {
        let mut state = sample_nanosearch_state(dark, rt_mode, locale);
        state.syntax_popover_open = syntax_open;
        state.quicklook_open = ql_open;
        state.context_menu_open = ctx_open;
        state.context_menu_pos = [320.0, 220.0];
        state.tier = tier;
        state.is_scanning = tier == NanoSearchTier::PortableFallback;

        let mut runtime = Runtime::new(
            state,
            nanosearch_view,
            (NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_DEFAULT_HEIGHT_DIP),
            Env::new(dark, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        assert!(
            !runtime.instances.is_empty(),
            "nanosearch_view produced empty frame for dark={dark}, rt={rt_mode}"
        );
    }
}

fn click_key<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

#[test]
fn quicklook_opens_with_space_and_closes_with_space_or_escape_across_focus_states() {
    let toggles = Arc::new(Mutex::new(Vec::<bool>::new()));
    let mut state = sample_nanosearch_state(false, false, UiLocale::ZhCn);
    state.set_query("report");
    state.selected_index = Some(0);
    state.callbacks.on_quicklook_toggle = Some({
        let log = Arc::clone(&toggles);
        Arc::new(move |open| {
            log.lock().unwrap().push(open);
        })
    });

    let mut rt = Runtime::new(
        state,
        nanosearch_view,
        (NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_DEFAULT_HEIGHT_DIP),
        Env::new(false, 1.0),
    );
    rt.on_key = Some(handle_search_key_preview);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    // 1. Typing Space in a focused non-empty search box inserts a space and does not open Quick Look.
    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(2.0 / 60.0);
    assert!(!rt.state.quicklook_open);
    assert!(rt.state.query_edit.text.ends_with(' '));

    // 2. Clicking a result row moves focus to nanosearch-root; Space opens Quick Look, Space closes it.
    click_key(&mut rt, "nanosearch-row-1");
    assert_eq!(rt.state.selected_index, Some(1));

    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.quicklook_open);

    // Clicking inside the Quick Look card (non-focusable) must NOT break Space/Esc dismissal.
    click_key(&mut rt, "nanosearch-ql-card");
    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(4.0 / 60.0);
    assert!(!rt.state.quicklook_open);

    // 3. Re-opening Quick Look and clicking inside the card: Escape still closes it.
    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(5.0 / 60.0);
    assert!(rt.state.quicklook_open);
    click_key(&mut rt, "nanosearch-ql-card");

    rt.key(KeyEvent::from(Key::Escape));
    rt.frame(6.0 / 60.0);
    assert!(!rt.state.quicklook_open);

    // 4. Pressing Ctrl+F focuses the search input; Down moves focus back to result list so Space opens Quick Look.
    let mut ctrl_f = KeyEvent::from(Key::Command('f'));
    ctrl_f.mods = Mods {
        ctrl: true,
        ..Default::default()
    };
    rt.key(ctrl_f.clone());
    rt.frame(7.0 / 60.0);

    rt.key(KeyEvent::from(Key::Down));
    rt.frame(8.0 / 60.0);
    assert_eq!(rt.state.selected_index, Some(2));
    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(9.0 / 60.0);
    assert!(rt.state.quicklook_open);
    rt.key(KeyEvent::from(Key::Escape));
    rt.frame(10.0 / 60.0);
    assert!(!rt.state.quicklook_open);

    // 5. With an empty query in the focused search input, pressing Space opens Quick Look directly.
    rt.state.clear_query();
    rt.key(ctrl_f);
    rt.frame(11.0 / 60.0);
    rt.key(KeyEvent::from(Key::Text(" ".into())));
    rt.frame(12.0 / 60.0);
    assert!(rt.state.quicklook_open);

    let recorded = toggles.lock().unwrap().clone();
    assert_eq!(recorded, vec![true, false, true, false, true, false, true]);
}

#[test]
fn default_sort_uses_modified_when_unsearched_and_relevance_when_searching() {
    use super::{NanoSearchSortColumn, NanoSearchState};

    let mut st = NanoSearchState::default();
    assert_eq!(st.sort_by, NanoSearchSortColumn::Modified);
    assert!(!st.sort_asc);

    st.set_query("report");
    assert_eq!(st.sort_by, NanoSearchSortColumn::Relevance);
    assert!(!st.sort_asc);

    st.clear_query();
    assert_eq!(st.sort_by, NanoSearchSortColumn::Modified);
    assert!(!st.sort_asc);

    // Explicit user sort override sticks across query changes.
    st.toggle_sort(NanoSearchSortColumn::Name);
    assert_eq!(st.sort_by, NanoSearchSortColumn::Name);
    assert!(st.sort_asc);
    st.set_query("abc");
    assert_eq!(st.sort_by, NanoSearchSortColumn::Name);
    st.clear_query();
    assert_eq!(st.sort_by, NanoSearchSortColumn::Name);
}

#[test]
fn native_virtual_rows_scroll_deep_without_blanking_and_trigger_lazy_load() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use super::{NanoSearchRowItem, NanoSearchState};

    let load_more_hits = Arc::new(AtomicUsize::new(0));
    let hydrate_calls = Arc::new(AtomicUsize::new(0));

    let mut state = NanoSearchState {
        total_matched: 2_000,
        rows: (0..220u32)
            .map(|i| NanoSearchRowItem {
                node_id: i + 1,
                name: format!("file_{i:04}.rs"),
                parent_path: r"C:\Work".into(),
                full_path: format!(r"C:\Work\file_{i:04}.rs"),
                extension: "rs".into(),
                is_dir: false,
                is_hidden: false,
                size_bytes: Some(1024),
                modified_label: "今天 10:00".into(),
                run_count: 0,
                name_spans: Vec::new(),
                path_spans: Vec::new(),
                icon: None,
            })
            .collect(),
        ..Default::default()
    };
    state.callbacks.on_load_more = Some({
        let c = Arc::clone(&load_more_hits);
        Arc::new(move || {
            c.fetch_add(1, Ordering::Relaxed);
        })
    });
    state.callbacks.on_request_viewport_hydrate = Some({
        let c = Arc::clone(&hydrate_calls);
        Arc::new(move |_s, _e| {
            c.fetch_add(1, Ordering::Relaxed);
        })
    });

    let mut rt = Runtime::new(
        state,
        nanosearch_view,
        (NANOSEARCH_DEFAULT_WIDTH_DIP, NANOSEARCH_DEFAULT_HEIGHT_DIP),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("nanosearch-row-0").is_some());
    assert!(hydrate_calls.load(Ordering::Relaxed) >= 1);

    // Rapid wheel scrolling deep into the list mounts deep rows immediately (never blank spacer)
    // and triggers on_load_more when approaching the loaded tail.
    let (sx, sy) = rt
        .find("nanosearch-result-scroll")
        .expect("result scroll container");
    for _ in 0..24 {
        rt.wheel(sx, sy, -320.0);
        rt.frame(1.0 / 60.0);
    }
    for _ in 0..16 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.presented("nanosearch-row-200").is_some()
            || rt.presented("nanosearch-row-180").is_some()
            || rt.presented("nanosearch-row-150").is_some(),
        "expected deep rows to be mounted after rapid scrolling"
    );
    assert!(
        load_more_hits.load(Ordering::Relaxed) >= 1,
        "expected on_load_more lazy-load trigger near end of loaded rows"
    );
}

#[test]
fn p1_05_context_menu_binds_target_identity_and_invalidates_on_refresh() {
    use super::{NanoSearchRowItem, NanoSearchState};

    let make_row = |id: u32, name: &str| NanoSearchRowItem {
        node_id: id,
        name: name.into(),
        parent_path: r"C:\Work".into(),
        full_path: format!(r"C:\Work\{name}"),
        extension: "txt".into(),
        is_dir: false,
        is_hidden: false,
        size_bytes: Some(10),
        modified_label: "now".into(),
        run_count: 0,
        name_spans: Vec::new(),
        path_spans: Vec::new(),
        icon: None,
    };

    let mut state = NanoSearchState {
        rows: vec![
            make_row(1, "alpha.txt"),
            make_row(2, "beta.txt"),
            make_row(3, "gamma.txt"),
        ],
        rows_version: 5,
        ..Default::default()
    };

    // Open context menu on row 2 ("gamma.txt").
    assert!(state.open_context_menu_for_row(2, [100.0, 120.0]));
    let target = state
        .active_context_menu_target()
        .expect("bound context target")
        .clone();
    assert_eq!(target.row_idx, 2);
    assert_eq!(target.node_id, 3);
    assert_eq!(target.full_path, r"C:\Work\gamma.txt");
    assert_eq!(target.rows_version, 5);

    // Background refresh reorders/inserts rows: context menu must close immediately and old target
    // must no longer validate against the refreshed table.
    state.apply_refreshed_rows(vec![
        make_row(99, "inserted.txt"),
        make_row(1, "alpha.txt"),
        make_row(2, "beta.txt"),
    ]);
    assert!(!state.context_menu_open);
    assert!(state.context_menu_target.is_none());
    assert!(state.active_context_menu_target().is_none());
    assert_eq!(state.rows_version, 6);

    // Even if a stale target were still attached after mutation at the same index, identity check rejects it.
    state.context_menu_open = true;
    state.context_menu_target = Some(target);
    assert!(
        state.active_context_menu_target().is_none(),
        "stale target must be rejected after rows_version or identity changes"
    );
}
