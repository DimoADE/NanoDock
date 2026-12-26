//! Unit tests for NanoIsland v2 elastic compact bar, 8-second overflow rotation, Daozai IM
//! side-wing geometry, and full-card detached windows (`460×268`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::tests::sample_widget_tree;
use super::*;

#[test]
fn detached_handoff_fallback_timeout_and_zero_double_dispatch() {
    let count = Arc::new(AtomicUsize::new(0));
    let count_cb = Arc::clone(&count);
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.canvas_size_dip = s.fixed_canvas_size_dip();
    s.callbacks.on_detach_module = Some(Arc::new(move |_, _| {
        count_cb.fetch_add(1, Ordering::SeqCst);
    }));

    let anchor = s.current_capsule_rect_dip(s.canvas_size_dip.0, s.canvas_size_dip.1);
    s.start_animated_detach(
        "weather_air".into(),
        anchor,
        [anchor[0] + 10.0, anchor[1] + 140.0],
        (ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP),
    );
    for _ in 0..240 {
        let _ = s.step(1.0 / 60.0);
        if count.load(Ordering::SeqCst) > 0 {
            break;
        }
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let held = s.bridge_drag.as_ref().expect("held during handoff");
    assert!(held.is_awaiting_handoff());
    let spec = build_liquid_bridge_spec(&s, anchor, held.rendered_detached_rect_dip(), held.gap_dip);
    assert_eq!(spec.smooth_k_pt, 0.0, "held pill must have smooth_k == 0.0");

    assert!(!s.complete_detached_handoff("other_widget"));
    assert!(s.bridge_drag.is_some());

    let res = s.step(ISLAND_DETACH_HANDOFF_TIMEOUT_SECS + 0.02);
    assert!(res.structure_changed);
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.bridge_drag.is_none());
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn detached_card_window_padding_deadzone_drag_and_stable_hidden_bridge_dom() {
    use std::sync::Mutex;

    let phases: Arc<Mutex<Vec<IslandDragPhase>>> = Arc::new(Mutex::new(Vec::new()));
    let phases_cb = Arc::clone(&phases);

    let mut det = DetachedIslandState::new("focus_pomodoro", "Focus");
    det.blur_percent = 85;
    det.tree = Some(sample_widget_tree());
    det.callbacks.on_drag_phase = Some(Arc::new(move |_, ph, _| {
        phases_cb.lock().unwrap().push(ph);
    }));

    let (w, h) = det.size_dip();
    let (win_w, win_h) = det.window_size_dip();
    assert!((win_w - (w + ISLAND_DETACHED_SHADOW_PAD_DIP * 2.0)).abs() < 1e-3);
    assert!((win_h - (h + ISLAND_DETACHED_SHADOW_PAD_DIP * 2.0)).abs() < 1e-3);

    let mut rt = rune::Runtime::new(
        det,
        detached_island_window_view,
        (win_w, win_h),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("detached-island-card-focus_pomodoro").is_some());
    assert!(rt.find("detached-island-content-focus_pomodoro").is_some());

    let cx = ISLAND_DETACHED_SHADOW_PAD_DIP + w * 0.5;
    let cy = ISLAND_DETACHED_SHADOW_PAD_DIP + h * 0.65;
    rt.pointer_down(cx, cy);
    rt.pointer_move(cx + 1.5, cy + 1.0);
    rt.pointer_up(cx + 1.5, cy + 1.0);
    rt.frame(0.016);
    assert!(phases.lock().unwrap().is_empty());

    rt.pointer_down(cx, cy);
    rt.pointer_move(cx + 10.0, cy + 12.0);
    rt.update(|st, _| st.hidden_for_bridge = true);
    rt.frame(0.032);
    assert!(
        rt.find("detached-island-card-focus_pomodoro").is_some()
            && rt.find("detached-island-content-focus_pomodoro").is_some(),
        "hidden_for_bridge must preserve exact DOM root & card keys"
    );
    rt.pointer_move(cx + 22.0, cy + 20.0);
    rt.pointer_up(cx + 22.0, cy + 20.0);
    rt.frame(0.048);

    assert_eq!(
        *phases.lock().unwrap(),
        vec![
            IslandDragPhase::Down,
            IslandDragPhase::Move,
            IslandDragPhase::Move,
            IslandDragPhase::Up,
        ]
    );
}

#[test]
fn elastic_compact_width_grows_shrinks_respects_safe_width_and_lyric_takeover() {
    use shell_island_core::{AiQuotaEntry, WirelessDeviceEntry, WirelessTransport};

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.v2.show_resident_performance = false;
    s.hub.clock_text = "14:28".into();
    s.sync_compact_width_target(true);

    let w_clock = desired_compact_width_dip(&s);
    assert!((w_clock - 140.0).abs() < 1e-3, "expected 140 DIP floor, got {w_clock}");

    s.hub.weather_text = "22°".into();
    s.hub.focus_remaining_text = "24:59".into();
    s.hub.ai.quotas.push(AiQuotaEntry {
        account_id: "claude".into(),
        provider: shell_island_core::AiProviderKind::Claude,
        label: "Claude".into(),
        accent_rgb: [217, 119, 87],
        pin_on_resident_bar: true,
        primary_remaining_01: Some(0.85),
        primary_text: "85%".into(),
        secondary_text: String::new(),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: 0,
    });
    s.hub.devices.wireless_devices.push(WirelessDeviceEntry {
        device_id: "airpods".into(),
        name: "AirPods".into(),
        category: "audio".into(),
        transport: WirelessTransport::Bluetooth,
        battery_percent: Some(92),
        connected: true,
        low_battery: false,
        pin_on_resident_bar: true,
    });
    s.media = Some(IslandMediaActivity {
        playing: true,
        title: "Midnight City".into(),
        lyric_line: "Waiting in a car, waiting for a ride in the dark".into(),
        ..Default::default()
    });
    let w_multi = desired_compact_width_dip(&s);
    assert!(
        w_multi > w_clock + 60.0 && w_multi <= ISLAND_COMPACT_MAX_W_DIP,
        "multi-slot width {w_multi} should exceed single-slot {w_clock}"
    );

    s.menubar_safe_width_dip = Some(190.0);
    assert!((desired_compact_width_dip(&s) - 190.0).abs() < 1e-3);
    s.menubar_safe_width_dip = None;

    s.v2.resident_lyric_takeover = true;
    let w_lyric = desired_compact_width_dip(&s);
    assert!(
        (290.0..=320.0).contains(&w_lyric),
        "lyric takeover width should be ~300 DIP, got {w_lyric}"
    );
    let visible = resident_bar::select_visible_horizontal_slots(&s, w_lyric);
    assert_eq!(visible, vec![shell_island_core::IslandResidentKind::MediaLyric]);

    s.v2.resident_lyric_takeover = false;
    s.media = None;
    let mut anim_frames = 0usize;
    for _ in 0..180 {
        let step = s.step(1.0 / 60.0);
        if step.needs_frame {
            anim_frames += 1;
        } else {
            break;
        }
    }
    assert!(anim_frames > 0, "compact_width_spring must animate on target change");
    let settled = s.step(1.0 / 60.0);
    assert!(!settled.needs_frame);
    assert!((s.compact_size_dip().0 - desired_compact_width_dip(&s)).abs() < 0.5);
}

#[test]
fn resident_overflow_rotation_advances_epoch_at_8s_with_zero_fps_idle() {
    use shell_island_core::{
        AiQuotaEntry, LiveActivityEntry, LiveActivityKind, WirelessDeviceEntry, WirelessTransport,
    };

    let mut s = NanoIslandState::new(NanoIslandConfig {
        dock_mode: IslandDockMode::TopMenubarFusion,
        ..Default::default()
    });
    s.v2 = NanoIslandV2Config::all_enabled();
    s.menubar_safe_width_dip = Some(170.0);
    s.hub.clock_text = "14:28".into();
    s.hub.weather_text = "22°".into();
    s.hub.focus_remaining_text = "24:59".into();
    s.hub.perf.cpu_percent = 36.0;
    s.hub.live_activities.push(LiveActivityEntry {
        task_id: "zip-1".into(),
        kind: LiveActivityKind::Archive,
        title: "Zip".into(),
        detail: String::new(),
        progress_01: 0.45,
        cancellable: true,
    });
    s.hub.ai.quotas.push(AiQuotaEntry {
        account_id: "claude".into(),
        provider: shell_island_core::AiProviderKind::Claude,
        label: "Claude".into(),
        accent_rgb: [217, 119, 87],
        pin_on_resident_bar: true,
        primary_remaining_01: Some(0.8),
        primary_text: "80%".into(),
        secondary_text: String::new(),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: 0,
    });
    s.hub.devices.wireless_devices.push(WirelessDeviceEntry {
        device_id: "bt-1".into(),
        name: "AirPods".into(),
        category: "audio".into(),
        transport: WirelessTransport::Bluetooth,
        battery_percent: Some(80),
        connected: true,
        low_battery: false,
        pin_on_resident_bar: true,
    });
    s.sync_compact_width_target(true);
    assert!(resident_bar_has_overflow(&s, 170.0));

    let page0 = resident_bar::select_visible_horizontal_slots(&s, 170.0);
    let armed = s.step(0.0);
    assert!(!armed.needs_frame, "overflow rotation must stay strictly 0-FPS idle");
    assert_eq!(armed.next_wake_secs, Some(ISLAND_RESIDENT_ROTATE_SECS));
    assert_eq!(s.resident_rotation_epoch, 0);

    let mid = s.step(3.0);
    assert!(!mid.needs_frame);
    let rem = mid.next_wake_secs.expect("pending rotation wake");
    assert!((rem - 5.0).abs() < 1e-3, "expected 5.0s remaining, got {rem}");
    assert_eq!(s.resident_rotation_epoch, 0);

    let rotated = s.step(5.05);
    assert!(rotated.structure_changed);
    assert!(rotated.needs_frame, "rotation triggers brief 200ms micro-lift fade");
    assert_eq!(s.resident_rotation_epoch, 1);
    let page1 = resident_bar::select_visible_horizontal_slots(&s, 170.0);
    assert_ne!(page0, page1, "overflow rotation must cycle to next slot page");

    let settled = s.step(0.25);
    assert!(!settled.needs_frame, "micro-lift settles back to strict 0-FPS idle");
    assert!(settled.next_wake_secs.is_some());
}

#[test]
fn im_side_wing_geometry_compact_expanded_right_align_and_suppression() {
    use shell_island_core::{ImAppKind, ImUnreadEntry};

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    let (cw, ch) = s.fixed_canvas_size_dip();
    assert!(s.im_wing_rect_dip(cw, ch).is_none());

    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-1".into(),
        app: ImAppKind::WeChat,
        account_label: "WeChat".into(),
        unread_count: 5,
        preview_text: Some("Hi".into()),
        target_hwnd: 1,
    });
    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "fs-1".into(),
        app: ImAppKind::Feishu,
        account_label: "Feishu".into(),
        unread_count: 2,
        preview_text: None,
        target_hwnd: 2,
    });
    assert_eq!(total_im_unread(&s), 7);
    assert_eq!(unread_im_apps(&s).len(), 2);

    let cap_c = s.current_capsule_rect_dip(cw, ch);
    let wing_c = s.im_wing_rect_dip(cw, ch).expect("compact IM side-wing");
    assert!((wing_c[0] - (cap_c[0] + cap_c[2] + ISLAND_IM_WING_GAP_DIP)).abs() < 1e-3);
    assert!(wing_c[0] + wing_c[2] <= cw + 1e-3);

    s.config.horizontal_align = IslandAlign::Right;
    let cap_r = s.current_capsule_rect_dip(cw, ch);
    let wing_r = s.im_wing_rect_dip(cw, ch).expect("left-flank compact IM side-wing");
    assert!((wing_r[0] + wing_r[2] + ISLAND_IM_WING_GAP_DIP - cap_r[0]).abs() < 1e-3);
    assert!(wing_r[0] >= 0.0);

    s.config.horizontal_align = IslandAlign::Center;
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    let cap_e = s.current_capsule_rect_dip(cw, ch);
    let wing_e = s.im_wing_rect_dip(cw, ch).expect("expanded IM side-wing");
    assert!((wing_e[2] - ISLAND_IM_WING_EXPANDED_W_DIP).abs() < 1e-3);
    assert!((wing_e[0] - (cap_e[0] + cap_e[2] + ISLAND_IM_WING_GAP_DIP)).abs() < 1e-3);
    assert!((wing_e[1] - (cap_e[1] + 22.0)).abs() < 1e-3);
    assert!(wing_e[0] + wing_e[2] <= cw + 1e-3);

    s.canvas_size_dip = (cw, ch);
    let mut rt = rune::Runtime::new(
        s.clone(),
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-im-side-wing").is_some());

    s.v2.show_im_side_wing = false;
    assert!(s.im_wing_rect_dip(cw, ch).is_none());
    s.v2.show_im_side_wing = true;
    s.phase = IslandPhase::HiddenEdge;
    assert!(s.im_wing_rect_dip(cw, ch).is_none());
}

