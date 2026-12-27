//! Regression tests for NanoIsland expand/collapse anti-flicker transitions and v3 14-island
//! modular split (Wireless Devices, Network & Proxy, IM Messages, Privacy Guard, AI Quota, AI Agents).

use rune::{Env, Runtime};
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiProviderKind, AiQuotaBar, AiQuotaEntry, ImAppKind,
    ImUnreadEntry,
};
use nano_i18n::UiLocale;
use feat_island::ui::copy::island_v2_page_title;
use feat_island::ui::{
    ISLAND_LEAVE_DELAY_SECS, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_DEVICES,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    IslandPhase, IslandShapeStyle, NanoIslandConfig, NanoIslandState, NanoIslandV2Config,
    nano_island_window_view,
};

#[test]
fn edge_notch_corner_radius_is_continuous_and_unified_shell_crossfades_without_empty_flash() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        ..Default::default()
    });
    s.v2 = NanoIslandV2Config::all_enabled();
    s.canvas_size_dip = s.fixed_canvas_size_dip();
    s.phase = IslandPhase::Expanded;

    // Sample corner radius across the entire 0.0 -> 1.0 transition, especially around 0.35.
    let mut prev_r: Option<f32> = None;
    for step in 0..=20 {
        let t = step as f32 / 20.0;
        s.expand_progress.snap(t);
        let rect = s.current_capsule_rect_dip(s.canvas_size_dip.0, s.canvas_size_dip.1);
        let r = s.capsule_corner_radius_dip(rect);
        if let Some(pr) = prev_r {
            assert!(
                (r - pr).abs() <= 1.2,
                "EdgeNotch corner radius jumped abruptly at t={t:.2}: {pr:.2} -> {r:.2}"
            );
        }
        prev_r = Some(r);
    }

    // At t = 0.35 midpoint, BOTH compact and expanded layers stay mounted inside one unified shell
    // so there is zero empty-shell flash frame.
    s.expand_progress.snap(0.35);
    let mut rt = Runtime::new(
        s,
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-primary-shell").is_some());
    assert!(rt.find("island-content-clip").is_some());
    assert!(rt.find("island-compact-layer").is_some());
    assert!(rt.find("island-expanded-layer").is_some());
}

#[test]
fn expanded_ui_hover_leave_uses_120ms_debounce_instead_of_immediate_collapse() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.toggle_expand();
    s.expand_grace_secs = 0.0;
    s.expand_progress.snap(1.0);
    assert_eq!(s.phase, IslandPhase::Expanded);

    // Leaving via declarative UI hover handler arms 120ms debounce rather than collapsing immediately.
    s.on_ui_hover_leave();
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert_eq!(s.leave_delay_secs, Some(ISLAND_LEAVE_DELAY_SECS));

    // Re-entering before 120ms cancels collapse with zero bounce flicker.
    let _ = s.step(0.05);
    assert_eq!(s.phase, IslandPhase::Expanded);
    s.on_pointer_enter();
    assert!(s.leave_delay_secs.is_none());
    let _ = s.step(0.20);
    assert_eq!(s.phase, IslandPhase::Expanded);

    // Staying outside past 120ms collapses cleanly.
    s.on_ui_hover_leave();
    let _ = s.step(ISLAND_LEAVE_DELAY_SECS + 0.02);
    assert_eq!(s.phase, IslandPhase::Compact);
}

