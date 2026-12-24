use super::*;

#[test]
fn dock_hig_capsule_constants_and_auto_hide_clearance() {
    assert_eq!(DOCK_ICON_BASE_SIZE_DIP, 44.0);
    assert_eq!(DOCK_PAD_TOP_DIP, 9.0);
    assert_eq!(DOCK_DOT_GAP_DIP, 3.0);
    assert_eq!(DOCK_DOT_SIZE_DIP, 4.0);
    assert_eq!(DOCK_PAD_BOTTOM_DIP, 4.0);
    const { assert!(DOCK_PAD_BOTTOM_DIP >= 4.0) };
    assert_eq!(DOCK_PAD_X_DIP, 10.0);
    assert_eq!(DOCK_CORNER_RADIUS_DIP, 19.0);
    assert_eq!(DOCK_DIVIDER_HEIGHT_DIP, 36.0);
    assert_eq!(DOCK_DIVIDER_SLOT_SPAN_DIP, 13.0);
    assert_eq!(DOCK_DIVIDER_SIDE_MARGIN_DIP, 9.0);
    assert_eq!(DOCK_PILL_HEIGHT_DIP, 64.0);
    assert_eq!(DOCK_WINDOW_HEIGHT_DIP, 160.0);

    // Resting pill top + auto-hide slide clears full window height plus upward shadow bleed (>= 8 DIP).
    let rest = compute_dock_pill_bounds_with_trash(1440.0, DOCK_WINDOW_HEIGHT_DIP, 8);
    assert_eq!(
        rest.y,
        DOCK_WINDOW_HEIGHT_DIP - DOCK_BOTTOM_MARGIN_DIP - DOCK_PILL_HEIGHT_DIP
    );
    assert_eq!(rest.y, 90.0);
    assert_eq!(rest.height, 64.0);
    assert_eq!(rest.radius, 19.0);
    assert!(
        rest.y + DOCK_AUTO_HIDE_OFFSET_Y_DIP >= DOCK_WINDOW_HEIGHT_DIP + 8.0,
        "auto-hide slide must clear window bottom and upward shadow bleed"
    );

    // Peak 1.48x fisheye icon (bottom-anchored with 0 lift) + 10 DIP tooltip gap + 6 DIP arrow clearance + 24 DIP tooltip + 36 DIP shadow headroom fits inside window.
    let peak_icon_top =
        rest.y + DOCK_PAD_TOP_DIP - DOCK_ICON_BASE_SIZE_DIP * (DOCK_MAX_SCALE - 1.0);
    let peak_tooltip_top = peak_icon_top
        - DOCK_TOOLTIP_GAP_DIP
        - DOCK_TOOLTIP_ARROW_CLEARANCE_DIP
        - DOCK_TOOLTIP_HEIGHT_DIP;
    assert!(
        peak_tooltip_top >= POPOVER_SHADOW_MARGIN_DIP,
        "tooltip headroom too tight at peak fisheye: top={peak_tooltip_top}"
    );
}

#[test]
fn dock_horizontal_padding_is_symmetric_around_apps_divider_and_trash() {
    let bounds = compute_dock_pill_bounds_with_trash(1440.0, DOCK_WINDOW_HEIGHT_DIP, 6);
    let first_left = dock_slot_center_x(0, 6) - DOCK_ICON_BASE_SIZE_DIP * 0.5;
    let last_app_right = dock_slot_center_x(5, 6) + DOCK_ICON_BASE_SIZE_DIP * 0.5;
    let trash_left = dock_slot_center_x(6, 6) - DOCK_ICON_BASE_SIZE_DIP * 0.5;
    let trash_right = dock_slot_center_x(6, 6) + DOCK_ICON_BASE_SIZE_DIP * 0.5;
    assert!((first_left - DOCK_PAD_X_DIP).abs() < 1e-4);
    assert!(((bounds.width - trash_right) - DOCK_PAD_X_DIP).abs() < 1e-4);
    // Divider channel = 8.0 (left margin) + 1.0 (divider) + 8.0 (right margin) = 17.0 DIP.
    assert!((trash_left - last_app_right - (DOCK_DIVIDER_SIDE_MARGIN_DIP * 2.0 + DOCK_DIVIDER_WIDTH_DIP)).abs() < 1e-4);
}

