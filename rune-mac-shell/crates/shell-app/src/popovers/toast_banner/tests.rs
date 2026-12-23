use shell_ui::{ToastPresentationDecision, ToastSuppressionReason};

use super::*;

#[test]
fn policy_gating_blocks_quns_3_4_dnd_and_user_disabled_and_allows_normal() {
    // QUNS 3 (D3D exclusive fullscreen) & QUNS 4 (Presentation Mode) suppress banner.
    assert_eq!(
        evaluate_toast_presentation_policy(false, false, 3),
        ToastPresentationDecision::NotificationCenterOnly(
            ToastSuppressionReason::FullscreenOrPresentation
        )
    );
    assert_eq!(
        evaluate_toast_presentation_policy(false, false, 4),
        ToastPresentationDecision::NotificationCenterOnly(
            ToastSuppressionReason::FullscreenOrPresentation
        )
    );

    // Do Not Disturb suppresses banner even when QUNS == 5 (normal).
    assert_eq!(
        evaluate_toast_presentation_policy(true, false, 5),
        ToastPresentationDecision::NotificationCenterOnly(ToastSuppressionReason::DoNotDisturb)
    );

    // Pre-takeover user disabled native toasts suppresses banner.
    assert_eq!(
        evaluate_toast_presentation_policy(false, true, 5),
        ToastPresentationDecision::NotificationCenterOnly(
            ToastSuppressionReason::UserOriginallyDisabled
        )
    );

    // Normal desktop with DND off and native toasts enabled shows banner.
    assert_eq!(
        evaluate_toast_presentation_policy(false, false, 5),
        ToastPresentationDecision::ShowBannerAndStore
    );
}

#[test]
fn reduce_motion_and_policy_integrate_with_toast_banner_state() {
    let mut state = ToastBannerState::default();
    state.set_reduce_motion(true);
    assert!(state.effective_reduce_motion());

    let notif = WpnNotification {
        id: 404,
        aumid: "com.tinyspeck.slackdesktop".into(),
        app_name: "Slack".into(),
        title: "Build Finished".into(),
        body: "Release artifact ready".into(),
        tag: "build".into(),
        arrival_unix_secs: 1_705_552_000,
        ..WpnNotification::default()
    };

    // Under QUNS == 3 (D3D fullscreen), banner is suppressed (not inserted).
    let (dec_fs, out_fs) = state.push_with_policy(
        build_toast_banner_input(&notif, None),
        ToastPresentationPolicy::from_quns(false, false, 3),
    );
    assert!(!dec_fs.should_show_banner());
    assert!(out_fs.is_none());
    assert!(state.is_empty());

    // Under QUNS == 5 (normal), banner is inserted and has zero horizontal slide under Reduce Motion.
    let (dec_ok, out_ok) = state.push_with_policy(
        build_toast_banner_input(&notif, None),
        ToastPresentationPolicy::from_quns(false, false, 5),
    );
    assert!(dec_ok.should_show_banner());
    assert!(matches!(out_ok, Some(ToastPushOutcome::Inserted { id: 404, .. })));
    assert_eq!(state.active_count(), 1);
    assert_eq!(state.slots()[0].visual_slide_offset_x(true), 0.0);
}

