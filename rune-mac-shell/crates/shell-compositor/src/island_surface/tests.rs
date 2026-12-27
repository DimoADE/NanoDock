use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::controller::CaptureExclusionCache;
use super::*;
use crate::CompositorError;
use crate::backdrop::{BackdropRegion, BackdropStyle};
use crate::hit_test::{DockDragCaptureCancelReason, DockDropFilesEvent, RectPx};
use crate::window_style::total_set_window_pos_count;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::HDROP;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowDisplayAffinity, GetWindowLongPtrW,
    HTCLIENT, HTTRANSPARENT, IsWindowVisible, MA_NOACTIVATE, SMTO_ABORTIFHUNG, SMTO_NORMAL,
    SendMessageTimeoutW, SendMessageW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_MOUSEACTIVATE, WM_NCHITTEST, WS_EX_ACCEPTFILES, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::w;

fn base_input() -> IslandPlacementInput {
    let mon = RectPx::new(0, 0, 1920, 1080);
    IslandPlacementInput {
        monitor_bounds_px: mon,
        work_area_px: RectPx::new(0, 32, 1920, 1080),
        menubar_height_px: 32,
        menubar_safe_center_gap_px: None,
        dock_edge: None,
        dock_rect_px: None,
        surface_size_px: (240, 36),
        island_edge: IslandDockEdge::TopMenubarFusion,
        align: IslandHorizontalAlign::Center,
        scale_factor: 1.0,
        flush_to_edge: false,
    }
}

#[test]
fn top_menubar_fusion_anchors_to_physical_monitor_center_despite_asymmetric_gap() {
    // Asymmetric MenuBar gap [500, 1500] (midpoint 1000) MUST NOT shift island off physical
    // monitor center 960 -> width 240 anchors strictly at [840, 1080].
    let mut input = base_input();
    input.menubar_safe_center_gap_px = Some([500, 1500]);
    let r = compute_island_window_rect_px(&input);
    assert_eq!(r, RectPx::new(840, 0, 1080, 36));
    assert_eq!((r.left + r.right) / 2, 960);

    // Changing app menu width (shifting gap to [1750, 1900]) leaves expanded panel dead-center on
    // physical monitor center 960 -> [750, 1170].
    input.menubar_safe_center_gap_px = Some([1750, 1900]);
    input.surface_size_px = (420, 160);
    let r_expanded = compute_island_window_rect_px(&input);
    assert_eq!(r_expanded, RectPx::new(750, 0, 1170, 160));
    assert_eq!((r_expanded.left + r_expanded.right) / 2, 960);

    // Non-Center alignments still respect edge margins and monitor bounds.
    input.surface_size_px = (240, 36);
    input.align = IslandHorizontalAlign::Left;
    assert_eq!(compute_island_window_rect_px(&input), RectPx::new(12, 0, 252, 36));
    input.align = IslandHorizontalAlign::Right;
    assert_eq!(
        compute_island_window_rect_px(&input),
        RectPx::new(1920 - 12 - 240, 0, 1920 - 12, 36)
    );

    // Negative-X secondary monitor anchors strictly to physical center -960 despite asymmetric gap.
    let mut left_mon = base_input();
    left_mon.monitor_bounds_px = RectPx::new(-1920, 0, 0, 1080);
    left_mon.work_area_px = RectPx::new(-1920, 32, 0, 1080);
    left_mon.menubar_safe_center_gap_px = Some([-1400, -600]);
    let r_neg = compute_island_window_rect_px(&left_mon);
    assert_eq!(r_neg, RectPx::new(-1080, 0, -840, 36));
    assert_eq!((r_neg.left + r_neg.right) / 2, -960);
}

#[test]
fn compute_symmetric_safe_width_px_preserves_monitor_center_across_gaps() {
    let mon = RectPx::new(0, 0, 1920, 1080);
    // Asymmetric gap [500, 1500] around center 960 -> min(460, 540) * 2 = 920.
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([500, 1500])), Some(920));
    // Opposite asymmetry [300, 1200] around center 960 -> min(660, 240) * 2 = 480.
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([300, 1200])), Some(480));
    // Symmetric full-width gap -> full monitor width.
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([-100, 2200])), Some(1920));
    // Valid gap that does not straddle physical monitor center -> Some(0).
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([1000, 1500])), Some(0));
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([200, 960])), Some(0));
    // Absent / invalid / empty monitor -> None.
    assert_eq!(compute_symmetric_safe_width_px(mon, None), None);
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([1500, 500])), None);
    assert_eq!(compute_symmetric_safe_width_px(mon, Some([960, 960])), None);
    assert_eq!(compute_symmetric_safe_width_px(RectPx::default(), Some([500, 1500])), None);

    // Negative-X secondary monitor [-1920, 0], center -960, gap [-1400, -600] -> min(440, 360)*2 = 720.
    let left_mon = RectPx::new(-1920, 0, 0, 1080);
    assert_eq!(
        compute_symmetric_safe_width_px(left_mon, Some([-1400, -600])),
        Some(720)
    );
}

#[test]
fn top_floating_respects_menubar_gap_scale_and_three_alignments() {
    // With menubar_height_px = 48 at 1.5x -> gap = round(8 * 1.5) = 12 -> y = 60, margin = 18.
    let mut input = base_input();
    input.island_edge = IslandDockEdge::TopFloating;
    input.menubar_height_px = 48;
    input.scale_factor = 1.5;
    input.surface_size_px = (300, 54);

    input.align = IslandHorizontalAlign::Center;
    let center = compute_island_window_rect_px(&input);
    assert_eq!(center, RectPx::new(810, 60, 1110, 114));

    input.align = IslandHorizontalAlign::Left;
    let left = compute_island_window_rect_px(&input);
    assert_eq!(left, RectPx::new(18, 60, 318, 114));

    input.align = IslandHorizontalAlign::Right;
    let right = compute_island_window_rect_px(&input);
    assert_eq!(right, RectPx::new(1920 - 18 - 300, 60, 1920 - 18, 114));

    // When menubar_height_px == 0 -> gap = round(6 * 1.5) = 9.
    input.menubar_height_px = 0;
    input.align = IslandHorizontalAlign::Center;
    let no_mb = compute_island_window_rect_px(&input);
    assert_eq!(no_mb.top, 9);
}

#[test]
fn vertical_and_bottom_edges_avoid_dock_on_same_edge_only() {
    // LeftVertical without Dock -> x = 12
    let mut left_in = base_input();
    left_in.island_edge = IslandDockEdge::LeftVertical;
    left_in.surface_size_px = (48, 220);
    let r_left_free = compute_island_window_rect_px(&left_in);
    assert_eq!(r_left_free.left, 12);

    // LeftVertical with Left Dock [0, 200, 74, 880] -> shifted past dock.right + 8 = 82
    left_in.dock_edge = Some(IslandDockEdge::LeftVertical);
    left_in.dock_rect_px = Some(RectPx::new(0, 200, 74, 880));
    let r_left_avoid = compute_island_window_rect_px(&left_in);
    assert_eq!(r_left_avoid.left, 82);
    assert_eq!(r_left_avoid.width(), 48);

    // RightVertical with Right Dock [1840, 200, 1920, 880] -> shifted left of dock.left - 8
    let mut right_in = base_input();
    right_in.island_edge = IslandDockEdge::RightVertical;
    right_in.surface_size_px = (48, 220);
    right_in.dock_edge = Some(IslandDockEdge::RightVertical);
    right_in.dock_rect_px = Some(RectPx::new(1840, 200, 1920, 880));
    let r_right_avoid = compute_island_window_rect_px(&right_in);
    assert_eq!(r_right_avoid.right, 1840 - 8);
    assert_eq!(r_right_avoid.width(), 48);

    // BottomEdge with Bottom Dock [560, 1004, 1360, 1076] -> shifted above dock.top - 8
    let mut bot_in = base_input();
    bot_in.island_edge = IslandDockEdge::BottomEdge;
    bot_in.surface_size_px = (260, 40);
    bot_in.dock_edge = Some(IslandDockEdge::BottomEdge);
    bot_in.dock_rect_px = Some(RectPx::new(560, 1004, 1360, 1076));
    let r_bot_avoid = compute_island_window_rect_px(&bot_in);
    assert_eq!(r_bot_avoid.bottom, 1004 - 8);
    assert_eq!(r_bot_avoid.top, 1004 - 8 - 40);

    // BottomEdge with Left Dock -> NOT shifted vertically (different edge!)
    bot_in.dock_edge = Some(IslandDockEdge::LeftVertical);
    bot_in.dock_rect_px = Some(RectPx::new(0, 200, 74, 880));
    let r_bot_diff = compute_island_window_rect_px(&bot_in);
    assert_eq!(r_bot_diff.bottom, 1080 - 12);
}

