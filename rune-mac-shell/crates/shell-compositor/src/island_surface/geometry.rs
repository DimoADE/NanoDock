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
/// docking modes, honoring MenuBar safe center gaps, monitor clamping, and automatic NanoDock
/// overlap avoidance when sharing the same edge.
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
            let x = match input.menubar_safe_center_gap_px {
                Some([gap_l, gap_r]) if gap_r > gap_l => {
                    let gl = gap_l.clamp(mon.left, mon.right);
                    let gr = gap_r.clamp(gl, mon.right);
                    if gr > gl {
                        let centered = gl + ((gr - gl) - w) / 2;
                        let in_gap = if w <= gr - gl {
                            clamp_origin(centered, w, gl, gr)
                        } else {
                            centered
                        };
                        clamp_origin(in_gap, w, mon.left, mon.right)
                    } else {
                        aligned_x(input.align, mon.left, mon.right, w, margin_px)
                    }
                }
                _ => aligned_x(input.align, mon.left, mon.right, w, margin_px),
            };
            let y = clamp_origin(mon.top, h, mon.top, mon.bottom);
            (x, y)
        }
        IslandDockEdge::TopFloating => {
            let x = aligned_x(input.align, mon.left, mon.right, w, margin_px);
            let raw_y = if input.flush_to_edge {
                mon.top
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
            if input.dock_edge == Some(IslandDockEdge::BottomEdge)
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
    let align = match edge {
        IslandDockEdge::TopFloating | IslandDockEdge::BottomEdge => {
            let rel_x = (px - monitor_bounds_px.left) as f32 / monitor_bounds_px.width().max(1) as f32;
            if rel_x < (1.0 / 3.0) {
                IslandHorizontalAlign::Left
            } else if rel_x > (2.0 / 3.0) {
                IslandHorizontalAlign::Right
            } else {
                IslandHorizontalAlign::Center
            }
        }
        IslandDockEdge::LeftVertical
        | IslandDockEdge::RightVertical
        | IslandDockEdge::TopMenubarFusion => IslandHorizontalAlign::Center,
    };
    Some((edge, align))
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
