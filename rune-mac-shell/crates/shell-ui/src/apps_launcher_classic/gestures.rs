use std::time::Duration;

use rune::{Drag, Key, KeyEvent, Phase, Tx};

pub(super) use super::grid::{FOLDER_MAX_VISIBLE_ROWS, FolderLayout, Grid, rubber_band};
use super::grid::{
    apply_wheel_to_scroll_axis, finish_scroll_drag_release, update_vertical_drag_scroll,
    update_vertical_edge_autoscroll,
};
use super::state::{EDGE_FLIP_DWELL_SECS, LONG_PRESS_EDIT_SECS};
use super::{AppsLauncherState, ClassicState, Edit, Tile, folder_name};

const SWIPE_PAGE_THRESHOLD_DIP: f32 = 60.0;
const SWIPE_FLICK_MIN_DIST_DIP: f32 = 18.0;
const SWIPE_FLICK_MIN_VEL_DIP_S: f32 = 380.0;
const SWIPE_RUBBER_LIMIT_DIP: f32 = 140.0;
const EDGE_FLIP_ZONE_DIP: f32 = 36.0;

/// Computes the visual slot index for `index` while dragging an item from `from` toward
/// `preview_target`, letting neighboring icons smoothly glide out of the way in real time.
#[inline]
pub(super) fn visual_slot_index(
    index: usize,
    from: usize,
    preview_target: Option<usize>,
) -> usize {
    let Some(target) = preview_target else {
        return index;
    };
    if index == from || from == target {
        return index;
    }
    if from < target && index > from && index <= target {
        index - 1
    } else if target < from && index >= target && index < from {
        index + 1
    } else {
        index
    }
}

pub(super) struct Gesture {
    pub index: usize,
    pub start: [f32; 2],
    pub point: [f32; 2],
    pub grab_offset: [f32; 2],
    pub moving: bool,
    pub is_background: bool,
    pub start_scroll_y: f32,
    pub last_point: [f32; 2],
    pub last_move_at: f64,
    pub velocity: [f32; 2],
    pub preview_target: Option<usize>,
    pub long_press_at: Option<f64>,
    pub entered_edit: bool,
    pub(super) edge: isize,
    pub(super) edge_enter_at: Option<f64>,
}

fn count(s: &AppsLauncherState, c: &ClassicState) -> usize {
    if let Some(members) = c.folder_members() {
        members.len()
    } else if s.query.text.trim().is_empty() {
        c.tiles.len()
    } else {
        s.visible_apps().len()
    }
}

fn folder_layout_for(s: &AppsLauncherState, c: &ClassicState, size: (f32, f32)) -> Option<FolderLayout> {
    let members = c.folder_members()?;
    Some(Grid::folder_layout(size, c, members.len(), s.search_bottom))
}

pub(super) fn page(s: &mut AppsLauncherState, requested: usize) {
    let Some(c) = &s.classic else { return };
    if c.folder.is_some() {
        return;
    }
    let capacity = c.capacity();
    let page = requested.min(count(s, c).saturating_sub(1) / capacity);
    let Some(c) = &mut s.classic else { return };
    c.page = page;
    if let Some(cb) = &s.callbacks.on_visible_range_change {
        cb(page * capacity);
    }
    s.selected_index = page * capacity;
    s.keyboard_nav_active = false;
}

