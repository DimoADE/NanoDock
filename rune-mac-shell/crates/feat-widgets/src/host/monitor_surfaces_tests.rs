//! Unit tests for tight bounding-box surface geometry, coordinate alignment with backdrop crop,
//! drag/preview full-area expansion & contraction, and occluded-monitor VM hibernation.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use rune::{App, AppSpec};
use shell_compositor::{DesktopWidgetsSurfaceWakeHandle, RectPx};
use shell_widget_ir::{WidgetHealthState, WidgetSize};
use shell_win32::{DisplayDescriptor, MonitorMetrics};

use crate::host::backdrop_crop::{
    WIDGET_TIGHT_SURFACE_PAD_DIP, canvas_origin_dip_for_window_rect,
    compute_tight_widgets_window_rect_px, full_work_area_window_rect_px,
    plan_widget_backdrop_crop,
};
use crate::host::bridge::NoopWidgetsHostBridge;
use crate::host::controller::DesktopWidgetsController;
use crate::host::layout_store::{PersistedWidgetCard, PersistedWidgetItem, monitor_key_for_descriptor};
use crate::host::monitor_surfaces::SecondaryWidgetSurfaceEntry;
use crate::host::occlusion_park::{
    WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS, parked_rect_px_for_tight_rect,
};
use crate::ui::{
    DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsState, ExternalWidgetDragPreview,
    desktop_widgets_view,
};

fn make_card_view(card_id: u64, x_dip: f32, y_dip: f32, size: WidgetSize) -> DesktopWidgetCardView {
    DesktopWidgetCardView {
        card_id,
        x_dip,
        y_dip,
        size,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![DesktopWidgetItemView {
            instance_id: card_id * 10,
            widget_id: "clock_calendar".into(),
            display_name: "Clock".into(),
            enabled: true,
            tree: None,
            health: WidgetHealthState::Ok { render_us: 10 },
            ui_issues: Vec::new(),
        }],
    }
}

fn make_display(
    hmonitor: isize,
    is_primary: bool,
    ox: i32,
    oy: i32,
    w_px: i32,
    h_px: i32,
    dpi: u32,
) -> DisplayDescriptor {
    let scale = dpi as f32 / 96.0;
    DisplayDescriptor {
        hmonitor,
        is_primary,
        metrics: MonitorMetrics {
            origin_phys: (ox, oy),
            size_phys: (w_px, h_px),
            work_rect_px: (ox, oy, ox + w_px, oy + h_px),
            dpi,
            scale,
            size_dip: (w_px as f32 / scale, h_px as f32 / scale),
        },
    }
}

#[test]
fn tight_aabb_empty_single_multi_clamped_and_drag_expanded() {
    let work = [0.0, 0.0, 2560.0, 1440.0];
    let origin = (1920, 0);
    let scale = 1.5;

    // 0 cards -> 2x2 hidden bounds anchored at monitor origin.
    let empty_rect = compute_tight_widgets_window_rect_px(work, origin, scale, &[], false);
    assert_eq!(empty_rect, RectPx::new(1920, 0, 1922, 2));

    // 1 card near top-left edge -> left clamps to work area left, other sides get 40 DIP padding.
    let c1 = make_card_view(1, 24.0, 44.0, WidgetSize::Small); // 164x164
    let r1 = compute_tight_widgets_window_rect_px(work, origin, scale, std::slice::from_ref(&c1), false);
    assert_eq!(r1.left, 1920, "left edge clamped cleanly to work area origin");
    assert_eq!(r1.top, ((44.0 - WIDGET_TIGHT_SURFACE_PAD_DIP) * scale).floor() as i32);
    assert_eq!(r1.right, 1920 + ((24.0 + 164.0 + WIDGET_TIGHT_SURFACE_PAD_DIP) * scale).ceil() as i32);
    assert_eq!(r1.bottom, ((44.0 + 164.0 + WIDGET_TIGHT_SURFACE_PAD_DIP) * scale).ceil() as i32);
    let full = full_work_area_window_rect_px(work, origin, scale);
    let ratio = (r1.width() as f64 * r1.height() as f64) / (full.width() as f64 * full.height() as f64);
    assert!(ratio < 0.05, "single corner card must save >95% swapchain area, got {ratio:.4}");

    // Multi-card union covers both cards + 40 DIP padding clamped to right edge.
    let c2 = make_card_view(2, 2372.0, 224.0, WidgetSize::Small);
    let r2 = compute_tight_widgets_window_rect_px(work, origin, scale, &[c1.clone(), c2], false);
    assert_eq!(r2.left, full.left);
    assert_eq!(r2.right, full.right, "right edge clamped to work area right");
    assert_eq!(r2.bottom, ((224.0 + 164.0 + WIDGET_TIGHT_SURFACE_PAD_DIP) * scale).ceil() as i32);

    // Dragging or external preview expands seamlessly to full work area.
    let expanded = compute_tight_widgets_window_rect_px(work, origin, scale, &[c1], true);
    assert_eq!(expanded, full);
}

