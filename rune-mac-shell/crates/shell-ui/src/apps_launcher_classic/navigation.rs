use std::time::Duration;

use rune::{Key, KeyEvent, Tx};

use super::grid::{
    FOLDER_MAX_VISIBLE_ROWS, Grid, apply_page_axis_transition, apply_wheel_to_scroll_axis,
};
use super::{AppsLauncherState, ClassicState, Tile};

pub(super) fn count(s: &AppsLauncherState, c: &ClassicState) -> usize {
    if let Some(members) = c.folder_members() {
        members.len()
    } else if s.query.text.trim().is_empty() {
        c.tiles.len()
    } else {
        s.visible_apps().len()
    }
}

pub(super) fn page_animated(
    s: &mut AppsLauncherState,
    requested: usize,
    size: (f32, f32),
    initial_vel: f32,
    tx: &mut Tx,
) -> bool {
    let vertical_pages = s.vertical_pages;
    let reduce_motion = s.reduce_motion;
    let Some(c) = &s.classic else { return false };
    if c.folder.is_some() {
        return false;
    }
    let capacity = c.capacity();
    let next_page = requested.min(count(s, c).saturating_sub(1) / capacity);
    let prev_page = c.page;
    let stride = if vertical_pages { size.1 } else { size.0 };
    let Some(c) = &mut s.classic else { return false };
    apply_page_axis_transition(
        &mut c.page_axis,
        prev_page,
        next_page,
        stride,
        vertical_pages,
        initial_vel,
        reduce_motion,
        tx,
    );
    if next_page == prev_page {
        return false;
    }
    c.page = next_page;
    if let Some(cb) = &s.callbacks.on_visible_range_change {
        cb(next_page * capacity);
    }
    s.selected_index = next_page * capacity;
    s.keyboard_nav_active = false;
    true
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
    let requested = current.saturating_add_signed(if delta < 0.0 { 1 } else { -1 });
    if !page_animated(s, requested, size, 0.0, tx) {
        tx.live_only();
    }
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

pub(super) fn activate(s: &mut AppsLauncherState, index: usize, size: (f32, f32), tx: &mut Tx) {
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
        let _ = page_animated(s, target / visible_capacity, size, 0.0, tx);
    }
    s.selected_index = target;
    s.keyboard_nav_active = true;
    true
}
