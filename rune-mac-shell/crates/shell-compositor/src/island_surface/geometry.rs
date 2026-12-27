//! Pure physical-pixel and multi-DPI placement geometry for NanoIsland.

use crate::hit_test::RectPx;

/// Default outer margin (DIPs) separating NanoIsland from screen edges in floating/edge modes.
pub const ISLAND_EDGE_MARGIN_DIP: f32 = 12.0;

/// Vertical gap (DIPs) below an active top MenuBar in [`IslandDockEdge::TopFloating`] mode.
pub const ISLAND_FLOATING_TOP_GAP_DIP: f32 = 8.0;

/// Vertical gap (DIPs) below the top monitor border when `menubar_height_px == 0`.
pub const ISLAND_FLOATING_TOP_GAP_NO_MENUBAR_DIP: f32 = 6.0;

/// Minimum breathing clearance (DIPs) kept between NanoIsland and NanoDock when sharing an edge.
pub const ISLAND_DOCK_CLEARANCE_DIP: f32 = 8.0;

/// Auto-hide edge probe strip length (DIPs) along the docked axis.
pub const ISLAND_AUTO_HIDE_PROBE_LENGTH_DIP: f32 = 72.0;

/// Auto-hide edge probe strip thickness (DIPs) perpendicular to the docked axis.
pub const ISLAND_AUTO_HIDE_PROBE_THICKNESS_DIP: f32 = 6.0;

/// Generous transparent canvas padding (DIPs) around the visible island capsule/notch so `22 DIP`
/// concave notch ears and `28..34 DIP` soft Gaussian drop shadows never clip at the HWND edge.
pub const ISLAND_CANVAS_SHADOW_PAD_DIP: f32 = 36.0;

/// Extra wake hot-zone padding (DIPs) added on each side along the docked edge around the
/// auto-hide edge probe strip (`72 + 42 * 2 = 156 DIP` total along-edge span).
pub const ISLAND_AUTO_HIDE_WAKE_ALONG_PAD_DIP: f32 = 42.0;

/// Wake hot-zone depth (DIPs) perpendicular to the docked edge for reliable auto-hide reveal.
pub const ISLAND_AUTO_HIDE_WAKE_DEPTH_DIP: f32 = 20.0;

/// Docking edge mode for NanoIsland on its active monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandDockEdge {
    /// Mode A: Fused seamlessly into the top MenuBar's safe center gap (aligned with monitor top).
    #[default]
    TopMenubarFusion,
    /// Mode B: Floating below the top MenuBar with configurable horizontal alignment.
    TopFloating,
    /// Mode C (Left): Docked vertically along the monitor's left edge.
    LeftVertical,
    /// Mode C (Right): Docked vertically along the monitor's right edge.
    RightVertical,
    /// Mode C (Bottom): Docked horizontally along the monitor's bottom edge.
    BottomEdge,
}

/// Horizontal alignment for top- and bottom-anchored NanoIsland placements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IslandHorizontalAlign {
    #[default]
    Center,
    Left,
    Right,
}

/// Complete physical-pixel layout input for [`compute_island_window_rect_px`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandPlacementInput {
    /// Full physical monitor rectangle in virtual-screen coordinates.
    pub monitor_bounds_px: RectPx,
    /// Usable monitor work area in virtual-screen coordinates.
    pub work_area_px: RectPx,
    /// Top MenuBar height in physical pixels (`0` when disabled or hidden).
    pub menubar_height_px: i32,
    /// Optional MenuBar safe center gap `[left_px, right_px]` in virtual-screen X coordinates.
    pub menubar_safe_center_gap_px: Option<[i32; 2]>,
    /// Optional active Dock edge when NanoDock is present on the same monitor.
    pub dock_edge: Option<IslandDockEdge>,
    /// Optional active Dock bounding rectangle in physical virtual-screen coordinates.
    pub dock_rect_px: Option<RectPx>,
    /// Desired NanoIsland surface `(width_px, height_px)` in physical pixels.
    pub surface_size_px: (i32, i32),
    /// Target NanoIsland docking edge mode.
    pub island_edge: IslandDockEdge,
    /// Horizontal alignment for horizontal edges (`Center`, `Left`, `Right`).
    pub align: IslandHorizontalAlign,
    /// Effective per-monitor DPI scale factor (`dpi / 96.0`, sanitized to `>= 0.5`).
    pub scale_factor: f32,
    /// When `true` (Edge Notch mode), dock flush to the monitor edge with `0 px` outer gap.
    pub flush_to_edge: bool,
}