#[test]
fn flush_to_edge_aligns_zero_gap_on_all_edges_while_preserving_floating_margins() {
    // TopFloating + flush_to_edge sits cleanly beneath an active MenuBar (avoiding overlapping
    // MenuBar left menus / right tray) and flushes to monitor top when MenuBar is hidden (0 px).
    let mut top_in = base_input();
    top_in.island_edge = IslandDockEdge::TopFloating;
    top_in.menubar_height_px = 40;
    top_in.surface_size_px = (240, 36);
    assert_eq!(compute_island_window_rect_px(&top_in).top, 48); // floating keeps menubar + 8px gap
    top_in.flush_to_edge = true;
    assert_eq!(compute_island_window_rect_px(&top_in).top, 40);

    top_in.menubar_height_px = 0;
    assert_eq!(compute_island_window_rect_px(&top_in).top, 0);

    // TopMenubarFusion stays flush at monitor top even when MenuBar is active.
    top_in.menubar_height_px = 40;
    top_in.island_edge = IslandDockEdge::TopMenubarFusion;
    assert_eq!(compute_island_window_rect_px(&top_in).top, 0);

    // BottomEdge: flush_to_edge aligns bottom == monitor_bounds_px.bottom, still clears same-edge Dock.
    let mut bot_in = base_input();
    bot_in.island_edge = IslandDockEdge::BottomEdge;
    bot_in.surface_size_px = (260, 40);
    assert_eq!(compute_island_window_rect_px(&bot_in).bottom, 1080 - 12);
    bot_in.flush_to_edge = true;
    let r_bot_flush = compute_island_window_rect_px(&bot_in);
    assert_eq!(r_bot_flush.bottom, 1080);
    assert_eq!(r_bot_flush.top, 1080 - 40);

    bot_in.dock_edge = Some(IslandDockEdge::BottomEdge);
    bot_in.dock_rect_px = Some(RectPx::new(560, 1004, 1360, 1076));
    let r_bot_dock = compute_island_window_rect_px(&bot_in);
    assert_eq!(r_bot_dock.bottom, 1004 - 8);

    for corner in [IslandHorizontalAlign::Left, IslandHorizontalAlign::Right] {
        bot_in.align = corner;
        let r_corner = compute_island_window_rect_px(&bot_in);
        assert_eq!(r_corner.bottom, 1080);
        assert!(is_island_rect_flush_to_anchor_edge(r_corner, bot_in.monitor_bounds_px, IslandDockEdge::BottomEdge, bot_in.menubar_height_px, bot_in.dock_edge, bot_in.dock_rect_px));
    }

    // LeftVertical: flush_to_edge aligns left == monitor_bounds_px.left, still clears same-edge Dock.
    let mut left_in = base_input();
    left_in.island_edge = IslandDockEdge::LeftVertical;
    left_in.surface_size_px = (48, 220);
    assert_eq!(compute_island_window_rect_px(&left_in).left, 12);
    left_in.flush_to_edge = true;
    assert_eq!(compute_island_window_rect_px(&left_in).left, 0);

    left_in.dock_edge = Some(IslandDockEdge::LeftVertical);
    left_in.dock_rect_px = Some(RectPx::new(0, 200, 74, 880));
    assert_eq!(compute_island_window_rect_px(&left_in).left, 82);

    // RightVertical: flush_to_edge aligns right == monitor_bounds_px.right (left == right - w).
    let mut right_in = base_input();
    right_in.island_edge = IslandDockEdge::RightVertical;
    right_in.surface_size_px = (48, 220);
    assert_eq!(compute_island_window_rect_px(&right_in).right, 1920 - 12);
    right_in.flush_to_edge = true;
    let r_right_flush = compute_island_window_rect_px(&right_in);
    assert_eq!(r_right_flush.left, 1920 - 48);
    assert_eq!(r_right_flush.right, 1920);
}

#[test]
fn auto_hide_probe_rects_match_dip_dimensions_for_all_edges() {
    let mon = RectPx::new(0, 0, 2560, 1440);
    // 1.5x scale: 72 * 1.5 = 108 px, 6 * 1.5 = 9 px, margin = 18 px
    let top_c = compute_auto_hide_probe_rect_px(
        IslandDockEdge::TopFloating,
        IslandHorizontalAlign::Center,
        mon,
        1.5,
    );
    assert_eq!(top_c.width(), 108);
    assert_eq!(top_c.height(), 9);
    assert_eq!(top_c.top, 0);
    assert_eq!(top_c.left, (2560 - 108) / 2);

    let top_l = compute_auto_hide_probe_rect_px(
        IslandDockEdge::TopMenubarFusion,
        IslandHorizontalAlign::Left,
        mon,
        1.5,
    );
    assert_eq!(top_l, RectPx::new(18, 0, 126, 9));

    let bot_r = compute_auto_hide_probe_rect_px(
        IslandDockEdge::BottomEdge,
        IslandHorizontalAlign::Right,
        mon,
        1.5,
    );
    assert_eq!(bot_r, RectPx::new(2560 - 18 - 108, 1440 - 9, 2560 - 18, 1440));

    let left = compute_auto_hide_probe_rect_px(
        IslandDockEdge::LeftVertical,
        IslandHorizontalAlign::Center,
        mon,
        1.5,
    );
    assert_eq!(left.width(), 9);
    assert_eq!(left.height(), 108);
    assert_eq!(left.left, 0);
    assert_eq!(left.top, (1440 - 108) / 2);

    let right = compute_auto_hide_probe_rect_px(
        IslandDockEdge::RightVertical,
        IslandHorizontalAlign::Center,
        mon,
        1.5,
    );
    assert_eq!(right.width(), 9);
    assert_eq!(right.height(), 108);
    assert_eq!(right.right, 2560);
    assert_eq!(right.top, (1440 - 108) / 2);
}

#[test]
fn bridge_canvas_guard_enforces_same_monitor_and_clamps_padding() {
    let mon = RectPx::new(0, 0, 1920, 1080);
    let main = RectPx::new(860, 8, 1060, 44);
    let detached_same = RectPx::new(1120, 20, 1220, 56);

    let canvas = compute_bridge_canvas_rect_px(main, detached_same, mon, 24)
        .expect("same-monitor detached pill produces bridge canvas");
    assert_eq!(canvas, RectPx::new(836, 0, 1244, 80));

    // Detached pill dragged onto secondary monitor (center outside `mon`) -> None!
    let detached_other = RectPx::new(1930, 100, 2050, 140);
    assert!(compute_bridge_canvas_rect_px(main, detached_other, mon, 24).is_none());

    // Detached pill partially crossing monitor boundary, center still outside -> None!
    let detached_mostly_outside = RectPx::new(1900, 100, 2020, 140);
    assert!(compute_bridge_canvas_rect_px(main, detached_mostly_outside, mon, 24).is_none());
}