#[test]
fn dock_reduce_motion_disables_fisheye_and_bounce_while_drag_drop_keeps_dot_baseline() {
    let mut items = vec![
        DockItemState::new("finder", "Finder"),
        DockItemState::new("notes", "Notes"),
    ];
    items[0].is_running = true;
    items[1].is_running = true;
    let mut state = DockState::new(
        items,
        crate::state::DockCallbacks::default(),
        (800.0, DOCK_WINDOW_HEIGHT_DIP),
    );
    state.set_reduce_motion(true);
    let rest = state.current_resting_bounds();

    let mut rt = rune::Runtime::new(
        state,
        dock_view,
        (800.0, DOCK_WINDOW_HEIGHT_DIP),
        rune::Env::new(true, 1.5),
    );
    rt.poll = Some(crate::state::dock_poll);
    rt.frame(0.0);
    let dot0_y = rt.presented("dock-dot-finder").expect("dot0").0[1];

    let (nx, ny) = rt.find("dock-btn-notes").expect("notes btn");
    rt.pointer_move(nx, ny);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    // Fisheye width does not expand under Reduce Motion.
    assert!((rt.state.current_animated_bounds().width - rest.width).abs() < 1e-3);
    rt.state.trigger_launch_bounce(1);
    assert!(!rt.state.has_active_bounce());

    // Drag-drop highlight & unread red badge do not shift running-dot baseline.
    rt.update(|state, _| {
        state.items[0].unread_count = 128;
        state.set_drag_drop_hover_index(Some(0));
    });
    rt.frame(1.0 / 60.0);
    let dot0_after = rt.presented("dock-dot-finder").expect("dot0 after").0[1];
    assert!((dot0_after - dot0_y).abs() < 1e-3);
    assert!(rt.presented("dock-badge-finder").is_some());
    assert_eq!(format_dock_badge_label(0), None);
    assert_eq!(format_dock_badge_label(7).as_deref(), Some("7"));
    assert_eq!(format_dock_badge_label(128).as_deref(), Some("99+"));
}