pub(super) fn wheel(
    s: &mut AppsLauncherState,
    delta: f32,
    now: f64,
    size: (f32, f32),
    tx: &mut Tx,
) -> bool {
    if s.closing {
        return true;
    }
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let reduce_motion = s.reduce_motion;
    let total = match &s.classic {
        Some(c) => count(s, c),
        None => return false,
    };
    let mut notify_vis: Option<usize> = None;
    {
        let Some(c) = &mut s.classic else {
            return false;
        };
        if c.folder.is_some() {
            if delta.abs() < 0.05 {
                return true;
            }
            let fl = Grid::folder_layout(size, c, total, search_bottom);
            let mut needs_rebuild = s.context_menu_app_id.is_some() || s.toolbar_menu_open;
            let (axis_reb, _) = apply_wheel_to_scroll_axis(
                &mut c.folder_scroll,
                fl.grid,
                total,
                delta,
                reduce_motion,
                tx,
            );
            needs_rebuild |= axis_reb;
            s.context_menu_app_id = None;
            s.toolbar_menu_open = false;
            if !needs_rebuild {
                tx.live_only();
            }
            return true;
        }
        if scroll_mode {
            if delta.abs() < 0.05 {
                return true;
            }
            let desktop = Grid::desktop(size, c, search_bottom);
            let cell_h = desktop.cell().1;
            let mut needs_rebuild = s.context_menu_app_id.is_some() || s.toolbar_menu_open;
            let (axis_reb, target) = apply_wheel_to_scroll_axis(
                &mut c.scroll,
                desktop,
                total,
                delta,
                reduce_motion,
                tx,
            );
            needs_rebuild |= axis_reb;
            if reduce_motion && cell_h > 1.0 {
                let vis = (target / cell_h).floor() as usize * c.columns;
                if vis != c.last_visible_reported {
                    c.last_visible_reported = vis;
                    notify_vis = Some(vis);
                }
            }
            s.context_menu_app_id = None;
            s.toolbar_menu_open = false;
            if !needs_rebuild {
                tx.live_only();
            }
            if let Some(vis) = notify_vis
                && let Some(cb) = &s.callbacks.on_visible_range_change
            {
                cb(vis);
            }
            return true;
        }
        if delta.abs() < 0.1 || c.wheel_at.is_some_and(|last| now - last < 0.22) {
            return true;
        }
        c.wheel_at = Some(now);
    }
    let current = s.classic.as_ref().map_or(0, |c| c.page);
    page(
        s,
        current.saturating_add_signed(if delta < 0.0 { 1 } else { -1 }),
    );
    true
}

pub(super) fn dismiss(s: &mut AppsLauncherState, tx: &mut Tx) {
    if s.closing {
        return;
    }
    if s.renaming_app.is_some() {
        s.cancel_rename_dialog();
        return;
    }
    if s.context_menu_app_id.is_some() || s.toolbar_menu_open {
        s.dismiss_tile_context_menu();
        return;
    }
    if s.editing {
        s.editing = false;
        return;
    }
    let reduce_motion = s.reduce_motion;
    let closed_idx = {
        let Some(c) = &mut s.classic else { return };
        c.close_folder_with_motion(reduce_motion)
    };
    if let Some(index) = closed_idx {
        s.selected_index = index;
        s.query.focused = true;
        if !reduce_motion {
            tx.wake_after(Duration::ZERO);
        }
    } else if !s.query.text.is_empty() {
        s.query.clear();
        search(s);
    } else if let Some(cb) = &s.callbacks.on_dismiss {
        cb();
    }
}

pub(super) fn search(s: &mut AppsLauncherState) {
    if let Some(c) = &mut s.classic {
        c.reset_navigation();
        c.drag = None;
        s.selected_index = 0;
        s.keyboard_nav_active = false;
        s.context_menu_app_id = None;
        s.toolbar_menu_open = false;
        // Keep the initial catalog hydrator alive while its first scan is pending.
        if c.edit.is_some() {
            s.dispatch_query_or_category_change();
        }
    }
}

fn folder_tile_origin_offset(
    c: &ClassicState,
    index: usize,
    size: (f32, f32),
    scroll_mode: bool,
    search_bottom: bool,
) -> [f32; 2] {
    let desktop = Grid::desktop(size, c, search_bottom);
    let (cw, ch) = desktop.cell();
    let (tx, ty) = if scroll_mode {
        let (x, raw_y) = desktop.position(index);
        (x, raw_y - c.scroll.y)
    } else {
        desktop.position(index % c.capacity())
    };
    let tile_cx = tx + cw * 0.5;
    let tile_cy = ty + ch * 0.5;
    [tile_cx - size.0 * 0.5, tile_cy - size.1 * 0.5]
}

fn activate(s: &mut AppsLauncherState, index: usize, size: (f32, f32), tx: &mut Tx) {
    if s.closing {
        return;
    }
    let reduce_motion = s.reduce_motion;
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let Some(c) = &mut s.classic else { return };
    let id = if let Some(members) = c.folder_members() {
        if s.editing {
            return;
        }
        members.get(index).map(String::as_str)
    } else if s.query.text.trim().is_empty() {
        match c.tiles.get(index) {
            Some(Tile::Folder { .. }) => {
                // Folders can always be opened (even in edit mode so users can remove apps inside).
                let origin = folder_tile_origin_offset(c, index, size, scroll_mode, search_bottom);
                c.open_folder_at_origin(index, origin, reduce_motion);
                s.query.focused = false;
                s.selected_index = 0;
                if !reduce_motion {
                    tx.wake_after(Duration::ZERO);
                }
                return;
            }
            Some(Tile::App(id)) => {
                if s.editing {
                    return;
                }
                Some(id.as_str())
            }
            None => None,
        }
    } else {
        if s.editing {
            return;
        }
        s.visible_apps().get(index).map(|app| app.id.as_str())
    };
    if let (Some(cb), Some(id)) = (&s.callbacks.on_launch_app, id) {
        cb(id);
    }
}