#[test]
fn rect_edge_gap_dip_handles_overlap_axis_aligned_and_diagonal() {
    let a = RectPx::new(100, 100, 200, 150);
    // Overlapping -> 0.0
    assert_eq!(rect_edge_gap_dip(a, RectPx::new(150, 120, 250, 180), 1.5), 0.0);
    // Touching edge -> 0.0
    assert_eq!(rect_edge_gap_dip(a, RectPx::new(200, 100, 280, 150), 2.0), 0.0);
    // Purely horizontal 120 px at 1.5x -> 80.0 DIP
    assert!((rect_edge_gap_dip(a, RectPx::new(320, 110, 400, 140), 1.5) - 80.0).abs() < 1e-4);
    // Purely vertical 60 px at 2.0x -> 30.0 DIP
    assert!((rect_edge_gap_dip(a, RectPx::new(110, 210, 190, 250), 2.0) - 30.0).abs() < 1e-4);
    // Diagonal 30x40 px at 1.0x -> 50.0 DIP
    assert!((rect_edge_gap_dip(a, RectPx::new(230, 190, 300, 240), 1.0) - 50.0).abs() < 1e-4);
}

#[test]
fn snap_point_to_edge_detects_all_four_edges_and_thirds_alignment() {
    let mon = RectPx::new(0, 0, 1920, 1080);
    let thresh = 48;

    // Middle of screen -> None
    assert_eq!(snap_point_to_edge((960, 540), mon, thresh), None);

    // Top left / center / right
    assert_eq!(
        snap_point_to_edge((200, 20), mon, thresh),
        Some((IslandDockEdge::TopFloating, IslandHorizontalAlign::Left))
    );
    assert_eq!(
        snap_point_to_edge((960, 10), mon, thresh),
        Some((IslandDockEdge::TopFloating, IslandHorizontalAlign::Center))
    );
    assert_eq!(
        snap_point_to_edge((1700, 30), mon, thresh),
        Some((IslandDockEdge::TopFloating, IslandHorizontalAlign::Right))
    );

    // Bottom left / right halves (never bottom-center behind the Dock)
    assert_eq!(snap_point_to_edge((200, 1060), mon, thresh), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Left)));
    assert_eq!(snap_point_to_edge((950, 1075), mon, thresh), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Left)));
    assert_eq!(snap_point_to_edge((970, 1075), mon, thresh), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Right)));
    assert_eq!(snap_point_to_edge((1750, 1050), mon, thresh), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Right)));

    // Left and right vertical edges
    assert_eq!(
        snap_point_to_edge((18, 540), mon, thresh),
        Some((IslandDockEdge::LeftVertical, IslandHorizontalAlign::Center))
    );
    assert_eq!(
        snap_point_to_edge((1900, 540), mon, thresh),
        Some((IslandDockEdge::RightVertical, IslandHorizontalAlign::Center))
    );

    // Far outside monitor -> None
    assert_eq!(snap_point_to_edge((2400, 540), mon, thresh), None);

    // Unbounded nearest_edge_for_point resolves closest of all 4 edges even from screen interior.
    assert_eq!(
        nearest_edge_for_point((300, 260), mon),
        Some((IslandDockEdge::TopFloating, IslandHorizontalAlign::Left))
    );
    assert_eq!(nearest_edge_for_point((950, 880), mon), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Left)));
    assert_eq!(nearest_edge_for_point((970, 880), mon), Some((IslandDockEdge::BottomEdge, IslandHorizontalAlign::Right)));
    assert_eq!(
        nearest_edge_for_point((200, 540), mon),
        Some((IslandDockEdge::LeftVertical, IslandHorizontalAlign::Center))
    );
    assert_eq!(
        nearest_edge_for_point((1750, 540), mon),
        Some((IslandDockEdge::RightVertical, IslandHorizontalAlign::Center))
    );
}

fn pack_lparam_xy(x: i32, y: i32) -> LPARAM {
    let lx = (x as i16 as u16) as usize;
    let ly = (y as i16 as u16) as usize;
    LPARAM((lx | (ly << 16)) as isize)
}

#[test]
fn live_island_surface_controller_styles_hit_regions_bounds_dedup_and_hide() {
    let hwnd = unsafe {
        let hinstance = GetModuleHandleW(None).expect("GetModuleHandleW");
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("shell-compositor-test-island-surface"),
            WS_POPUP,
            400,
            40,
            320,
            80,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("CreateWindowExW")
    };

    let mut ctrl =
        IslandSurfaceController::attach(hwnd.0 as isize, BackdropStyle::clear_glass())
            .expect("attach IslandSurfaceController");

    assert_eq!(ctrl.hwnd(), hwnd.0 as isize);
    assert!(!ctrl.is_visible());
    assert!(ctrl.is_paint_suppressed());
    assert!(unsafe { !IsWindowVisible(hwnd).as_bool() });

    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
    assert_ne!(ex_style & WS_EX_TOPMOST.0, 0, "must set WS_EX_TOPMOST");
    assert_ne!(ex_style & WS_EX_TOOLWINDOW.0, 0, "must set WS_EX_TOOLWINDOW");
    assert_ne!(ex_style & WS_EX_NOACTIVATE.0, 0, "must set WS_EX_NOACTIVATE");
    assert_ne!(ex_style & WS_EX_LAYERED.0, 0, "need per-pixel layered input coverage");
    assert_eq!(ex_style & WS_EX_TRANSPARENT.0, 0, "must NOT set WS_EX_TRANSPARENT");

    // WM_MOUSEACTIVATE unconditionally returns MA_NOACTIVATE.
    let mut ma_out: usize = 0;
    let sent_ma = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_MOUSEACTIVATE,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL | SMTO_ABORTIFHUNG,
            250,
            Some(&mut ma_out),
        )
    };
    assert_ne!(sent_ma.0, 0);
    assert_eq!(ma_out as isize, MA_NOACTIVATE as isize);

    // Show at [400, 40, 720, 120] and verify redundant set_bounds_px makes 0 extra SetWindowPos calls.
    let win_rect = RectPx::new(400, 40, 720, 120);
    ctrl.set_bounds_px(win_rect, true).expect("show bounds");
    assert!(ctrl.is_visible());
    assert!(!ctrl.is_paint_suppressed());
    assert!(unsafe { IsWindowVisible(hwnd).as_bool() });

    let before_swp = total_set_window_pos_count();
    ctrl.set_bounds_px(win_rect, true).expect("redundant bounds noop");
    assert_eq!(
        total_set_window_pos_count(),
        before_swp,
        "identical bounds + show must skip SetWindowPos"
    );

    // Two active pill hit rects inside the 320x80 window: main [20..180, 10..50] + detached [220..300, 10..50].
    ctrl.update_hit_regions(vec![
        RectPx::new(20, 10, 180, 50),
        RectPx::new(220, 10, 300, 50),
    ]);

    let query_hit = |sx: i32, sy: i32| -> isize {
        let mut out: usize = 0;
        let sent = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_NCHITTEST,
                WPARAM(0),
                pack_lparam_xy(sx, sy),
                SMTO_NORMAL | SMTO_ABORTIFHUNG,
                250,
                Some(&mut out),
            )
        };
        assert_ne!(sent.0, 0);
        out as isize
    };

    // Inside main pill (client 100, 30 -> screen 500, 70) -> HTCLIENT
    assert_eq!(query_hit(500, 70), HTCLIENT as isize);
    // Inside detached pill (client 260, 30 -> screen 660, 70) -> HTCLIENT
    assert_eq!(query_hit(660, 70), HTCLIENT as isize);
    // Transparent air gap between pills (client 200, 30 -> screen 600, 70) -> HTTRANSPARENT
    assert_eq!(query_hit(600, 70), HTTRANSPARENT as isize);

    // Global click-through toggle overrides active hit regions -> HTTRANSPARENT everywhere.
    ctrl.set_click_through_all(true);
    assert_eq!(query_hit(500, 70), HTTRANSPARENT as isize);
    ctrl.set_click_through_all(false);
    assert_eq!(query_hit(500, 70), HTCLIENT as isize);

    // Backdrop sync with enabled = false (Obsidian / Reduce Transparency) succeeds cleanly and hides backdrop.
    ctrl.sync_backdrop_regions(
        &[BackdropRegion::new(20.0, 10.0, 160.0, 40.0, 20.0)],
        BackdropStyle::clear_glass(),
        false,
    )
    .expect("sync backdrop disabled");
    assert!(!ctrl.is_backdrop_enabled());
    if let Some(bd) = ctrl.backdrop() {
        assert!(!bd.is_visible());
    }

    ctrl.ensure_topmost().expect("ensure_topmost");
    ctrl.yield_below_screenshot(None).expect("yield_below_screenshot");

    // Capture exclusion (WDA_EXCLUDEFROMCAPTURE) cached toggle on live HWND.
    assert!(!ctrl.is_excluded_from_capture());
    ctrl.set_exclude_from_capture(false)
        .expect("initial false is cached no-op");
    if ctrl.set_exclude_from_capture(true).is_ok() {
        assert!(ctrl.is_excluded_from_capture());
        let mut affinity: u32 = 0;
        if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok() {
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }
        // Repeated true is a cached no-op.
        ctrl.set_exclude_from_capture(true)
            .expect("cached true no-op");
        ctrl.set_exclude_from_capture(false)
            .expect("restore WDA_NONE");
        assert!(!ctrl.is_excluded_from_capture());
        if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) }.is_ok() {
            assert_eq!(affinity, WDA_NONE.0);
        }
    }

    // File drop (WM_DROPFILES / DragAcceptFiles) toggle updates WS_EX_ACCEPTFILES cleanly.
    assert!(!ctrl.is_file_drop_enabled());
    ctrl.set_file_drop_enabled(true);
    assert!(ctrl.is_file_drop_enabled());
    let ex_drop_on = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
    assert_ne!(
        ex_drop_on & WS_EX_ACCEPTFILES.0,
        0,
        "set_file_drop_enabled(true) must set WS_EX_ACCEPTFILES"
    );
    ctrl.set_file_drop_enabled(false);
    assert!(!ctrl.is_file_drop_enabled());
    let ex_drop_off = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
    assert_eq!(
        ex_drop_off & WS_EX_ACCEPTFILES.0,
        0,
        "set_file_drop_enabled(false) must clear WS_EX_ACCEPTFILES"
    );

    ctrl.hide().expect("hide");
    assert!(!ctrl.is_visible());
    assert!(ctrl.is_paint_suppressed());
    assert!(unsafe { !IsWindowVisible(hwnd).as_bool() });

    drop(ctrl);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn apply_oled_shift_px_shifts_and_clamps_strictly_inside_monitor_bounds() {
    let mon = RectPx::new(0, 0, 1920, 1080);
    let center = RectPx::new(860, 40, 1060, 76);

    // Interior shift preserves exact dimensions.
    let shifted = apply_oled_shift_px(center, 3, -2, mon);
    assert_eq!(shifted, RectPx::new(863, 38, 1063, 74));
    assert_eq!((shifted.width(), shifted.height()), (200, 36));

    // Top-left edge clamping prevents negative out-of-bounds.
    let top_left = RectPx::new(0, 0, 200, 36);
    assert_eq!(
        apply_oled_shift_px(top_left, -4, -3, mon),
        RectPx::new(0, 0, 200, 36)
    );

    // Bottom-right edge clamping prevents exceeding monitor right/bottom.
    let bot_right = RectPx::new(1720, 1044, 1920, 1080);
    assert_eq!(
        apply_oled_shift_px(bot_right, 5, 5, mon),
        RectPx::new(1720, 1044, 1920, 1080)
    );

    // Negative-X secondary monitor clamping.
    let left_mon = RectPx::new(-1920, 0, 0, 1080);
    let neg_rect = RectPx::new(-1920, 1040, -1720, 1076);
    assert_eq!(
        apply_oled_shift_px(neg_rect, -8, 10, left_mon),
        RectPx::new(-1920, 1044, -1720, 1080)
    );

    // Extreme shifts never overflow i32 and remain strictly inside monitor bounds.
    let extreme_pos = apply_oled_shift_px(center, i32::MAX, i32::MAX, mon);
    assert_eq!(extreme_pos, RectPx::new(1720, 1044, 1920, 1080));
    let extreme_neg = apply_oled_shift_px(center, i32::MIN, i32::MIN, mon);
    assert_eq!(extreme_neg, RectPx::new(0, 0, 200, 36));

    // Oversized rect is safely clamped to monitor bounds; empty rects return unchanged.
    let oversized = RectPx::new(-100, -50, 2500, 1500);
    assert_eq!(apply_oled_shift_px(oversized, 2, 2, mon), mon);
    assert_eq!(
        apply_oled_shift_px(RectPx::default(), 2, 2, mon),
        RectPx::default()
    );
    assert_eq!(apply_oled_shift_px(center, 2, 2, RectPx::default()), center);
}

