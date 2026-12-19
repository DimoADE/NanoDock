//! Comprehensive unit and view-tree tests for NanoMonitor UI (`monitor/`).

use std::sync::{Arc, Mutex};

use rune::{Env, Runtime};

use crate::UiLocale;

use super::model::{
    MonitorAccessLevel, MonitorAction, MonitorConfirmDialog, MonitorContextMenuState,
    MonitorInspectorTab, MonitorPriority, MonitorProcessItem, MonitorSortColumn, MonitorTab,
    ProcessViewMode, SortDir,
};
use super::{
    MonitorLabel, SIZE, demo_state, format_bytes, format_percent, format_rate_bps,
    format_sample_interval, format_uptime, view,
};

#[test]
fn inspector_only_requests_elevation_on_explicit_action_and_ignores_double_clicks() {
    let mut state = demo_state(UiLocale::ZhCn, false, false);
    let actions = Arc::new(Mutex::new(Vec::new()));
    let sink = actions.clone();
    state.on_action = Some(Arc::new(move |action| sink.lock().unwrap().push(action)));
    state.open_inspector(4120, 1004);
    let initial = state.inspector.pending_request.take().unwrap();
    assert!(!initial.elevated);
    state.inspector.loading = false;
    state.inspector.access = super::InspectorAccess::Restricted;
    state.request_inspection(true);
    state.request_inspection(true);
    state.request_inspection(false);
    let elevated = state.inspector.pending_request.unwrap();
    assert!(elevated.elevated);
    assert!(!state.inspector.loading);
    assert_ne!(elevated.id, initial.id);
    assert_eq!(actions.lock().unwrap().len(), 2);
    state.open_inspector(4120, 1004);
    let reopened = state.inspector.pending_request.unwrap();
    assert!(!reopened.elevated);
    assert_ne!(reopened.id, initial.id);
}

#[test]
fn changing_persistent_authorization_rechecks_open_panel_but_cancellation_keeps_it() {
    let mut state = demo_state(UiLocale::ZhCn, false, false);
    state.open_inspector(4120, 1004);
    let initial = state.inspector.pending_request;
    state.sync_admin_authorization(false, true, None);
    state.sync_admin_authorization(false, false, Some("Cancelled".into()));
    assert_eq!(state.inspector.pending_request, initial);
    state.sync_admin_authorization(true, false, None);
    let authorized = state.inspector.pending_request;
    assert_ne!(authorized, initial);
    assert!(state.admin_authorized);
    assert!(!authorized.unwrap().elevated);
    state.sync_admin_authorization(false, false, None);
    assert_ne!(state.inspector.pending_request, authorized);
    assert!(!state.admin_authorized);
}

#[test]
fn localization_covers_all_four_locales_without_prohibited_tokens() {
    let locales = [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ];
    for &locale in &locales {
        for &label in MonitorLabel::ALL {
            let txt = label.text(locale);
            assert!(
                !txt.trim().is_empty(),
                "Empty copy for {label:?} in {locale:?}"
            );
            assert!(
                !txt.contains("DIP"),
                "Prohibited 'DIP' in {label:?} ({locale:?}): {txt}"
            );
            assert!(
                !txt.contains("::"),
                "Prohibited '::' in {label:?} ({locale:?}): {txt}"
            );
            assert!(
                !contains_number_px(txt),
                "Prohibited '<number>px' in {label:?} ({locale:?}): {txt}"
            );
        }
    }
}

fn contains_number_px(s: &str) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i].is_ascii_digit()
            && bytes[i + 1].eq_ignore_ascii_case(&b'p')
            && bytes[i + 2].eq_ignore_ascii_case(&b'x')
        {
            return true;
        }
    }
    false
}

#[test]
fn formatting_helpers_and_tab_indices_are_consistent() {
    for tab in MonitorTab::ALL {
        assert_eq!(MonitorTab::from_index(tab.index()), Some(tab));
    }
    assert_eq!(MonitorTab::from_index(99), None);

    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(2048), "2 KB");
    assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
    assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    assert_eq!(format_rate_bps(0), "0 B/s");
    assert_eq!(format_rate_bps(4096), "4.0 KB/s");
    assert_eq!(format_percent(f32::NAN), "0.0%");
    assert_eq!(format_percent(42.34), "42.3%");
    assert!(!format_uptime(90_061, UiLocale::EnUs).is_empty());
    assert_eq!(format_sample_interval(1000, false, UiLocale::EnUs), "1s");
    assert_eq!(
        format_sample_interval(1000, true, UiLocale::EnUs),
        MonitorLabel::IntervalPaused.text(UiLocale::EnUs)
    );
}

