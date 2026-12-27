use std::time::Duration;

use rune::{Drag, Phase, Tx};

#[cfg(test)]
pub(super) use super::grid::{Grid, rubber_band};
#[cfg(not(test))]
use super::grid::Grid;
use super::grid::{
    FolderLayout, finish_scroll_drag_release, resolve_paged_swipe_target, update_paged_drag_swipe,
    update_vertical_drag_scroll, update_vertical_edge_autoscroll,
};
use super::navigation::{activate, count, dismiss};
pub(super) use super::navigation::{key, page_animated, search, secondary_press, wheel};
pub(super) use super::reorder::{DragPlan, visual_slot_index};
use super::reorder::{hit_drag_cell, update_icon_drag_plan};
use super::state::{EDGE_FLIP_DWELL_SECS, LONG_PRESS_EDIT_SECS};
use super::{AppsLauncherState, ClassicState, Edit, Tile, folder_name};

const EDGE_FLIP_ZONE_DIP: f32 = 36.0;

pub(super) struct Gesture {
    pub index: usize,
    pub start: [f32; 2],
    pub point: [f32; 2],
    pub grab_offset: [f32; 2],
    pub moving: bool,
    pub is_background: bool,
    pub start_scroll_y: f32,
    pub start_page_offset: f32,
    pub last_point: [f32; 2],
    pub last_move_at: f64,
    pub velocity: [f32; 2],
    pub preview_target: Option<usize>,
    pub plan: DragPlan,
    pub long_press_at: Option<f64>,
    pub entered_edit: bool,
    pub(super) edge: isize,
    pub(super) edge_enter_at: Option<f64>,
}

fn folder_layout_for(s: &AppsLauncherState, c: &ClassicState, size: (f32, f32)) -> Option<FolderLayout> {
    let members = c.folder_members()?;
    Some(Grid::folder_layout(size, c, members.len(), s.search_bottom))
}

/// Returns the current locked merge-target tile index (original index in `c.tiles`) while
/// dragging an App tile over the center of another icon or folder.
pub(super) fn active_merge_target(s: &AppsLauncherState, c: &ClassicState) -> Option<usize> {
    if !s.allow_folders || c.folder.is_some() || !s.query.text.trim().is_empty() {
        return None;
    }
    let g = c.drag.as_ref().filter(|g| g.moving && !g.is_background)?;
    g.plan.merge_target.filter(|&i| i < c.tiles.len() && i != g.index)
}