#[test]
fn capture_exclusion_cache_dedups_calls_and_preserves_state_on_error() {
    let mut cache = CaptureExclusionCache::new();
    let mut calls = Vec::new();

    assert!(!cache.is_excluded());
    // Same as default (false) -> 0 calls.
    assert!(!cache.apply_if_changed(false, |v| {
        calls.push(v);
        Ok(())
    }).expect("noop false"));
    assert!(calls.is_empty());

    // Transition false -> true triggers apply once.
    assert!(cache.apply_if_changed(true, |v| {
        calls.push(v);
        Ok(())
    }).expect("enable true"));
    assert!(cache.is_excluded());
    assert_eq!(calls, vec![true]);

    // Repeated true is a cached no-op.
    assert!(!cache.apply_if_changed(true, |v| {
        calls.push(v);
        Ok(())
    }).expect("cached true"));
    assert_eq!(calls, vec![true]);

    // Failed apply must NOT flip cached state, allowing subsequent retry.
    let err = cache.apply_if_changed(false, |_| Err(CompositorError::InvalidHwnd(0)));
    assert!(err.is_err());
    assert!(cache.is_excluded());

    // Successful retry false commits cached state.
    assert!(cache.apply_if_changed(false, |v| {
        calls.push(v);
        Ok(())
    }).expect("disable false"));
    assert!(!cache.is_excluded());
    assert_eq!(calls, vec![true, false]);
}

#[test]
fn file_drop_helpers_handle_null_hdrop_and_convert_multi_paths() {
    let null_paths = unsafe { extract_hdrop_paths(HDROP(std::ptr::null_mut())) };
    assert!(null_paths.is_empty());
    let zero_wparam = unsafe { extract_hdrop_paths_from_wparam(0) };
    assert!(zero_wparam.is_empty());

    let ev = DockDropFilesEvent {
        paths: vec![
            PathBuf::from(r"C:\Users\Demo\report.pdf"),
            PathBuf::from(""),
            PathBuf::from(r"D:\Workspace\Folder"),
        ],
        client_x_px: 120,
        client_y_px: 20,
        client_x_dip: 80.0,
        client_y_dip: 13.3,
        dpi_scale: 1.5,
    };
    assert_eq!(
        drop_event_paths_as_strings(&ev),
        vec![
            r"C:\Users\Demo\report.pdf".to_owned(),
            r"D:\Workspace\Folder".to_owned(),
        ]
    );
}

