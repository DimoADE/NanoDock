//! Verifies NanoIsland expanded pages render beyond legacy 3/4-item scroll truncation caps.

use rune::{Env, Mods, Runtime, WheelEvent};
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiProviderKind, AiQuotaEntry, ClipboardItem,
    ClipboardKind, ImAppKind, ImUnreadEntry, ListeningPortEntry, MailSummary, ShelfFileEntry,
    TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};
use shell_ui::island::{
    ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DEVICES,
    ISLAND_PAGE_MAIL, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF,
    IslandExpandTrigger, IslandPhase, NanoIslandConfig, NanoIslandState, NanoIslandV2Config,
    nano_island_window_view,
};

#[test]
fn nano_island_expanded_pages_render_past_legacy_scroll_caps() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.canvas_size_dip = (520.0, 340.0);

    s.hub.shelf.files = (0..8)
        .map(|i| ShelfFileEntry {
            id: format!("f{i}"),
            path: format!("C:\\tmp\\file-{i}.txt"),
            display_name: format!("file-{i}.txt"),
            extension: "txt".into(),
            is_dir: false,
            is_image: false,
            size_bytes: 1024,
            added_unix_secs: 0,
        })
        .collect();
    s.hub.shelf.clipboard_items = (0..10)
        .map(|i| ClipboardItem {
            id: format!("c{i}"),
            kind: ClipboardKind::Text,
            preview: format!("clip-{i}"),
            payload: format!("clip-{i}"),
            source_app: "App".into(),
            pinned: false,
            captured_unix_secs: 0,
        })
        .collect();
    s.hub.ai.quotas = (0..7)
        .map(|i| AiQuotaEntry {
            account_id: format!("q{i}"),
            provider: AiProviderKind::Claude,
            label: format!("Quota {i}"),
            accent_rgb: [99, 102, 241],
            pin_on_resident_bar: false,
            primary_remaining_01: Some(0.5),
            primary_text: "50%".into(),
            secondary_text: "Weekly".into(),
            reset_countdown_text: "2h".into(),
            quota_bars: Vec::new(),
            healthy: true,
            error_hint: None,
            updated_unix_secs: 0,
        })
        .collect();
    s.hub.ai.agents = (0..6)
        .map(|i| AiAgentEntry {
            session_id: format!("a{i}"),
            kind: AiAgentKind::ClaudeCode,
            title: format!("Agent {i}"),
            workspace_name: "NanoDock".into(),
            status: AiAgentStatus::Thinking,
            status_detail: "Working".into(),
            target_hwnd: 0,
            updated_unix_secs: 0,
        })
        .collect();
    s.hub.devices.wireless_devices = (0..6)
        .map(|i| WirelessDeviceEntry {
            device_id: format!("d{i}"),
            name: format!("Device {i}"),
            category: "Mouse".into(),
            transport: WirelessTransport::Bluetooth,
            connected: true,
            battery_percent: Some(80),
            low_battery: false,
            pin_on_resident_bar: false,
        })
        .collect();
    s.hub.devices.im_unreads = (0..6)
        .map(|i| ImUnreadEntry {
            id: format!("im{i}"),
            app: ImAppKind::WeChat,
            account_label: format!("Chat {i}"),
            unread_count: 1,
            target_hwnd: 0,
            preview_text: None,
        })
        .collect();
    s.hub.perf.top_processes = (0..6)
        .map(|i| TopProcessEntry {
            pid: 100 + i,
            name: format!("proc-{i}.exe"),
            cpu_percent: 5.0,
            memory_mb: 128,
        })
        .collect();
    s.hub.perf.dev_ports = (0..6)
        .map(|i| ListeningPortEntry {
            protocol: "TCP".into(),
            port: 3000 + i as u16,
            pid: 200 + i,
            process_name: format!("srv-{i}"),
        })
        .collect();
    s.hub.mail.messages = (0..8)
        .map(|i| MailSummary {
            mail_id: format!("m{i}"),
            account_id: "acc".into(),
            account_label: "Mail".into(),
            uid: i,
            sender: format!("Sender {i}"),
            subject: format!("Subject {i}"),
            snippet: String::new(),
            received_unix_secs: 0,
            unread: true,
            in_trash: false,
            otp_code: None,
            has_calendar_invite: false,
            invite_ignored: false,
        })
        .collect();

    let render_page = |mut st: NanoIslandState, page: &str, setup: fn(&mut NanoIslandState)| {
        st.active_tab_widget_id = Some(page.to_owned());
        setup(&mut st);
        let mut rt = Runtime::new(st, nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    };

    let rt = render_page(s.clone(), ISLAND_PAGE_SHELF, |_| {});
    assert!(rt.find("island-shelf-card-7").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_CLIPBOARD, |_| {});
    assert!(rt.find("island-clip-row-9").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_AI_QUOTA, |_| {});
    assert!(rt.find("island-ai-quota-row-6").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_AI_AGENTS, |_| {});
    assert!(rt.find("island-ai-agent-card-5").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_DEVICES, |_| {});
    assert!(rt.find("island-wireless-card-5").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_MESSAGES, |_| {});
    assert!(rt.find("island-im-row-5").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_PERFORMANCE, |st| st.hub.perf.active_subtab = 1);
    assert!(rt.find("island-perf-proc-5").is_some());
    assert!(rt.find("island-perf-port-5").is_some());

    let rt = render_page(s, ISLAND_PAGE_MAIL, |_| {});
    assert!(rt.find("island-mail-row-7").is_some());
}