#[test]
fn dock_autoshrink_10_to_40_items_preserves_concentricity_shadow_margin_and_flat_dot_baseline()
{
    assert_eq!(DOCK_MIN_ICON_SIZE_DIP, 24.0);
    assert_eq!(DOCK_SCREEN_EDGE_MARGIN_DIP, 16.0);
    assert_eq!(DOCK_DRAG_OUT_THRESHOLD_DIP, 60.0);

    for monitor_w in [1280.0_f32, 1440.0, 1920.0] {
        let mut prev_eff = DOCK_ICON_BASE_SIZE_DIP;
        for app_count in 10..=40 {
            let total_slots = app_count + 1;
            let m = DockScaleMetrics::for_monitor(
                DOCK_ICON_BASE_SIZE_DIP,
                total_slots,
                true,
                monitor_w,
            );
            assert!(
                m.effective_icon_dip >= DOCK_MIN_ICON_SIZE_DIP
                    && m.effective_icon_dip <= DOCK_ICON_BASE_SIZE_DIP,
                "monitor={monitor_w}, apps={app_count}: effective={} out of [24, 44]",
                m.effective_icon_dip
            );
            // Monotonically non-increasing as app_count grows.
            assert!(
                m.effective_icon_dip <= prev_eff + 1e-4,
                "monitor={monitor_w}, apps={app_count}: effective grew from {prev_eff} to {}",
                m.effective_icon_dip
            );
            prev_eff = m.effective_icon_dip;

            // Corner Concentricity Law: |R_outer - (R_inner + pad)| <= 1.0 DIP at every size.
            assert!(
                m.concentricity_error_top_dip() <= crate::tokens::CONCENTRICITY_MAX_ERROR_DIP + 1e-4,
                "top concentricity violated at apps={app_count}: err={}",
                m.concentricity_error_top_dip()
            );
            if m.is_shrunk {
                assert!(
                    m.concentricity_error_side_dip()
                        <= crate::tokens::CONCENTRICITY_MAX_ERROR_DIP + 1e-4,
                    "side concentricity violated at apps={app_count}: err={}",
                    m.concentricity_error_side_dip()
                );
            }
            // Continuous squircle radius never collapses into semicircular stadium pill (height / 2).
            assert!(m.pill_radius_dip < m.pill_height_dip * 0.5);

            // Bounds fit within monitor with >= 20.0 DIP transparent outer shadow margin on both sides.
            let bounds =
                compute_dock_pill_bounds_with_trash(monitor_w, DOCK_WINDOW_HEIGHT_DIP, app_count);
            assert!(
                bounds.x >= DOCK_SHADOW_MARGIN_DIP - 1e-3,
                "monitor={monitor_w}, apps={app_count}: left shadow margin clipped (x={})",
                bounds.x
            );
            assert!(
                monitor_w - (bounds.x + bounds.width) >= DOCK_SHADOW_MARGIN_DIP - 1e-3,
                "monitor={monitor_w}, apps={app_count}: right shadow margin clipped (right={})",
                bounds.x + bounds.width
            );
            assert!((bounds.radius - m.pill_radius_dip).abs() < 1e-4);
        }

        // Shrunk at 40 items on 1280 & 1440 DIP displays, and restores cleanly to 44.0 at 10 items.
        if monitor_w <= 1440.0 {
            let shrunk = DockScaleMetrics::for_monitor(DOCK_ICON_BASE_SIZE_DIP, 41, true, monitor_w);
            assert!(shrunk.is_shrunk);
            assert!(shrunk.effective_icon_dip < DOCK_ICON_BASE_SIZE_DIP);
        }
        let restored =
            DockScaleMetrics::for_monitor(DOCK_ICON_BASE_SIZE_DIP, 11, true, monitor_w);
        assert!(!restored.is_shrunk);
        assert_eq!(restored.effective_icon_dip, DOCK_ICON_BASE_SIZE_DIP);
    }

    // Verify flat 4x4 running-dot bottom baseline in Rune layout under heavy auto-shrink (32 items @ 1280 DIP).
    let items: Vec<DockItemState> = (0..32)
        .map(|i| {
            let mut it = DockItemState::new(format!("app-{i}"), format!("App {i}"));
            it.is_pinned = i < 12;
            it.is_running = true;
            it
        })
        .collect();
    let state = DockState::new(
        items,
        crate::state::DockCallbacks::default(),
        (1280.0, DOCK_WINDOW_HEIGHT_DIP),
    );
    assert!(state.effective_icon_dip() < DOCK_ICON_BASE_SIZE_DIP);
    assert!(state.effective_icon_dip() >= DOCK_MIN_ICON_SIZE_DIP);

    let mut rt = rune::Runtime::new(
        state,
        dock_view,
        (1280.0, DOCK_WINDOW_HEIGHT_DIP),
        rune::Env::new(true, 1.5),
    );
    rt.frame(0.0);
    let dot0_y = rt.presented("dock-dot-app-0").expect("dot 0").0[1];
    for i in 1..32 {
        let dot_y = rt
            .presented(&format!("dock-dot-app-{i}"))
            .unwrap_or_else(|| panic!("dot {i}"))
            .0[1];
        assert!(
            (dot_y - dot0_y).abs() < 1e-3,
            "running dot {i} drifted from baseline under auto-shrink: {dot_y} vs {dot0_y}"
        );
    }
}