#[test]
fn sorting_filtering_and_order_freeze_prevent_row_jumping() {
    let mut state = demo_state(UiLocale::ZhCn, true, false);
    state.sort_col = MonitorSortColumn::Cpu;
    state.sort_dir = SortDir::Desc;

    let initial_pids: Vec<u32> = state
        .filtered_sorted_processes()
        .into_iter()
        .map(|p| p.pid)
        .collect();
    assert!(initial_pids.len() >= 18);
    assert_eq!(initial_pids[0], 4188); // rust-analyzer.exe 18.6%

    // Trigger order freeze via hovering action bar
    state.set_action_bar_hovered(true);
    assert!(state.is_order_frozen());
    assert!(state.frozen_order.is_some());

    // Mutate CPU% drastically so another process would jump to #0 if unfrozen
    if let Some(p) = state.processes.iter_mut().find(|p| p.pid == 6510) {
        p.cpu_percent = 99.5;
    }
    let frozen_pids: Vec<u32> = state
        .filtered_sorted_processes()
        .into_iter()
        .map(|p| p.pid)
        .collect();
    assert_eq!(
        frozen_pids, initial_pids,
        "Row PID order must stay locked during hover freeze"
    );

    // Unfreeze: 6510 should now move to #0
    state.set_action_bar_hovered(false);
    assert!(!state.is_order_frozen());
    let unfrozen_pids: Vec<u32> = state
        .filtered_sorted_processes()
        .into_iter()
        .map(|p| p.pid)
        .collect();
    assert_eq!(unfrozen_pids[0], 6510);

    // Search filtering works for both processes and ports
    state.search.text = "5173".to_owned();
    assert_eq!(state.filtered_ports().len(), 1);
    assert_eq!(state.filtered_ports()[0].local_port, 5173);

    state.search.text = "rust-analyzer".to_owned();
    let matched = state.filtered_sorted_processes();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].pid, 4188);
}

#[test]
fn icon_cache_upsert_and_prune_avoids_leaks() {
    let mut state = demo_state(UiLocale::EnUs, true, false);
    state.processes[0].icon_key = Some("alive.exe".to_owned());
    let rgba = vec![255u8; 4 * 4 * 4];
    state.upsert_icon_rgba("alive.exe".to_owned(), 4, 4, rgba.clone());
    state.upsert_icon_rgba("dead.exe".to_owned(), 4, 4, rgba);
    assert_eq!(state.icon_pixels.len(), 2);

    state.prune_icons();
    assert_eq!(state.icon_pixels.len(), 1);
    assert!(state.icon_pixels.contains_key("alive.exe"));
}

#[test]
fn virtual_viewport_handles_500_processes_in_flat_grouped_and_tree_modes() {
    let mut state = demo_state(UiLocale::EnUs, true, false);
    state.active_tab = MonitorTab::Processes;
    state.proc_view_mode = ProcessViewMode::Flat;
    state.tree_mode = false;
    state.processes.clear();
    for i in 0..500u32 {
        let pid = 1000 + i;
        let parent_pid = if i % 5 == 0 { 0 } else { 1000 + (i - (i % 5)) };
        state.processes.push(MonitorProcessItem {
            pid,
            parent_pid,
            creation_time_100ns: 10_000 + u64::from(i),
            name: format!("worker-{i:03}.exe"),
            app_group: format!("WorkerGroup-{}", i % 20),
            cpu_percent: (i % 40) as f32 * 0.5,
            memory_working_set_bytes: u64::from(16 + (i % 200)) * 1024 * 1024,
            memory_private_bytes: u64::from(12 + (i % 150)) * 1024 * 1024,
            threads: 4 + (i % 12),
            handles: 120 + i,
            eco_qos: i % 7 == 0,
            access: MonitorAccessLevel::Full,
            priority: MonitorPriority::Normal,
            ..MonitorProcessItem::default()
        });
        if i % 5 == 0 {
            state.expanded_pids.insert(pid);
        }
    }

    // Flat virtual window
    let mut rt = Runtime::new(state, view, SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("monitor-window").is_some());
    assert!(rt.presented("monitor-proc-table").is_some());

    // Grouped-by-App virtual window
    rt.update(|st, _| st.set_proc_view_mode(ProcessViewMode::Grouped));
    rt.frame(0.008);
    assert!(rt.presented("monitor-proc-table").is_some());

    // Tree outline virtual window
    rt.update(|st, _| st.set_proc_view_mode(ProcessViewMode::Tree));
    rt.frame(0.016);
    assert!(rt.presented("monitor-proc-outline").is_some());
}