#[test]
fn detached_full_card_460x268_renders_interactive_pages_and_full_card_helper() {
    let mut det = DetachedIslandState::new(ISLAND_PAGE_AI_QUOTA, "AI Quota");
    det.scale_percent = 80;
    assert_eq!(det.size_dip(), (460.0, 268.0));
    assert_eq!(ISLAND_DETACHED_W_DIP, 460.0);
    assert_eq!(ISLAND_DETACHED_H_DIP, 268.0);

    let (win_w, win_h) = det.window_size_dip();
    let mut rt = rune::Runtime::new(
        det,
        detached_island_window_view,
        (win_w, win_h),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(
        rt.find("island-page-ai-quota").is_some(),
        "detached built-in page must render full interactive page body"
    );

    rt.update(|st, _| {
        st.dispatch_hub_action(shell_island_core::IslandAction::Daily(
            shell_island_core::DailyAction::SetCalendarViewMode(1),
        ));
    });
    assert_eq!(rt.state.hub.daily.calendar_view_mode, 1);

    let mut island = NanoIslandState::new(NanoIslandConfig::default());
    island.v2 = NanoIslandV2Config::all_enabled();
    for page_id in [
        ISLAND_PAGE_MEDIA,
        ISLAND_PAGE_CALENDAR,
        ISLAND_PAGE_TODOS,
        ISLAND_PAGE_HEALTH,
        ISLAND_PAGE_SHELF,
        ISLAND_PAGE_CLIPBOARD,
        ISLAND_PAGE_MAIL,
        ISLAND_PAGE_AI_QUOTA,
        ISLAND_PAGE_AI_AGENTS,
        ISLAND_PAGE_PERFORMANCE,
        ISLAND_PAGE_DEVICES,
        ISLAND_PAGE_NETWORK,
        ISLAND_PAGE_MESSAGES,
        ISLAND_PAGE_PRIVACY,
    ] {
        let _ = render_island_full_card(&island, page_id, 460.0);
    }
}

#[test]
fn im_app_icon_rgba_populates_cache_and_renders_in_island_wing_and_messages_page() {
    use shell_island_core::{ImAppKind, ImUnreadEntry};

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);

    let invalid = shell_ui::RgbaImage {
        width: 2,
        height: 2,
        rgba: vec![255; 4],
    };
    assert!(!s.set_im_app_icon_rgba(ImAppKind::WeChat, &invalid));
    assert!(s.im_app_icons.is_empty());

    let valid = shell_ui::RgbaImage::new(4, 4, vec![255u8; 4 * 4 * 4]).expect("valid 4x4 rgba");
    assert!(s.set_im_app_icon_rgba(ImAppKind::WeChat, &valid));
    assert!(s.im_app_icons.contains_key(&ImAppKind::WeChat));

    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-real".into(),
        app: ImAppKind::WeChat,
        account_label: "Work".into(),
        unread_count: 3,
        preview_text: Some("See you at 3pm".into()),
        target_hwnd: 42,
    });
    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "fs-brand".into(),
        app: ImAppKind::Feishu,
        account_label: "Design".into(),
        unread_count: 1,
        preview_text: Some("Figma updated".into()),
        target_hwnd: 43,
    });

    // Compact wing with mixed real icon (WeChat) + vector brand fallback (Feishu), and clicking
    // an individual IM app icon dispatches `SenseAction::FocusImApp` directly.
    let actions = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let actions_cb = std::sync::Arc::clone(&actions);
    s.callbacks.on_hub_action = Some(std::sync::Arc::new(move |act| {
        actions_cb.lock().expect("actions").push(act);
    }));
    let mut rt = rune::Runtime::new(
        s.clone(),
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-im-side-wing").is_some());
    assert!(rt.find("island-im-wing-icon-0").is_some());
    assert!(rt.find("island-im-wing-icon-1").is_some());
    rt.click("island-im-wing-icon-0");
    rt.frame(0.0);
    assert!(actions.lock().expect("actions").contains(
        &shell_island_core::IslandAction::Sense(shell_island_core::SenseAction::FocusImApp {
            app: ImAppKind::WeChat,
            hwnd: 42,
        })
    ));

    // Expanded messages page + expanded vertical wing render cleanly and clicking an app icon opens it.
    actions.lock().expect("actions").clear();
    let mut expanded = s;
    expanded.active_tab_widget_id = Some(ISLAND_PAGE_MESSAGES.to_owned());
    expanded.phase = IslandPhase::Expanded;
    expanded.expand_progress.snap(1.0);
    let mut rt_exp = rune::Runtime::new(
        expanded,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt_exp.frame(0.0);
    assert!(rt_exp.find("island-im-side-wing").is_some());
    assert!(rt_exp.find("island-im-row-0").is_some());
    assert!(rt_exp.find("island-im-row-1").is_some());
    assert!(rt_exp.find("island-im-wing-app-1").is_some());
    rt_exp.click("island-im-wing-app-1");
    rt_exp.frame(0.0);
    assert!(actions.lock().expect("actions").contains(
        &shell_island_core::IslandAction::Sense(shell_island_core::SenseAction::FocusImApp {
            app: ImAppKind::Feishu,
            hwnd: 43,
        })
    ));
}

#[test]
fn ai_agent_done_alert_floats_outside_without_focus_button_and_supports_swipe_or_hover_dismiss() {
    use shell_island_core::{IslandAction, IslandAlertBanner, IslandAlertKind};
    use std::sync::{Arc, Mutex};

    let sample_alert = || IslandAlertBanner {
        id: "agent-done-42".into(),
        kind: IslandAlertKind::AiAgentDone,
        title: "Claude Code 已完成".into(),
        body: "NanoDock · 已完成代码修改与验证".into(),
        action_label: Some("回到页面".into()),
        action_payload: Some("focus_hwnd:98765".into()),
        ttl_secs: 10,
    };

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.hub.active_alert = Some(sample_alert());

    // 1. Compact phase: floating below compact pill, no "回到页面" / "切回窗口" action button.
    let cap_compact = s.current_capsule_rect_dip(cw, ch);
    let rect_compact = s
        .alert_banner_rect_dip(cw, ch)
        .expect("AiAgentDone must render externally in Compact phase");
    assert!(
        rect_compact[1] >= cap_compact[1] + cap_compact[3],
        "floating alert must sit below compact pill: cap={cap_compact:?} alert={rect_compact:?}"
    );
    assert!(rect_compact[1] + rect_compact[3] <= ch);

    let mut rt_compact = rune::Runtime::new(
        s.clone(),
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt_compact.frame(0.0);
    assert!(rt_compact.find("island-piercing-alert-wrap").is_some());
    assert!(rt_compact.find("island-alert-floating-host").is_some());
    assert!(
        rt_compact.find("island-alert-action-btn").is_none(),
        "AiAgentDone must never show the focus/return button"
    );
    assert!(rt_compact.find("island-alert-dismiss").is_some());

    // 2. Expanded phase: MUST NOT embed inside expanded card; stays floating outside below card.
    let mut expanded = s.clone();
    expanded.active_tab_widget_id = Some(ISLAND_PAGE_AI.to_owned());
    expanded.phase = IslandPhase::Expanded;
    expanded.expand_progress.snap(1.0);
    let cap_exp = expanded.current_capsule_rect_dip(cw, ch);
    let rect_exp = expanded
        .alert_banner_rect_dip(cw, ch)
        .expect("AiAgentDone must stay floating externally in Expanded phase");
    assert!(
        rect_exp[1] >= cap_exp[1] + cap_exp[3],
        "floating alert must sit outside below expanded card: cap={cap_exp:?} alert={rect_exp:?}"
    );
    assert!(
        rect_exp[1] + rect_exp[3] <= ch,
        "fixed canvas must provide headroom for floating alert below expanded card (ch={ch})"
    );
    let mut rt_exp = rune::Runtime::new(
        expanded,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt_exp.frame(0.0);
    assert!(rt_exp.find("island-piercing-alert-wrap").is_some());
    assert!(rt_exp.find("island-alert-action-btn").is_none());
    assert!(rt_exp.find("island-alert-dismiss").is_some());

    // 3. Swipe drag < threshold snaps back without dismissing; swipe left/right >= threshold dismisses.
    for swipe_dx in [-72.0_f32, 72.0_f32] {
        let actions: Arc<Mutex<Vec<IslandAction>>> = Arc::new(Mutex::new(Vec::new()));
        let actions_cb = Arc::clone(&actions);
        let mut swipe_state = s.clone();
        swipe_state.callbacks.on_hub_action = Some(Arc::new(move |act| {
            actions_cb.lock().expect("lock").push(act);
        }));
        let mut rt = rune::Runtime::new(
            swipe_state,
            nano_island_window_view,
            (cw, ch),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (cx, cy) = rt.find("island-alert-floating-host").expect("floating host");

        // Short drag (20 DIP) rebounds smoothly back to 0 via alert_drag_spring without dismissing.
        rt.pointer_down(cx, cy);
        rt.pointer_move(cx + 20.0, cy);
        rt.pointer_up(cx + 20.0, cy);
        rt.frame(0.016);
        assert!(rt.state.hub.active_alert.is_some());
        assert_eq!(rt.state.alert_drag_spring.target(), 0.0);
        for _ in 0..60 {
            if !rt.state.step(1.0 / 60.0).needs_frame {
                break;
            }
        }
        assert!(rt.state.alert_drag_offset_x.abs() < 0.1);

        // Full left/right swipe dismisses cleanly.
        rt.pointer_down(cx, cy);
        rt.pointer_move(cx + swipe_dx, cy);
        rt.pointer_up(cx + swipe_dx, cy);
        rt.frame(0.032);
        assert!(rt.state.hub.active_alert.is_none());
        let recorded = actions.lock().expect("lock");
        assert!(
            recorded
                .iter()
                .any(|a| matches!(a, IslandAction::DismissAlert(id) if id == "agent-done-42")),
            "swipe dx={swipe_dx} must dispatch DismissAlert"
        );
    }

    // 4. Hover reveals top-right close button and clicking it dismisses the alert.
    let actions: Arc<Mutex<Vec<IslandAction>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_cb = Arc::clone(&actions);
    let mut hover_state = s;
    hover_state.callbacks.on_hub_action = Some(Arc::new(move |act| {
        actions_cb.lock().expect("lock").push(act);
    }));
    let mut rt_hover = rune::Runtime::new(
        hover_state,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt_hover.frame(0.0);
    let (hx, hy) = rt_hover
        .find("island-alert-floating-host")
        .expect("floating host");
    rt_hover.pointer_move(hx, hy);
    rt_hover.frame(0.016);
    assert!(rt_hover.state.alert_hovered, "hovering floating alert must set alert_hovered");
    let (dx, dy) = rt_hover
        .find("island-alert-dismiss")
        .expect("corner dismiss button");
    assert!(
        dx > hx + 40.0 && dy < hy,
        "dismiss button must sit in the top-right corner of the floating banner: host=({hx},{hy}) btn=({dx},{dy})"
    );
    rt_hover.click("island-alert-dismiss");
    rt_hover.frame(0.032);
    assert!(rt_hover.state.hub.active_alert.is_none());
    let recorded = actions.lock().expect("lock");
    assert!(
        recorded
            .iter()
            .any(|a| matches!(a, IslandAction::DismissAlert(id) if id == "agent-done-42"))
    );
}

#[test]
fn v3_fourteen_islands_order_filters_desk_hub_and_expands_legacy_keys() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.v2.page_order = vec![
        ISLAND_PAGE_MEDIA.into(),
        "desk_hub".into(),
        ISLAND_PAGE_DAILY.into(),
        ISLAND_PAGE_SHELF_CLIP.into(),
        ISLAND_PAGE_MAIL.into(),
        ISLAND_PAGE_AI.into(),
        ISLAND_PAGE_PERFORMANCE.into(),
        ISLAND_PAGE_DEVICES.into(),
        ISLAND_PAGE_MESSAGES.into(),
    ];
    s.mounted_cards.push(IslandPluginCard {
        widget_id: "desk_hub".into(),
        title: "Media Hub".into(),
        summary: String::new(),
        accent_rgb: [255, 55, 95],
        tree_compact: None,
        tree_expanded: None,
        tree_vertical: None,
        tree_detached: None,
    });

    let pages = s.available_page_ids();
    assert!(!pages.iter().any(|p| p == "desk_hub"), "desk_hub must be strictly filtered");
    assert_eq!(
        pages,
        vec![
            ISLAND_PAGE_MEDIA,
            ISLAND_PAGE_CALENDAR,
            ISLAND_PAGE_TODOS,
            ISLAND_PAGE_HEALTH,
            ISLAND_PAGE_SHELF,
            ISLAND_PAGE_CLIPBOARD,
            ISLAND_PAGE_MAIL,
            ISLAND_PAGE_AI_QUOTA,
            ISLAND_PAGE_AI_AGENTS,
            ISLAND_PAGE_PERFORMANCE,
            ISLAND_PAGE_DEVICES,
            ISLAND_PAGE_NETWORK,
            ISLAND_PAGE_MESSAGES,
            ISLAND_PAGE_PRIVACY,
        ]
    );

    s.v2.enable_todos = false;
    s.v2.enable_privacy = false;
    let trimmed = s.available_page_ids();
    assert_eq!(trimmed.len(), 12);
    assert!(!trimmed.iter().any(|p| p == ISLAND_PAGE_TODOS));
    assert!(!trimmed.iter().any(|p| p == ISLAND_PAGE_PRIVACY));
}

#[test]
fn v3_figure2_media_split_lyrics_offset_volume_and_collapsed_single_line_mode() {
    use shell_island_core::IslandAction;
    use std::sync::{Arc, Mutex};

    let actions: Arc<Mutex<Vec<IslandAction>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_cb = Arc::clone(&actions);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.hub.clock_text = "09:41".into();
    s.media = Some(IslandMediaActivity {
        playing: true,
        title: "愿每一个认真生活的人".into(),
        artist: "The Lanterns".into(),
        lyric_prev_line: "慢慢走过这段时光".into(),
        lyric_line: "愿每个认真生活的人都能找到属于自己的光".into(),
        lyric_next_line: "愿风带你去远方".into(),
        lyric_has_synced: true,
        progress_01: 0.28,
        elapsed_secs: 66,
        duration_secs: 239,
        volume_01: 0.72,
        muted: false,
        source_label: "QQ 音乐".into(),
        audio_levels: [0.5, 0.8, 0.6, 0.7],
        ..Default::default()
    });
    s.callbacks.on_hub_action = Some(Arc::new(move |act| {
        actions_cb.lock().expect("lock").push(act);
    }));
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_MEDIA.into());

    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    // Default Media view renders single-column with a clickable single-line lyric below cover & title.
    assert!(rt.find("island-media-left-pane").is_some());
    assert!(rt.find("island-media-inline-lyric").is_some());
    assert!(rt.find("island-media-right-lyrics").is_none());
    assert!(rt.find("island-media-v2-lyric-text").is_some());
    assert!(rt.find("island-media-v2-seek-hit").is_some());
    assert!(rt.find("island-media-v2-lyrics-toggle").is_some());
    assert!(rt.find("island-media-v2-island-lyrics").is_some());
    assert!(rt.find("island-media-v2-volume-btn").is_some());

    // Clicking the single-line lyric switches to the left-right split lyrics view.
    rt.click("island-media-inline-lyric");
    rt.frame(0.016);
    assert!(rt.state.show_lyrics_panel);
    assert!(rt.find("island-media-right-lyrics").is_some());
    assert!(rt.find("island-media-v2-lyrics-stage").is_some());

    // Toggle inline volume bar open & offset +0.5s & toggle island lyrics.
    rt.click("island-media-v2-volume-btn");
    rt.click("island-media-lyric-offset-plus");
    rt.click("island-media-v2-island-lyrics");
    rt.frame(0.016);
    assert!(rt.state.media_volume_open);
    assert!(rt.find("island-media-inline-volume").is_some());
    assert_eq!(rt.state.config.media_lyric_offset_ms, 500);
    assert!(rt.state.v2.resident_lyric_takeover);

    // Clicking the split lyrics stage returns to single-line mode.
    rt.click("island-media-v2-lyrics-stage");
    rt.frame(0.016);
    assert!(!rt.state.show_lyrics_panel);
    assert!(rt.find("island-media-inline-lyric").is_some());
    assert!(rt.find("island-media-right-lyrics").is_none());

    // Collapse into Figure 2 single-line island lyrics capsule.
    rt.update(|st, _| {
        st.phase = IslandPhase::Compact;
        st.expand_progress.snap(0.0);
        st.sync_compact_width_target(true);
    });
    rt.frame(0.032);
    assert!(rt.find("island-slot-media-lyric-takeover").is_some());
    assert!(rt.find("island-lyric-takeover-art").is_some());
    assert!(rt.find("island-lyric-takeover-play-pause").is_some());
    assert!(rt.find("island-lyric-spectrum-dots").is_some());

    let recorded = actions.lock().expect("lock");
    assert!(recorded.iter().any(|a| matches!(a, IslandAction::MediaAdjustLyricOffsetMs(500))));
    assert!(recorded.iter().any(|a| matches!(a, IslandAction::MediaToggleIslandLyrics)));
}

#[test]
fn v3_todos_calendar_draft_and_mail_otp_split_render_cleanly() {
    use shell_island_core::{MailSummary, OtpCard};

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.hub.mail.otp_enabled = true;
    s.hub.mail.active_otp = Some(OtpCard {
        mail_id: "m1".into(),
        account_id: "a1".into(),
        code: "482910".into(),
        sender: "GitHub".into(),
        subject: "Verify".into(),
        received_unix_secs: 0,
        auto_hide_remaining_secs: 55,
        masked: false,
    });
    s.hub.mail.messages.push(MailSummary {
        mail_id: "m1".into(),
        account_id: "a1".into(),
        account_label: "Work".into(),
        uid: 1,
        sender: "GitHub".into(),
        subject: "Your verification code".into(),
        snippet: "482910".into(),
        received_unix_secs: 0,
        unread: true,
        in_trash: false,
        otp_code: Some("482910".into()),
        has_calendar_invite: false,
        invite_ignored: false,
    });
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);

    // Mail OTP split layout
    s.active_tab_widget_id = Some(ISLAND_PAGE_MAIL.into());
    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-mail-otp-split").is_some());
    assert!(rt.find("island-mail-otp-card").is_some());

    // Todos top-bottom layout + real TextEdit input
    rt.update(|st, _| st.active_tab_widget_id = Some(ISLAND_PAGE_TODOS.into()));
    rt.frame(0.016);
    assert!(rt.find("island-page-todos").is_some());
    assert!(rt.find("island-todos-summary-bar").is_some());
    assert!(rt.find("island-todos-left-summary").is_none());
    assert!(rt.find("island-todos-draft-input").is_some());

    // Calendar month view -> click date -> optimistic switch to agenda view with quick-add input
    rt.update(|st, _| {
        st.active_tab_widget_id = Some(ISLAND_PAGE_CALENDAR.into());
        st.hub.daily.selected_year = 2026;
        st.hub.daily.selected_month = 12;
        st.hub.daily.selected_day = 1;
        st.hub.daily.calendar_view_mode = 0;
    });
    rt.frame(0.032);
    assert!(rt.find("island-page-calendar").is_some());
    assert!(rt.find("island-daily-calendar-tab").is_some());
    assert!(rt.find("island-cal-day-15").is_some());
    assert!(rt.find("island-cal-draft-input").is_none());

    rt.click("island-cal-day-15");
    rt.frame(0.048);
    assert_eq!(rt.state.hub.daily.selected_day, 15);
    assert_eq!(rt.state.hub.daily.calendar_view_mode, 1);
    assert!(rt.find("island-daily-agenda-view").is_some());
    assert!(rt.find("island-cal-agenda-overview").is_some());
    assert!(rt.find("island-cal-draft-input").is_some());

    rt.click("island-cal-back-to-month");
    rt.frame(0.064);
    assert_eq!(rt.state.hub.daily.calendar_view_mode, 0);
    assert!(rt.find("island-daily-calendar-tab").is_some());

    // Health progress ring
    rt.update(|st, _| st.active_tab_widget_id = Some(ISLAND_PAGE_HEALTH.into()));
    rt.frame(0.080);
    assert!(rt.find("island-page-health").is_some());
    assert!(rt.find("island-health-water-ring").is_some());
}

#[test]
fn v3_network_core_info_grid_compact_speed_strip_and_frameless_perf_render_cleanly() {
    use shell_island_core::NetworkProxySummary;

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.hub.perf.down_kbps = 14_848.0;
    s.hub.perf.up_kbps = 2_355.0;
    s.hub.perf.proxy = NetworkProxySummary {
        tun_active: true,
        proxy_label: "mihomo-tun".into(),
        exit_region: "TUN".into(),
        latency_ms: Some(42),
        network_name: "Studio-5G".into(),
        public_ip: "203.0.113.42".into(),
        ip_location: "日本 · 东京".into(),
    };
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.active_tab_widget_id = Some(ISLAND_PAGE_NETWORK.into());

    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-page-network").is_some());
    assert!(rt.find("island-network-info-grid").is_some());
    assert!(rt.find("island-network-cell-net").is_some());
    assert!(rt.find("island-network-cell-proxy").is_some());
    assert!(rt.find("island-network-cell-rtt").is_some());
    assert!(rt.find("island-network-cell-ip").is_some());
    assert!(rt.find("island-network-speed-strip").is_some());
    assert!(rt.find("island-network-speed-cards").is_none());

    // Frameless 2x2 sys_perf overview
    rt.update(|st, _| st.active_tab_widget_id = Some(ISLAND_PAGE_PERFORMANCE.into()));
    rt.frame(0.016);
    assert!(rt.find("island-perf-overview").is_some());
    assert!(rt.find("island-perf-cpu").is_some());
    assert!(rt.find("island-perf-gpu").is_some());
    assert!(rt.find("island-perf-mem").is_some());
    assert!(rt.find("island-perf-disk").is_some());
}

#[test]
fn capsule_expand_spring_runs_live_only_on_intermediate_non_boundary_frames() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::Capsule,
        ..Default::default()
    });
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);
    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Expanded);

    let mut live_only_frames = 0u32;
    let mut rebuild_frames = 0u32;
    for _ in 0..90 {
        let res = s.step(1.0 / 120.0);
        if res.needs_frame {
            if res.structure_changed {
                rebuild_frames += 1;
            } else {
                live_only_frames += 1;
            }
        } else {
            break;
        }
    }
    assert!(
        live_only_frames > rebuild_frames,
        "most intermediate expand frames should use live_only (live_only={live_only_frames}, rebuild={rebuild_frames})"
    );
}