#[test]
fn dock_p1_sizing_32_to_72_preserves_concentricity_pill_height_window_height_and_dual_dividers()
{
    for base in [32.0_f32, 36.0, 44.0, 56.0, 68.0, 72.0] {
        for max_scale in [1.0_f32, 1.25, 1.48, 2.0] {
            let cfg = DockLayoutConfig {
                base_icon_dip: base,
                max_scale,
                pinned_count: 4,
                trailing_utility_count: 2,
            };
            assert!(cfg.has_pinned_divider(7));
            assert!(cfg.has_trailing_divider(7));
            assert_eq!(cfg.divider_count(7), 2);
            assert_eq!(cfg.total_slots(7), 9);

            let m = DockScaleMetrics::for_layout(7, &cfg, 1920.0);
            assert!(!m.is_shrunk);
            assert!((m.effective_icon_dip - base).abs() < 1e-4);
            assert!(
                (m.pill_height_dip - (m.effective_icon_dip + 20.0)).abs() < 1e-4,
                "pill_height must equal eff + 20.0 at base={base}, got {}",
                m.pill_height_dip
            );
            assert!(m.concentricity_error_top_dip() <= 1.0 + 1e-4);
            if (base - DOCK_ICON_BASE_SIZE_DIP).abs() > 1e-4 {
                assert!(m.concentricity_error_side_dip() <= 1.0 + 1e-4);
            }
            assert!(m.pill_radius_dip < m.pill_height_dip * 0.5);
            assert!((m.divider_side_margin_dip - DOCK_DIVIDER_SIDE_MARGIN_DIP).abs() < 1e-4);

            let win_h = m.window_height_dip(max_scale);
            let expected_h = (m.effective_icon_dip * max_scale + DOCK_WINDOW_HEADROOM_EXTRA_DIP)
                .max(DOCK_MIN_WINDOW_HEIGHT_DIP)
                .ceil();
            assert!((win_h - expected_h).abs() < 1e-4);

            let bounds = compute_dock_pill_bounds_for_layout(1920.0, win_h, 7, &cfg);
            assert!(bounds.x >= DOCK_SHADOW_MARGIN_DIP - 1e-3);
            assert!(1920.0 - (bounds.x + bounds.width) >= DOCK_SHADOW_MARGIN_DIP - 1e-3);
            assert!((bounds.height - (base + 20.0)).abs() < 1e-4);

            // Verify symmetric dual-divider channels and end-cap symmetry.
            let first_left =
                m.slot_center_x_for_layout(0, 7, 4) - m.effective_icon_dip * 0.5;
            let last_pinned_right =
                m.slot_center_x_for_layout(3, 7, 4) + m.effective_icon_dip * 0.5;
            let first_recent_left =
                m.slot_center_x_for_layout(4, 7, 4) - m.effective_icon_dip * 0.5;
            let last_app_right =
                m.slot_center_x_for_layout(6, 7, 4) + m.effective_icon_dip * 0.5;
            let dl_left = m.slot_center_x_for_layout(7, 7, 4) - m.effective_icon_dip * 0.5;
            let trash_right =
                m.slot_center_x_for_layout(8, 7, 4) + m.effective_icon_dip * 0.5;
            let div_channel = m.divider_side_margin_dip * 2.0 + m.divider_width_dip;
            assert!((first_left - m.pad_x_dip).abs() < 1e-3);
            assert!(((bounds.width - trash_right) - m.pad_x_dip).abs() < 1e-3);
            assert!((first_recent_left - last_pinned_right - div_channel).abs() < 1e-3);
            assert!((dl_left - last_app_right - div_channel).abs() < 1e-3);
        }
    }
}

#[test]
fn dock_p1_magnify_1_0_disables_fisheye_cleanly() {
    let centers: Vec<f32> = (0..6).map(dock_icon_center_x).collect();
    let res = compute_dock_fisheye_with_envelope_and_scale(
        &centers,
        Some(centers[2]),
        1.0,
        44.0,
        1.0,
    );
    for &(scale, ox, oy) in &res {
        assert!((scale - 1.0).abs() < 1e-5);
        assert!(ox.abs() < 1e-5);
        assert!(oy.abs() < 1e-5);
    }

    let boosted = compute_dock_fisheye_with_envelope_and_scale(
        &centers,
        Some(centers[2]),
        1.0,
        56.0,
        2.0,
    );
    // Under continuous integral fisheye, the centered slot averages 0.5*(1+cos(pi*v)) across
    // its full resting span `L_i`, yielding `1.95..=2.0` with exact zero horizontal slip.
    assert!(boosted[2].0 > 1.95 && boosted[2].0 <= 2.0);
    assert!(boosted[2].1.abs() < 1e-5);
}

#[test]
fn dock_icons_load_as_linear_light_mipmaps_not_streaming_rgba() {
    let mut raw = vec![0u8; 128 * 128 * 4];
    for y in 0..128u32 {
        for x in 0..128u32 {
            let v = if (x + y) % 2 == 0 { 240u8 } else { 20u8 };
            let idx = ((y * 128 + x) * 4) as usize;
            raw[idx] = v;
            raw[idx + 1] = v;
            raw[idx + 2] = v;
            raw[idx + 3] = 255;
        }
    }
    let item = DockItemState::with_straight_rgba("test.mip", "MipTest", 128, 128, raw);
    assert!(item.has_icon);
    assert_eq!(item.icon.size(), (128, 128));
    // `load_straight_rgba_synced` builds a single linear-premultiplied mipmap chain in `gpu_icon`
    // (128 -> 64 -> ... -> 1 = 8 levels) prioritized by GPU renderers, while retaining the
    // square-padded RGBA buffer in `icon` for O(1) software fallback and dimension parity.
    assert!(item.gpu_icon.generation() > 0);
    let payload = item
        .gpu_icon
        .snapshot()
        .expect("Dock icons must populate linear-light mipmaps in gpu_icon");
    assert_eq!((payload.width, payload.height), (128, 128));
    assert_eq!(payload.mips.len(), 8);
    let (rw, rh, bytes) = item.icon.to_rgba().expect("Pixels::to_rgba");
    assert_eq!((rw, rh), (128, 128));
    assert_eq!(bytes.len(), 128 * 128 * 4);
}