#[test]
fn tight_surface_coordinate_roundtrip_and_backdrop_crop_align_at_fractional_dpi() {
    let work = [0.0, 0.0, 1706.6667, 1066.6667];
    let origin = (100, 50);
    let scale = 1.5;
    let card = make_card_view(1, 500.0, 300.0, WidgetSize::Medium); // 344x164

    let win_rect = compute_tight_widgets_window_rect_px(work, origin, scale, std::slice::from_ref(&card), false);
    let canvas_origin = canvas_origin_dip_for_window_rect(work, origin, win_rect, scale);

    let mut st = DesktopWidgetsState::new(work, true, false);
    st.canvas_origin_dip = canvas_origin;
    st.canvas_size_dip = [win_rect.width() as f32 / scale, win_rect.height() as f32 / scale];
    st.sync_cards_preserving_motion(vec![card]);

    let (sx, sy) = st.work_to_surface_dip(500.0, 300.0);
    let (wx, wy) = st.surface_to_work_dip(sx, sy);
    assert!((wx - 500.0).abs() < 1e-4);
    assert!((wy - 300.0).abs() < 1e-4);

    // Backdrop crop on tight HWND must probe the EXACT screen pixels of the card (`origin + work_dip * scale`).
    let specs = st.compute_backdrop_regions();
    let plan = plan_widget_backdrop_crop(win_rect, &specs, scale)
        .expect("visible liquid glass card must produce backdrop crop plan");
    let expected_l = origin.0 + (500.0 * scale).round() as i32;
    let expected_t = origin.1 + (300.0 * scale).round() as i32;
    let expected_r = origin.0 + ((500.0 + 344.0) * scale).round() as i32;
    let expected_b = origin.1 + ((300.0 + 164.0) * scale).round() as i32;
    assert_eq!(plan.lens_probe_px, [expected_l, expected_t, expected_r, expected_b]);
}

#[test]
fn drag_and_external_preview_expand_surface_then_contract_back_to_tight_aabb() {
    let work = [0.0, 0.0, 1920.0, 1080.0];
    let mut ctrl = DesktopWidgetsController::new(true, false, work, (0, 0), 1.0, true, false);
    ctrl.set_primary_monitor_id(0x1001);
    ctrl.layout.cards.truncate(1);
    ctrl.layout.cards[0].x_dip = 600.0;
    ctrl.layout.cards[0].y_dip = 300.0;
    ctrl.layout.cards[0].size = WidgetSize::Small;
    ctrl.rebuild_views_from_layout();
    ctrl.sync_ui_and_surface();

    let card_id = ctrl.layout.cards[0].card_id;
    let tight_target = ctrl.surface_wake().take_pending().0.expect("tight target");
    assert!(tight_target.visible);
    assert_eq!(tight_target.rect_px, RectPx::new(560, 260, 804, 504));
    assert_eq!(tight_target.hit_rects_dip, vec![[40.0, 40.0, 164.0, 164.0]]);

    // Starting a card drag expands to full work area (`0..1920 x 0..1080`).
    ctrl.handle_card_drag_start(card_id);
    let drag_target = ctrl.surface_wake().take_pending().0.expect("expanded drag target");
    assert_eq!(drag_target.rect_px, RectPx::new(0, 0, 1920, 1080));
    assert_eq!(drag_target.hit_rects_dip, vec![[600.0, 300.0, 164.0, 164.0]]);

    // Cancelling drag contracts immediately back to tight bounds.
    let bridge = NoopWidgetsHostBridge;
    ctrl.handle_card_cross_monitor_drag_end(card_id, None, true, &bridge);
    let contracted = ctrl.surface_wake().take_pending().0.expect("contracted target");
    assert_eq!(contracted.rect_px, RectPx::new(560, 260, 804, 504));

    // External Gallery preview expands to full work area and clearing contracts back.
    ctrl.set_active_external_preview(
        Some(0x1001),
        Some(ExternalWidgetDragPreview {
            widget_id: "clock_calendar".into(),
            display_name: "Clock".into(),
            size: WidgetSize::Small,
            tree: None,
            live_x: 100.0,
            live_y: 100.0,
            snapped_x: 24.0,
            snapped_y: 44.0,
            merge_target_card_id: None,
        }),
    );
    let preview_target = ctrl.surface_wake().take_pending().0.expect("preview expanded target");
    assert_eq!(preview_target.rect_px, RectPx::new(0, 0, 1920, 1080));

    ctrl.set_active_external_preview(None, None);
    let after_preview = ctrl.surface_wake().take_pending().0.expect("after preview contracted");
    assert_eq!(after_preview.rect_px, RectPx::new(560, 260, 804, 504));
}