#[test]
fn virtual_viewport_lazily_materializes_large_services_ports_and_startup_tables() {
    use super::model::{MonitorPortItem, MonitorServiceItem, MonitorStartupItem};

    let mut state = demo_state(UiLocale::EnUs, true, false);
    state.services = (0..300)
        .map(|i| MonitorServiceItem {
            name: format!("svc-{i:03}"),
            display_name: format!("Service {i}"),
            status: if i % 2 == 0 {
                "running".to_owned()
            } else {
                "stopped".to_owned()
            },
            pid: if i % 2 == 0 { 2000 + i } else { 0 },
            start_type: "Auto".to_owned(),
            can_control: true,
        })
        .collect();
    state.ports = (0..250)
        .map(|i| MonitorPortItem {
            protocol: "TCP".to_owned(),
            local_addr: "127.0.0.1".to_owned(),
            local_port: 8000 + i as u16,
            remote_addr: "0.0.0.0".to_owned(),
            remote_port: 0,
            state: "LISTEN".to_owned(),
            pid: 3000 + i,
            creation_time_100ns: 100 + u64::from(i),
            process_name: format!("srv-{i}.exe"),
            is_protected: false,
        })
        .collect();
    state.startup_apps = (0..150)
        .map(|i| MonitorStartupItem {
            id: format!("app-{i:03}"),
            name: format!("Startup App {i}"),
            publisher: "Acme".to_owned(),
            source_label: "Registry".to_owned(),
            impact_label: "Low".to_owned(),
            impact_level: 0,
            command: format!("C:\\Apps\\app-{i}.exe"),
            enabled: i % 2 == 0,
            can_toggle: true,
        })
        .collect();

    let mut rt = Runtime::new(state, view, SIZE, Env::new(true, 1.0));

    // Services tab: only visible slice materialized (not row 250).
    rt.update(|st, _| st.active_tab = MonitorTab::Services);
    rt.frame(0.0);
    assert!(rt.presented("monitor-services-table").is_some());
    assert!(rt.presented("svc-row-0-svc-000").is_some());
    assert!(rt.presented("svc-row-250-svc-250").is_none());

    // Ports tab: only visible slice materialized (not row 200).
    rt.update(|st, _| st.active_tab = MonitorTab::Ports);
    rt.frame(0.008);
    assert!(rt.presented("monitor-ports-table").is_some());
    assert!(rt.presented("port-row-0-8000").is_some());
    assert!(rt.presented("port-row-200-8200").is_none());

    // Startup tab: only visible slice materialized (not row 120).
    rt.update(|st, _| st.active_tab = MonitorTab::Startup);
    rt.frame(0.016);
    assert!(rt.presented("monitor-startup-table").is_some());
    assert!(rt.presented("startup-row-0-app-000").is_some());
    assert!(rt.presented("startup-row-120-app-120").is_none());

    // Rapid wheel scrolling in Services tab mounts deep rows immediately (never blank spacer).
    rt.update(|st, _| st.active_tab = MonitorTab::Services);
    rt.frame(0.032);
    let (sx, sy) = rt
        .find("monitor-services-scroll")
        .expect("services scroll container");
    for _ in 0..24 {
        rt.wheel(sx, sy, -340.0);
        rt.frame(1.0 / 60.0);
    }
    for _ in 0..16 {
        rt.frame(1.0 / 60.0);
    }
    let any_deep_service = (180..300).any(|i| rt.presented(&format!("svc-row-{i}-svc-{i:03}")).is_some());
    assert!(
        any_deep_service,
        "expected deep service rows to mount immediately during rapid scrolling"
    );
}