#[test]
fn tray_balloon_show_and_empty_body_withdraw_converge_with_toast_banner_state() {
    let mut state = ToastBannerState::default();
    let show_ev = ShellTrayBalloonEvent {
        owner_hwnd: 0x0012_3456,
        uid: 7,
        callback_message: 0x0401,
        protocol_version: 4,
        exe_name: r"C:\Apps\WeChat\WeChat.exe".into(),
        title: "微信".into(),
        body: "收到一条新消息".into(),
        info_flags: 1,
        icon_rgba: Some((2, 2, vec![255; 16])),
    };

    let action = convert_shell_tray_balloon_event(&show_ev, 0x4000_0001);
    let notif = match action {
        TrayBalloonAction::Show(n) => n,
        other => panic!("expected Show, got {other:?}"),
    };
    assert_eq!(notif.aumid, "tray:wechat.exe");
    assert_eq!(notif.tag, "tray-balloon:0x123456:7");
    let target = notif
        .tray_balloon
        .as_ref()
        .expect("balloon callback target must be attached");
    assert_eq!(target.owner_hwnd, 0x0012_3456);
    assert_eq!(target.uid, 7);
    assert_eq!(target.callback_message, 0x0401);
    assert_eq!(target.protocol_version, 4);

    let icon = show_ev
        .icon_rgba
        .as_ref()
        .and_then(|(w, h, px)| RgbaImage::new(*w, *h, px.clone()));
    let (dec, out) = state.push_with_policy(
        build_toast_banner_input(&notif, icon),
        ToastPresentationPolicy::from_quns(false, false, 5),
    );
    assert!(dec.should_show_banner());
    assert!(matches!(
        out,
        Some(ToastPushOutcome::Inserted {
            id: 0x4000_0001,
            ..
        })
    ));
    assert_eq!(state.active_count(), 1);

    // Empty-body NIF_INFO withdraws the matching card immediately by `(aumid, tag)`.
    let withdraw_ev = ShellTrayBalloonEvent {
        body: String::new(),
        title: String::new(),
        ..show_ev
    };
    match convert_shell_tray_balloon_event(&withdraw_ev, 0x4000_0002) {
        TrayBalloonAction::Withdraw { aumid, tag, .. } => {
            assert!(state.dismiss_by_tag(&aumid, &tag));
            assert_eq!(state.active_count(), 0);
            for _ in 0..15 {
                let _ = state.step(0.05);
            }
            assert!(state.is_empty());
        }
        other => panic!("expected Withdraw, got {other:?}"),
    }
}

#[test]
fn windowless_submit_banner_wakes_only_when_allowed_and_non_empty() {
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState, UiLocale};
    use shell_win32::{MonitorMetrics, PinStore, ShellSettingsStore};

    use crate::state::UiIconStore;

    let pid = std::process::id();
    let base = std::env::temp_dir().join(format!("rune_shell_toast_banner_wake_test_{pid}"));
    let pin_path = base.with_extension("pins.json");
    let settings_path = base.with_extension("settings.json");
    let _ = std::fs::remove_file(&pin_path);
    let _ = std::fs::remove_file(&settings_path);

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 2560, 1440, 144,
    ));
    let mb_app = rune::App::new(rune::AppSpec::new(
        "Test MenuBar",
        layout.menubar_size_dip,
        MenuBarState::default,
        shell_ui::menubar_view,
    ));
    let dock_app = rune::App::new(rune::AppSpec::new(
        "Test Dock",
        layout.dock_size_dip,
        DockState::default,
        shell_ui::dock_view,
    ));
    let pop_app = rune::App::new(rune::AppSpec::new(
        "Test Popover",
        (320.0, 240.0),
        PopoverState::default,
        shell_ui::popover_view,
    ));
    let sp_app = rune::App::new(rune::AppSpec::new(
        "Test Spotlight",
        (640.0, 64.0),
        SpotlightState::default,
        shell_ui::spotlight_view,
    ));
    let tb_app = rune::App::new(rune::AppSpec::new(
        "Test Toast Banner",
        (TOAST_BANNER_WIDTH_DIP, TOAST_BANNER_DEFAULT_HEIGHT_DIP),
        ToastBannerState::default,
        shell_ui::toast_banner_view,
    ));

    let runtime = ShellRuntime::new(
        layout,
        true,
        Arc::new(UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        PinStore::load_or_seed_at(pin_path.clone(), Vec::new),
        ShellSettingsStore::load_or_default_at(settings_path.clone()),
        UiLocale::EnUs,
        false,
        None,
    );

    let controller = Arc::new(Mutex::new(ToastBannerController::new(
        tb_app.handle(),
        true,
    )));
    let visible_flag = controller.lock().unwrap().visible_flag();
    assert!(!visible_flag.load(Ordering::Acquire));

    let normal_policy = ToastPresentationPolicy::from_quns(false, false, 5);

    // 1. Empty / whitespace body MUST NOT wake the windowless banner surface.
    let empty_input = ToastBannerInput::new(1, "com.test.app", "Notes", "Note", "   ");
    ToastBannerController::submit_banner(&controller, &runtime, empty_input, normal_policy, None);
    {
        let ctrl = controller.lock().unwrap();
        assert!(ctrl.surface.is_none());
        assert!(!ctrl.pending_show, "empty body must not set pending_show");
        assert!(ctrl.last_placement.is_none());
        assert!(!visible_flag.load(Ordering::Acquire));
    }

    // 2. Policy-suppressed notifications (DND, QUNS 3/4, pre-takeover disabled) MUST NOT wake.
    for suppressed in [
        ToastPresentationPolicy::from_quns(true, false, 5),
        ToastPresentationPolicy::from_quns(false, true, 5),
        ToastPresentationPolicy::from_quns(false, false, 3),
        ToastPresentationPolicy::from_quns(false, false, 4),
    ] {
        let input = ToastBannerInput::new(2, "com.test.app", "Calendar", "Standup", "Starts in 5m");
        ToastBannerController::submit_banner(&controller, &runtime, input, suppressed, None);
        let ctrl = controller.lock().unwrap();
        assert!(!ctrl.pending_show, "suppressed policy {suppressed:?} must not wake");
        assert!(ctrl.last_placement.is_none());
        assert!(!visible_flag.load(Ordering::Acquire));
    }

    // 3. Allowed policy + non-empty body while windowless MUST immediately arm `pending_show`,
    //    compute initial top-right placement, and mark `visible_atomic = true` to wake Rune.
    let live_input = ToastBannerInput::new(3, "com.test.notes", "Notes", "Reminder", "Ship fix");
    ToastBannerController::submit_banner(&controller, &runtime, live_input, normal_policy, None);
    {
        let ctrl = controller.lock().unwrap();
        assert!(ctrl.surface.is_none());
        assert!(ctrl.pending_show, "windowless submit_banner must arm pending_show");
        let placement = ctrl
            .last_placement
            .expect("windowless submit_banner must compute initial placement");
        assert!(
            placement.outer_window_size_dip.0
                >= TOAST_BANNER_WIDTH_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0 - 1.0
        );
        assert!(visible_flag.load(Ordering::Acquire));
    }

    // 4. Zero-card hide resets `pending_show`, `last_placement`, and `visible_atomic`.
    {
        let mut ctrl = controller.lock().unwrap();
        ctrl.on_visibility_changed(false);
        assert!(!ctrl.pending_show);
        assert!(ctrl.last_placement.is_none());
        assert!(!visible_flag.load(Ordering::Acquire));
    }

    let _ = std::fs::remove_file(&pin_path);
    let _ = std::fs::remove_file(&settings_path);
}