pub(super) fn secondary_press(s: &mut AppsLauncherState, point: [f32; 2], size: (f32, f32)) {
    if s.closing {
        return;
    }
    let Some(c) = &s.classic else { return };
    let searching = !s.query.text.trim().is_empty();
    let app_id: Option<String> = if let Some(members) = c.folder_members() {
        let fl = Grid::folder_layout(size, c, members.len(), s.search_bottom);
        fl.grid
            .hit_scroll(point, c.folder_scroll.y, true)
            .and_then(|(idx, _)| members.get(idx).cloned())
    } else {
        let grid = Grid::desktop(size, c, s.search_bottom);
        let idx = if s.scroll_mode {
            grid.hit_scroll(point, c.scroll.y, true).map(|(i, _)| i)
        } else {
            grid.hit_icon(point).map(|i| i + c.page * c.capacity())
        };
        idx.and_then(|idx| {
            if searching {
                s.visible_apps().get(idx).map(|app| app.id.clone())
            } else {
                match c.tiles.get(idx) {
                    Some(Tile::App(id)) => Some(id.clone()),
                    _ => None,
                }
            }
        })
    };
    if let Some(id) = app_id {
        s.open_tile_context_menu(id, point[0], point[1]);
    } else {
        s.dismiss_tile_context_menu();
    }
}

pub(super) fn key(s: &mut AppsLauncherState, ev: &KeyEvent, size: (f32, f32), tx: &mut Tx) -> bool {
    if s.closing {
        return true;
    }
    if s.renaming_app.is_some() {
        if ev.key == Key::Escape {
            s.cancel_rename_dialog();
            return true;
        }
        return false;
    }
    let Some(c) = &s.classic else { return false };
    let folder = c.folder.is_some();
    let columns = c.columns as isize;
    let visible_capacity = if folder {
        c.columns * FOLDER_MAX_VISIBLE_ROWS
    } else {
        c.capacity()
    };
    let step = match ev.key {
        Key::Escape => {
            dismiss(s, tx);
            return true;
        }
        _ if folder && c.title.focused => return false,
        Key::Enter => {
            activate(s, s.selected_index, size, tx);
            return true;
        }
        Key::Up => -columns,
        Key::Down => columns,
        Key::Left if s.query.text.is_empty() => -1,
        Key::Right if s.query.text.is_empty() => 1,
        Key::PageUp => -(visible_capacity as isize),
        Key::PageDown => visible_capacity as isize,
        _ => return false,
    };
    let total = count(s, c);
    let target = s
        .selected_index
        .saturating_add_signed(step)
        .min(total.saturating_sub(1));
    if folder {
        let search_bottom = s.search_bottom;
        let reduce_motion = s.reduce_motion;
        if let Some(c) = &mut s.classic {
            let fl = Grid::folder_layout(size, c, total, search_bottom);
            let cell_h = fl.grid.cell().1;
            let row_top = (target / c.columns) as f32 * cell_h;
            let row_bottom = row_top + cell_h;
            let max_y = fl.max_scroll_y(total);
            let next_y = if row_top < c.folder_scroll.y {
                row_top
            } else if row_bottom > c.folder_scroll.y + fl.grid.h {
                (row_bottom - fl.grid.h).min(max_y)
            } else {
                c.folder_scroll.y
            }
            .clamp(0.0, max_y);
            c.folder_scroll.max_y = max_y;
            c.folder_scroll.cell_h = cell_h;
            c.folder_scroll.viewport_h = fl.grid.h;
            if (next_y - c.folder_scroll.y).abs() > 0.5 {
                if reduce_motion {
                    c.folder_scroll.y = next_y;
                    c.folder_scroll.spring.snap(next_y);
                    let _ = c.sync_folder_scroll_live();
                } else {
                    c.folder_scroll.spring.pos = c.folder_scroll.y;
                    c.folder_scroll.spring.retarget(next_y);
                    tx.wake_after(Duration::ZERO);
                }
            }
        }
    } else {
        page(s, target / visible_capacity);
    }
    s.selected_index = target;
    s.keyboard_nav_active = true;
    true
}

