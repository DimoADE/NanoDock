//! Pure viewport-clamped geometry placement solvers for NanoShot toolbars and color loupe.

use super::state::ShotRectDip;

/// Margin kept between floating NanoShot chrome (toolbar, loupe) and viewport edges.
pub const SHOT_VIEWPORT_MARGIN_DIP: f32 = 12.0;

/// Vertical gap between selection frame and floating annotation toolbar.
pub const SHOT_TOOLBAR_GAP_DIP: f32 = 10.0;

/// Vertical gap between the primary toolbar capsule and the secondary property capsule.
pub const SHOT_TOOLBAR_TIER_GAP_DIP: f32 = 6.0;

/// Cursor offset applied to the 16×16 color-picker loupe card.
pub const SHOT_LOUPE_CURSOR_OFFSET_DIP: f32 = 18.0;

/// Solved floating coordinates for the primary and secondary annotation toolbars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarPlacement {
    pub primary_x: f32,
    pub primary_y: f32,
    pub secondary_x: f32,
    pub secondary_y: f32,
    pub placed_above: bool,
    pub inside_fallback: bool,
}

/// Computes non-overlapping, viewport-clamped placement for the primary and optional secondary
/// NanoShot toolbars relative to `selection`.
///
/// Placement policy:
/// 1. Prefer directly below `selection` (with secondary capsule beneath primary).
/// 2. If bottom space is insufficient, flip cleanly above `selection` (secondary above primary).
/// 3. If neither below nor above fits, fall back safely inside the bottom edge of `selection`.
/// 4. Clamp horizontally within `[margin, viewport_w - margin - primary_w]` and vertically inside
///    the viewport bounds so bars are never clipped off-screen.
pub fn compute_toolbar_placement(
    selection: ShotRectDip,
    viewport_w: f32,
    viewport_h: f32,
    primary_w: f32,
    primary_h: f32,
    secondary_h: f32,
    show_secondary: bool,
) -> ToolbarPlacement {
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let gap = SHOT_TOOLBAR_GAP_DIP;
    let tier_gap = SHOT_TOOLBAR_TIER_GAP_DIP;
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let pw = primary_w.max(0.0);
    let ph = primary_h.max(0.0);
    let sh = if show_secondary {
        secondary_h.max(0.0)
    } else {
        0.0
    };
    let stack_h = if show_secondary {
        ph + tier_gap + sh
    } else {
        ph
    };

    let max_x = (vw - margin - pw).max(margin);
    let aligned_x = selection.right() - pw;
    let clamped_x = aligned_x.clamp(margin, max_x);

    let below_primary_y = selection.bottom() + gap;
    let fits_below = below_primary_y + stack_h <= vh - margin;

    let above_stack_top = selection.y - gap - stack_h;
    let fits_above = above_stack_top >= margin;

    let (primary_y, secondary_y, placed_above, inside_fallback) = if fits_below {
        let sy = below_primary_y + ph + tier_gap;
        (below_primary_y, sy, false, false)
    } else if fits_above {
        let py = selection.y - gap - ph;
        let sy = py - tier_gap - sh;
        (py, sy, true, false)
    } else {
        let inside_bottom = selection.bottom().min(vh - margin) - gap;
        let max_stack_top = (vh - margin - stack_h).max(margin);
        let stack_top = (inside_bottom - stack_h).clamp(margin, max_stack_top);
        if show_secondary {
            (stack_top, stack_top + ph + tier_gap, false, true)
        } else {
            (stack_top, stack_top, false, true)
        }
    };

    ToolbarPlacement {
        primary_x: clamped_x,
        primary_y,
        secondary_x: clamped_x,
        secondary_y,
        placed_above,
        inside_fallback,
    }
}

/// Computes viewport-clamped `(x, y)` coordinates for the cursor-following color-picker loupe,
/// mirroring horizontally/vertically whenever the cursor approaches the right or bottom edge.
pub fn compute_loupe_placement(
    cursor_x: f32,
    cursor_y: f32,
    viewport_w: f32,
    viewport_h: f32,
    loupe_w: f32,
    loupe_h: f32,
) -> (f32, f32) {
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let offset = SHOT_LOUPE_CURSOR_OFFSET_DIP;
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let lw = loupe_w.max(0.0);
    let lh = loupe_h.max(0.0);

    let right_x = cursor_x + offset;
    let left_x = cursor_x - offset - lw;
    let raw_x = if right_x + lw <= vw - margin {
        right_x
    } else {
        left_x
    };

    let below_y = cursor_y + offset;
    let above_y = cursor_y - offset - lh;
    let raw_y = if below_y + lh <= vh - margin {
        below_y
    } else {
        above_y
    };

    let max_x = (vw - margin - lw).max(margin);
    let max_y = (vh - margin - lh).max(margin);
    (raw_x.clamp(margin, max_x), raw_y.clamp(margin, max_y))
}