#[test]
fn multi_toast_stack_grows_outer_window_and_always_syncs_geometry_for_1_2_3_cards() {
    use shell_compositor::MonitorBoundsPx;

    let monitor = CursorMonitorInfo {
        monitor_bounds_px: MonitorBoundsPx::new(0, 0, 2560, 1440),
        work_area_px: MonitorBoundsPx::new(0, 42, 2560, 1440),
        dpi_scale: 1.5,
    };

    let mut state = ToastBannerState::default();
    let mut last_synced: Option<(RectPx, u32)> = None;
    let mut observed_content_h = Vec::new();
    let mut observed_outer_h = Vec::new();

    for (idx, (id, title, body)) in [
        (101, "构建完成", "Release 产物已就绪"),
        (102, "日历提醒", "设计评审将在 5 分钟后开始"),
        (103, "系统通知", "云端同步已完成"),
    ]
    .into_iter()
    .enumerate()
    {
        let out = state.push_or_update(ToastBannerInput::new(
            id,
            format!("com.test.app{id}"),
            format!("App {id}"),
            title,
            body,
        ));
        assert!(matches!(out, ToastPushOutcome::Inserted { .. }));
        // Pin measured card height to default 77 DIP to verify exact 1/2/3-card stack bounds
        // (77 / 164 / 251 DIP content -> 149 / 236 / 323 DIP outer window).
        let inst_id = state.slots()[idx].instance_id;
        let _ = state.update_measured_card_height(inst_id, TOAST_BANNER_DEFAULT_HEIGHT_DIP);
        state.snap_all_active();

        let hit_rects = state.interactive_card_rects_dip();
        let backdrop_rects = state.backdrop_card_rects_dip();
        assert_eq!(hit_rects.len(), idx + 1);
        assert_eq!(backdrop_rects.len(), idx + 1);

        let est_content =
            estimate_content_size_from_rects(&backdrop_rects, &hit_rects, POPOVER_SHADOW_MARGIN_DIP);
        assert_eq!(
            est_content,
            (state.content_size_dip().0, state.content_size_dip().1 + 2.0)
        );

        let placement = compute_toast_banner_placement(
            est_content,
            MENUBAR_HEIGHT_DIP,
            TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
            TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
            TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
            monitor,
        );
        observed_content_h.push(est_content.1);
        observed_outer_h.push(placement.outer_window_size_dip.1);

        let plan = compute_toast_geometry_sync_plan(
            placement,
            Some(1.5),
            1.5,
            false,
            last_synced,
            Some(placement.outer_window_rect_px),
        )
        .expect("sync plan must exist for active toast stack");
        assert!(
            plan.needs_geometry_sync,
            "growing stack to {} card(s) must trigger synchronous geometry notification",
            idx + 1
        );
        assert!(!plan.needs_dpi_sync);
        last_synced = Some((plan.outer_rect_px, plan.target_dpi));

        // Subsequent slide frames with identical outer rect and matching DPI skip redundant WM_SIZE.
        let steady_plan = compute_toast_geometry_sync_plan(
            placement,
            Some(1.5),
            1.5,
            false,
            last_synced,
            Some(placement.outer_window_rect_px),
        )
        .expect("steady sync plan");
        assert!(!steady_plan.needs_geometry_sync);
    }

    assert_eq!(observed_content_h, vec![79.0, 166.0, 253.0]);
    for (actual, expected) in observed_outer_h.iter().zip([151.0_f32, 238.0, 325.0]) {
        assert!(
            (*actual - expected).abs() <= 1.0,
            "expected outer window height ~{expected} DIP, got {actual} DIP"
        );
    }
}