#[test]
fn list_island_wheel_scrolls_list_while_non_list_zones_and_toggle_gate_page_flip() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    assert!(
        !s.config.wheel_switch_enabled,
        "wheel page switching must be disabled by default"
    );
    s.v2 = NanoIslandV2Config::all_enabled();
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.canvas_size_dip = (520.0, 340.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_CLIPBOARD.to_owned());
    s.hub.shelf.clipboard_items = (0..14)
        .map(|i| ClipboardItem {
            id: format!("c{i}"),
            kind: ClipboardKind::Text,
            preview: format!("clipboard-entry-{i}"),
            payload: format!("clipboard-entry-{i}"),
            source_app: "Editor".into(),
            pinned: false,
            captured_unix_secs: 0,
        })
        .collect();

    let mut rt = Runtime::new(s, nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
    rt.frame(0.0);

    let (scroll_x, scroll_y) = rt.find("island-clip-scroll").expect("clipboard scroll viewport");
    let (top_bar_x, top_bar_y) = rt.find("island-clip-top-bar").expect("clipboard top bar");
    let (hdr_x, hdr_y) = rt.find("island-expanded-header").expect("expanded header");
    let (dots_x, dots_y) = rt.find("island-pagination-dots").expect("pagination dots");
    let before_top = rt.find("island-clip-row-0").expect("first clip row").1;

    // --- Part A: Default (wheel_switch_enabled = false) ---
    // 1. Plain vertical wheel inside the clipboard list scrolls the list and never flips.
    rt.wheel_xy(scroll_x, scroll_y, 0.0, -80.0);
    for _ in 0..12 {
        rt.frame(0.016);
    }
    assert_eq!(rt.state.active_page_id(), ISLAND_PAGE_CLIPBOARD);
    let after_top = rt.find("island-clip-row-0").expect("first clip row after scroll").1;
    assert!(
        after_top < before_top - 4.0,
        "clipboard list must still scroll when wheel_switch_enabled is false: before={before_top}, after={after_top}"
    );

    // 2. When wheel_switch_enabled is false, wheel over top bar / header / dots / Shift+wheel never flips.
    for (x, y) in [(top_bar_x, top_bar_y), (hdr_x, hdr_y), (dots_x, dots_y)] {
        rt.frame(0.35);
        rt.wheel_xy(x, y, 0.0, -40.0);
        rt.frame(0.016);
        assert_eq!(
            rt.state.active_page_id(),
            ISLAND_PAGE_CLIPBOARD,
            "wheel switching disabled must block page flip at ({x}, {y})"
        );
    }
    rt.frame(0.35);
    let shift_mods = Mods {
        shift: true,
        ..Mods::default()
    };
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(scroll_x, scroll_y).mods(shift_mods));
    rt.frame(0.016);
    assert_eq!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "Shift+wheel must not flip when wheel_switch_enabled is false"
    );

    // --- Part B: Enabled (wheel_switch_enabled = true) ---
    rt.state.config.wheel_switch_enabled = true;
    rt.frame(0.35);

    // 3. Plain vertical wheel INSIDE the scroll list still scrolls the list and does NOT flip.
    let mid_top = rt.find("island-clip-row-0").expect("clip row before second scroll").1;
    rt.wheel_xy(scroll_x, scroll_y, 0.0, -80.0);
    for _ in 0..12 {
        rt.frame(0.016);
    }
    assert_eq!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "vertical wheel inside clipboard scroll list must scroll instead of flipping even when wheel switching is enabled"
    );
    let mid_after = rt.find("island-clip-row-0").expect("clip row after second scroll").1;
    assert!(
        mid_after < mid_top - 2.0,
        "clipboard scroll list must keep scrolling when wheel switching is enabled: before={mid_top}, after={mid_after}"
    );

    // 4. Vertical wheel OUTSIDE the list (top toolbar inside the list page body!) flips pages!
    rt.frame(0.35);
    rt.wheel_xy(top_bar_x, top_bar_y, 0.0, -40.0);
    rt.frame(0.016);
    assert_ne!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "wheel over non-list top toolbar inside a list page must flip pages when enabled"
    );

    // 5. Vertical wheel on the expanded header flips pages cleanly.
    rt.state.active_tab_widget_id = Some(ISLAND_PAGE_CLIPBOARD.to_owned());
    rt.frame(0.35);
    rt.wheel_xy(hdr_x, hdr_y, 0.0, -40.0);
    rt.frame(0.016);
    assert_ne!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "wheel over expanded header must flip to the next island page when enabled"
    );

    // 6. Shift + wheel and horizontal wheel over the list body flip pages when enabled.
    rt.state.active_tab_widget_id = Some(ISLAND_PAGE_CLIPBOARD.to_owned());
    rt.frame(0.35);
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(scroll_x, scroll_y).mods(shift_mods));
    rt.frame(0.016);
    assert_ne!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "Shift + wheel over list body must flip island pages when enabled"
    );

    rt.state.active_tab_widget_id = Some(ISLAND_PAGE_CLIPBOARD.to_owned());
    rt.frame(0.35);
    rt.wheel_xy(scroll_x, scroll_y, -40.0, 0.0);
    rt.frame(0.016);
    assert_ne!(
        rt.state.active_page_id(),
        ISLAND_PAGE_CLIPBOARD,
        "horizontal wheel over list body must flip island pages when enabled"
    );

    // 7. Plain vertical wheel on non-list Hardware Overview flips pages when enabled.
    rt.state.active_tab_widget_id = Some(ISLAND_PAGE_PERFORMANCE.to_owned());
    rt.state.hub.perf.active_subtab = 0;
    rt.frame(0.35);
    assert!(!rt.state.active_page_has_scroll_list());
    rt.wheel_xy(scroll_x, scroll_y, 0.0, -40.0);
    rt.frame(0.016);
    assert_ne!(rt.state.active_page_id(), ISLAND_PAGE_PERFORMANCE);
}