#[test]
fn all_tabs_inspector_tabs_and_overlays_render_cleanly_in_three_themes() {
    let themes = [
        (false, false), // Light Liquid Glass
        (true, false),  // Dark Liquid Glass
        (true, true),   // Dark Reduce Transparency
        (false, true),  // Light Reduce Transparency
    ];

    for (dark, reduce_transparency) in themes {
        let state = demo_state(UiLocale::ZhCn, dark, reduce_transparency);
        let mut rt = Runtime::new(state, view, SIZE, Env::new(dark, 1.0));

        // 1. All 11 v2 tabs (Overview has zero process table; 5 hardware tabs mount right drawer)
        for tab in MonitorTab::ALL {
            rt.update(|st, _| {
                st.active_tab = tab;
                st.device_drawer_open = true;
            });
            rt.frame(0.0);
            assert!(rt.presented("monitor-window").is_some());
            assert!(rt.presented("monitor-sidebar-footer").is_some());
            if tab == MonitorTab::Overview {
                assert!(rt.presented("monitor-overview-content").is_some());
                assert!(rt.presented("monitor-proc-table").is_none());
            } else if tab.is_device_tab() {
                let drawer_key = format!("monitor-device-drawer-{}", tab.index());
                assert!(rt.presented(&drawer_key).is_some());
            }
        }
        rt.update(|st, _| st.tiled_sidebar = true);
        rt.frame(0.008);
        assert!(rt.presented("monitor-sidebar-footer").is_some());
        assert!(rt.presented("monitor-tab-0").is_some());
        assert!(rt.presented("monitor-tab-10").is_some());
        rt.update(|st, _| st.tiled_sidebar = false);

        // 2. Collapsible right device drawer toggle on CPU tab
        rt.update(|st, _| {
            st.active_tab = MonitorTab::Cpu;
            st.device_drawer_open = false;
        });
        rt.frame(0.016);
        let cpu_drawer_key = format!("monitor-device-drawer-{}", MonitorTab::Cpu.index());
        assert!(rt.presented(&cpu_drawer_key).is_none());
        rt.update(|st, _| st.device_drawer_open = true);
        rt.frame(0.020);
        assert!(rt.presented(&cpu_drawer_key).is_some());

        // 2b. Argus-style Takeover configuration modal
        rt.update(|st, _| st.takeover_modal_open = true);
        rt.frame(0.024);
        assert!(rt.presented("monitor-takeover-modal").is_some());
        assert!(rt.find("takeover-sw-admin").is_some());
        rt.update(|st, _| st.takeover_modal_open = false);

        // 3. All 6 inspector tabs (including deadlock warning & access note)
        rt.update(|st, _| {
            st.inspector.open = true;
            st.inspector.access = super::InspectorAccess::Restricted;
            st.inspector
                .wait_chains
                .push((999, "Deadlock cycle".to_owned(), true));
        });
        for insp_tab in MonitorInspectorTab::ALL {
            rt.update(|st, _| st.inspector.tab = insp_tab);
            rt.frame(0.032);
            assert!(rt.presented("monitor-inspector-panel").is_some());
            assert!(rt.presented("monitor-insp-authorize").is_some());
        }
        rt.update(|st, _| st.inspector.access = super::InspectorAccess::Protected);
        rt.frame(0.040);
        assert!(rt.find("monitor-insp-authorize").is_none());

        // 4. Right-click context menu + confirmation alert + status banner + interval popup
        rt.update(|st, _| {
            st.status_banner = Some(("已结束进程 PID 21572".to_owned(), false));
            st.open_interval_popup = true;
            st.context_menu = Some(MonitorContextMenuState {
                pid: 4120,
                creation_time_100ns: 1004,
                process_name: "Code.exe".to_owned(),
                x_dip: 360.0,
                y_dip: 220.0,
                is_protected: false,
                is_self: false,
                eco_qos: false,
                suspended: false,
                has_exe_path: true,
            });
            st.confirm_dialog = Some(MonitorConfirmDialog {
                pid: 4120,
                creation_time_100ns: 1004,
                process_name: "Code.exe".to_owned(),
                kill_tree: true,
                child_count: 3,
            });
        });
        rt.frame(0.048);
        let (banner_rect, _opacity) = rt
            .presented("monitor-status-banner")
            .expect("status banner presented");
        assert!(
            banner_rect[2] > banner_rect[3] * 2.5
                && banner_rect[2] >= 140.0
                && banner_rect[3] <= 60.0,
            "status banner must lay out horizontally without 1-char vertical wrap: rect={banner_rect:?}"
        );
        assert!(rt.presented("monitor-confirm-alert").is_some());
        assert!(rt.presented("monitor-proc-context-menu").is_some());
    }
}