/// Returns the current merge-target slot index on the desktop grid while dragging an App tile
/// over the center of another tile.
pub(super) fn active_merge_target(
    s: &AppsLauncherState,
    c: &ClassicState,
    size: (f32, f32),
) -> Option<usize> {
    if !s.allow_folders || c.folder.is_some() || !s.query.text.trim().is_empty() {
        return None;
    }
    let g = c.drag.as_ref().filter(|g| g.moving && !g.is_background)?;
    if !matches!(c.tiles.get(g.index), Some(Tile::App(_))) {
        return None;
    }
    let desktop = Grid::desktop(size, c, s.search_bottom);
    let (to, center) = if s.scroll_mode {
        desktop.hit_scroll(g.point, c.scroll.y, false)?
    } else {
        let (slot, center) = desktop.hit(g.point)?;
        (slot + c.page * c.capacity(), center)
    };
    (center && to != g.index && to < c.tiles.len()).then_some(to)
}

/// Computes the live insertion slot index for sibling make-way animations while dragging an icon.
/// Returns `None` when hovering over a merge target center (so the target stays put for folder creation).
pub(super) fn active_preview_target(
    s: &AppsLauncherState,
    c: &ClassicState,
    size: (f32, f32),
    folder: bool,
) -> Option<usize> {
    if !s.query.text.trim().is_empty() || (c.folder.is_some() != folder) {
        return None;
    }
    let g = c.drag.as_ref().filter(|g| g.moving && !g.is_background)?;
    if folder {
        let members_len = c.folder_members()?.len();
        if members_len == 0 {
            return None;
        }
        let fl = Grid::folder_layout(size, c, members_len, s.search_bottom);
        let (slot, _) = fl.grid.hit_scroll(g.point, c.folder_scroll.y, false)?;
        Some(slot.min(members_len - 1))
    } else {
        if active_merge_target(s, c, size).is_some() || c.tiles.is_empty() {
            return None;
        }
        let desktop = Grid::desktop(size, c, s.search_bottom);
        let to = if s.scroll_mode {
            desktop.hit_scroll(g.point, c.scroll.y, false)?.0
        } else {
            let (slot, _) = desktop.hit(g.point)?;
            slot + c.page * c.capacity()
        };
        Some(to.min(c.tiles.len() - 1))
    }
}

fn tile_origin_for_index(
    c: &ClassicState,
    desktop: Grid,
    folder_grid: Option<Grid>,
    scroll_mode: bool,
    index: usize,
) -> (f32, f32) {
    if let Some(fg) = folder_grid {
        let (x, raw_y) = fg.position(index);
        (x, raw_y - c.folder_scroll.y)
    } else if scroll_mode {
        let (x, raw_y) = desktop.position(index);
        (x, raw_y - c.scroll.y)
    } else {
        desktop.position(index % c.capacity())
    }
}