#[test]
fn occluded_monitor_excludes_desktop_cards_while_keeping_unoccluded_and_nc_cards_active() {
    let primary_work = [0.0, 0.0, 1920.0, 1080.0];
    let sec_work = [0.0, 0.0, 1920.0, 1080.0];
    let sec_desc = make_display(0x2002, false, -1920, 0, 1920, 1080, 96);
    let sec_key = monitor_key_for_descriptor(&sec_desc).unwrap();

    let sec_app = App::new(AppSpec::new(
        "Sec",
        (1920.0, 1080.0),
        || DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false),
        desktop_widgets_view,
    ));
    let mut ctrl = DesktopWidgetsController::new(true, false, primary_work, (0, 0), 1.0, true, false);
    ctrl.set_primary_monitor_id(0x1001);
    ctrl.layout.cards = vec![
        PersistedWidgetCard {
            card_id: 1,
            x_dip: 24.0,
            y_dip: 44.0,
            size: WidgetSize::Small,
            mode_override: None,
            smart_rotate_enabled: false,
            active_index: 0,
            monitor_key: None,
            entries: vec![PersistedWidgetItem {
                instance_id: 901,
                widget_id: "clock_calendar".into(),
                enabled: true,
                settings: Default::default(),
            }],
        },
        PersistedWidgetCard {
            card_id: 2,
            x_dip: 24.0,
            y_dip: 44.0,
            size: WidgetSize::Small,
            mode_override: None,
            smart_rotate_enabled: false,
            active_index: 0,
            monitor_key: Some(sec_key.clone()),
            entries: vec![PersistedWidgetItem {
                instance_id: 902,
                widget_id: "weather_air".into(),
                enabled: true,
                settings: Default::default(),
            }],
        },
    ];
    ctrl.register_secondary_surface(SecondaryWidgetSurfaceEntry {
        monitor_id: 0x2002,
        descriptor: sec_desc,
        monitor_key: sec_key,
        work_area_dip: sec_work,
        work_area_origin_px: (-1920, 0),
        dpi_scale: 1.0,
        app_handle: sec_app.handle(),
        surface_wake: DesktopWidgetsSurfaceWakeHandle::new(1.0),
    });
    ctrl.rebuild_views_from_layout();

    let nc_id = ctrl.layout.accessory_slots[0].instance_id;

    // Initially both monitors active, NC closed.
    let active0 = ctrl.compute_active_worker_instances(false);
    assert!(active0.contains(&901));
    assert!(active0.contains(&902));
    assert!(!active0.contains(&nc_id));

    // Occlude primary via raw snapshot key `0` -> primary card 901 hibernates, secondary 902 stays active.
    assert!(ctrl.update_occluded_monitors_from_surface_keys(&HashSet::from([0])));
    let active1 = ctrl.compute_active_worker_instances(false);
    assert!(!active1.contains(&901), "occluded primary monitor card must be excluded");
    assert!(active1.contains(&902), "unoccluded secondary monitor card must stay active");

    // Occlude both monitors while NC is open -> desktop cards hibernate, NC accessory stays active!
    assert!(ctrl.set_monitor_occluded(0x2002, true, true));
    let active2 = ctrl.compute_active_worker_instances(true);
    assert!(!active2.contains(&901));
    assert!(!active2.contains(&902));
    assert!(active2.contains(&nc_id), "open NC accessory slots must remain active");

    // Un-occlude primary -> primary card 901 wakes back up.
    assert!(ctrl.set_monitor_occluded(0x1001, false, false));
    let active3 = ctrl.compute_active_worker_instances(false);
    assert!(active3.contains(&901));
    assert!(!active3.contains(&902));
}