#[test]
fn on_rects_changed_grows_outer_window_and_tracks_rune_size_for_multi_card_stack() {
    use shell_compositor::MonitorBoundsPx;

    let tb_app = rune::App::new(rune::AppSpec::new(
        "Test Toast Multi-Card",
        (TOAST_BANNER_WIDTH_DIP, TOAST_BANNER_DEFAULT_HEIGHT_DIP),
        ToastBannerState::default,
        shell_ui::toast_banner_view,
    ));
    let mut ctrl = ToastBannerController::new(tb_app.handle(), true);
    ctrl.active_monitor = Some(CursorMonitorInfo {
        monitor_bounds_px: MonitorBoundsPx::new(0, 0, 2560, 1440),
        work_area_px: MonitorBoundsPx::new(0, 42, 2560, 1440),
        dpi_scale: 1.5,
    });

    let card1 = [36.0, 36.0, 340.0, 84.0]; // y=36..120
    let card2 = [36.0, 130.0, 340.0, 84.0]; // y=130..214
    let card3 = [36.0, 224.0, 340.0, 84.0]; // y=224..308

    let mut last_synced: Option<(RectPx, u32)> = None;
    let mut prev_h = 0.0_f32;
    let cases: [(&[[f32; 4]], f32); 3] = [
        (&[card1], 158.0),
        (&[card1, card2], 252.0),
        (&[card1, card2, card3], 346.0),
    ];

    for (idx, (cards, min_expected_outer_h)) in cases.into_iter().enumerate() {
        ctrl.on_rects_changed(cards, cards, false);
        let placement = ctrl
            .last_placement
            .expect("on_rects_changed must compute outer window placement");
        let target_size = placement.outer_window_size_dip;
        assert!(
            target_size.1 >= min_expected_outer_h - 1.0,
            "{} card(s): expected outer height >= {min_expected_outer_h} DIP, got {}",
            idx + 1,
            target_size.1
        );
        assert!(
            target_size.1 > prev_h + 80.0,
            "{} card(s): outer height {} must strictly grow past {}",
            idx + 1,
            target_size.1,
            prev_h
        );
        assert!(
            rune_size_needs_update(ctrl.last_requested_rune_size_dip, target_size),
            "{} card(s): Rune viewport resize must be requested",
            idx + 1
        );
        let plan = compute_toast_geometry_sync_plan(
            placement,
            Some(1.5),
            1.5,
            false,
            last_synced,
            Some(placement.outer_window_rect_px),
        )
        .expect("sync plan must exist");
        assert!(plan.needs_geometry_sync);
        last_synced = Some((plan.outer_rect_px, plan.target_dpi));
        ctrl.last_requested_rune_size_dip = Some(target_size);
        assert!(!rune_size_needs_update(
            ctrl.last_requested_rune_size_dip,
            target_size
        ));
        prev_h = target_size.1;
    }

    // Drift guard in `on_frame_drawn` handles stale SwapChain height safely even without live HWND.
    ctrl.on_frame_drawn(false, Some((412.0, 156.0)));

    // Clearing all cards resets placement and tracked Rune size.
    ctrl.on_rects_changed(&[], &[], false);
    assert!(ctrl.last_placement.is_none());
    assert!(ctrl.last_requested_rune_size_dip.is_none());
}