#[test]
fn protected_and_self_processes_block_termination_while_normal_emits_confirm() {
    let emitted = Arc::new(Mutex::new(Vec::<MonitorAction>::new()));
    let sink = Arc::clone(&emitted);
    let mut state = demo_state(UiLocale::EnUs, true, false);
    state.on_action = Some(Arc::new(move |act| {
        sink.lock().unwrap_or_else(|e| e.into_inner()).push(act);
    }));

    // Protected System PID 4 cannot be terminated
    state.request_terminate(4, 1000, false);
    assert!(state.confirm_dialog.is_none());

    // Self PID 2210 cannot be terminated
    state.request_terminate(2210, 1003, false);
    assert!(state.confirm_dialog.is_none());

    // Normal process opens confirm dialog with descendant count
    state.request_terminate(4120, 1004, true);
    let dlg = state.confirm_dialog.as_ref().expect("confirm dialog");
    assert_eq!(dlg.pid, 4120);
    assert!(dlg.kill_tree);
    assert_eq!(dlg.child_count, 3);

    // Dismissing overlays unwinds in strict priority order
    assert!(state.dismiss_topmost_overlay());
    assert!(state.confirm_dialog.is_none());

    // With confirm_before_kill = false, emits directly
    state.confirm_before_kill = false;
    state.request_terminate(4120, 1004, false);
    let acts = emitted.lock().unwrap_or_else(|e| e.into_inner());
    assert!(matches!(
        acts.last(),
        Some(MonitorAction::ForceQuitProcess { pid: 4120, .. })
    ));
}