#[inline]
fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale >= 0.5 {
        scale
    } else {
        1.0
    }
}

#[inline]
fn clamp_origin(origin: i32, extent: i32, min_bound: i32, max_bound: i32) -> i32 {
    let hi = (max_bound - extent).max(min_bound);
    origin.clamp(min_bound, hi)
}

#[inline]
fn aligned_x(
    align: IslandHorizontalAlign,
    min_x: i32,
    max_x: i32,
    width: i32,
    margin_px: i32,
) -> i32 {
    let raw = match align {
        IslandHorizontalAlign::Center => min_x + ((max_x - min_x) - width) / 2,
        IslandHorizontalAlign::Left => min_x + margin_px,
        IslandHorizontalAlign::Right => max_x - margin_px - width,
    };
    clamp_origin(raw, width, min_x, max_x)
}

/// Computes the physical virtual-screen [`RectPx`] for the NanoIsland overlay window across all 5
/// docking modes, anchoring `Center` strictly to the physical monitor center (never drifting with
/// asymmetric MenuBar gaps), clamping to monitor bounds, and avoiding same-edge NanoDock overlap.
pub fn compute_island_window_rect_px(input: &IslandPlacementInput) -> RectPx {
    let mon = input.monitor_bounds_px;
    if mon.is_empty() {
        return RectPx::default();
    }

    let scale = sanitize_scale(input.scale_factor);
    let w = input.surface_size_px.0.max(1).min(mon.width());
    let h = input.surface_size_px.1.max(1).min(mon.height());
    let margin_px = (ISLAND_EDGE_MARGIN_DIP * scale).round() as i32;
    let edge_margin_px = if input.flush_to_edge { 0 } else { margin_px };
    let dock_clear_px = (ISLAND_DOCK_CLEARANCE_DIP * scale).round() as i32;
    let menubar_h = input.menubar_height_px.max(0);

    let (x, y) = match input.island_edge {
        IslandDockEdge::TopMenubarFusion => {
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let y = clamp_origin(mon.top, h, mon.top, mon.bottom);
            (x, y)
        }
        IslandDockEdge::TopFloating => {
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let raw_y = if input.flush_to_edge {
                // Keep floating EdgeNotch cleanly beneath an active MenuBar instead of covering
                // MenuBar menus or tray icons; flush to monitor top when MenuBar is hidden.
                mon.top + menubar_h
            } else {
                let gap_dip = if menubar_h > 0 {
                    ISLAND_FLOATING_TOP_GAP_DIP
                } else {
                    ISLAND_FLOATING_TOP_GAP_NO_MENUBAR_DIP
                };
                mon.top + menubar_h + (gap_dip * scale).round() as i32
            };
            let y = clamp_origin(raw_y, h, mon.top, mon.bottom);
            (x, y)
        }
        IslandDockEdge::LeftVertical => {
            let mut x = mon.left + edge_margin_px;
            if input.dock_edge == Some(IslandDockEdge::LeftVertical)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                x = x.max(dock.right + dock_clear_px);
            }
            let x = clamp_origin(x, w, mon.left, mon.right);
            let top_span = (mon.top + menubar_h + margin_px).min(mon.bottom);
            let bottom_span = (mon.bottom - margin_px).max(top_span);
            let raw_y = top_span + ((bottom_span - top_span) - h) / 2;
            let y = clamp_origin(raw_y, h, mon.top, mon.bottom);
            (x, y)
        }
        IslandDockEdge::RightVertical => {
            let mut x = mon.right - edge_margin_px - w;
            if input.dock_edge == Some(IslandDockEdge::RightVertical)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                x = x.min(dock.left - dock_clear_px - w);
            }
            let x = clamp_origin(x, w, mon.left, mon.right);
            let top_span = (mon.top + menubar_h + margin_px).min(mon.bottom);
            let bottom_span = (mon.bottom - margin_px).max(top_span);
            let raw_y = top_span + ((bottom_span - top_span) - h) / 2;
            let y = clamp_origin(raw_y, h, mon.top, mon.bottom);
            (x, y)
        }
        IslandDockEdge::BottomEdge => {
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let mut y = mon.bottom - edge_margin_px - h;
            if input.align == IslandHorizontalAlign::Center
                && input.dock_edge == Some(IslandDockEdge::BottomEdge)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                y = y.min(dock.top - dock_clear_px - h);
            }
            let min_y = (mon.top + menubar_h).min(mon.bottom - h).max(mon.top);
            let y = clamp_origin(y, h, min_y, mon.bottom);
            (x, y)
        }
    };

    RectPx::new(x, y, x + w, y + h)
}