#[test]
fn cohesive_v3_fourteen_page_split_renders_independent_islands_and_ai_quota_bars() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.locale = UiLocale::ZhCn;
    s.canvas_size_dip = (540.0, 340.0);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);

    let pages = s.available_page_ids();
    assert_eq!(pages.len(), 14, "all 14 dedicated v3 islands should be present: {pages:?}");
    for expected in [
        ISLAND_PAGE_DEVICES,
        ISLAND_PAGE_NETWORK,
        ISLAND_PAGE_MESSAGES,
        ISLAND_PAGE_PRIVACY,
        ISLAND_PAGE_AI_QUOTA,
        ISLAND_PAGE_AI_AGENTS,
    ] {
        assert!(pages.iter().any(|p| p == expected), "missing split island {expected}");
    }

    assert_eq!(island_v2_page_title(ISLAND_PAGE_DEVICES, UiLocale::ZhCn), "无线设备");
    assert_eq!(island_v2_page_title(ISLAND_PAGE_NETWORK, UiLocale::ZhCn), "网络与代理");
    assert_eq!(island_v2_page_title(ISLAND_PAGE_MESSAGES, UiLocale::ZhCn), "IM 消息");
    assert_eq!(island_v2_page_title(ISLAND_PAGE_PRIVACY, UiLocale::ZhCn), "隐私守护");
    assert_eq!(island_v2_page_title(ISLAND_PAGE_AI_QUOTA, UiLocale::ZhCn), "AI 额度");
    assert_eq!(island_v2_page_title(ISLAND_PAGE_AI_AGENTS, UiLocale::ZhCn), "Agent 看板");

    // Verify unified Antigravity 4-bar 2x2 grid renders cleanly on the dedicated AI Quota island.
    s.hub.ai.quotas.push(AiQuotaEntry {
        account_id: "auto:antigravity".into(),
        provider: AiProviderKind::Antigravity,
        label: "Antigravity".into(),
        accent_rgb: AiProviderKind::Antigravity.default_accent_rgb(),
        pin_on_resident_bar: true,
        primary_remaining_01: Some(0.84),
        primary_text: "5h 剩余 84%".into(),
        secondary_text: String::new(),
        reset_countdown_text: "3h".into(),
        quota_bars: vec![
            AiQuotaBar {
                label: "Gemini 5h".into(),
                remaining_01: 0.98,
                percent_text: "98%".into(),
                reset_countdown_text: "4h50m 重置".into(),
                accent_rgb: Some(AiProviderKind::Gemini.default_accent_rgb()),
            },
            AiQuotaBar {
                label: "Gemini 1 week".into(),
                remaining_01: 0.61,
                percent_text: "61%".into(),
                reset_countdown_text: "4d9h 重置".into(),
                accent_rgb: Some(AiProviderKind::Gemini.default_accent_rgb()),
            },
            AiQuotaBar {
                label: "Claude & GPT 5h".into(),
                remaining_01: 0.84,
                percent_text: "84%".into(),
                reset_countdown_text: "2h10m 重置".into(),
                accent_rgb: Some(AiProviderKind::Claude.default_accent_rgb()),
            },
            AiQuotaBar {
                label: "Claude & GPT 1 week".into(),
                remaining_01: 0.55,
                percent_text: "55%".into(),
                reset_countdown_text: "5d12h 重置".into(),
                accent_rgb: Some(AiProviderKind::Claude.default_accent_rgb()),
            },
        ],
        healthy: true,
        error_hint: None,
        updated_unix_secs: 0,
    });
    s.hub.ai.agents.push(AiAgentEntry {
        session_id: "agy-active".into(),
        kind: AiAgentKind::Antigravity,
        title: "Antigravity".into(),
        workspace_name: "NanoDock".into(),
        status: AiAgentStatus::Thinking,
        status_detail: "Running".into(),
        target_hwnd: 9999,
        updated_unix_secs: 0,
    });
    s.active_tab_widget_id = Some(ISLAND_PAGE_AI_QUOTA.to_owned());
    let mut ai_rt = Runtime::new(
        s.clone(),
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    ai_rt.frame(0.0);
    assert!(ai_rt.find("island-page-ai-quota").is_some());
    for bar_idx in 0..4 {
        assert!(
            ai_rt
                .find(&format!("island-ai-quota-bar-cell-{bar_idx}"))
                .is_some(),
            "missing unified Antigravity quota bar {bar_idx}"
        );
    }

    // Verify dedicated Agent Board renders agent card with one-click window focus button.
    let mut s_agents = s.clone();
    s_agents.active_tab_widget_id = Some(ISLAND_PAGE_AI_AGENTS.to_owned());
    let mut agents_rt = Runtime::new(
        s_agents,
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    agents_rt.frame(0.0);
    assert!(agents_rt.find("island-page-ai-agents").is_some());
    assert!(agents_rt.find("island-ai-agent-card-0").is_some());
    assert!(agents_rt.find("island-ai-agent-focus-0").is_some());

    // Verify dedicated Wireless Devices and Network & Proxy islands render independently.
    s.active_tab_widget_id = Some(ISLAND_PAGE_DEVICES.to_owned());
    let mut dev_rt = Runtime::new(
        s.clone(),
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    dev_rt.frame(0.0);
    assert!(dev_rt.find("island-page-devices").is_some());

    s.active_tab_widget_id = Some(ISLAND_PAGE_NETWORK.to_owned());
    let mut net_rt = Runtime::new(
        s.clone(),
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    net_rt.frame(0.0);
    assert!(net_rt.find("island-page-network").is_some());
    assert!(net_rt.find("island-network-cell-net").is_some());
    assert!(net_rt.find("island-network-cell-proxy").is_some());
    assert!(net_rt.find("island-network-speed-strip").is_some());

    // Verify dedicated IM Messages and Privacy Guard islands render independently.
    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-1".into(),
        app: ImAppKind::WeChat,
        account_label: "WeChat".into(),
        unread_count: 2,
        preview_text: None,
        target_hwnd: 0,
    });
    s.active_tab_widget_id = Some(ISLAND_PAGE_MESSAGES.to_owned());
    let mut msg_rt = Runtime::new(
        s.clone(),
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    msg_rt.frame(0.0);
    assert!(msg_rt.find("island-page-messages").is_some());
    assert!(msg_rt.find("island-im-row-0").is_some());

    s.active_tab_widget_id = Some(ISLAND_PAGE_PRIVACY.to_owned());
    let mut priv_rt = Runtime::new(
        s.clone(),
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    priv_rt.frame(0.0);
    assert!(priv_rt.find("island-page-privacy").is_some());

    // Verify Performance page no longer has a duplicate Net/Proxy subtab.
    s.active_tab_widget_id = Some(ISLAND_PAGE_PERFORMANCE.to_owned());
    let mut perf_rt = Runtime::new(
        s,
        nano_island_window_view,
        (540.0, 340.0),
        Env::new(true, 1.0),
    );
    perf_rt.frame(0.0);
    assert!(perf_rt.find("island-perf-tab-overview").is_some());
    assert!(perf_rt.find("island-perf-tab-procs").is_some());
    assert!(perf_rt.find("island-perf-tab-net").is_none());
}

#[test]
fn edge_notch_liquid_glass_matches_dock_frost_radius_pure_blur_and_dock_optics() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: feat_island::ui::IslandShapeStyle::EdgeNotch,
        style_mode: feat_island::ui::IslandStyleMode::LiquidGlass,
        ..NanoIslandConfig::default()
    });
    s.actually_flush = true;
    s.dark_mode = true;
    s.glass_tinted = true;
    s.blur_percent = 24;
    let spec_24 = feat_island::ui::build_liquid_bridge_spec(
        &s,
        [4.0, 0.0, 260.0, 34.0],
        [0.0; 4],
        0.0,
    );
    assert!(spec_24.dock_optics && spec_24.dock_tinted);
    assert!(spec_24.refract_strength >= 1.4 && spec_24.fill_rgba[3] <= 0.48);
    assert_eq!(spec_24.blur_mix, 1.0);
    assert!(
        (spec_24.frost_radius_pt() - shell_ui::surface_material::frost_radius_for_blur(24)).abs()
            < 1e-5,
        "EdgeNotch frost radius at 24% blur must match Dock (9.6 DIP), got {}",
        spec_24.frost_radius_pt()
    );

    s.glass_tinted = false;
    let spec_clear = feat_island::ui::build_liquid_bridge_spec(
        &s,
        [4.0, 0.0, 260.0, 34.0],
        [0.0; 4],
        0.0,
    );
    assert!(spec_clear.dock_optics && !spec_clear.dock_tinted);
    assert!(
        spec_clear.fill_rgba[3] < spec_24.fill_rgba[3],
        "Clear Liquid Glass must be lighter than Tinted ({} vs {})",
        spec_clear.fill_rgba[3],
        spec_24.fill_rgba[3]
    );
    s.glass_tinted = true;

    s.blur_percent = 80;
    let spec_80 = feat_island::ui::build_liquid_bridge_spec(
        &s,
        [4.0, 0.0, 260.0, 34.0],
        [0.0; 4],
        0.0,
    );
    assert_eq!(spec_80.blur_mix, 1.0);
    assert!(
        (spec_80.frost_radius_pt() - shell_ui::surface_material::frost_radius_for_blur(80)).abs()
            < 1e-5
    );

    s.blur_percent = 0;
    let spec_0 = feat_island::ui::build_liquid_bridge_spec(
        &s,
        [4.0, 0.0, 260.0, 34.0],
        [0.0; 4],
        0.0,
    );
    assert_eq!(spec_0.blur_mix, 0.0);
    assert_eq!(spec_0.frost_radius_pt(), 0.0);
}