#[test]
fn auto_hide_probe_rect_for_input_aligns_with_compact_projection_across_all_edges() {
    // 1. TopFloating: placed directly below menubar_height_px (avoiding MenuBar collision and
    //    36px jump), horizontally aligned with compact capsule for Left / Center / Right.
    let mut top_float = base_input();
    top_float.island_edge = IslandDockEdge::TopFloating;
    top_float.menubar_height_px = 36;
    top_float.scale_factor = 1.5; // probe: 108 x 9, margin: 18
    for align in [
        IslandHorizontalAlign::Left,
        IslandHorizontalAlign::Center,
        IslandHorizontalAlign::Right,
    ] {
        top_float.align = align;
        let probe = compute_auto_hide_probe_rect_px_for_input(&top_float);
        let compact = compute_island_window_rect_px(&top_float);
        assert_eq!(probe.width(), 108);
        assert_eq!(probe.height(), 9);
        assert_eq!(probe.top, 36, "TopFloating probe must sit directly below MenuBar");
        assert_eq!(probe.bottom, 45);
        match align {
            IslandHorizontalAlign::Left => assert_eq!(probe.left, compact.left),
            IslandHorizontalAlign::Right => assert_eq!(probe.right, compact.right),
            IslandHorizontalAlign::Center => {
                let probe_cx = (probe.left + probe.right) / 2;
                let compact_cx = (compact.left + compact.right) / 2;
                assert!((probe_cx - compact_cx).abs() <= 1);
            }
        }
    }
    // TopFloating with hidden MenuBar (0 px) sits flush at mon.top.
    top_float.menubar_height_px = 0;
    top_float.align = IslandHorizontalAlign::Center;
    assert_eq!(compute_auto_hide_probe_rect_px_for_input(&top_float).top, 0);

    // 2. TopMenubarFusion: flush at mon.top and centered strictly on physical monitor center
    //    when Center, ignoring asymmetric menubar_safe_center_gap_px.
    let mut fusion = base_input();
    fusion.island_edge = IslandDockEdge::TopMenubarFusion;
    fusion.align = IslandHorizontalAlign::Center;
    fusion.menubar_safe_center_gap_px = Some([500, 1500]); // asymmetric midpoint 1000 != center 960
    let fusion_probe = compute_auto_hide_probe_rect_px_for_input(&fusion);
    let fusion_compact = compute_island_window_rect_px(&fusion);
    assert_eq!(fusion_probe, RectPx::new(924, 0, 996, 6));
    assert_eq!(
        (fusion_probe.left + fusion_probe.right) / 2,
        (fusion_compact.left + fusion_compact.right) / 2
    );
    assert_eq!((fusion_probe.left + fusion_probe.right) / 2, 960);

    // TopMenubarFusion on negative-X secondary monitor centers strictly at physical center -960.
    let mut fusion_neg = fusion;
    fusion_neg.monitor_bounds_px = RectPx::new(-1920, 0, 0, 1080);
    fusion_neg.work_area_px = RectPx::new(-1920, 32, 0, 1080);
    fusion_neg.menubar_safe_center_gap_px = Some([-1400, -600]);
    let neg_probe = compute_auto_hide_probe_rect_px_for_input(&fusion_neg);
    assert_eq!(neg_probe, RectPx::new(-996, 0, -924, 6));

    // TopMenubarFusion with non-Center align falls back to aligned_x.
    fusion.align = IslandHorizontalAlign::Left;
    assert_eq!(
        compute_auto_hide_probe_rect_px_for_input(&fusion),
        RectPx::new(12, 0, 84, 6)
    );

    // 3. BottomEdge: Bottom-Right stays flush at mon.bottom even with centered Bottom Dock;
    //    only Center alignment lifts above dock.top.
    let mut bottom = base_input();
    bottom.island_edge = IslandDockEdge::BottomEdge;
    bottom.align = IslandHorizontalAlign::Right;
    let bot_free = compute_auto_hide_probe_rect_px_for_input(&bottom);
    assert_eq!(bot_free, RectPx::new(1920 - 12 - 72, 1080 - 6, 1920 - 12, 1080));

    bottom.dock_edge = Some(IslandDockEdge::BottomEdge);
    bottom.dock_rect_px = Some(RectPx::new(560, 1004, 1360, 1076));
    assert_eq!(compute_auto_hide_probe_rect_px_for_input(&bottom), bot_free);

    bottom.align = IslandHorizontalAlign::Center;
    let bot_dock = compute_auto_hide_probe_rect_px_for_input(&bottom);
    assert_eq!(bot_dock.bottom, 1004);
    assert_eq!(bot_dock.top, 1004 - 6);

    // Non-matching dock edge does not displace bottom probe.
    bottom.align = IslandHorizontalAlign::Right;
    bottom.dock_edge = Some(IslandDockEdge::LeftVertical);
    bottom.dock_rect_px = Some(RectPx::new(0, 200, 74, 880));
    assert_eq!(compute_auto_hide_probe_rect_px_for_input(&bottom), bot_free);

    // 4. LeftVertical & RightVertical: centered vertically within [mon.top + menubar_h, mon.bottom]
    //    (matching compact capsule vertical center) and shifted past same-side Dock only.
    let mut left = base_input();
    left.island_edge = IslandDockEdge::LeftVertical;
    left.menubar_height_px = 32;
    left.surface_size_px = (48, 220);
    let left_probe_free = compute_auto_hide_probe_rect_px_for_input(&left);
    let left_compact = compute_island_window_rect_px(&left);
    assert_eq!(left_probe_free.left, 0);
    assert_eq!(left_probe_free.width(), 6);
    assert_eq!(left_probe_free.height(), 72);
    assert_eq!(
        (left_probe_free.top + left_probe_free.bottom) / 2,
        (left_compact.top + left_compact.bottom) / 2,
        "LeftVertical probe must share vertical center with compact capsule"
    );

    left.dock_edge = Some(IslandDockEdge::LeftVertical);
    left.dock_rect_px = Some(RectPx::new(0, 200, 74, 880));
    let left_probe_dock = compute_auto_hide_probe_rect_px_for_input(&left);
    assert_eq!(left_probe_dock.left, 74);
    assert_eq!(left_probe_dock.right, 80);

    let mut right = base_input();
    right.island_edge = IslandDockEdge::RightVertical;
    right.menubar_height_px = 32;
    right.surface_size_px = (48, 220);
    let right_probe_free = compute_auto_hide_probe_rect_px_for_input(&right);
    let right_compact = compute_island_window_rect_px(&right);
    assert_eq!(right_probe_free.right, 1920);
    assert_eq!(
        (right_probe_free.top + right_probe_free.bottom) / 2,
        (right_compact.top + right_compact.bottom) / 2,
        "RightVertical probe must share vertical center with compact capsule"
    );

    right.dock_edge = Some(IslandDockEdge::RightVertical);
    right.dock_rect_px = Some(RectPx::new(1840, 200, 1920, 880));
    let right_probe_dock = compute_auto_hide_probe_rect_px_for_input(&right);
    assert_eq!(right_probe_dock.right, 1840);
    assert_eq!(right_probe_dock.left, 1840 - 6);
}