#[test]
fn dock_uses_pressed_switch_optics_with_native_blur_and_its_own_shadow() {
    for dark in [false, true] {
        let spec = dock_liquid_glass_spec(dark);
        let theme = MacTheme { dark, ..MacTheme::default() };
        let switch = macos_kit::materials::physical_params_for_component(
            OpticalComponentKind::Switch,
            &theme,
            [1.0, 1.0, 0.0, 0.0],
        );
        let lens = spec.physical.expect("Dock needs physical refraction");
        assert!(spec.lip_bezel);
        assert_eq!(lens.profile_mode, switch.profile_mode);
        assert_eq!(lens.bezel_width_pt, switch.bezel_width_pt);
        assert_eq!(lens.glass_thickness_pt, switch.glass_thickness_pt);
        assert_eq!(lens.ior, switch.ior);
        assert_eq!(lens.dispersion, switch.dispersion);
        assert_eq!(lens.opposite_rim_gain, switch.opposite_rim_gain);
        assert_eq!(lens.frost_mix, 0.0);
        assert_eq!(spec.frost_radius, 10.0);
        assert_eq!(dock_frost_radius(0), 0.0);
        assert_eq!(dock_frost_radius(100), 40.0);
        assert_eq!(dock_frost_radius(101), 40.0);
        assert_eq!(spec.corner_smoothing, 0.6);
        assert_eq!(spec.dark_mode, dark);
        assert!(spec.hollow_shadow.is_none());
        assert!(spec.directional_specular_rim);
        assert!(spec.inside_stroke.is_none());
        assert_eq!(lens.tint_alpha, 0.0);
        assert_eq!(spec.base_fills[0].1, macos_optical::FigmaBlendMode::Luminosity);
        assert!(spec.base_fills[0].0[3] > 0.30);

        let clear = crate::dock::dock_liquid_glass_spec_styled(dark, false);
        assert_eq!(
            clear.physical.expect("Clear Dock needs physical refraction").tint_alpha,
            if dark { 0.10 } else { 0.065 }
        );
        assert_eq!(clear.base_fills[0].0[3], 0.0);
    }
}

#[test]
fn dock_tooltip_suppressed_for_multi_window_apps_and_open_dock_popovers() {
    let mut apps = DockItemState::new_apps_launcher(crate::i18n::UiLocale::EnUs);
    apps.window_count = 4; // Virtual `rune:apps` keeps its tooltip regardless of window_count.
    let mut single = DockItemState::new("notes", "Notes");
    single.is_running = true;
    single.window_count = 1;
    let mut multi = DockItemState::new("explorer", "File Explorer");
    multi.is_running = true;
    multi.window_count = 2;

    let mut state = DockState::new(
        vec![apps, single, multi],
        crate::state::DockCallbacks::default(),
        (900.0, DOCK_WINDOW_HEIGHT_DIP),
    );
    state.snap_fisheye_envelope(1.0);
    let bounds = state.current_resting_bounds();

    // Slot 0 (`rune:apps`): tooltip stays visible.
    let cx_apps = bounds.x + dock_slot_center_x(0, 3);
    state.set_hover_window_x(Some(cx_apps));
    assert_eq!(state.hovered_index, Some(0));
    assert!(state.is_tooltip_visible());

    // Slot 1 (single window): tooltip visible; opening any Dock popover hides it cleanly.
    let cx_single = bounds.x + dock_slot_center_x(1, 3);
    state.set_hover_window_x(Some(cx_single));
    assert_eq!(state.hovered_index, Some(1));
    assert!(state.is_tooltip_visible());
    assert_eq!(state.tooltip_label(), "Notes");

    assert!(state.set_tooltip_suppressed_by_popover(true));
    assert!(state.is_tooltip_suppressed_by_popover());
    assert!(!state.is_tooltip_visible());
    assert!(!state.set_tooltip_suppressed_by_popover(true));

    assert!(state.set_tooltip_suppressed_by_popover(false));
    assert!(!state.is_tooltip_suppressed_by_popover());
    assert!(state.is_tooltip_visible());

    // Slot 2 (multi-window `window_count >= 2`): fisheye stays hovered, tooltip strictly hidden.
    let cx_multi = bounds.x + dock_slot_center_x(2, 3);
    state.set_hover_window_x(Some(cx_multi));
    assert_eq!(state.hovered_index, Some(2));
    assert!(!state.is_tooltip_visible());
    assert_eq!(state.tooltip_label(), "");

    // Live window-count transition (single `1` -> multi `2` -> single `1`) updates tooltip in place.
    state.set_hover_window_x(Some(cx_single));
    assert!(state.is_tooltip_visible());
    let mut updated = state.items.clone();
    updated[1].window_count = 2;
    state.set_items(updated);
    assert!(!state.is_tooltip_visible(), "promoting hovered slot to >= 2 windows must hide tooltip");

    let mut reverted = state.items.clone();
    reverted[1].window_count = 1;
    state.set_items(reverted);
    assert!(state.is_tooltip_visible(), "closing down to 1 window restores tooltip");
}