#[test]
fn ai_quota_page_hides_unfound_local_agents() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.canvas_size_dip = (520.0, 340.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_AI_QUOTA.to_owned());

    s.hub.ai.quotas = vec![
        AiQuotaEntry {
            account_id: "auto:antigravity".into(),
            provider: AiProviderKind::Antigravity,
            label: "Antigravity".into(),
            accent_rgb: [99, 102, 241],
            pin_on_resident_bar: true,
            primary_remaining_01: Some(0.92),
            primary_text: "5h 剩余 92%".into(),
            secondary_text: String::new(),
            reset_countdown_text: "3h".into(),
            quota_bars: Vec::new(),
            healthy: true,
            error_hint: None,
            updated_unix_secs: 100,
        },
        AiQuotaEntry {
            account_id: "auto:claude:local".into(),
            provider: AiProviderKind::Claude,
            label: "Claude 本地".into(),
            accent_rgb: [217, 119, 87],
            pin_on_resident_bar: false,
            primary_remaining_01: None,
            primary_text: "未检测到本地缓存".into(),
            secondary_text: String::new(),
            reset_countdown_text: String::new(),
            quota_bars: Vec::new(),
            healthy: false,
            error_hint: Some("未找到本机 Claude Desktop / Claude Code 只读用量缓存".into()),
            updated_unix_secs: 100,
        },
    ];

    let mut rt = Runtime::new(s.clone(), nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("island-ai-quota-row-0").is_some());
    assert!(
        rt.find("island-ai-quota-row-1").is_none(),
        "missing local agent entry must not be rendered on the AI Quota page"
    );

    // When all entries are unfound local agents, show the clean empty state.
    s.hub.ai.quotas.remove(0);
    let mut rt_empty = Runtime::new(s, nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
    rt_empty.frame(0.0);
    assert!(rt_empty.find("island-ai-quotas-empty").is_some());
}