#[test]
fn full_motion_upgrade_dual_axis_page_turn_sweep_accent_fft_and_drag_settle_to_zero_fps() {
    use shell_island_core::{ImAppKind, ImUnreadEntry, IslandAlertBanner, IslandAlertKind};

    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::Capsule,
        ..Default::default()
    });
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);

    // 1. Dual-axis async expand: width responds crisply ahead of softer height, and collapse is critically damped.
    s.toggle_expand();
    let _ = s.step(0.06);
    assert!(
        s.expand_progress.value() > s.expand_height_progress.value(),
        "width spring ({}) should lead softer height spring ({}) during opening",
        s.expand_progress.value(),
        s.expand_height_progress.value()
    );
    for _ in 0..100 {
        if !s.step(1.0 / 60.0).needs_frame {
            break;
        }
    }
    assert!((s.expand_progress.value() - 1.0).abs() < 1e-3);
    assert!((s.expand_height_progress.value() - 1.0).abs() < 1e-3);

    // 2. Directional page turn with anti-ghosting header + elastic pagination dot springs.
    let first_page = s.active_page_id();
    assert!(s.step_page(1));
    assert!(s.fx.page_turn.is_active());
    let _ = s.step(0.04);
    assert!(s.fx.page_turn.outgoing_title_opacity() > 0.0);
    assert_eq!(s.fx.page_turn.incoming_title_opacity(), 0.0);
    let _ = s.step(0.12);
    assert_eq!(s.fx.page_turn.outgoing_title_opacity(), 0.0);
    assert!(s.fx.page_turn.incoming_title_opacity() > 0.0);
    // Mid-flight reversal back to previous page remains smooth and renders cleanly.
    assert!(s.step_page(-1));
    assert_eq!(s.active_page_id(), first_page);
    let _ = nano_island_view(&s);
    for _ in 0..40 {
        if !s.step(1.0 / 60.0).needs_frame {
            break;
        }
    }
    assert!(!s.fx.page_turn.is_active());

    // 3. Critically damped collapse never overshoots below 0.
    s.collapse();
    for _ in 0..60 {
        let _ = s.step(1.0 / 60.0);
        assert!(s.expand_progress.value() >= -1e-4);
        assert!(s.expand_height_progress.value() >= -1e-4);
    }

    // 4. Edge Sweep Light + smooth album accent crossfade + alert entrance reveal.
    let mut hub = demo_island_hub_snapshot(nano_i18n::UiLocale::ZhCn);
    hub.album_accent_rgb = Some([255, 40, 40]);
    hub.active_alert = Some(IslandAlertBanner {
        id: "sweep-1".into(),
        kind: IslandAlertKind::OtpVerification,
        title: "GitHub".into(),
        body: "123456".into(),
        action_label: Some("Copy".into()),
        action_payload: Some("123456".into()),
        ttl_secs: 15,
    });
    hub.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-motion".into(),
        app: ImAppKind::WeChat,
        account_label: "WeChat".into(),
        unread_count: 2,
        preview_text: Some("Hi".into()),
        target_hwnd: 1,
    });
    s.set_hub_snapshot(hub.clone());
    assert!(s.fx.edge_sweep.is_active());
    assert_eq!(s.alert_reveal.value(), 0.0);
    let _ = s.step(0.15);
    assert!(s.alert_reveal.value() > 0.2);
    let _ = nano_island_view(&s);
    // Switch album accent to blue and verify smooth intermediate RGB blend.
    hub.album_accent_rgb = Some([40, 80, 255]);
    s.set_hub_snapshot(hub);
    let _ = s.step(0.12);
    let mid_rgb = s.fx.accent_fade.current_rgb(None).expect("blended accent");
    assert!(mid_rgb[0] > 40 && mid_rgb[0] < 255 && mid_rgb[2] > 40 && mid_rgb[2] < 255);

    // 5. Lyric line advance triggers micro-lift fade, and FFT filter tracks live levels smoothly.
    let mut m = IslandMediaActivity {
        playing: true,
        title: "Track".into(),
        lyric_line: "Line A".into(),
        ..Default::default()
    };
    s.set_media(Some(m.clone()));
    m.lyric_line = "Line B".into();
    s.set_media(Some(m));
    assert!(s.fx.lyric_fade.is_animating());
    assert!(s.set_live_audio_levels(Some([0.9, 0.7, 0.5, 0.3])));
    assert!(s.set_live_audio_levels(Some([0.1, 0.1, 0.1, 0.1])));
    let filtered = s.fx.fft_filter.levels([0.0; 4]);
    assert!(filtered[0] > 0.1 && filtered[0] < 0.9, "FFT decay should be smooth: {filtered:?}");

    // 6. Main-island drag pickup lift + arrival squish.
    let rest_rect = s.current_capsule_rect_dip(cw, ch);
    s.set_main_dragging(true);
    let _ = s.step(0.08);
    let lifted_rect = s.current_capsule_rect_dip(cw, ch);
    assert!(lifted_rect[2] > rest_rect[2] && lifted_rect[3] > rest_rect[3]);
    s.set_main_dragging(false);
    let _ = s.step(0.02);
    assert!(s.fx.drag_physics.is_animating());

    // 7. Everything settles back to strict 0-FPS idle once media/alert clear.
    s.set_media(None);
    s.set_live_audio_levels(None);
    s.hub.active_alert = None;
    for _ in 0..180 {
        if !s.step(1.0 / 60.0).needs_frame {
            break;
        }
    }
    let idle = s.step(1.0 / 60.0);
    assert!(!idle.needs_frame, "all motion extras must settle strictly to 0 FPS");
}

