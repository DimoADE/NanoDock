use std::time::Duration;

use rune::Tx;

use super::ClassicState;
use super::state::{PageAxisState, ScrollAxisState};

/// Maximum visible rows inside an expanded fullscreen Launchpad folder before vertical scrolling.
pub(super) const FOLDER_MAX_VISIBLE_ROWS: usize = 4;

const SCROLL_RUBBER_LIMIT_DIP: f32 = 110.0;
const SCROLL_EDGE_AUTOSCROLL_ZONE_DIP: f32 = 56.0;
const SCROLL_EDGE_AUTOSCROLL_MAX_SPEED: f32 = 540.0;
const SWIPE_PAGE_THRESHOLD_DIP: f32 = 60.0;
const SWIPE_FLICK_MIN_DIST_DIP: f32 = 18.0;
const SWIPE_FLICK_MIN_VEL_DIP_S: f32 = 380.0;
const SWIPE_RUBBER_LIMIT_DIP: f32 = 140.0;

/// Smooth macOS/iOS rubber-band damping curve for overscroll & boundary page swipes.
#[inline]
pub(super) fn rubber_band(delta: f32, limit: f32) -> f32 {
    if delta == 0.0 || limit <= 0.0 {
        return 0.0;
    }
    let abs = delta.abs();
    delta.signum() * (limit * abs) / (abs + limit)
}