#[test]
fn hardware_overview_renders_four_nanomonitor_units_without_separators() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.canvas_size_dip = (520.0, 340.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_PERFORMANCE.to_owned());
    s.hub.perf.active_subtab = 0;
    s.hub.perf.cpu_percent = 28.0;
    s.hub.perf.cpu_kernel_percent = 6.0;
    s.hub.perf.cpu_history = vec![20.0, 24.0, 28.0];
    s.hub.perf.cpu_kernel_history = vec![4.0, 5.0, 6.0];
    s.hub.perf.mem_used_bytes = 16 * 1024 * 1024 * 1024;
    s.hub.perf.mem_total_bytes = 32 * 1024 * 1024 * 1024;
    s.hub.perf.mem_history = vec![48.0, 49.0, 50.0];
    s.hub.perf.gpu_percent = 18.0;
    s.hub.perf.gpu_history = vec![12.0, 15.0, 18.0];
    s.hub.perf.disk_read_bps = 40 * 1024 * 1024;
    s.hub.perf.disk_write_bps = 12 * 1024 * 1024;
    s.hub.perf.disk_read_history = vec![20.0, 30.0, 40.0];
    s.hub.perf.disk_write_history = vec![5.0, 8.0, 12.0];

    let mut rt = Runtime::new(s, nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for key in [
        "island-perf-overview",
        "island-perf-cpu",
        "island-perf-cpu-spark",
        "island-perf-mem",
        "island-perf-mem-spark",
        "island-perf-mem-bar",
        "island-perf-gpu",
        "island-perf-gpu-spark",
        "island-perf-disk",
        "island-perf-disk-spark",
    ] {
        assert!(rt.find(key).is_some(), "missing NanoMonitor overview unit element {key}");
    }
}

#[test]
fn three_phase_morph_animation_preserves_unified_shell_overshoot_and_zero_fps_settle() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        expand_trigger: IslandExpandTrigger::ClickOnly,
        ..NanoIslandConfig::default()
    });
    s.v2 = NanoIslandV2Config::all_enabled();
    s.canvas_size_dip = s.fixed_canvas_size_dip();
    s.phase = IslandPhase::HiddenEdge;
    s.edge_reveal.snap(0.0);
    s.expand_progress.snap(0.0);

    // Wake HiddenEdge -> Compact and confirm elastic spring animates smoothly without sudden cut.
    assert!(s.wake_from_edge_proximity());
    let mut saw_reveal_overshoot = false;
    let mut mid_reveal_rect = None;
    for i in 0..180 {
        let step = s.step(1.0 / 60.0);
        if i == 3 {
            mid_reveal_rect = Some(s.current_capsule_rect_dip(s.canvas_size_dip.0, s.canvas_size_dip.1));
        }
        if s.edge_reveal.value() > 1.002 {
            saw_reveal_overshoot = true;
        }
        if !step.needs_frame {
            break;
        }
    }
    assert!(saw_reveal_overshoot, "HiddenEdge -> Compact should exhibit gentle Apple spring overshoot");
    assert!(mid_reveal_rect.is_some());

    // Expand Compact -> Expanded and confirm subtle overshoot + smooth settle to 0 FPS.
    s.toggle_expand();
    let (exp_w, _) = s.expanded_size_dip();
    let mut max_w = 0.0_f32;
    let mut settled = false;
    for _ in 0..240 {
        let step = s.step(1.0 / 60.0);
        let rect = s.current_capsule_rect_dip(s.canvas_size_dip.0, s.canvas_size_dip.1);
        max_w = max_w.max(rect[2]);
        if !step.needs_frame {
            settled = true;
            break;
        }
    }
    assert!(settled, "Expanded spring must settle cleanly to 0 FPS");
    assert!(
        max_w > exp_w + 1.0 && max_w <= s.canvas_size_dip.0,
        "Compact -> Expanded should allow gentle elastic overshoot within canvas: max_w={max_w}, exp_w={exp_w}"
    );
}