#[test]
fn resident_pet_face_renders_on_left_and_reacts_to_moods_poke_and_blink() {
    use shell_island_core::IslandResidentKind;

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    s.hub.clock_text = "14:28".into();
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);

    // Pet appears first (leftmost) in compact resident bar.
    let visible = resident_bar::select_visible_horizontal_slots(&s, cw);
    assert_eq!(visible.first(), Some(&IslandResidentKind::Pet));

    // Curious on hover, Music when playing, Focused on timer, Worried on privacy/high CPU, Happy on poke.
    s.pointer_inside = true;
    let _ = s.step(0.05);
    assert_eq!(s.fx.pet.mood, PetMood::Curious);

    s.pointer_inside = false;
    s.set_media(Some(IslandMediaActivity {
        playing: true,
        title: "Groove".into(),
        ..Default::default()
    }));
    let _ = s.step(0.05);
    assert_eq!(s.fx.pet.mood, PetMood::Music);
    let _ = nano_island_view(&s);

    s.set_media(None);
    s.hub.focus_remaining_text = "24:00".into();
    let _ = s.step(0.05);
    assert_eq!(s.fx.pet.mood, PetMood::Focused);

    s.hub.perf.cpu_percent = 92.0;
    let _ = s.step(0.05);
    assert_eq!(s.fx.pet.mood, PetMood::Worried);

    // Poking triggers Happy smile + blush and renders cleanly via Rune runtime.
    s.poke_pet_face();
    let _ = s.step(0.05);
    assert_eq!(s.fx.pet.mood, PetMood::Happy);
    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-slot-pet").is_some());
    assert!(rt.find("island-pet-smile-l").is_some());
    assert!(rt.find("island-pet-blush-l").is_some());
}