fn drag_down(
    s: &mut AppsLauncherState,
    desktop: Grid,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    now: f64,
    tx: &mut Tx,
) {
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let can_long_press = s.query.text.trim().is_empty();
    let editing = s.editing;
    let folder_layout = s
        .classic
        .as_ref()
        .and_then(|c| folder_layout_for(s, c, size));
    let Some(c) = &mut s.classic else { return };
    c.just_dropped_key = None;
    c.scroll.velocity = 0.0;
    c.scroll.edge_rate = 0.0;
    c.scroll.spring.snap(c.scroll.y);
    c.folder_scroll.velocity = 0.0;
    c.folder_scroll.edge_rate = 0.0;
    c.folder_scroll.spring.snap(c.folder_scroll.y);

    // Clicking the folder title input must focus/edit the title — never dismiss the folder.
    if let Some(fl) = folder_layout
        && fl.contains_title(point)
    {
        c.drag = None;
        return;
    }

    let source = if let Some(fl) = folder_layout {
        fl.grid
            .hit_scroll(point, c.folder_scroll.y, true)
            .map(|(i, _)| i)
            .filter(|i| *i < len)
    } else if scroll_mode {
        desktop
            .hit_scroll(point, c.scroll.y, true)
            .map(|(i, _)| i)
            .filter(|i| *i < len)
    } else {
        desktop
            .hit_icon(point)
            .map(|i| i + c.page * c.capacity())
            .filter(|i| *i < len)
    };
    let start_scroll_y = if folder_layout.is_some() {
        c.folder_scroll.y
    } else {
        c.scroll.y
    };
    let _ = search_bottom;
    if let Some(index) = source {
        let (tx_pos, ty_pos) = tile_origin_for_index(
            c,
            desktop,
            folder_layout.map(|fl| fl.grid),
            scroll_mode,
            index,
        );
        c.drag = Some(Gesture {
            index,
            start: point,
            point,
            grab_offset: [point[0] - tx_pos, point[1] - ty_pos],
            moving: false,
            is_background: false,
            start_scroll_y,
            last_point: point,
            last_move_at: now,
            velocity: [0.0, 0.0],
            preview_target: None,
            long_press_at: can_long_press.then_some(now),
            entered_edit: false,
            edge: 0,
            edge_enter_at: None,
        });
        if can_long_press && !editing {
            tx.wake_after(Duration::from_millis((LONG_PRESS_EDIT_SECS * 1000.0) as u64));
        }
    } else {
        c.drag = Some(Gesture {
            index: 0,
            start: point,
            point,
            grab_offset: [0.0, 0.0],
            moving: false,
            is_background: true,
            start_scroll_y,
            last_point: point,
            last_move_at: now,
            velocity: [0.0, 0.0],
            preview_target: None,
            long_press_at: None,
            entered_edit: false,
            edge: 0,
            edge_enter_at: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn drag_move(
    s: &mut AppsLauncherState,
    desktop: Grid,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    now: f64,
    tx: &mut Tx,
) {
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let vertical_pages = s.vertical_pages;
    let searching = !s.query.text.trim().is_empty();
    let mut entered_edit_now = false;
    let mut notify_vis: Option<usize> = None;
    let mut scroll_live_only = false;
    {
        let Some(c) = &mut s.classic else { return };
        let in_folder = c.folder.is_some();
        let folder_layout = in_folder.then(|| Grid::folder_layout(size, c, len, search_bottom));
        let last_page = len.saturating_sub(1) / c.capacity();
        let current_page = c.page;
        let Some(g) = &mut c.drag else { return };

        let dt = (now - g.last_move_at).clamp(0.002, 0.1) as f32;
        let inst_vx = (point[0] - g.last_point[0]) / dt;
        let inst_vy = (point[1] - g.last_point[1]) / dt;
        g.velocity = [
            g.velocity[0] * 0.45 + inst_vx * 0.55,
            g.velocity[1] * 0.45 + inst_vy * 0.55,
        ];
        g.last_point = point;
        g.last_move_at = now;
        g.point = point;

        let moved = (point[0] - g.start[0]).hypot(point[1] - g.start[1]) > 6.0;
        if moved {
            g.moving = true;
            g.long_press_at = None;
        } else if let Some(down_at) = g.long_press_at
            && !g.is_background
            && now - down_at >= LONG_PRESS_EDIT_SECS
        {
            g.long_press_at = None;
            g.entered_edit = true;
            entered_edit_now = true;
        }
        let start_scroll_y = g.start_scroll_y;
        let drag_dy = point[1] - g.start[1];
        let drag_dx = point[0] - g.start[0];
        let is_bg = g.is_background;
        let is_moving = g.moving;

        if !entered_edit_now && is_moving {
            if is_bg {
                if let Some(fl) = folder_layout {
                    if fl.max_scroll_y(len) > 0.5 && fl.contains_panel(point) {
                        let (window_changed, _) = update_vertical_drag_scroll(
                            &mut c.folder_scroll,
                            fl.grid,
                            len,
                            start_scroll_y,
                            drag_dy,
                        );
                        if !window_changed {
                            scroll_live_only = true;
                        }
                    }
                } else if scroll_mode {
                    let cell_h = desktop.cell().1;
                    let (window_changed, damped) = update_vertical_drag_scroll(
                        &mut c.scroll,
                        desktop,
                        len,
                        start_scroll_y,
                        drag_dy,
                    );
                    if !window_changed {
                        scroll_live_only = true;
                    }
                    if cell_h > 1.0 {
                        let vis = (damped.max(0.0) / cell_h).floor() as usize * c.columns;
                        if vis != c.last_visible_reported {
                            c.last_visible_reported = vis;
                            notify_vis = Some(vis);
                        }
                    }
                } else {
                    let raw = if vertical_pages { drag_dy } else { drag_dx };
                    let overscrolling = (current_page == 0 && raw > 0.0)
                        || (current_page >= last_page && raw < 0.0);
                    c.swipe_offset = if overscrolling {
                        rubber_band(raw, SWIPE_RUBBER_LIMIT_DIP)
                    } else {
                        raw
                    };
                }
            } else if let Some(fl) = folder_layout {
                if fl.max_scroll_y(len) > 0.5 && fl.contains_panel(point) {
                    update_vertical_edge_autoscroll(&mut c.folder_scroll, fl.grid, len, point[1], tx);
                } else {
                    c.folder_scroll.edge_rate = 0.0;
                }
            } else if !searching {
                update_drag_edge_scroll(
                    c,
                    desktop,
                    point,
                    size,
                    len,
                    scroll_mode,
                    vertical_pages,
                    now,
                    tx,
                );
            }
        }
    }
    if entered_edit_now {
        s.editing = true;
    } else if let Some(c) = &s.classic
        && let Some(g) = c.drag.as_ref()
        && g.moving
        && !g.is_background
    {
        let in_folder = c.folder.is_some();
        let next_preview = active_preview_target(s, c, size, in_folder);
        if let Some(c) = &mut s.classic
            && let Some(g) = &mut c.drag
        {
            g.preview_target = next_preview;
        }
    }
    if scroll_live_only && !entered_edit_now {
        tx.live_only();
    }
    if let Some(vis) = notify_vis
        && let Some(cb) = &s.callbacks.on_visible_range_change
    {
        cb(vis);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_drag_edge_scroll(
    c: &mut ClassicState,
    desktop: Grid,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    scroll_mode: bool,
    vertical_pages: bool,
    now: f64,
    tx: &mut Tx,
) {
    if scroll_mode {
        update_vertical_edge_autoscroll(&mut c.scroll, desktop, len, point[1], tx);
    } else {
        let Some(g) = &mut c.drag else { return };
        let edge = if vertical_pages {
            if point[1] < EDGE_FLIP_ZONE_DIP {
                -1
            } else if point[1] > size.1 - EDGE_FLIP_ZONE_DIP {
                1
            } else {
                0
            }
        } else if point[0] < EDGE_FLIP_ZONE_DIP {
            -1
        } else if point[0] > size.0 - EDGE_FLIP_ZONE_DIP {
            1
        } else {
            0
        };
        if edge != g.edge {
            g.edge = edge;
            g.edge_enter_at = (edge != 0).then_some(now);
            if edge != 0 {
                tx.wake_at(now + EDGE_FLIP_DWELL_SECS);
            }
        }
    }
}

fn drag_up(
    s: &mut AppsLauncherState,
    desktop: Grid,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    cancelled: bool,
    tx: &mut Tx,
) {
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let vertical_pages = s.vertical_pages;
    let reduce_motion = s.reduce_motion;
    let (gesture, swipe) = {
        let Some(c) = &mut s.classic else { return };
        c.scroll.edge_rate = 0.0;
        c.folder_scroll.edge_rate = 0.0;
        (c.drag.take(), std::mem::take(&mut c.swipe_offset))
    };
    if cancelled {
        return;
    }
    let Some(g) = gesture else { return };
    if g.is_background {
        if g.moving {
            let in_folder = s.classic.as_ref().is_some_and(|c| c.folder.is_some());
            if in_folder {
                if let Some(c) = &mut s.classic {
                    let fl = Grid::folder_layout(size, c, len, search_bottom);
                    if fl.max_scroll_y(len) > 0.5 {
                        finish_scroll_drag_release(
                            &mut c.folder_scroll,
                            fl.grid,
                            len,
                            g.velocity[1],
                            reduce_motion,
                            tx,
                        );
                    }
                }
            } else if scroll_mode {
                if let Some(c) = &mut s.classic {
                    finish_scroll_drag_release(
                        &mut c.scroll,
                        desktop,
                        len,
                        g.velocity[1],
                        reduce_motion,
                        tx,
                    );
                }
            } else if let Some(cur_page) = s.classic.as_ref().map(|c| c.page) {
                let axis_vel = if vertical_pages {
                    g.velocity[1]
                } else {
                    g.velocity[0]
                };
                let flick_next = swipe < -SWIPE_FLICK_MIN_DIST_DIP
                    && axis_vel < -SWIPE_FLICK_MIN_VEL_DIP_S;
                let flick_prev = swipe > SWIPE_FLICK_MIN_DIST_DIP
                    && axis_vel > SWIPE_FLICK_MIN_VEL_DIP_S;
                if swipe < -SWIPE_PAGE_THRESHOLD_DIP || flick_next {
                    page(s, cur_page.saturating_add(1));
                } else if swipe > SWIPE_PAGE_THRESHOLD_DIP || flick_prev {
                    page(s, cur_page.saturating_sub(1));
                }
            }
        } else if s.editing {
            s.editing = false;
        } else {
            dismiss(s, tx);
        }
        return;
    }
    if !g.moving {
        if !g.entered_edit {
            activate(s, g.index, size, tx);
        }
        return;
    }
    if !s.query.text.trim().is_empty() {
        return;
    }
    let allow_folders = s.allow_folders;
    let locale = s.locale;
    let mut closed_folder = false;
    let selected_after = {
        let Some(c) = &mut s.classic else { return };
        let dropped_key = if let Some(members) = c.folder_members() {
            members
                .get(g.index)
                .map(|id| format!("classic-folder-{id}"))
        } else {
            c.tiles
                .get(g.index)
                .map(|t| format!("classic-desktop-{}", super::view::tile_key(t)))
        };
        c.just_dropped_key = dropped_key;
        let desktop_len = c.tiles.len();
        let (to, center) = if scroll_mode {
            desktop
                .hit_scroll(point, c.scroll.y, false)
                .unwrap_or((desktop_len.saturating_sub(1), false))
        } else {
            let (slot, center) = desktop.hit(point).unwrap_or((c.capacity() - 1, false));
            (slot + c.page * c.capacity(), center)
        };
        if let Some(folder) = c.folder {
            let fl = Grid::folder_layout(size, c, len, search_bottom);
            if fl.contains_panel(point) {
                if let Some((slot, _)) = fl.grid.hit_scroll(point, c.folder_scroll.y, false) {
                    c.apply(Edit::MoveInFolder {
                        folder,
                        from: g.index,
                        to: slot.min(len.saturating_sub(1)),
                    });
                }
            } else {
                c.commit_title();
                c.apply(Edit::Extract {
                    folder,
                    member: g.index,
                    to,
                });
                c.folder = None;
                c.closing_folder = None;
                c.folder_anim.snap(0.0);
                c.folder_scroll.reset();
                c.sync_folder_live(reduce_motion);
                closed_folder = true;
            }
        } else if allow_folders
            && center
            && to < len
            && to != g.index
            && matches!(c.tiles.get(g.index), Some(Tile::App(_)))
        {
            c.apply(Edit::Merge {
                from: g.index,
                onto: to,
                name: folder_name(locale).into(),
            });
        } else {
            c.apply(Edit::Move { from: g.index, to });
        }
        c.page * c.capacity()
    };
    if closed_folder {
        s.query.focused = true;
    }
    s.selected_index = selected_after;
    s.keyboard_nav_active = false;
}

pub(super) fn drag(s: &mut AppsLauncherState, d: &mut Drag, size: (f32, f32), tx: &mut Tx) {
    if s.renaming_app.is_some() || s.closing {
        return;
    }
    let Some(c) = &s.classic else { return };
    let desktop = Grid::desktop(size, c, s.search_bottom);
    let point = d.window_point();
    let len = count(s, c);
    let now = tx.clock();
    if d.phase == Phase::Down && (s.context_menu_app_id.is_some() || s.toolbar_menu_open) {
        s.dismiss_tile_context_menu();
        if let Some(c) = &mut s.classic {
            c.drag = None;
        }
        return;
    }
    if let Some(c) = &mut s.classic {
        c.clock_now = now;
    }
    match d.phase {
        Phase::Down => drag_down(s, desktop, point, size, len, now, tx),
        Phase::Move => drag_move(s, desktop, point, size, len, now, tx),
        Phase::Up => drag_up(s, desktop, point, size, len, d.cancelled(), tx),
    }
}