#[test]
fn native_dock_icon_omits_rectangular_shadow_plate() {
    use rune::{Env, Runtime};

    let rgba = vec![255u8; 32 * 32 * 4];
    let mut native = DockItemState::with_straight_rgba("native.app", "Native", 32, 32, rgba.clone());
    native.is_pinned = true;
    native.use_squircle_tile = false;

    let mut tiled = DockItemState::with_straight_rgba("tiled.app", "Tiled", 32, 32, rgba);
    tiled.is_pinned = true;
    tiled.use_squircle_tile = true;

    let state = DockState::new(
        vec![native, tiled],
        crate::state::DockCallbacks::default(),
        (720.0, DOCK_WINDOW_HEIGHT_DIP),
    );
    let mut rt = Runtime::new(
        state,
        dock_view,
        (720.0, DOCK_WINDOW_HEIGHT_DIP),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    assert!(rt.presented("dock-img-native.app").is_some());
    assert!(
        rt.presented("dock-shadow-native.app").is_none(),
        "native icons must not render the rectangular plate shadow behind transparent artwork"
    );
    assert!(rt.presented("dock-img-tiled.app").is_some());
    assert!(
        rt.presented("dock-shadow-tiled.app").is_some(),
        "tiled squircle icons retain their contact shadow plate"
    );
}

#[test]
fn dock_tooltip_native_capsule_preserves_three_visual_states_without_in_window_blur() {
    use crate::colors::{dock_tooltip_capsule_border, dock_tooltip_capsule_gradient};

    let (light_top, light_bot) = dock_tooltip_capsule_gradient(false, false);
    let (dark_top, dark_bot) = dock_tooltip_capsule_gradient(true, false);
    let (rt_light_top, rt_light_bot) = dock_tooltip_capsule_gradient(false, true);
    let (rt_dark_top, rt_dark_bot) = dock_tooltip_capsule_gradient(true, true);

    assert!((0.84..=0.92).contains(&light_top.a) && (0.84..=0.92).contains(&light_bot.a));
    assert!((0.80..=0.88).contains(&dark_top.a) && (0.80..=0.88).contains(&dark_bot.a));
    assert!(rt_light_top.a >= 0.96 && rt_light_bot.a >= 0.96);
    assert!(rt_dark_top.a >= 0.96 && rt_dark_bot.a >= 0.96);
    assert!(dock_tooltip_capsule_border(false, true).a > dock_tooltip_capsule_border(false, false).a);
    assert!(dock_tooltip_capsule_border(true, true).a > dock_tooltip_capsule_border(true, false).a);

    for (dark, rt_mode) in [(false, false), (true, false), (true, true)] {
        let mut state = DockState::new(
            vec![DockItemState::new("notes", "Notes")],
            crate::state::DockCallbacks::default(),
            (720.0, DOCK_WINDOW_HEIGHT_DIP),
        );
        state.dark = dark;
        state.reduce_transparency = rt_mode;
        state.snap_fisheye_envelope(1.0);
        let bounds = state.current_resting_bounds();
        state.set_hover_window_x(Some(bounds.x + dock_slot_center_x(0, 1)));
        assert!(state.is_tooltip_visible());

        let mut rt = rune::Runtime::new(
            state,
            dock_view,
            (720.0, DOCK_WINDOW_HEIGHT_DIP),
            rune::Env::new(dark, 1.5),
        );
        rt.frame(0.0);
        assert!(rt.presented("dock-tooltip-capsule").is_some());
        assert!(rt.presented("dock-tooltip-label").is_some());
    }
}