/// Returns the current empty-hole slot index for live sibling make-way animations.
/// Stays strictly frozen while `merge_target` is active so sibling icons never jump or flicker.
pub(super) fn active_preview_target(
    s: &AppsLauncherState,
    c: &ClassicState,
    folder: bool,
) -> Option<usize> {
    if !s.query.text.trim().is_empty() || (c.folder.is_some() != folder) {
        return None;
    }
    let g = c.drag.as_ref().filter(|g| g.moving && !g.is_background)?;
    let len = if folder {
        c.folder_members()?.len()
    } else {
        c.tiles.len()
    };
    (len > 0).then(|| g.plan.reorder_slot.min(len - 1))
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
    let vertical_pages = s.vertical_pages;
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
    if !scroll_mode && folder_layout.is_none() {
        let stride = if vertical_pages { size.1 } else { size.0 };
        c.page_axis.ensure_stride(stride, vertical_pages, c.page);
        c.page_axis.spring.snap(c.page_axis.pos);
    }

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
    let start_page_offset = c.page_axis.pos;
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
            start_page_offset,
            last_point: point,
            last_move_at: now,
            velocity: [0.0, 0.0],
            preview_target: None,
            plan: DragPlan::new(index),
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
            start_page_offset,
            last_point: point,
            last_move_at: now,
            velocity: [0.0, 0.0],
            preview_target: None,
            plan: DragPlan::new(0),
            long_press_at: None,
            entered_edit: false,
            edge: 0,
            edge_enter_at: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn update_background_drag_move(
    c: &mut ClassicState,
    desktop: Grid,
    folder_layout: Option<FolderLayout>,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    start_scroll_y: f32,
    start_page_offset: f32,
    drag_dx: f32,
    drag_dy: f32,
    scroll_mode: bool,
    vertical_pages: bool,
) -> (bool, Option<usize>) {
    let mut scroll_live_only = false;
    let mut notify_vis = None;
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
        let (window_changed, damped) =
            update_vertical_drag_scroll(&mut c.scroll, desktop, len, start_scroll_y, drag_dy);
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
        let last_page = len.saturating_sub(1) / c.capacity();
        update_paged_drag_swipe(
            &mut c.page_axis,
            c.page,
            last_page,
            size,
            start_page_offset,
            drag_dx,
            drag_dy,
            vertical_pages,
        );
        scroll_live_only = true;
    }
    (scroll_live_only, notify_vis)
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
    let allow_folders = s.allow_folders;
    let reduce_motion = s.reduce_motion;
    let searching = !s.query.text.trim().is_empty();
    let mut entered_edit_now = false;
    let inst_speed_dip_s;
    let mut notify_vis: Option<usize> = None;
    let mut scroll_live_only = false;
    {
        let Some(c) = &mut s.classic else { return };
        let in_folder = c.folder.is_some();
        let folder_layout = in_folder.then(|| Grid::folder_layout(size, c, len, search_bottom));
        let Some(g) = &mut c.drag else { return };

        let raw_dt = (now - g.last_move_at).max(0.0) as f32;
        let dt = raw_dt.clamp(0.002, 0.1);
        let step_dx = point[0] - g.last_point[0];
        let step_dy = point[1] - g.last_point[1];
        let inst_vx = step_dx / dt;
        let inst_vy = step_dy / dt;
        inst_speed_dip_s = if raw_dt > 0.001 {
            step_dx.hypot(step_dy) / raw_dt
        } else {
            inst_vx.hypot(inst_vy)
        };
        let blend = 1.0 - (-dt / 0.024).exp();
        g.velocity = [
            g.velocity[0] + (inst_vx - g.velocity[0]) * blend,
            g.velocity[1] + (inst_vy - g.velocity[1]) * blend,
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
        let start_page_offset = g.start_page_offset;
        let drag_dy = point[1] - g.start[1];
        let drag_dx = point[0] - g.start[0];
        let is_bg = g.is_background;
        let is_moving = g.moving;

        if !entered_edit_now && is_moving {
            if is_bg {
                let (live_only, vis) = update_background_drag_move(
                    c,
                    desktop,
                    folder_layout,
                    point,
                    size,
                    len,
                    start_scroll_y,
                    start_page_offset,
                    drag_dx,
                    drag_dy,
                    scroll_mode,
                    vertical_pages,
                );
                scroll_live_only = live_only;
                notify_vis = vis;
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
        } else if !entered_edit_now && is_bg {
            scroll_live_only = true;
        }
    }
    let mut animate_icon_drag = false;
    let mut dwell_wake_at = None;
    if entered_edit_now {
        s.editing = true;
    } else if !searching
        && let Some(c) = &mut s.classic
    {
        let (is_icon_drag, wake) = update_icon_drag_plan(
            c,
            desktop,
            point,
            size,
            len,
            scroll_mode,
            search_bottom,
            allow_folders,
            inst_speed_dip_s,
            now,
        );
        animate_icon_drag = is_icon_drag && !reduce_motion;
        dwell_wake_at = wake;
    }
    if animate_icon_drag {
        // Override Rune's default `Commit::Instant` on `Phase::Move` so sibling tiles glide
        // smoothly on `SPRING_LAUNCHPAD_REORDER` while the lifted tile tracks 1:1 via `Anim::INSTANT`.
        tx.animated();
    }
    if let Some(wake_at) = dwell_wake_at {
        tx.wake_at(wake_at);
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

fn finish_background_drag_up(
    s: &mut AppsLauncherState,
    desktop: Grid,
    size: (f32, f32),
    len: usize,
    g: &Gesture,
    tx: &mut Tx,
) {
    if !g.moving {
        if s.editing {
            s.editing = false;
        } else {
            dismiss(s, tx);
        }
        return;
    }
    let scroll_mode = s.scroll_mode;
    let search_bottom = s.search_bottom;
    let vertical_pages = s.vertical_pages;
    let reduce_motion = s.reduce_motion;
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
    } else if let Some((cur_page, pos)) = s.classic.as_ref().map(|c| (c.page, c.page_axis.pos)) {
        let stride = if vertical_pages { size.1 } else { size.0 };
        let axis_vel = if vertical_pages {
            g.velocity[1]
        } else {
            g.velocity[0]
        };
        let target_page = resolve_paged_swipe_target(cur_page, pos, stride, axis_vel);
        let changed = page_animated(
            s,
            target_page,
            size,
            axis_vel.clamp(-3200.0, 3200.0),
            tx,
        );
        if !changed {
            tx.live_only();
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
    let reduce_motion = s.reduce_motion;
    let gesture = {
        let Some(c) = &mut s.classic else { return };
        c.scroll.edge_rate = 0.0;
        c.folder_scroll.edge_rate = 0.0;
        c.drag.take()
    };
    if cancelled {
        if !scroll_mode
            && let Some(cur_page) = s
                .classic
                .as_ref()
                .filter(|c| c.folder.is_none())
                .map(|c| c.page)
        {
            let _ = page_animated(s, cur_page, size, 0.0, tx);
            tx.live_only();
        }
        return;
    }
    let Some(g) = gesture else { return };
    if g.is_background {
        finish_background_drag_up(s, desktop, size, len, &g, tx);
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
        let extract_to = if scroll_mode {
            desktop
                .hit_scroll(point, c.scroll.y, false)
                .map_or(desktop_len.saturating_sub(1), |(slot, _)| slot)
        } else {
            desktop
                .hit_cell(point)
                .map_or(c.capacity() - 1, |h| h.slot)
                + c.page * c.capacity()
        };
        if let Some(folder) = c.folder {
            let fl = Grid::folder_layout(size, c, len, search_bottom);
            if fl.contains_panel(point) {
                let to = g.plan.reorder_slot.min(len.saturating_sub(1));
                c.apply(Edit::MoveInFolder {
                    folder,
                    from: g.index,
                    to,
                });
            } else {
                c.commit_title();
                c.apply(Edit::Extract {
                    folder,
                    member: g.index,
                    to: extract_to,
                });
                c.folder = None;
                c.closing_folder = None;
                c.folder_anim.snap(0.0);
                c.folder_scroll.reset();
                c.sync_folder_live(reduce_motion);
                closed_folder = true;
            }
        } else {
            let hit = hit_drag_cell(c, desktop, None, scroll_mode, point);
            let can_merge = allow_folders && matches!(c.tiles.get(g.index), Some(Tile::App(_)));
            let merge_onto = g.plan.resolve_drop_merge(hit, g.index, desktop_len, can_merge, |i| {
                matches!(c.tiles.get(i), Some(Tile::Folder { .. }))
            });
            if let Some(onto) = merge_onto {
                c.apply(Edit::Merge {
                    from: g.index,
                    onto,
                    name: folder_name(locale).into(),
                });
            } else {
                let to = g.plan.reorder_slot.min(desktop_len.saturating_sub(1));
                c.apply(Edit::Move { from: g.index, to });
            }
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