#[test]
fn is_island_rect_flush_to_edge_enforces_2px_tolerance_and_dock_downgrade() {
    let mon = RectPx::new(0, 0, 1920, 1080);

    // Empty rects always return false.
    assert!(!is_island_rect_flush_to_edge(
        RectPx::default(),
        mon,
        IslandDockEdge::TopMenubarFusion
    ));
    assert!(!is_island_rect_flush_to_edge(
        RectPx::new(800, 0, 1000, 36),
        RectPx::default(),
        IslandDockEdge::TopMenubarFusion
    ));

    // Top edges: 0, 1, 2 px tolerance -> true; 3 px -> false.
    for edge in [IslandDockEdge::TopMenubarFusion, IslandDockEdge::TopFloating] {
        assert!(is_island_rect_flush_to_edge(RectPx::new(800, 0, 1040, 36), mon, edge));
        assert!(is_island_rect_flush_to_edge(RectPx::new(800, 2, 1040, 38), mon, edge));
        assert!(!is_island_rect_flush_to_edge(RectPx::new(800, 3, 1040, 39), mon, edge));
    }

    // TopFloating with flush_to_edge=true and active MenuBar sits below MenuBar -> not flush to physical top edge.
    let mut top_float_mb = base_input();
    top_float_mb.island_edge = IslandDockEdge::TopFloating;
    top_float_mb.menubar_height_px = 32;
    top_float_mb.flush_to_edge = true;
    let r_below_mb = compute_island_window_rect_px(&top_float_mb);
    assert_eq!(r_below_mb.top, 32);
    assert!(!is_island_rect_flush_to_edge(
        r_below_mb,
        mon,
        IslandDockEdge::TopFloating
    ));

    // TopFloating with flush_to_edge=true and hidden MenuBar -> flush to physical top edge.
    top_float_mb.menubar_height_px = 0;
    let r_top_flush = compute_island_window_rect_px(&top_float_mb);
    assert!(is_island_rect_flush_to_edge(
        r_top_flush,
        mon,
        IslandDockEdge::TopFloating
    ));

    // BottomEdge: flush without dock -> true (including 2px OLED shift); displaced by Bottom Dock -> false!
    let mut bot = base_input();
    bot.island_edge = IslandDockEdge::BottomEdge;
    bot.flush_to_edge = true;
    let r_bot_flush = compute_island_window_rect_px(&bot);
    assert!(is_island_rect_flush_to_edge(
        r_bot_flush,
        mon,
        IslandDockEdge::BottomEdge
    ));
    let r_bot_oled = apply_oled_shift_px(r_bot_flush, 2, -2, mon);
    assert!(is_island_rect_flush_to_edge(
        r_bot_oled,
        mon,
        IslandDockEdge::BottomEdge
    ));
    assert!(!is_island_rect_flush_to_edge(
        RectPx::new(800, 1040, 1040, 1077),
        mon,
        IslandDockEdge::BottomEdge
    ));

    bot.dock_edge = Some(IslandDockEdge::BottomEdge);
    bot.dock_rect_px = Some(RectPx::new(560, 1004, 1360, 1076));
    let r_bot_dock = compute_island_window_rect_px(&bot);
    assert!(
        !is_island_rect_flush_to_edge(r_bot_dock, mon, IslandDockEdge::BottomEdge),
        "same-side Bottom Dock must cause EdgeNotch -> Capsule downgrade"
    );

    // LeftVertical & RightVertical: flush vs 2px tolerance vs Dock pushback.
    assert!(is_island_rect_flush_to_edge(
        RectPx::new(2, 400, 50, 620),
        mon,
        IslandDockEdge::LeftVertical
    ));
    assert!(!is_island_rect_flush_to_edge(
        RectPx::new(3, 400, 51, 620),
        mon,
        IslandDockEdge::LeftVertical
    ));
    assert!(is_island_rect_flush_to_edge(
        RectPx::new(1870, 400, 1918, 620),
        mon,
        IslandDockEdge::RightVertical
    ));
    assert!(!is_island_rect_flush_to_edge(
        RectPx::new(1869, 400, 1917, 620),
        mon,
        IslandDockEdge::RightVertical
    ));

    // Multi-monitor guard: a rect on an adjacent monitor sharing y=0 must NOT match primary monitor.
    let adjacent_rect = RectPx::new(2100, 0, 2340, 36);
    assert!(!is_island_rect_flush_to_edge(
        adjacent_rect,
        mon,
        IslandDockEdge::TopMenubarFusion
    ));
    // Negative-X secondary monitor works accurately.
    let left_mon = RectPx::new(-1920, 0, 0, 1080);
    assert!(is_island_rect_flush_to_edge(
        RectPx::new(-1918, 400, -1870, 620),
        left_mon,
        IslandDockEdge::LeftVertical
    ));
}