/// Canonical icon square size inside a grid cell `(cell_w, cell_h)`.
#[inline]
pub(super) fn tile_icon_side((w, h): (f32, f32)) -> f32 {
    (h * 0.70).min(h - 36.0).min(w * 0.66).clamp(16.0, 106.0)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Grid {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub columns: usize,
    pub rows: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FolderLayout {
    pub grid: Grid,
    pub panel_x: f32,
    pub panel_y: f32,
    pub panel_w: f32,
    pub panel_h: f32,
    pub title_rect: [f32; 4],
    pub total_rows: usize,
}

impl FolderLayout {
    #[inline]
    pub fn contains_panel(self, [x, y]: [f32; 2]) -> bool {
        (self.panel_x..=self.panel_x + self.panel_w).contains(&x)
            && (self.panel_y..=self.panel_y + self.panel_h).contains(&y)
    }

    #[inline]
    pub fn contains_title(self, [x, y]: [f32; 2]) -> bool {
        let [tx, ty, tw, th] = self.title_rect;
        (tx..=tx + tw).contains(&x) && (ty..=ty + th).contains(&y)
    }

    #[inline]
    pub fn max_scroll_y(self, member_count: usize) -> f32 {
        self.grid.max_scroll_y(member_count)
    }
}

impl Grid {
    pub fn desktop((w, h): (f32, f32), c: &ClassicState, search_bottom: bool) -> Self {
        let side_margin = (w * 0.032).clamp(28.0, 56.0);
        let width = (w - side_margin * 2.0)
            .max(1.0)
            .min(c.columns as f32 * 260.0);
        let top_inset = if search_bottom { 46.0 } else { 66.0 };
        let bottom_inset = if search_bottom { 64.0 } else { 44.0 };
        let avail_h = (h - top_inset - bottom_inset).max(1.0);
        let height = avail_h.min(c.rows as f32 * 204.0);
        Self {
            x: (w - width) * 0.5,
            y: top_inset + (avail_h - height) * 0.5,
            w: width,
            h: height,
            columns: c.columns,
            rows: c.rows,
        }
    }

    /// Computes the centered `n × m` Launchpad folder panel & scrollable grid layout:
    /// - `m = c.columns` (Launchpad's configured columns per row),
    /// - `n = member_count.div_ceil(m).clamp(1, 4)` (up to 4 visible rows; overflow scrolls vertically).
    pub fn folder_layout(
        (w, h): (f32, f32),
        c: &ClassicState,
        member_count: usize,
        search_bottom: bool,
    ) -> FolderLayout {
        let desktop = Self::desktop((w, h), c, search_bottom);
        let columns = c.columns.max(1);
        let total_rows = member_count.div_ceil(columns).max(1);
        let visible_rows = total_rows.min(FOLDER_MAX_VISIBLE_ROWS);

        let panel_pad_x = 32.0;
        let header_h = 70.0;
        let bottom_pad = 28.0;
        let max_panel_w = (w * 0.88).clamp(320.0, 1320.0);
        let grid_w = (desktop.w * 0.92)
            .min((max_panel_w - panel_pad_x * 2.0).max(220.0))
            .max(220.0);
        let max_grid_h = (h - 96.0 - header_h - bottom_pad).max(120.0);
        let preferred_cell_h = desktop.cell().1.clamp(112.0, 152.0);
        let cell_h = preferred_cell_h
            .min(max_grid_h / visible_rows as f32)
            .max(76.0);
        let grid_h = cell_h * visible_rows as f32;

        let panel_w = grid_w + panel_pad_x * 2.0;
        let panel_h = header_h + grid_h + bottom_pad;
        let panel_x = (w - panel_w) * 0.5;
        let panel_y = (h - panel_h) * 0.5;

        let title_w = grid_w.min(360.0);
        let title_rect = [(w - title_w) * 0.5, panel_y + 20.0, title_w, 34.0];

        let grid = Self {
            x: panel_x + panel_pad_x,
            y: panel_y + header_h,
            w: grid_w,
            h: grid_h,
            columns,
            rows: visible_rows,
        };
        FolderLayout {
            grid,
            panel_x,
            panel_y,
            panel_w,
            panel_h,
            title_rect,
            total_rows,
        }
    }

    pub fn cell(self) -> (f32, f32) {
        (self.w / self.columns as f32, self.h / self.rows as f32)
    }

    pub fn position(self, index: usize) -> (f32, f32) {
        let (width, height) = self.cell();
        (
            self.x + (index % self.columns) as f32 * width,
            self.y + (index / self.columns) as f32 * height,
        )
    }

    /// Fractional hit-test in paged grid coordinates, returning exact cell coordinates for the
    /// drag-reorder & folder-merge state machine.
    pub fn hit_cell(self, [x, y]: [f32; 2]) -> Option<super::reorder::CellHit> {
        if !(self.x..self.x + self.w).contains(&x) || !(self.y..self.y + self.h).contains(&y) {
            return None;
        }
        let (cell_w, cell_h) = self.cell();
        let col = (x - self.x) / cell_w;
        let row = (y - self.y) / cell_h;
        Some(super::reorder::CellHit {
            slot: row as usize * self.columns + col as usize,
            fx: col.fract(),
            fy: row.fract(),
            cell_w,
            cell_h,
        })
    }

    /// Fractional hit-test in vertically scrolled grid coordinates.
    pub fn hit_scroll_cell(
        self,
        [x, y]: [f32; 2],
        scroll_y: f32,
    ) -> Option<super::reorder::CellHit> {
        if !(self.x..self.x + self.w).contains(&x) || !(self.y..self.y + self.h).contains(&y) {
            return None;
        }
        let (cell_w, cell_h) = self.cell();
        let col = (x - self.x) / cell_w;
        let row = (y - self.y + scroll_y) / cell_h;
        if row < 0.0 {
            return None;
        }
        Some(super::reorder::CellHit {
            slot: row as usize * self.columns + col as usize,
            fx: col.fract(),
            fy: row.fract(),
            cell_w,
            cell_h,
        })
    }

    /// Exact visual icon + label footprint check inside a cell so gaps between icons are treated
    /// as blank space (for folder dismiss or background drag-scroll/swipe).
    #[inline]
    fn in_icon_footprint(local_x: f32, local_y: f32, cell_w: f32, cell_h: f32) -> bool {
        let side = tile_icon_side((cell_w, cell_h));
        let half_w = (side * 0.50).min(cell_w * 0.40);
        let content_h = (side + 24.0).min(cell_h * 0.88);
        let top = (cell_h - content_h) * 0.5;
        (local_x - cell_w * 0.5).abs() <= half_w && local_y >= top && local_y <= top + content_h
    }

    /// Hit-test for starting an icon drag / click: matches the icon + label footprint so
    /// grabbing the empty gap between icons initiates background drag-scroll / page-swipe.
    pub fn hit_icon(self, [x, y]: [f32; 2]) -> Option<usize> {
        if !(self.x..self.x + self.w).contains(&x) || !(self.y..self.y + self.h).contains(&y) {
            return None;
        }
        let (w, h) = self.cell();
        let col = (x - self.x) / w;
        let row = (y - self.y) / h;
        let local_x = col.fract() * w;
        let local_y = row.fract() * h;
        Self::in_icon_footprint(local_x, local_y, w, h)
            .then_some(row as usize * self.columns + col as usize)
    }

    pub fn hit_scroll(self, [x, y]: [f32; 2], scroll_y: f32, icon_only: bool) -> Option<(usize, bool)> {
        if !(self.x..self.x + self.w).contains(&x) || !(self.y..self.y + self.h).contains(&y) {
            return None;
        }
        let (w, h) = self.cell();
        let col = (x - self.x) / w;
        let row = (y - self.y + scroll_y) / h;
        if row < 0.0 {
            return None;
        }
        if icon_only {
            let local_x = col.fract() * w;
            let local_y = row.fract() * h;
            if !Self::in_icon_footprint(local_x, local_y, w, h) {
                return None;
            }
        }
        let center = (col.fract() - 0.5).abs() < 0.24 && (row.fract() - 0.44).abs() < 0.28;
        Some((row as usize * self.columns + col as usize, center))
    }

    pub fn max_scroll_y(self, total_items: usize) -> f32 {
        let rows = total_items.div_ceil(self.columns);
        let (_, cell_h) = self.cell();
        (rows as f32 * cell_h - self.h).max(0.0)
    }
}

pub(super) fn apply_wheel_to_scroll_axis(
    axis: &mut ScrollAxisState,
    grid: Grid,
    total: usize,
    delta: f32,
    reduce_motion: bool,
    tx: &mut Tx,
) -> (bool, f32) {
    let max_y = grid.max_scroll_y(total);
    let cell_h = grid.cell().1;
    axis.max_y = max_y;
    axis.cell_h = cell_h;
    axis.viewport_h = grid.h;
    axis.velocity = 0.0;
    let base = if axis.spring.settled {
        axis.y
    } else {
        axis.spring.target
    };
    let target = (base - delta * 1.65).clamp(0.0, max_y);
    let mut needs_rebuild = false;
    if reduce_motion {
        axis.y = target;
        axis.spring.snap(target);
        needs_rebuild |= axis.sync_live();
    } else {
        axis.spring.pos = axis.y;
        axis.spring.retarget(target);
        tx.wake_after(Duration::ZERO);
    }
    (needs_rebuild, target)
}

pub(super) fn update_vertical_drag_scroll(
    axis: &mut ScrollAxisState,
    grid: Grid,
    len: usize,
    start_scroll_y: f32,
    drag_dy: f32,
) -> (bool, f32) {
    let max_y = grid.max_scroll_y(len);
    let cell_h = grid.cell().1;
    let desired = start_scroll_y - drag_dy;
    let damped = if desired < 0.0 {
        rubber_band(desired, SCROLL_RUBBER_LIMIT_DIP)
    } else if desired > max_y {
        max_y + rubber_band(desired - max_y, SCROLL_RUBBER_LIMIT_DIP)
    } else {
        desired
    };
    axis.y = damped;
    axis.spring.snap(damped);
    axis.max_y = max_y;
    axis.cell_h = cell_h;
    axis.viewport_h = grid.h;
    let window_changed = axis.sync_live();
    (window_changed, damped)
}

pub(super) fn update_vertical_edge_autoscroll(
    axis: &mut ScrollAxisState,
    grid: Grid,
    len: usize,
    point_y: f32,
    tx: &mut Tx,
) {
    let max_y = grid.max_scroll_y(len);
    axis.max_y = max_y;
    axis.cell_h = grid.cell().1;
    axis.viewport_h = grid.h;
    let top_dist = point_y - grid.y;
    let bot_dist = (grid.y + grid.h) - point_y;
    let rate = if top_dist < SCROLL_EDGE_AUTOSCROLL_ZONE_DIP && axis.y > 0.0 {
        let t = (1.0 - (top_dist / SCROLL_EDGE_AUTOSCROLL_ZONE_DIP).clamp(0.0, 1.0)).max(0.15);
        -SCROLL_EDGE_AUTOSCROLL_MAX_SPEED * t
    } else if bot_dist < SCROLL_EDGE_AUTOSCROLL_ZONE_DIP && axis.y < max_y {
        let t = (1.0 - (bot_dist / SCROLL_EDGE_AUTOSCROLL_ZONE_DIP).clamp(0.0, 1.0)).max(0.15);
        SCROLL_EDGE_AUTOSCROLL_MAX_SPEED * t
    } else {
        0.0
    };
    axis.edge_rate = rate;
    if rate.abs() > 1.0 {
        tx.wake_after(Duration::ZERO);
    }
}

pub(super) fn finish_scroll_drag_release(
    axis: &mut ScrollAxisState,
    grid: Grid,
    len: usize,
    vel_y: f32,
    reduce_motion: bool,
    tx: &mut Tx,
) {
    let max_y = grid.max_scroll_y(len);
    axis.max_y = max_y;
    axis.cell_h = grid.cell().1;
    axis.viewport_h = grid.h;
    if axis.y < 0.0 || axis.y > max_y {
        axis.velocity = 0.0;
        let target = axis.y.clamp(0.0, max_y);
        if reduce_motion {
            axis.y = target;
            axis.spring.snap(target);
            let _ = axis.sync_live();
        } else {
            axis.spring.pos = axis.y;
            axis.spring.vel = 0.0;
            axis.spring.retarget(target);
            tx.wake_after(Duration::ZERO);
        }
    } else if !reduce_motion && (-vel_y).abs() > 45.0 {
        axis.velocity = (-vel_y).clamp(-2800.0, 2800.0);
        tx.wake_after(Duration::ZERO);
    }
}

/// Applies 1:1 paged-mode background drag with boundary rubber-band damping straight onto
/// `PageAxisState::live_offset` so dragging never rebuilds or re-lays out the tile tree.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_paged_drag_swipe(
    axis: &mut PageAxisState,
    page: usize,
    last_page: usize,
    size: (f32, f32),
    start_page_offset: f32,
    drag_dx: f32,
    drag_dy: f32,
    vertical_pages: bool,
) {
    let stride = if vertical_pages { size.1 } else { size.0 };
    axis.ensure_stride(stride, vertical_pages, page);
    let raw = if vertical_pages { drag_dy } else { drag_dx };
    let min_pos = -(last_page as f32) * stride;
    let desired = start_page_offset + raw;
    let damped = if desired > 0.0 {
        rubber_band(desired, SWIPE_RUBBER_LIMIT_DIP)
    } else if desired < min_pos {
        min_pos + rubber_band(desired - min_pos, SWIPE_RUBBER_LIMIT_DIP)
    } else {
        desired
    };
    axis.snap(damped);
}

/// Resolves the target page index on paged-mode background drag release from displacement & flick velocity.
#[inline]
pub(super) fn resolve_paged_swipe_target(
    cur_page: usize,
    pos: f32,
    stride: f32,
    axis_vel: f32,
) -> usize {
    let swipe = pos - (-(cur_page as f32) * stride);
    let flick_next = swipe < -SWIPE_FLICK_MIN_DIST_DIP && axis_vel < -SWIPE_FLICK_MIN_VEL_DIP_S;
    let flick_prev = swipe > SWIPE_FLICK_MIN_DIST_DIP && axis_vel > SWIPE_FLICK_MIN_VEL_DIP_S;
    if swipe < -SWIPE_PAGE_THRESHOLD_DIP || flick_next {
        cur_page.saturating_add(1)
    } else if swipe > SWIPE_PAGE_THRESHOLD_DIP || flick_prev {
        cur_page.saturating_sub(1)
    } else {
        cur_page
    }
}

/// Retargets `PageAxisState` smoothly from `prev_page` to `next_page` using one container spring.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_page_axis_transition(
    axis: &mut PageAxisState,
    prev_page: usize,
    next_page: usize,
    stride: f32,
    vertical_pages: bool,
    initial_vel: f32,
    reduce_motion: bool,
    tx: &mut Tx,
) {
    if stride <= 0.5 {
        return;
    }
    axis.ensure_stride(stride, vertical_pages, prev_page);
    let target_pos = -(next_page as f32) * stride;
    if next_page.abs_diff(prev_page) > 1 {
        let dir = if next_page > prev_page { 1.0 } else { -1.0 };
        axis.pos = target_pos + dir * stride;
    }
    if reduce_motion {
        axis.snap(target_pos);
    } else {
        axis.spring.pos = axis.pos;
        if initial_vel.abs() > 1.0 {
            axis.spring.vel = initial_vel;
        }
        axis.spring.retarget(target_pos);
        axis.sync_live();
        if !axis.spring.settled {
            tx.wake_after(Duration::ZERO);
        }
    }
}