#[test]
fn continuous_occlusion_parks_surface_to_2x2_after_20s_and_wakes_in_1_frame() {
    let primary_work = [0.0, 0.0, 1920.0, 1080.0];
    let sec_work = [0.0, 0.0, 1920.0, 1080.0];
    let sec_desc = make_display(0x2002, false, -1920, 0, 1920, 1080, 96);
    let sec_key = monitor_key_for_descriptor(&sec_desc).unwrap();

    let sec_app = App::new(AppSpec::new(
        "SecPark",
        (1920.0, 1080.0),
        || DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false),
        desktop_widgets_view,
    ));
    let sec_wake = DesktopWidgetsSurfaceWakeHandle::new(1.0);
    let mut ctrl = DesktopWidgetsController::new(true, false, primary_work, (0, 0), 1.0, true, false);
    ctrl.set_primary_monitor_id(0x1001);
    ctrl.layout.cards = vec![
        PersistedWidgetCard {
            card_id: 1,
            x_dip: 600.0,
            y_dip: 300.0,
            size: WidgetSize::Small,
            mode_override: None,
            smart_rotate_enabled: false,
            active_index: 0,
            monitor_key: None,
            entries: vec![PersistedWidgetItem {
                instance_id: 901,
                widget_id: "clock_calendar".into(),
                enabled: true,
                settings: Default::default(),
            }],
        },
        PersistedWidgetCard {
            card_id: 2,
            x_dip: 100.0,
            y_dip: 100.0,
            size: WidgetSize::Small,
            mode_override: None,
            smart_rotate_enabled: false,
            active_index: 0,
            monitor_key: Some(sec_key.clone()),
            entries: vec![PersistedWidgetItem {
                instance_id: 902,
                widget_id: "weather_air".into(),
                enabled: true,
                settings: Default::default(),
            }],
        },
    ];
    ctrl.register_secondary_surface(SecondaryWidgetSurfaceEntry {
        monitor_id: 0x2002,
        descriptor: sec_desc,
        monitor_key: sec_key,
        work_area_dip: sec_work,
        work_area_origin_px: (-1920, 0),
        dpi_scale: 1.0,
        app_handle: sec_app.handle(),
        surface_wake: sec_wake.clone(),
    });
    ctrl.rebuild_views_from_layout();
    ctrl.sync_ui_and_surface();

    let expected_tight = RectPx::new(560, 260, 804, 504);
    let [pl, pt, pr, pb] = parked_rect_px_for_tight_rect([560, 260, 804, 504]);
    let expected_parked = RectPx::new(pl, pt, pr, pb);
    assert_eq!(ctrl.surface_wake().take_pending().0.unwrap().rect_px, expected_tight);
    assert_eq!(
        sec_wake.take_pending().0.unwrap().rect_px,
        RectPx::new(-1920 + 60, 60, -1920 + 304, 304)
    );

    let t0 = Instant::now();
    ctrl.update_occluded_monitors_from_surface_keys(&HashSet::from([0]));
    assert!(!ctrl.sync_occlusion_park_at(t0));
    assert!(!ctrl.sync_occlusion_park_at(
        t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS - 1),
    ));
    assert!(!ctrl.occlusion_park.is_parked(0x1001));
    assert!(ctrl.surface_wake().take_pending().0.is_none());

    // At 20,000 ms, primary parks to 2x2 centered in tight AABB (visible=true, empty hit rects);
    // secondary stays completely untouched and unparked.
    assert!(ctrl.sync_occlusion_park_at(
        t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS),
    ));
    assert!(ctrl.occlusion_park.is_parked(0x1001));
    assert!(!ctrl.occlusion_park.is_parked(0x2002));
    let parked_target = ctrl.surface_wake().take_pending().0.expect("parked target");
    assert!(parked_target.visible, "HWND must stay visible for GW_HWNDPREV un-occlusion");
    assert_eq!(parked_target.rect_px, expected_parked);
    assert!(parked_target.hit_rects_dip.is_empty(), "parked 2x2 must not intercept clicks");
    assert!(sec_wake.take_pending().0.is_none(), "unoccluded secondary must not wake");

    // Instant 1-frame wake on first non-occluded tick (0 ms lag).
    ctrl.update_occluded_monitors_from_surface_keys(&HashSet::new());
    assert!(ctrl.sync_occlusion_park_at(
        t0 + Duration::from_millis(WIDGETS_OCCLUDED_SURFACE_PARK_DELAY_MS),
    ));
    assert!(!ctrl.occlusion_park.is_parked(0x1001));
    let woken = ctrl.surface_wake().take_pending().0.expect("woken target");
    assert!(woken.visible);
    assert_eq!(woken.rect_px, expected_tight);
    assert_eq!(woken.hit_rects_dip, vec![[40.0, 40.0, 164.0, 164.0]]);
}

