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
    assert!(!rotated.needs_frame);
    assert_eq!(s.resident_rotation_epoch, 1);
    let page1 = resident_bar::select_visible_horizontal_slots(&s, 170.0);
    assert_ne!(page0, page1, "overflow rotation must cycle to next slot page");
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
    let mut det = DetachedIslandState::new(ISLAND_PAGE_AI, "AI Hub");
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
        rt.find("island-page-ai-hub").is_some(),
        "detached built-in page must render full interactive page body"
    );

    rt.update(|st, _| {
        st.dispatch_hub_action(shell_island_core::IslandAction::Ai(
            shell_island_core::AiAction::SetSubTab(1),
        ));
    });
    assert_eq!(rt.state.hub.ai.active_subtab, 1);

    let mut island = NanoIslandState::new(NanoIslandConfig::default());
    island.v2 = NanoIslandV2Config::all_enabled();
    for page_id in [
        ISLAND_PAGE_MEDIA,
        ISLAND_PAGE_SHELF_CLIP,
        ISLAND_PAGE_MAIL,
        ISLAND_PAGE_DAILY,
        ISLAND_PAGE_AI,
        ISLAND_PAGE_PERFORMANCE,
        ISLAND_PAGE_DEVICES,
        ISLAND_PAGE_MESSAGES,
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

    let invalid = crate::RgbaImage {
        width: 2,
        height: 2,
        rgba: vec![255; 4],
    };
    assert!(!s.set_im_app_icon_rgba(ImAppKind::WeChat, &invalid));
    assert!(s.im_app_icons.is_empty());

    let valid = crate::RgbaImage::new(4, 4, vec![255u8; 4 * 4 * 4]).expect("valid 4x4 rgba");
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

    // Compact wing with mixed real icon (WeChat) + vector brand fallback (Feishu).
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

    // Expanded messages page + expanded vertical wing render cleanly with real & fallback icons.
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
}