#[test]
fn edge_sweep_light_uses_wall_clock_cooldown_across_zero_fps_idle() {
    use std::time::Duration;
    use shell_island_core::{IslandAlertBanner, IslandAlertKind};
    use super::motion_effects::EdgeSweepLight;

    let mut sweep = EdgeSweepLight::default();
    let make_alert = |id: &str| IslandAlertBanner {
        id: id.into(),
        kind: IslandAlertKind::OtpVerification,
        title: "OTP".into(),
        body: "123456".into(),
        action_label: None,
        action_payload: None,
        ttl_secs: 15,
    };

    let a1 = make_alert("alert-1");
    sweep.observe_snapshot(Some(&a1), 0, None, false);
    assert!(sweep.is_active());
    assert!((sweep.strength() - 1.0).abs() < 1e-4);

    // Rapid follow-up within 6 s is attenuated to 45%.
    let a2 = make_alert("alert-2");
    sweep.observe_snapshot(Some(&a2), 0, None, false);
    assert!((sweep.strength() - 0.45).abs() < 1e-4);

    // After > 6 s wall-clock idle (with ZERO step() calls), full 100% strength recovers.
    sweep.backdate_last_trigger(Duration::from_secs(7));
    let a3 = make_alert("alert-3");
    sweep.observe_snapshot(Some(&a3), 0, None, false);
    assert!(
        (sweep.strength() - 1.0).abs() < 1e-4,
        "after 6 s wall-clock idle, sweep strength must recover to 1.0, got {}",
        sweep.strength()
    );
}