#[test]
fn drag_preview_and_virtual_desktop_suppress_occlusion_parking() {
    let work = [0.0, 0.0, 1920.0, 1080.0];
    let mut ctrl = DesktopWidgetsController::new(true, false, work, (0, 0), 1.0, true, false);
    ctrl.set_primary_monitor_id(0x1001);
    ctrl.layout.cards.truncate(1);
    ctrl.layout.cards[0].x_dip = 600.0;
    ctrl.layout.cards[0].y_dip = 300.0;
    ctrl.layout.cards[0].size = WidgetSize::Small;
    ctrl.rebuild_views_from_layout();
    ctrl.sync_ui_and_surface();
    let card_id = ctrl.layout.cards[0].card_id;
    let _ = ctrl.surface_wake().take_pending();

    let t0 = Instant::now();
    ctrl.update_occluded_monitors_from_surface_keys(&HashSet::from([0]));

    // Active drag suppresses parking past 20s.
    ctrl.handle_card_drag_start(card_id);
    let _ = ctrl.surface_wake().take_pending();
    assert!(!ctrl.sync_occlusion_park_at(t0));
    assert!(!ctrl.sync_occlusion_park_at(t0 + Duration::from_secs(30)));
    assert!(!ctrl.occlusion_park.is_parked(0x1001));

    // Ending drag allows parking again; then starting external preview clears parked state.
    let bridge = NoopWidgetsHostBridge;
    ctrl.handle_card_cross_monitor_drag_end(card_id, None, true, &bridge);
    let _ = ctrl.surface_wake().take_pending();
    let t1 = t0 + Duration::from_secs(35);
    assert!(!ctrl.sync_occlusion_park_at(t1));
    assert!(ctrl.sync_occlusion_park_at(t1 + Duration::from_secs(20)));
    assert!(ctrl.occlusion_park.is_parked(0x1001));
    let _ = ctrl.surface_wake().take_pending();

    ctrl.set_active_external_preview(
        Some(0x1001),
        Some(ExternalWidgetDragPreview {
            widget_id: "clock_calendar".into(),
            display_name: "Clock".into(),
            size: WidgetSize::Small,
            tree: None,
            live_x: 100.0,
            live_y: 100.0,
            snapped_x: 24.0,
            snapped_y: 44.0,
            merge_target_card_id: None,
        }),
    );
    assert!(!ctrl.occlusion_park.is_parked(0x1001));
    let preview_target = ctrl.surface_wake().take_pending().0.expect("preview expanded");
    assert_eq!(preview_target.rect_px, RectPx::new(0, 0, 1920, 1080));
    assert!(!ctrl.sync_occlusion_park_at(t1 + Duration::from_secs(50)));
    assert!(!ctrl.occlusion_park.is_parked(0x1001));
    ctrl.set_active_external_preview(None, None);

    // `virtual_desktop_mode` always suppresses parking so headless `--desktop` stays deterministic.
    ctrl.virtual_desktop_mode = true;
    let t2 = t1 + Duration::from_secs(60);
    assert!(!ctrl.sync_occlusion_park_at(t2));
    assert!(!ctrl.sync_occlusion_park_at(t2 + Duration::from_secs(60)));
    assert!(!ctrl.occlusion_park.is_parked(0x1001));
}