#[test]
fn toast_geometry_sync_never_skips_when_dpi_scale_differs_or_hwnd_drifts() {
    use shell_compositor::MonitorBoundsPx;

    let monitor_150 = CursorMonitorInfo {
        monitor_bounds_px: MonitorBoundsPx::new(0, 0, 2560, 1440),
        work_area_px: MonitorBoundsPx::new(0, 42, 2560, 1440),
        dpi_scale: 1.5,
    };
    let two_card_placement = compute_toast_banner_placement(
        (TOAST_BANNER_WIDTH_DIP, 164.0),
        MENUBAR_HEIGHT_DIP,
        TOAST_BANNER_DEFAULT_MARGIN_RIGHT_DIP,
        TOAST_BANNER_DEFAULT_TOP_GAP_DIP,
        TOAST_BANNER_DEFAULT_SHADOW_MARGIN_DIP,
        monitor_150,
    );

    // Even if `last_synced_geometry` already recorded this rect, a stale Rune scale (1.0 vs 1.5)
    // MUST NOT skip sync — it must arm both `needs_dpi_sync` (144 DPI) and `needs_geometry_sync`.
    let already_synced = Some((two_card_placement.outer_window_rect_px, 144));
    let mismatch_plan = compute_toast_geometry_sync_plan(
        two_card_placement,
        Some(1.0),
        1.5,
        false,
        already_synced,
        Some(two_card_placement.outer_window_rect_px),
    )
    .expect("dpi mismatch must produce a sync plan");
    assert!(mismatch_plan.needs_dpi_sync);
    assert!(mismatch_plan.needs_geometry_sync);
    assert_eq!(mismatch_plan.dpi_to_sync(), Some(144));
    assert_eq!(
        mismatch_plan.outer_rect_px,
        two_card_placement.outer_window_rect_px
    );

    // Pending `WM_DPICHANGED` captured while repositioning must also force DPI + geometry sync.
    let pending_dpi_plan = compute_toast_geometry_sync_plan(
        two_card_placement,
        Some(1.5),
        1.5,
        true,
        already_synced,
        Some(two_card_placement.outer_window_rect_px),
    )
    .expect("pending dpi change must produce a sync plan");
    assert!(pending_dpi_plan.needs_dpi_sync);
    assert!(pending_dpi_plan.needs_geometry_sync);
    assert_eq!(pending_dpi_plan.dpi_to_sync(), Some(144));

    // Live HWND rect drift (e.g. winit rescaling back to single-card height) forces geometry sync.
    let drifted_rect = RectPx::new(
        two_card_placement.outer_window_rect_px.left,
        two_card_placement.outer_window_rect_px.top,
        two_card_placement.outer_window_rect_px.right,
        two_card_placement.outer_window_rect_px.top + 224,
    );
    let drift_plan = compute_toast_geometry_sync_plan(
        two_card_placement,
        Some(1.5),
        1.5,
        false,
        already_synced,
        Some(drifted_rect),
    )
    .expect("drifted hwnd must produce a sync plan");
    assert!(!drift_plan.needs_dpi_sync);
    assert!(drift_plan.needs_geometry_sync);
}