#[test]
fn liquid_glass_bridge_spec_preserves_snell_refraction_and_tinted_vs_clear() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::TopMenubarFusion,
        horizontal_align: IslandAlign::Center,
        style_mode: IslandStyleMode::LiquidGlass,
        ..Default::default()
    });
    s.actually_flush = true;
    s.dark_mode = true;
    s.glass_tinted = true;
    s.blur_percent = 25;
    let lg_tinted = build_liquid_bridge_spec(&s, [4.0, 0.0, 260.0, 44.0], [0.0; 4], 0.0);
    assert!(
        lg_tinted.refract_strength >= 1.4 && lg_tinted.fill_rgba[3] <= 0.48,
        "Liquid Glass EdgeNotch/Bridge must preserve crisp Snell lens refraction (fill_a={}, refract={})",
        lg_tinted.fill_rgba[3],
        lg_tinted.refract_strength
    );
    s.glass_tinted = false;
    let lg_clear = build_liquid_bridge_spec(&s, [4.0, 0.0, 260.0, 44.0], [0.0; 4], 0.0);
    assert!(
        lg_clear.fill_rgba[3] < lg_tinted.fill_rgba[3],
        "Clear Liquid Glass must be lighter than Tinted ({} vs {})",
        lg_clear.fill_rgba[3],
        lg_tinted.fill_rgba[3]
    );
}