#[test]
fn monitor_drawer_white_interval_bottom_left_search_left_of_inspector_and_inspector_drags() {
    // 1. Light telemetry drawer background is pure #FFFFFF in both normal and RT modes.
    for rt in [false, true] {
        let pal = crate::colors::monitor_palette(false, rt);
        assert_eq!(pal.drawer_fill, rune::Color::WHITE);
    }

    // 2. Interval popup lives in bottom-left sidebar; search field sits left of Deep Inspector button.
    let mut state = demo_state(UiLocale::ZhCn, false, false);
    state.active_tab = MonitorTab::Cpu;
    state.inspector.open = true;
    let mut rt = Runtime::new(state, view, SIZE, Env::new(false, 1.0));
    rt.frame(0.0);

    let interval_rect = rt.presented("monitor-interval-popup").expect("interval popup").0;
    assert!(
        interval_rect[0] + interval_rect[2] <= 216.0,
        "interval popup must be inside left sidebar: {interval_rect:?}"
    );
    assert!(
        interval_rect[1] > SIZE.1 * 0.75,
        "interval popup must sit at bottom-left of sidebar: {interval_rect:?}"
    );

    let search_rect = rt.presented("monitor-toolbar-search").expect("search field").0;
    let actions_rect = rt.presented("monitor-tb-actions").expect("action buttons").0;
    assert!(
        search_rect[0] + search_rect[2] <= actions_rect[0],
        "search field must sit to the left of Deep Inspector button group: search={search_rect:?}, actions={actions_rect:?}"
    );

    // 3. Deep Inspector panel moves smoothly when dragged via its titlebar handle.
    let anchor_before = rt.presented("monitor-inspector-anchor").expect("inspector anchor").0;
    let (hx, hy) = rt.find("monitor-inspector-drag-handle").expect("drag handle");
    rt.pointer_down(hx, hy);
    rt.pointer_move(hx - 140.0, hy - 36.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(hx - 140.0, hy - 36.0);
    rt.frame(1.0 / 60.0);

    let anchor_after = rt.presented("monitor-inspector-anchor").expect("inspector anchor after").0;
    assert!(
        (anchor_after[0] - (anchor_before[0] - 140.0)).abs() < 2.0,
        "inspector X should move left by 140pt: before={anchor_before:?}, after={anchor_after:?}"
    );
    assert!(
        (anchor_after[1] - (anchor_before[1] - 36.0)).abs() < 2.0,
        "inspector Y should move up by 36pt: before={anchor_before:?}, after={anchor_after:?}"
    );
}

#[test]
fn idle_process_excluded_and_status_banner_gpu_snapshots_three_themes() {
    use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
    use std::fs::File;
    use std::io::BufWriter;

    let mut state = demo_state(UiLocale::ZhCn, false, false);
    let mut idle = state.processes[0].clone();
    idle.pid = 0;
    idle.name = "System Idle Process".to_owned();
    idle.cpu_percent = 81.0;
    state.processes.insert(0, idle);
    let visible = state.filtered_sorted_processes();
    assert!(
        visible.iter().all(|p| p.pid != 0 && !p.name.eq_ignore_ascii_case("System Idle Process")),
        "PID 0 / System Idle Process must never appear in filtered process list"
    );

    let Ok(out_dir) = std::env::var("SHELL_UI_SNAPSHOT_DIR") else {
        return;
    };
    let Some(gpu) = Gpu::test_headless() else {
        return;
    };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let out_path = std::path::PathBuf::from(out_dir);
    let _ = std::fs::create_dir_all(&out_path);

    for (tag, dark, reduce_transparency) in [
        ("light", false, false),
        ("dark", true, false),
        ("reduce_transparency", false, true),
    ] {
        let mut st = demo_state(UiLocale::ZhCn, dark, reduce_transparency);
        st.active_tab = MonitorTab::Processes;
        st.status_banner = Some(("已结束进程 PID 21572".to_owned(), false));
        let mut rt = Runtime::new(st, view, SIZE, Env::new(dark, 1.0));
        rt.frame(0.0);
        rt.frame(0.05);
        let (rect, _) = rt.presented("monitor-status-banner").expect("banner");
        assert!(
            rect[2] > rect[3] * 2.5 && rect[2] >= 140.0 && rect[3] <= 60.0,
            "{tag}: horizontal banner expected, got {rect:?}"
        );

        let target = Offscreen::new(&gpu.device, SIZE.0 as u32, SIZE.1 as u32);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let file = File::create(out_path.join(format!("monitor_banner_{tag}.png"))).expect("create png");
        let mut encoder = png::Encoder::new(BufWriter::new(file), SIZE.0 as u32, SIZE.1 as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().expect("hdr").write_image_data(&rgba).expect("data");
    }
}

#[test]
fn tree_mode_expands_by_default_tracks_collapses_search_and_cycles() {
    use super::process_table::test_flatten_visible_tree_rows;

    let mut state = demo_state(UiLocale::ZhCn, false, false);
    state.active_tab = MonitorTab::Processes;
    state.set_proc_view_mode(ProcessViewMode::Tree);
    state.processes = vec![
        MonitorProcessItem {
            pid: 100,
            parent_pid: 0,
            name: "explorer.exe".to_owned(),
            cpu_percent: 2.0,
            ..MonitorProcessItem::default()
        },
        MonitorProcessItem {
            pid: 101,
            parent_pid: 100,
            name: "chrome.exe".to_owned(),
            cpu_percent: 5.0,
            ..MonitorProcessItem::default()
        },
        MonitorProcessItem {
            pid: 102,
            parent_pid: 101,
            name: "chrome-renderer.exe".to_owned(),
            cpu_percent: 3.0,
            ..MonitorProcessItem::default()
        },
        // Simulated Windows PID-reuse cycle: 200 <-> 201
        MonitorProcessItem {
            pid: 200,
            parent_pid: 201,
            name: "cycle-a.exe".to_owned(),
            cpu_percent: 1.0,
            ..MonitorProcessItem::default()
        },
        MonitorProcessItem {
            pid: 201,
            parent_pid: 200,
            name: "cycle-b.exe".to_owned(),
            cpu_percent: 1.0,
            ..MonitorProcessItem::default()
        },
    ];

    // 1. Default expanded: all 5 processes visible, including PID-reuse cycle nodes.
    let visible = state.filtered_sorted_process_indices();
    let rows = test_flatten_visible_tree_rows(&state, &visible);
    assert_eq!(rows.len(), 5, "all processes including cycle nodes must appear by default");

    // 2. Collapsing root PID 100 hides its 2 descendants and reports descendant_count = 2.
    state.collapsed_pids.insert(100);
    let rows_collapsed = test_flatten_visible_tree_rows(&state, &visible);
    assert_eq!(rows_collapsed.len(), 3);
    let root_row = rows_collapsed
        .iter()
        .find(|r| r.0 == 100)
        .expect("root row");
    assert!(!root_row.3);
    assert_eq!(root_row.4, 2);

    // 3. Active search query auto-expands collapsed ancestors so matches are never hidden.
    state.search.text = "chrome-renderer".to_owned();
    let matched = state.filtered_sorted_process_indices();
    let rows_search = test_flatten_visible_tree_rows(&state, &matched);
    assert_eq!(rows_search.len(), 1);
    assert_eq!(rows_search[0].0, 102);

    // 4. Hardware tabs (CPU / Memory) always render the flat table even when tree_mode == true.
    state.search.text.clear();
    state.active_tab = MonitorTab::Cpu;
    let mut rt = Runtime::new(state, view, SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(
        rt.presented("monitor-proc-table").is_some(),
        "CPU tab must render flat process table even when tree_mode is enabled"
    );
    assert!(rt.presented("monitor-proc-outline").is_none());
}