#[test]
fn commit_card_move_defers_contraction_until_drag_settled_on_live_surface() {
    let work = [0.0, 0.0, 1920.0, 1080.0];
    let mut ctrl = DesktopWidgetsController::new(true, false, work, (0, 0), 1.0, true, false);
    ctrl.is_headless = false;
    ctrl.set_primary_monitor_id(0x1001);
    let app = App::new(AppSpec::new(
        "Primary",
        (1920.0, 1080.0),
        || DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false),
        desktop_widgets_view,
    ));
    ctrl.app_handle = Some(app.handle());
    ctrl.layout.cards.truncate(1);
    ctrl.layout.cards[0].x_dip = 600.0;
    ctrl.layout.cards[0].y_dip = 300.0;
    ctrl.layout.cards[0].size = WidgetSize::Small;
    ctrl.rebuild_views_from_layout();
    ctrl.sync_ui_and_surface();
    let _ = ctrl.surface_wake().take_pending();

    let card_id = ctrl.layout.cards[0].card_id;
    ctrl.handle_card_drag_start(card_id);
    let expanded = ctrl.surface_wake().take_pending().0.expect("expanded");
    assert_eq!(expanded.rect_px, RectPx::new(0, 0, 1920, 1080));

    // Same-monitor drag end leaves active drag intact until commit_card_move runs.
    let bridge = NoopWidgetsHostBridge;
    assert!(!ctrl.handle_card_cross_monitor_drag_end(card_id, Some((700, 350)), false, &bridge));

    // Committing move keeps the live surface expanded while grid-snap spring & grace settle.
    ctrl.commit_card_move(card_id, 700.0, 360.0, None);
    let settling = ctrl.surface_wake().take_pending().0.expect("settling target");
    assert_eq!(settling.rect_px, RectPx::new(0, 0, 1920, 1080));

    // Once the UI signals drag settled, surface contracts cleanly to the new tight AABB.
    ctrl.handle_card_drag_settled(None);
    let contracted = ctrl.surface_wake().take_pending().0.expect("contracted target");
    assert_eq!(contracted.rect_px, RectPx::new(660, 320, 904, 564));
}

#[test]
fn reconcile_surface_rect_transition_shifts_lens_subrect_origin_for_zero_frame_drift() {
    use crate::host::backdrop_crop::reconcile_surface_rect_transition;
    use macos_optical::{LensSubrectPx, hwnd_lens_subrect_px, set_hwnd_lens_subrect_px};

    let fake_hwnd: isize = 0x7FFF_1234;
    let tight = RectPx::new(560, 260, 804, 504);
    let full = RectPx::new(0, 0, 1920, 1080);

    set_hwnd_lens_subrect_px(
        fake_hwnd,
        Some(LensSubrectPx {
            origin_px: [0, 0],
            size_px: [244, 244],
        }),
    );

    assert!(reconcile_surface_rect_transition(fake_hwnd, Some(tight), Some(full)));
    assert_eq!(
        hwnd_lens_subrect_px(fake_hwnd),
        Some(LensSubrectPx {
            origin_px: [560, 260],
            size_px: [244, 244],
        })
    );

    assert!(reconcile_surface_rect_transition(fake_hwnd, Some(full), Some(tight)));
    assert_eq!(
        hwnd_lens_subrect_px(fake_hwnd),
        Some(LensSubrectPx {
            origin_px: [0, 0],
            size_px: [244, 244],
        })
    );

    assert!(!reconcile_surface_rect_transition(fake_hwnd, Some(tight), Some(tight)));
    set_hwnd_lens_subrect_px(fake_hwnd, None);
}