#[test]
fn file_drag_auto_expands_shelf_only_when_enabled_and_handles_leave_vs_drop() {
    let cfg = NanoIslandConfig {
        // Even with ClickOnly expand trigger, dragging a file must auto-expand the Shelf.
        expand_trigger: IslandExpandTrigger::ClickOnly,
        ..Default::default()
    };
    let mut s = NanoIslandState::new(cfg);
    s.v2 = NanoIslandV2Config::all_enabled();
    s.active_tab_widget_id = Some(ISLAND_PAGE_MEDIA.into());
    s.system_hud = Some(IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title: "Volume".into(),
        level_01: Some(0.5),
        detail: "50%".into(),
        expires_in_secs: 3.0,
    });
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);

    // 1. Disabled Shelf (even with Clipboard enabled) must NOT expand on file drag.
    s.v2.enable_shelf = false;
    s.v2.enable_clipboard = true;
    assert!(!s.begin_file_drag_to_shelf());
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(!s.file_drag_hovering);

    // 2. Enabled Shelf: DragEnter switches directly to `__shelf__`, expands, and renders Shelf
    //    (bypassing transient HUD) with drop-hover highlight.
    s.v2.enable_shelf = true;
    assert!(s.begin_file_drag_to_shelf());
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert_eq!(s.active_page_id(), ISLAND_PAGE_SHELF);
    assert!(s.file_drag_hovering);

    // Spurious hover-leave / focus-loss while OLE drag is active must NOT collapse.
    assert!(!s.collapse_from_external_focus_loss());
    assert!(!s.sync_external_cursor_presence(false, 1.0));
    s.on_ui_hover_leave();
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert!((s.expand_progress.target - 1.0).abs() < 1e-4);
    for _ in 0..45 {
        let _ = s.step(1.0 / 60.0);
    }

    // Render check: empty Shelf displays drop-target state, and non-empty Shelf displays banner.
    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-page-shelf").is_some());
    assert!(rt.find("island-shelf-empty").is_some());

    rt.update(|st, _| {
        st.hub.shelf.files.push(shell_island_core::ShelfFileEntry {
            id: "f1".into(),
            path: "C:\\demo.txt".into(),
            display_name: "demo.txt".into(),
            extension: "txt".into(),
            size_bytes: 128,
            is_dir: false,
            is_image: false,
            added_unix_secs: 0,
        });
    });
    rt.frame(0.016);
    assert!(rt.find("island-shelf-drop-banner").is_some());

    // 3. DragLeave on an auto-expanded unpinned island clears highlight and collapses after debounce.
    rt.update(|st, _| {
        assert!(st.end_file_drag_to_shelf(false));
        assert!(!st.file_drag_hovering);
        assert!(st.leave_delay_secs.is_some());
        let _ = st.step(ISLAND_LEAVE_DELAY_SECS + 0.05);
        assert_eq!(st.phase, IslandPhase::Compact);
    });

    // 4. DragEnter -> Drop keeps Shelf expanded so user sees staged files.
    rt.update(|st, _| {
        assert!(st.begin_file_drag_to_shelf());
        assert_eq!(st.phase, IslandPhase::Expanded);
        assert!(st.end_file_drag_to_shelf(true));
        assert!(!st.file_drag_hovering);
        assert_eq!(st.phase, IslandPhase::Expanded);
        assert_eq!(st.active_page_id(), ISLAND_PAGE_SHELF);
        assert!(st.leave_delay_secs.is_none());
    });
}