/// Computes the maximum symmetric physical-pixel width centered on the physical monitor center
/// that fits strictly inside `safe_gap_px` (`[gap_l, gap_r]`), i.e.
/// `2 * min(center - gl, gr - center)` after clamping the gap to `monitor_bounds_px`.
///
/// Allows the UI layer to shrink compact island width to clear asymmetric MenuBar menus or tray
/// icons without ever shifting the island's horizontal center away from the physical screen center.
/// Returns `None` when `monitor_bounds_px` is empty, `safe_gap_px` is `None`, or the clamped gap
/// is empty (`gr <= gl`); returns `Some(0)` when a valid gap does not straddle the monitor center.
pub fn compute_symmetric_safe_width_px(
    monitor_bounds_px: RectPx,
    safe_gap_px: Option<[i32; 2]>,
) -> Option<i32> {
    if monitor_bounds_px.is_empty() {
        return None;
    }
    let [gap_l, gap_r] = safe_gap_px?;
    if gap_r <= gap_l {
        return None;
    }

    let mon_l = i64::from(monitor_bounds_px.left);
    let mon_r = i64::from(monitor_bounds_px.right);
    let gl = i64::from(gap_l).clamp(mon_l, mon_r);
    let gr = i64::from(gap_r).clamp(mon_l, mon_r);
    if gr <= gl {
        return None;
    }

    // `two_center = 2 * center = mon_l + mon_r`. Using doubled coordinates equals
    // `2 * min(center - gl, gr - center)` exactly for even monitor widths and avoids losing 1 px
    // on odd widths.
    let two_center = mon_l + mon_r;
    let left_span = two_center - 2 * gl;
    let right_span = 2 * gr - two_center;
    let sym_width = left_span.min(right_span).max(0).min(mon_r - mon_l);
    Some(sym_width as i32)
}