#[test]
fn live_island_surface_drag_capture_recovers_on_capturechanged_cancelmode_and_hide() {
    let hinstance = unsafe { GetModuleHandleW(None).expect("GetModuleHandleW") };
    let island_hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("shell-compositor-test-island-drag-capture"),
            WS_POPUP,
            400,
            40,
            320,
            80,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("CreateWindowExW island")
    };
    let other_hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("shell-compositor-test-island-other"),
            WS_POPUP,
            100,
            100,
            120,
            120,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("CreateWindowExW other")
    };

    let mut ctrl =
        IslandSurfaceController::attach(island_hwnd.0 as isize, BackdropStyle::clear_glass())
            .expect("attach IslandSurfaceController");
    ctrl.set_bounds_px(RectPx::new(400, 40, 720, 120), true)
        .expect("show island");
    ctrl.update_hit_regions(vec![RectPx::new(20, 10, 300, 70)]);

    let cancels = Arc::new(Mutex::new(Vec::<DockDragCaptureCancelReason>::new()));
    let cancels_cb = Arc::clone(&cancels);
    ctrl.set_drag_cancel_hook(Some(Arc::new(move |reason| {
        cancels_cb.lock().expect("lock").push(reason);
    })));

    // 1. Real external capture steal (another HWND takes capture -> WM_CAPTURECHANGED).
    ctrl.begin_pointer_drag_capture()
        .expect("begin_pointer_drag_capture on WS_EX_NOACTIVATE island");
    assert!(ctrl.is_pointer_drag_capturing());
    assert_eq!(unsafe { GetCapture() }, island_hwnd);

    unsafe {
        let _ = SetCapture(other_hwnd);
    }
    assert!(!ctrl.is_pointer_drag_capturing());
    assert_eq!(unsafe { GetCapture() }, other_hwnd);
    assert_eq!(
        *cancels.lock().expect("lock"),
        vec![DockDragCaptureCancelReason::CaptureChanged]
    );
    unsafe {
        let _ = ReleaseCapture();
    }

    // 2. Synthetic WM_CAPTURECHANGED(0, 0) releases Win32 capture and invokes hook once.
    cancels.lock().expect("lock").clear();
    ctrl.set_pointer_drag_capture(true)
        .expect("set_pointer_drag_capture(true)");
    assert!(ctrl.is_pointer_drag_capturing());
    unsafe {
        let _ = SendMessageW(
            island_hwnd,
            WM_CAPTURECHANGED,
            Some(WPARAM(0)),
            Some(LPARAM(0)),
        );
    }
    assert!(!ctrl.is_pointer_drag_capturing());
    assert_ne!(unsafe { GetCapture() }, island_hwnd);
    assert_eq!(
        *cancels.lock().expect("lock"),
        vec![DockDragCaptureCancelReason::CaptureChanged]
    );

    // 3. WM_CANCELMODE (e.g., Alt-Tab / Win key / system modal) releases capture and invokes hook once.
    cancels.lock().expect("lock").clear();
    let handle = ctrl.drag_capture_handle();
    handle
        .begin_pointer_drag_capture()
        .expect("handle begin_pointer_drag_capture");
    assert!(ctrl.is_pointer_drag_capturing());
    unsafe {
        let _ = SendMessageW(island_hwnd, WM_CANCELMODE, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    assert!(!ctrl.is_pointer_drag_capturing());
    assert_ne!(unsafe { GetCapture() }, island_hwnd);
    assert_eq!(
        *cancels.lock().expect("lock"),
        vec![DockDragCaptureCancelReason::CancelMode]
    );

    // 4. Normal end_pointer_drag_capture / set_pointer_drag_capture(false) does NOT fire cancel hook.
    cancels.lock().expect("lock").clear();
    ctrl.begin_pointer_drag_capture()
        .expect("begin_pointer_drag_capture");
    assert!(ctrl.end_pointer_drag_capture());
    assert!(!ctrl.is_pointer_drag_capturing());
    assert_ne!(unsafe { GetCapture() }, island_hwnd);
    assert!(cancels.lock().expect("lock").is_empty());

    // 5. hide() while capturing releases Win32 capture cleanly so hidden HWND never locks input.
    ctrl.set_pointer_drag_capture(true)
        .expect("begin capture before hide");
    assert_eq!(unsafe { GetCapture() }, island_hwnd);
    ctrl.hide().expect("hide while capturing");
    assert!(!ctrl.is_pointer_drag_capturing());
    assert_ne!(unsafe { GetCapture() }, island_hwnd);

    drop(ctrl);
    unsafe {
        let _ = DestroyWindow(other_hwnd);
        let _ = DestroyWindow(island_hwnd);
    }
}

#[test]
fn auto_hide_wake_zone_covers_probe_across_all_five_edges_and_dpi_scales() {
    assert_eq!(ISLAND_CANVAS_SHADOW_PAD_DIP, 36.0);
    assert_eq!(ISLAND_AUTO_HIDE_WAKE_ALONG_PAD_DIP, 42.0);
    assert_eq!(ISLAND_AUTO_HIDE_WAKE_DEPTH_DIP, 20.0);

    // Empty monitor returns empty rect.
    let mut empty = base_input();
    empty.monitor_bounds_px = RectPx::default();
    assert_eq!(compute_auto_hide_wake_zone_px(&empty), RectPx::default());

    for scale in [1.0_f32, 1.5_f32, 2.0_f32] {
        let expected_along = (156.0 * scale).round() as i32;
        let expected_depth = (20.0 * scale).round() as i32;

        // 1. TopMenubarFusion: flush at mon.top, strictly centered on physical monitor center.
        let mut fusion = base_input();
        fusion.island_edge = IslandDockEdge::TopMenubarFusion;
        fusion.scale_factor = scale;
        fusion.menubar_safe_center_gap_px = Some([400, 1600]);
        let wz_fusion = compute_auto_hide_wake_zone_px(&fusion);
        let pr_fusion = compute_auto_hide_probe_rect_px_for_input(&fusion);
        assert_eq!((wz_fusion.width(), wz_fusion.height()), (expected_along, expected_depth));
        assert_eq!(wz_fusion.top, 0);
        assert_eq!((wz_fusion.left + wz_fusion.right) / 2, 960);
        assert!(wz_fusion.left <= pr_fusion.left && wz_fusion.right >= pr_fusion.right);
        assert!(wz_fusion.top <= pr_fusion.top && wz_fusion.bottom >= pr_fusion.bottom);

        // 2. TopFloating: anchored at mon.top + menubar_height_px when MenuBar visible, mon.top when 0.
        let mut floating = base_input();
        floating.island_edge = IslandDockEdge::TopFloating;
        floating.scale_factor = scale;
        floating.menubar_height_px = (32.0 * scale).round() as i32;
        for align in [
            IslandHorizontalAlign::Left,
            IslandHorizontalAlign::Center,
            IslandHorizontalAlign::Right,
        ] {
            floating.align = align;
            let wz = compute_auto_hide_wake_zone_px(&floating);
            let pr = compute_auto_hide_probe_rect_px_for_input(&floating);
            assert_eq!((wz.width(), wz.height()), (expected_along, expected_depth));
            assert_eq!(wz.top, floating.menubar_height_px);
            assert!(wz.left <= pr.left && wz.right >= pr.right);
            assert!(wz.top <= pr.top && wz.bottom >= pr.bottom);
        }
        floating.menubar_height_px = 0;
        floating.align = IslandHorizontalAlign::Center;
        let wz_no_mb = compute_auto_hide_wake_zone_px(&floating);
        assert_eq!(wz_no_mb.top, 0);
        assert_eq!(wz_no_mb.bottom, expected_depth);

        // 3. BottomEdge: flush at mon.bottom without dock; directly above dock.top with bottom dock.
        let mut bottom = base_input();
        bottom.island_edge = IslandDockEdge::BottomEdge;
        bottom.scale_factor = scale;
        let wz_bot = compute_auto_hide_wake_zone_px(&bottom);
        assert_eq!((wz_bot.width(), wz_bot.height()), (expected_along, expected_depth));
        assert_eq!(wz_bot.bottom, 1080);

        bottom.dock_edge = Some(IslandDockEdge::BottomEdge);
        bottom.dock_rect_px = Some(RectPx::new(560, 1000, 1360, 1076));
        let wz_bot_dock = compute_auto_hide_wake_zone_px(&bottom);
        assert_eq!(wz_bot_dock.bottom, 1000);
        assert_eq!(wz_bot_dock.top, 1000 - expected_depth);

        // 4. LeftVertical & RightVertical: 20 DIP wide x 156 DIP tall, respecting same-side Dock.
        let mut left = base_input();
        left.island_edge = IslandDockEdge::LeftVertical;
        left.scale_factor = scale;
        let wz_left = compute_auto_hide_wake_zone_px(&left);
        let pr_left = compute_auto_hide_probe_rect_px_for_input(&left);
        assert_eq!((wz_left.width(), wz_left.height()), (expected_depth, expected_along));
        assert_eq!(wz_left.left, 0);
        assert!(wz_left.top <= pr_left.top && wz_left.bottom >= pr_left.bottom);

        let mut right = base_input();
        right.island_edge = IslandDockEdge::RightVertical;
        right.scale_factor = scale;
        let wz_right = compute_auto_hide_wake_zone_px(&right);
        let pr_right = compute_auto_hide_probe_rect_px_for_input(&right);
        assert_eq!((wz_right.width(), wz_right.height()), (expected_depth, expected_along));
        assert_eq!(wz_right.right, 1920);
        assert!(wz_right.top <= pr_right.top && wz_right.bottom >= pr_right.bottom);
    }
}

#[test]
fn is_island_rect_flush_to_anchor_edge_preserves_top_floating_cat_ears_beneath_menubar() {
    let mon = RectPx::new(0, 0, 1920, 1080);

    // TopFloating with flush_to_edge=true and active MenuBar sits at mon.top + menubar_h:
    // anchor-edge check MUST return true so EdgeNotch cat ears stay visible right under MenuBar!
    let mut top_float = base_input();
    top_float.island_edge = IslandDockEdge::TopFloating;
    top_float.menubar_height_px = 36;
    top_float.flush_to_edge = true;
    let r_under_mb = compute_island_window_rect_px(&top_float);
    assert_eq!(r_under_mb.top, 36);
    assert!(is_island_rect_flush_to_anchor_edge(
        r_under_mb,
        mon,
        IslandDockEdge::TopFloating,
        36,
        None,
        None
    ));
    // Tolerance <= 2px around mon.top + menubar_h succeeds; 3px away fails.
    assert!(is_island_rect_flush_to_anchor_edge(
        RectPx::new(840, 38, 1080, 74),
        mon,
        IslandDockEdge::TopFloating,
        36,
        None,
        None
    ));
    assert!(!is_island_rect_flush_to_anchor_edge(
        RectPx::new(840, 39, 1080, 75),
        mon,
        IslandDockEdge::TopFloating,
        36,
        None,
        None
    ));

    // TopFloating with flush_to_edge=false (floating gap below MenuBar) -> false (Capsule).
    top_float.flush_to_edge = false;
    let r_floating_gap = compute_island_window_rect_px(&top_float);
    assert_eq!(r_floating_gap.top, 44);
    assert!(!is_island_rect_flush_to_anchor_edge(
        r_floating_gap,
        mon,
        IslandDockEdge::TopFloating,
        36,
        None,
        None
    ));

    // TopFloating flush to monitor top when MenuBar is hidden -> true.
    top_float.menubar_height_px = 0;
    top_float.flush_to_edge = true;
    let r_top = compute_island_window_rect_px(&top_float);
    assert!(is_island_rect_flush_to_anchor_edge(
        r_top,
        mon,
        IslandDockEdge::TopFloating,
        0,
        None,
        None
    ));

    // TopMenubarFusion only flush at mon.top (NOT at mon.top + menubar_h).
    assert!(is_island_rect_flush_to_anchor_edge(
        RectPx::new(840, 0, 1080, 36),
        mon,
        IslandDockEdge::TopMenubarFusion,
        36,
        None,
        None
    ));
    assert!(!is_island_rect_flush_to_anchor_edge(
        RectPx::new(840, 36, 1080, 72),
        mon,
        IslandDockEdge::TopMenubarFusion,
        36,
        None,
        None
    ));

    // BottomEdge: flush at mon.bottom -> true; pushed up by same-edge Bottom Dock -> false.
    let mut bot = base_input();
    bot.island_edge = IslandDockEdge::BottomEdge;
    bot.flush_to_edge = true;
    let r_bot = compute_island_window_rect_px(&bot);
    assert!(is_island_rect_flush_to_anchor_edge(
        r_bot,
        mon,
        IslandDockEdge::BottomEdge,
        32,
        None,
        None
    ));
    let dock = RectPx::new(560, 1004, 1360, 1076);
    bot.dock_edge = Some(IslandDockEdge::BottomEdge);
    bot.dock_rect_px = Some(dock);
    let r_bot_dock = compute_island_window_rect_px(&bot);
    assert!(!is_island_rect_flush_to_anchor_edge(
        r_bot_dock,
        mon,
        IslandDockEdge::BottomEdge,
        32,
        Some(IslandDockEdge::BottomEdge),
        Some(dock)
    ));

    // LeftVertical / RightVertical remain flush only when touching monitor left/right within <= 2px.
    assert!(is_island_rect_flush_to_anchor_edge(
        RectPx::new(0, 400, 48, 620),
        mon,
        IslandDockEdge::LeftVertical,
        32,
        None,
        None
    ));
    assert!(is_island_rect_flush_to_anchor_edge(
        RectPx::new(1872, 400, 1920, 620),
        mon,
        IslandDockEdge::RightVertical,
        32,
        None,
        None
    ));
}

#[test]
fn apply_oled_shift_for_edge_px_zeros_attached_axis_when_flush_to_edge() {
    let mon = RectPx::new(0, 0, 1920, 1080);

    // Horizontal EdgeNotch modes: dx shifts freely, dy is strictly zeroed so ears stay flush.
    let top_fusion = RectPx::new(840, 0, 1080, 36);
    assert_eq!(
        apply_oled_shift_for_edge_px(top_fusion, 3, 2, IslandDockEdge::TopMenubarFusion, true, mon),
        RectPx::new(843, 0, 1083, 36)
    );
    let top_float_mb = RectPx::new(840, 32, 1080, 68);
    assert_eq!(
        apply_oled_shift_for_edge_px(top_float_mb, -3, 2, IslandDockEdge::TopFloating, true, mon),
        RectPx::new(837, 32, 1077, 68)
    );
    let bot_flush = RectPx::new(840, 1044, 1080, 1080);
    assert_eq!(
        apply_oled_shift_for_edge_px(bot_flush, 2, -3, IslandDockEdge::BottomEdge, true, mon),
        RectPx::new(842, 1044, 1082, 1080)
    );

    // Vertical EdgeNotch modes: dy shifts freely, dx is strictly zeroed so ears stay flush.
    let left_flush = RectPx::new(0, 400, 48, 620);
    assert_eq!(
        apply_oled_shift_for_edge_px(left_flush, 3, -2, IslandDockEdge::LeftVertical, true, mon),
        RectPx::new(0, 398, 48, 618)
    );
    let right_flush = RectPx::new(1872, 400, 1920, 620);
    assert_eq!(
        apply_oled_shift_for_edge_px(right_flush, -3, 2, IslandDockEdge::RightVertical, true, mon),
        RectPx::new(1872, 402, 1920, 622)
    );

    // Floating capsule mode (flush_to_edge == false): both axes shift normally.
    assert_eq!(
        apply_oled_shift_for_edge_px(top_float_mb, 3, -2, IslandDockEdge::TopFloating, false, mon),
        RectPx::new(843, 30, 1083, 66)
    );
    assert_eq!(
        apply_oled_shift_for_edge_px(left_flush, 3, -2, IslandDockEdge::LeftVertical, false, mon),
        RectPx::new(3, 398, 51, 618)
    );
}

#[test]
fn live_island_surface_passes_cross_thread_window_from_point_through_transparent_canvas() {
    use std::sync::mpsc;
    use std::thread;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, HWND_TOPMOST, MSG, PostThreadMessageW, SWP_NOACTIVATE,
        SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, WM_QUIT, WindowFromPoint,
    };

    let win_rect = RectPx::new(640, 260, 960, 380);
    let (tx, rx) = mpsc::channel::<(u32, isize)>();
    let bg_thread = thread::spawn(move || {
        let tid = unsafe { GetCurrentThreadId() };
        let hinstance = unsafe { GetModuleHandleW(None).expect("GetModuleHandleW") };
        let bg_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("shell-compositor-test-island-bg"),
                WS_POPUP,
                win_rect.left,
                win_rect.top,
                win_rect.width(),
                win_rect.height(),
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("CreateWindowExW bg")
        };
        unsafe {
            let _ = SetWindowPos(
                bg_hwnd,
                Some(HWND_TOPMOST),
                win_rect.left,
                win_rect.top,
                win_rect.width(),
                win_rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        tx.send((tid, bg_hwnd.0 as isize)).expect("send bg hwnd");
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0).as_bool() } {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        unsafe {
            let _ = DestroyWindow(bg_hwnd);
        }
    });

    let (bg_tid, bg_raw) = rx.recv().expect("recv bg hwnd");
    let island_hwnd = unsafe {
        let hinstance = GetModuleHandleW(None).expect("GetModuleHandleW");
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("shell-compositor-test-island-cross-thread"),
            WS_POPUP,
            win_rect.left,
            win_rect.top,
            win_rect.width(),
            win_rect.height(),
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("CreateWindowExW island")
    };

    let ctrl = IslandSurfaceController::attach(island_hwnd.0 as isize, BackdropStyle::clear_glass())
        .expect("attach IslandSurfaceController");
    // Only [40..180, 20..60] is interactive; surrounding shadow/headroom canvas is click-through.
    ctrl.update_hit_regions(vec![RectPx::new(40, 20, 180, 60)]);
    ctrl.set_bounds_px(win_rect, true).expect("show island");

    let probe_from_other_thread = |pt: POINT| -> isize {
        thread::spawn(move || unsafe { WindowFromPoint(pt).0 as isize })
            .join()
            .expect("probe WindowFromPoint")
    };

    let pill_pt = POINT { x: win_rect.left + 100, y: win_rect.top + 40 };
    let air_pt = POINT { x: win_rect.left + 20, y: win_rect.top + 95 };
    assert_eq!(
        probe_from_other_thread(pill_pt),
        island_hwnd.0 as isize,
        "interactive capsule must catch cross-thread input"
    );
    assert_eq!(
        probe_from_other_thread(air_pt),
        bg_raw,
        "transparent canvas air must pass cross-thread WindowFromPoint through to underlying window"
    );

    ctrl.set_click_through_all(true);
    assert_eq!(
        probe_from_other_thread(pill_pt),
        bg_raw,
        "set_click_through_all(true) must pass cross-thread input through everywhere"
    );

    ctrl.set_click_through_all(false);
    assert_eq!(
        probe_from_other_thread(pill_pt),
        island_hwnd.0 as isize,
        "set_click_through_all(false) must restore capsule hit-testing"
    );

    drop(ctrl);
    unsafe {
        let _ = DestroyWindow(island_hwnd);
        let _ = PostThreadMessageW(bg_tid, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    let _ = bg_thread.join();
}

#[test]
fn live_island_surface_set_animating_defers_mask_shrink_and_flushes_on_settle() {
    let win_rect = RectPx::new(500, 200, 820, 320);
    let hwnd = unsafe {
        let hi = GetModuleHandleW(None).expect("GetModuleHandleW");
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("shell-compositor-test-island-animating"),
            WS_POPUP,
            win_rect.left, win_rect.top, win_rect.width(), win_rect.height(),
            None, None, Some(hi.into()), None,
        )
        .expect("CreateWindowExW")
    };

    let mut ctrl = IslandSurfaceController::attach(hwnd.0 as isize, BackdropStyle::clear_glass())
        .expect("attach");
    assert!(!ctrl.is_animating());
    ctrl.update_hit_regions(vec![RectPx::new(20, 10, 260, 70)]);
    ctrl.set_bounds_px(win_rect, true).expect("show");
    ctrl.sync_backdrop_regions(
        &[BackdropRegion::new(20.0, 10.0, 240.0, 60.0, 20.0)],
        BackdropStyle::clear_glass(),
        true,
    )
    .expect("sync backdrop");
    if let Some(bd) = ctrl.backdrop() {
        assert!(bd.uses_squircle_clip());
    }

    ctrl.set_animating(true);
    assert!(ctrl.is_animating());
    ctrl.update_hit_regions(vec![RectPx::new(60, 10, 220, 70)]);
    ctrl.sync_backdrop_regions(
        &[BackdropRegion::new(60.0, 10.0, 160.0, 60.0, 20.0)],
        BackdropStyle::clear_glass(),
        true,
    )
    .expect("sync backdrop animating");
    if let Some(bd) = ctrl.backdrop() {
        assert!(bd.is_animating() && !bd.uses_squircle_clip());
    }

    ctrl.set_animating(false);
    assert!(!ctrl.is_animating());
    if let Some(bd) = ctrl.backdrop() {
        assert!(!bd.is_animating() && bd.uses_squircle_clip());
    }

    drop(ctrl);
    unsafe { let _ = DestroyWindow(hwnd); }
}