#[test]
fn unconfigured_islands_show_quick_config_cta_and_expired_otp_hides_split_card() {
    use std::sync::{Arc, Mutex};
    use shell_island_core::OtpCard;

    let opened: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let opened_cb = Arc::clone(&opened);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    s.callbacks.on_open_module_config = Some(Arc::new(move |page_id| {
        opened_cb.lock().unwrap().push(page_id);
    }));
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    let (cw, ch) = s.fixed_canvas_size_dip();
    s.canvas_size_dip = (cw, ch);

    // 1. Unconfigured Mail shows "island-mail-setup-btn" and hides expired/masked OTP card.
    s.active_tab_widget_id = Some(ISLAND_PAGE_MAIL.into());
    s.hub.mail.connected_accounts = 0;
    s.hub.mail.active_otp = Some(OtpCard {
        mail_id: "acc1:1".into(),
        account_id: "acc1".into(),
        code: "123456".into(),
        sender: "GitHub".into(),
        subject: "Verify".into(),
        received_unix_secs: 0,
        auto_hide_remaining_secs: 0,
        masked: true,
    });
    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (cw, ch),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-mail-otp-card").is_none(), "masked/expired OTP must NOT stay stuck on screen");
    assert!(rt.find("island-mail-setup-btn").is_some(), "unconfigured mail quick-config button");
    rt.click("island-mail-setup-btn");
    rt.frame(0.016);

    // 2. Unconfigured AI Quota shows "island-ai-quota-setup-btn" and dispatches its page ID.
    rt.update(|st, _| {
        st.active_tab_widget_id = Some(ISLAND_PAGE_AI_QUOTA.into());
        st.hub.ai.quotas.clear();
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-quota-setup-btn").is_some(), "unconfigured AI quick-config button");
    rt.click("island-ai-quota-setup-btn");
    rt.frame(0.016);

    let log = opened.lock().unwrap().clone();
    assert_eq!(log, vec![ISLAND_PAGE_MAIL.to_owned(), ISLAND_PAGE_AI_QUOTA.to_owned()]);
}

#[test]
fn expand_animation_pins_inner_content_with_zero_jitter_across_all_docks_and_overshoot() {
    use super::bridge_layer::{
        MorphFrame, compute_compact_layer_geom, compute_expanded_layer_geom,
    };

    for shape in [IslandShapeStyle::Capsule, IslandShapeStyle::EdgeNotch] {
        for dock in [
            IslandDockMode::TopMenubarFusion,
            IslandDockMode::TopFloating,
            IslandDockMode::BottomEdge,
            IslandDockMode::LeftVertical,
            IslandDockMode::RightVertical,
        ] {
            let aligns = if dock.is_vertical() {
                &[IslandAlign::Center][..]
            } else {
                &[IslandAlign::Left, IslandAlign::Center, IslandAlign::Right][..]
            };
            for &align in aligns {
                let mut s = NanoIslandState::new(NanoIslandConfig {
                    shape_style: shape,
                    dock_mode: dock,
                    horizontal_align: align,
                    ..Default::default()
                });
                s.set_v2_config(NanoIslandV2Config::all_enabled());
                s.sync_compact_width_target(true);
                let (cw, ch) = s.fixed_canvas_size_dip();
                s.canvas_size_dip = (cw, ch);
                s.hover_swell.snap(0.75);

                let settled_exp = s.settled_expanded_rect_dip(cw, ch);
                let settled_com = s.settled_compact_rect_dip(cw, ch);

                s.toggle_expand();
                assert_eq!(s.phase, IslandPhase::Expanded);

                let mut prev_exp_opacity = 0.0_f32;
                let mut saw_w_overshoot = false;
                let mut saw_h_overshoot = false;
                let mut saw_visible_expanded = false;

                for frame in 0..120 {
                    let res = s.step(1.0 / 60.0);
                    let shell = s.current_capsule_rect_dip(cw, ch);
                    let m = MorphFrame::compute(&s, shell);
                    let (exp_rect, exp_scale) = compute_expanded_layer_geom(&s, m);
                    let (com_rect, com_scale) = compute_compact_layer_geom(&s, m);

                    if s.expand_progress.value() > 1.005 {
                        saw_w_overshoot = true;
                    }
                    if s.expand_height_progress.value() > 1.005 {
                        saw_h_overshoot = true;
                    }

                    // Expanded layer must remain rock-steady in canvas space across every frame
                    // (including width/height spring overshoot frames) with 1.0x scale & zero reflow.
                    let canvas_x = shell[0] + exp_rect[0];
                    let canvas_y = shell[1] + exp_rect[1];
                    assert!(
                        (canvas_x - settled_exp[0]).abs() < 1e-3
                            && (canvas_y - settled_exp[1]).abs() < 1e-3,
                        "frame {frame} ({shape:?}/{dock:?}/{align:?}): expanded canvas origin ({canvas_x}, {canvas_y}) drifted from settled ({}, {})",
                        settled_exp[0],
                        settled_exp[1]
                    );
                    assert!(
                        (exp_rect[2] - settled_exp[2]).abs() < 1e-3
                            && (exp_rect[3] - settled_exp[3]).abs() < 1e-3,
                        "frame {frame}: expanded size ({}, {}) reflowed from settled ({}, {})",
                        exp_rect[2],
                        exp_rect[3],
                        settled_exp[2],
                        settled_exp[3]
                    );
                    assert!((exp_scale - 1.0).abs() < 1e-6, "expanded content must never scale-jitter");
                    assert!(
                        m.expanded_opacity + 1e-5 >= prev_exp_opacity,
                        "frame {frame}: expanded opacity dipped from {prev_exp_opacity} to {}",
                        m.expanded_opacity
                    );
                    prev_exp_opacity = m.expanded_opacity;
                    if m.show_expanded {
                        saw_visible_expanded = true;
                    }
                    if s.expand_progress.value() > 1.005 || s.expand_height_progress.value() > 1.005
                    {
                        assert!(
                            (m.expanded_opacity - 1.0).abs() < 1e-4,
                            "frame {frame}: expanded opacity ({}) must be fully settled during shell overshoot",
                            m.expanded_opacity
                        );
                    }

                    // Compact layer stays pinned during expand fade-out with zero scale wobble.
                    if m.show_compact && (m.expand_t > 0.005 || m.content_t > 0.005) {
                        assert!(
                            ((shell[0] + com_rect[0]) - settled_com[0]).abs() < 1e-3
                                && ((shell[1] + com_rect[1]) - settled_com[1]).abs() < 1e-3,
                            "frame {frame}: compact layer drifted during expand fade-out"
                        );
                        assert!((com_scale - 1.0).abs() < 1e-6);
                    }

                    if !res.needs_frame {
                        break;
                    }
                }
                assert!(saw_visible_expanded);
                assert!(saw_w_overshoot, "outer shell width spring should keep elastic overshoot");
                assert!(saw_h_overshoot, "outer shell height spring should keep elastic overshoot");

                // Collapse keeps expanded content pinned while fading monotonically out.
                s.collapse();
                let mut prev_collapse_opacity = 1.0_f32;
                for frame in 0..90 {
                    let res = s.step(1.0 / 60.0);
                    let shell = s.current_capsule_rect_dip(cw, ch);
                    let m = MorphFrame::compute(&s, shell);
                    let (exp_rect, exp_scale) = compute_expanded_layer_geom(&s, m);
                    assert!(((shell[0] + exp_rect[0]) - settled_exp[0]).abs() < 1e-3);
                    assert!(((shell[1] + exp_rect[1]) - settled_exp[1]).abs() < 1e-3);
                    assert!((exp_scale - 1.0).abs() < 1e-6);
                    assert!(
                        m.expanded_opacity <= prev_collapse_opacity + 1e-5,
                        "collapse frame {frame}: opacity bounced up from {prev_collapse_opacity} to {}",
                        m.expanded_opacity
                    );
                    prev_collapse_opacity = m.expanded_opacity;
                    if !res.needs_frame {
                        break;
                    }
                }
            }
        }
    }
}