/// Computes the thin physical-pixel auto-hide edge wake probe strip (`72 DIP × 6 DIP` for top and
/// bottom edges; `6 DIP × 72 DIP` for left and right edges).
pub fn compute_auto_hide_probe_rect_px(
    edge: IslandDockEdge,
    align: IslandHorizontalAlign,
    monitor_bounds_px: RectPx,
    scale: f32,
) -> RectPx {
    if monitor_bounds_px.is_empty() {
        return RectPx::default();
    }
    let s = sanitize_scale(scale);
    let len_px = (ISLAND_AUTO_HIDE_PROBE_LENGTH_DIP * s).round().max(1.0) as i32;
    let thick_px = (ISLAND_AUTO_HIDE_PROBE_THICKNESS_DIP * s).round().max(1.0) as i32;
    let margin_px = (ISLAND_EDGE_MARGIN_DIP * s).round() as i32;

    match edge {
        IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating => {
            let w = len_px.min(monitor_bounds_px.width());
            let h = thick_px.min(monitor_bounds_px.height());
            let x = aligned_x(align, monitor_bounds_px.left, monitor_bounds_px.right, w, margin_px);
            let y = monitor_bounds_px.top;
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::BottomEdge => {
            let w = len_px.min(monitor_bounds_px.width());
            let h = thick_px.min(monitor_bounds_px.height());
            let x = aligned_x(align, monitor_bounds_px.left, monitor_bounds_px.right, w, margin_px);
            let y = monitor_bounds_px.bottom - h;
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::LeftVertical => {
            let w = thick_px.min(monitor_bounds_px.width());
            let h = len_px.min(monitor_bounds_px.height());
            let x = monitor_bounds_px.left;
            let y = monitor_bounds_px.top + (monitor_bounds_px.height() - h) / 2;
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::RightVertical => {
            let w = thick_px.min(monitor_bounds_px.width());
            let h = len_px.min(monitor_bounds_px.height());
            let x = monitor_bounds_px.right - w;
            let y = monitor_bounds_px.top + (monitor_bounds_px.height() - h) / 2;
            RectPx::new(x, y, x + w, y + h)
        }
    }
}

/// Shared edge-anchored strip geometry used for both the thin auto-hide probe strip and the
/// generous screen-space wake hot-zone across all 5 docking edges.
fn compute_edge_strip_rect_px_for_input(
    input: &IslandPlacementInput,
    along_dip: f32,
    depth_dip: f32,
) -> RectPx {
    let mon = input.monitor_bounds_px;
    if mon.is_empty() {
        return RectPx::default();
    }
    let s = sanitize_scale(input.scale_factor);
    let along_px = (along_dip * s).round().max(1.0) as i32;
    let depth_px = (depth_dip * s).round().max(1.0) as i32;
    let margin_px = (ISLAND_EDGE_MARGIN_DIP * s).round() as i32;
    let menubar_h = input.menubar_height_px.max(0);

    match input.island_edge {
        IslandDockEdge::TopMenubarFusion => {
            let w = along_px.min(mon.width());
            let h = depth_px.min(mon.height());
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let y = clamp_origin(mon.top, h, mon.top, mon.bottom);
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::TopFloating => {
            let w = along_px.min(mon.width());
            let h = depth_px.min(mon.height());
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let y = clamp_origin(mon.top + menubar_h, h, mon.top, mon.bottom);
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::BottomEdge => {
            let w = along_px.min(mon.width());
            let h = depth_px.min(mon.height());
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let mut y = mon.bottom - h;
            if input.align == IslandHorizontalAlign::Center
                && input.dock_edge == Some(IslandDockEdge::BottomEdge)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                y = y.min(dock.top - h);
            }
            let min_y = (mon.top + menubar_h).min(mon.bottom - h).max(mon.top);
            let y = clamp_origin(y, h, min_y, mon.bottom);
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::LeftVertical => {
            let w = depth_px.min(mon.width());
            let h = along_px.min(mon.height());
            let mut x = mon.left;
            if input.dock_edge == Some(IslandDockEdge::LeftVertical)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                x = x.max(dock.right);
            }
            let x = clamp_origin(x, w, mon.left, mon.right);
            let usable_top = (mon.top + menubar_h).min(mon.bottom);
            let raw_y = usable_top + ((mon.bottom - usable_top) - h) / 2;
            let min_y = usable_top.min(mon.bottom - h).max(mon.top);
            let y = clamp_origin(raw_y, h, min_y, mon.bottom);
            RectPx::new(x, y, x + w, y + h)
        }
        IslandDockEdge::RightVertical => {
            let w = depth_px.min(mon.width());
            let h = along_px.min(mon.height());
            let mut x = mon.right - w;
            if input.dock_edge == Some(IslandDockEdge::RightVertical)
                && let Some(dock) = input.dock_rect_px
                && !dock.is_empty()
            {
                x = x.min(dock.left - w);
            }
            let x = clamp_origin(x, w, mon.left, mon.right);
            let usable_top = (mon.top + menubar_h).min(mon.bottom);
            let raw_y = usable_top + ((mon.bottom - usable_top) - h) / 2;
            let min_y = usable_top.min(mon.bottom - h).max(mon.top);
            let y = clamp_origin(raw_y, h, min_y, mon.bottom);
            RectPx::new(x, y, x + w, y + h)
        }
    }
}

/// Computes the thin physical-pixel auto-hide edge wake probe strip aligned along the same
/// horizontal/vertical projection as [`compute_island_window_rect_px`]:
///
/// - [`IslandDockEdge::TopFloating`]: placed directly below `menubar_height_px` when active so the
///   probe avoids colliding with the MenuBar and eliminates vertical jump on reveal.
/// - [`IslandDockEdge::TopMenubarFusion`]: flush at `mon.top`, anchored strictly to the physical
///   monitor center when `align == Center`.
/// - [`IslandDockEdge::BottomEdge`]: sits directly above a same-edge Dock (`dock.top - h`) when
///   present, or flush at `mon.bottom - h` otherwise.
/// - [`IslandDockEdge::LeftVertical`] / [`IslandDockEdge::RightVertical`]: centered vertically
///   within the usable span below `menubar_height_px` (`mon.top + menubar_height_px .. mon.bottom`),
///   shifting clear of a same-side Dock when present.
pub fn compute_auto_hide_probe_rect_px_for_input(input: &IslandPlacementInput) -> RectPx {
    compute_edge_strip_rect_px_for_input(
        input,
        ISLAND_AUTO_HIDE_PROBE_LENGTH_DIP,
        ISLAND_AUTO_HIDE_PROBE_THICKNESS_DIP,
    )
}

/// Computes a generous screen-space physical-pixel wake hot-zone around the hidden auto-hide edge
/// strip (`72 + 42 * 2 = 156 DIP` wide × `20 DIP` deep on horizontal edges; `20 DIP` wide ×
/// `156 DIP` tall on vertical edges), clamped to `monitor_bounds_px` and anchored at the exact
/// same edge and alignment as the island.
///
/// For [`IslandDockEdge::TopFloating`], anchors at `mon.top + menubar_height_px` when a MenuBar
/// is active, or flush at `mon.top` when `menubar_height_px == 0`.
pub fn compute_auto_hide_wake_zone_px(input: &IslandPlacementInput) -> RectPx {
    let along_dip = ISLAND_AUTO_HIDE_PROBE_LENGTH_DIP + 2.0 * ISLAND_AUTO_HIDE_WAKE_ALONG_PAD_DIP;
    compute_edge_strip_rect_px_for_input(input, along_dip, ISLAND_AUTO_HIDE_WAKE_DEPTH_DIP)
}

/// Returns `true` when `rect_px` physically touches the target screen edge of `monitor_bounds_px`
/// within `<= 2 px` tolerance (accounting for rounding and OLED pixel shift).
///
/// Enables the UI layer to cleanly downgrade `EdgeNotch` styling to `Capsule` whenever a
/// same-side Dock, active MenuBar, or floating margin pushes the island away from the physical
/// screen edge.
pub fn is_island_rect_flush_to_edge(
    rect_px: RectPx,
    monitor_bounds_px: RectPx,
    edge: IslandDockEdge,
) -> bool {
    const FLUSH_TOLERANCE_PX: i64 = 2;
    if rect_px.is_empty() || monitor_bounds_px.is_empty() {
        return false;
    }
    match edge {
        IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating => {
            let horiz_overlap =
                rect_px.right > monitor_bounds_px.left && rect_px.left < monitor_bounds_px.right;
            horiz_overlap
                && (i64::from(rect_px.top) - i64::from(monitor_bounds_px.top)).abs()
                    <= FLUSH_TOLERANCE_PX
        }
        IslandDockEdge::BottomEdge => {
            let horiz_overlap =
                rect_px.right > monitor_bounds_px.left && rect_px.left < monitor_bounds_px.right;
            horiz_overlap
                && (i64::from(monitor_bounds_px.bottom) - i64::from(rect_px.bottom)).abs()
                    <= FLUSH_TOLERANCE_PX
        }
        IslandDockEdge::LeftVertical => {
            let vert_overlap =
                rect_px.bottom > monitor_bounds_px.top && rect_px.top < monitor_bounds_px.bottom;
            vert_overlap
                && (i64::from(rect_px.left) - i64::from(monitor_bounds_px.left)).abs()
                    <= FLUSH_TOLERANCE_PX
        }
        IslandDockEdge::RightVertical => {
            let vert_overlap =
                rect_px.bottom > monitor_bounds_px.top && rect_px.top < monitor_bounds_px.bottom;
            vert_overlap
                && (i64::from(monitor_bounds_px.right) - i64::from(rect_px.right)).abs()
                    <= FLUSH_TOLERANCE_PX
        }
    }
}

/// Returns `true` when `rect_px` sits flush against its effective anchor edge within `<= 2 px`
/// tolerance, preserving `EdgeNotch` concave cat ears when [`IslandDockEdge::TopFloating`] is
/// anchored cleanly beneath an active MenuBar (`mon.top + menubar_height_px`).
///
/// - [`IslandDockEdge::TopMenubarFusion`]: flush when `|rect.top - mon.top| <= 2`.
/// - [`IslandDockEdge::TopFloating`]: flush when `|rect.top - (mon.top + menubar_height_px)| <= 2`
///   or `|rect.top - mon.top| <= 2`.
/// - [`IslandDockEdge::BottomEdge`], [`IslandDockEdge::LeftVertical`],
///   [`IslandDockEdge::RightVertical`]: flush when touching the corresponding physical monitor
///   edge within `<= 2 px` (a same-edge Dock's clearance pushes the island away from that edge and
///   naturally downgrades `EdgeNotch` to `Capsule`).
pub fn is_island_rect_flush_to_anchor_edge(
    rect_px: RectPx,
    monitor_bounds_px: RectPx,
    edge: IslandDockEdge,
    menubar_height_px: i32,
    dock_edge: Option<IslandDockEdge>,
    dock_rect_px: Option<RectPx>,
) -> bool {
    const FLUSH_TOLERANCE_PX: i64 = 2;
    let _ = (dock_edge, dock_rect_px);
    if rect_px.is_empty() || monitor_bounds_px.is_empty() {
        return false;
    }
    match edge {
        IslandDockEdge::TopFloating => {
            let horiz_overlap =
                rect_px.right > monitor_bounds_px.left && rect_px.left < monitor_bounds_px.right;
            let menubar_anchor_top =
                i64::from(monitor_bounds_px.top) + i64::from(menubar_height_px.max(0));
            horiz_overlap
                && ((i64::from(rect_px.top) - menubar_anchor_top).abs() <= FLUSH_TOLERANCE_PX
                    || (i64::from(rect_px.top) - i64::from(monitor_bounds_px.top)).abs()
                        <= FLUSH_TOLERANCE_PX)
        }
        IslandDockEdge::TopMenubarFusion
        | IslandDockEdge::BottomEdge
        | IslandDockEdge::LeftVertical
        | IslandDockEdge::RightVertical => {
            is_island_rect_flush_to_edge(rect_px, monitor_bounds_px, edge)
        }
    }
}

/// Computes the tight physical-pixel bounding union of `main_rect_px` and `detached_rect_px`
/// expanded by `pad_px` and clamped to `monitor_bounds_px`, returning `None` unless the center of
/// `detached_rect_px` lies inside `monitor_bounds_px` (mixed-DPI same-monitor safety guard).
pub fn compute_bridge_canvas_rect_px(
    main_rect_px: RectPx,
    detached_rect_px: RectPx,
    monitor_bounds_px: RectPx,
    pad_px: i32,
) -> Option<RectPx> {
    if main_rect_px.is_empty() || detached_rect_px.is_empty() || monitor_bounds_px.is_empty() {
        return None;
    }
    let cx = ((i64::from(detached_rect_px.left) + i64::from(detached_rect_px.right)) / 2) as i32;
    let cy = ((i64::from(detached_rect_px.top) + i64::from(detached_rect_px.bottom)) / 2) as i32;
    if !monitor_bounds_px.contains(cx, cy) {
        return None;
    }

    let pad = pad_px.max(0);
    let left = main_rect_px
        .left
        .min(detached_rect_px.left)
        .saturating_sub(pad)
        .max(monitor_bounds_px.left);
    let top = main_rect_px
        .top
        .min(detached_rect_px.top)
        .saturating_sub(pad)
        .max(monitor_bounds_px.top);
    let right = main_rect_px
        .right
        .max(detached_rect_px.right)
        .saturating_add(pad)
        .min(monitor_bounds_px.right);
    let bottom = main_rect_px
        .bottom
        .max(detached_rect_px.bottom)
        .saturating_add(pad)
        .min(monitor_bounds_px.bottom);

    let out = RectPx::new(left, top, right, bottom);
    (!out.is_empty()).then_some(out)
}

/// Computes the Euclidean edge-to-edge gap in logical DIPs between two physical rectangles
/// (`0.0` whenever the rectangles touch or overlap).
pub fn rect_edge_gap_dip(a_px: RectPx, b_px: RectPx, dpi_scale: f32) -> f32 {
    let scale = sanitize_scale(dpi_scale);
    let dx = if a_px.right < b_px.left {
        i64::from(b_px.left) - i64::from(a_px.right)
    } else if b_px.right < a_px.left {
        i64::from(a_px.left) - i64::from(b_px.right)
    } else {
        0
    } as f32;

    let dy = if a_px.bottom < b_px.top {
        i64::from(b_px.top) - i64::from(a_px.bottom)
    } else if b_px.bottom < a_px.top {
        i64::from(a_px.top) - i64::from(b_px.bottom)
    } else {
        0
    } as f32;

    dx.hypot(dy) / scale
}

/// Detects whether drag point `pt_px` lies within `threshold_px` of any of the four monitor edges
/// for magnetic `Alt+Drag` / right-drag NanoIsland repositioning.
///
/// Top-edge snaps resolve to `(IslandDockEdge::TopFloating, align)` (with horizontal thirds
/// mapping to `Left`, `Center`, `Right`), bottom-edge snaps to `(IslandDockEdge::BottomEdge, align)`,
/// and left/right vertical edges to `Center`.
pub fn snap_point_to_edge(
    pt_px: (i32, i32),
    monitor_bounds_px: RectPx,
    threshold_px: i32,
) -> Option<(IslandDockEdge, IslandHorizontalAlign)> {
    if monitor_bounds_px.is_empty() || threshold_px <= 0 {
        return None;
    }
    let (px, py) = pt_px;
    if px < monitor_bounds_px.left.saturating_sub(threshold_px)
        || px > monitor_bounds_px.right.saturating_add(threshold_px)
        || py < monitor_bounds_px.top.saturating_sub(threshold_px)
        || py > monitor_bounds_px.bottom.saturating_add(threshold_px)
    {
        return None;
    }

    let d_top = (i64::from(py) - i64::from(monitor_bounds_px.top)).abs();
    let d_bottom = (i64::from(monitor_bounds_px.bottom) - i64::from(py)).abs();
    let d_left = (i64::from(px) - i64::from(monitor_bounds_px.left)).abs();
    let d_right = (i64::from(monitor_bounds_px.right) - i64::from(px)).abs();

    let limit = i64::from(threshold_px);
    let mut best: Option<(i64, IslandDockEdge)> = None;
    for (dist, edge) in [
        (d_top, IslandDockEdge::TopFloating),
        (d_bottom, IslandDockEdge::BottomEdge),
        (d_left, IslandDockEdge::LeftVertical),
        (d_right, IslandDockEdge::RightVertical),
    ] {
        if dist <= limit && best.is_none_or(|(best_d, _)| dist < best_d) {
            best = Some((dist, edge));
        }
    }

    let (_, edge) = best?;
    let align = resolve_horizontal_align_for_edge(edge, px, monitor_bounds_px);
    Some((edge, align))
}

/// Resolves the closest of the four monitor edges for `pt_px` regardless of distance, used when a
/// main-island drag is released in the interior of a monitor so the capsule snaps cleanly to the
/// nearest edge (automatically selecting vertical layout on left/right edges).
pub fn nearest_edge_for_point(
    pt_px: (i32, i32),
    monitor_bounds_px: RectPx,
) -> Option<(IslandDockEdge, IslandHorizontalAlign)> {
    if monitor_bounds_px.is_empty() {
        return None;
    }
    let px = pt_px.0.clamp(monitor_bounds_px.left, monitor_bounds_px.right);
    let py = pt_px.1.clamp(monitor_bounds_px.top, monitor_bounds_px.bottom);

    let d_top = (i64::from(py) - i64::from(monitor_bounds_px.top)).abs();
    let d_bottom = (i64::from(monitor_bounds_px.bottom) - i64::from(py)).abs();
    let d_left = (i64::from(px) - i64::from(monitor_bounds_px.left)).abs();
    let d_right = (i64::from(monitor_bounds_px.right) - i64::from(px)).abs();

    let mut best = (d_top, IslandDockEdge::TopFloating);
    for candidate in [
        (d_bottom, IslandDockEdge::BottomEdge),
        (d_left, IslandDockEdge::LeftVertical),
        (d_right, IslandDockEdge::RightVertical),
    ] {
        if candidate.0 < best.0 {
            best = candidate;
        }
    }
    let align = resolve_horizontal_align_for_edge(best.1, px, monitor_bounds_px);
    Some((best.1, align))
}

fn resolve_horizontal_align_for_edge(
    edge: IslandDockEdge,
    px: i32,
    monitor_bounds_px: RectPx,
) -> IslandHorizontalAlign {
    match edge {
        IslandDockEdge::TopFloating => {
            let rel_x =
                (px - monitor_bounds_px.left) as f32 / monitor_bounds_px.width().max(1) as f32;
            if rel_x < (1.0 / 3.0) {
                IslandHorizontalAlign::Left
            } else if rel_x > (2.0 / 3.0) {
                IslandHorizontalAlign::Right
            } else {
                IslandHorizontalAlign::Center
            }
        }
        IslandDockEdge::BottomEdge => {
            let rel_x =
                (px - monitor_bounds_px.left) as f32 / monitor_bounds_px.width().max(1) as f32;
            if rel_x < 0.5 {
                IslandHorizontalAlign::Left
            } else {
                IslandHorizontalAlign::Right
            }
        }
        IslandDockEdge::LeftVertical
        | IslandDockEdge::RightVertical
        | IslandDockEdge::TopMenubarFusion => IslandHorizontalAlign::Center,
    }
}

/// Applies an OLED anti-burn-in pixel shift `(shift_x_px, shift_y_px)` to `rect` while clamping
/// the resulting rectangle strictly inside `monitor_bounds` so it never crosses monitor edges.
///
/// Uses `i64` intermediate arithmetic to guarantee overflow safety for arbitrary shift magnitudes.
/// Returns `rect` unchanged if either `rect` or `monitor_bounds` is empty.
pub fn apply_oled_shift_px(
    rect: RectPx,
    shift_x_px: i32,
    shift_y_px: i32,
    monitor_bounds: RectPx,
) -> RectPx {
    if rect.is_empty() || monitor_bounds.is_empty() {
        return rect;
    }

    let mon_w = i64::from(monitor_bounds.right) - i64::from(monitor_bounds.left);
    let mon_h = i64::from(monitor_bounds.bottom) - i64::from(monitor_bounds.top);
    let w = (i64::from(rect.right) - i64::from(rect.left)).min(mon_w);
    let h = (i64::from(rect.bottom) - i64::from(rect.top)).min(mon_h);

    let min_x = i64::from(monitor_bounds.left);
    let max_x = i64::from(monitor_bounds.right) - w;
    let min_y = i64::from(monitor_bounds.top);
    let max_y = i64::from(monitor_bounds.bottom) - h;

    let shifted_x = i64::from(rect.left) + i64::from(shift_x_px);
    let shifted_y = i64::from(rect.top) + i64::from(shift_y_px);

    let x = shifted_x.clamp(min_x, max_x) as i32;
    let y = shifted_y.clamp(min_y, max_y) as i32;
    RectPx::new(x, y, (i64::from(x) + w) as i32, (i64::from(y) + h) as i32)
}

/// Applies an OLED anti-burn-in pixel shift `(dx_px, dy_px)` to `rect_px` while clamping strictly
/// inside `monitor_bounds_px`, suppressing the shift axis perpendicular to the docked edge when
/// `flush_to_edge` is `true` (`EdgeNotch` mode).
///
/// - Horizontal edges (`TopMenubarFusion`, `TopFloating`, `BottomEdge`) with `flush_to_edge`:
///   `dy_px` is zeroed so concave notch ears never detach vertically from the monitor or MenuBar.
/// - Vertical edges (`LeftVertical`, `RightVertical`) with `flush_to_edge`:
///   `dx_px` is zeroed so concave notch ears never detach horizontally from the monitor edge.
/// - Floating capsule mode (`flush_to_edge == false`): applies both axes identically to
///   [`apply_oled_shift_px`].
pub fn apply_oled_shift_for_edge_px(
    rect_px: RectPx,
    dx_px: i32,
    dy_px: i32,
    edge: IslandDockEdge,
    flush_to_edge: bool,
    monitor_bounds_px: RectPx,
) -> RectPx {
    let (eff_dx, eff_dy) = if flush_to_edge {
        match edge {
            IslandDockEdge::TopMenubarFusion
            | IslandDockEdge::TopFloating
            | IslandDockEdge::BottomEdge => (dx_px, 0),
            IslandDockEdge::LeftVertical | IslandDockEdge::RightVertical => (0, dy_px),
        }
    } else {
        (dx_px, dy_px)
    };
    apply_oled_shift_px(rect_px, eff_dx, eff_dy, monitor_bounds_px)
}
