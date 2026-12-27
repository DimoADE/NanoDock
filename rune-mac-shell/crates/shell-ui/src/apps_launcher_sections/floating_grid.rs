//! Interactive editable tile grid (apps + folders, long-press jiggle edit mode, drag reorder,
//! drag-to-merge `"未命名"` folders, scroll/paging mode, mouse drag scroll/swipe, and folder modal)
//! for the Floating Apps Launcher card.

use std::time::Duration;

use rune::{Drag, El, Phase, Spring, TextStyle, Tx, col, el, row, text, text_input};

use crate::apps_launcher_classic::{
    Edit, LONG_PRESS_EDIT_SECS, LaunchpadGlassRole, Tile, launchpad_glass,
};
use crate::colors::{GlassMaterialVariant, accent_blue_for, apply_glass_surface, fg_primary};
use crate::motion::SPRING_WIDGET_GRID_SNAP;
use crate::tokens::{
    APPS_LAUNCHER_GRID_COLUMNS, APPS_LAUNCHER_HEIGHT_DIP, APPS_LAUNCHER_PADDING_DIP,
    APPS_LAUNCHER_SEARCH_HEIGHT_DIP, APPS_LAUNCHER_TILE_GAP_DIP, APPS_LAUNCHER_TILE_HEIGHT_DIP,
    APPS_LAUNCHER_TILE_ICON_SIZE_DIP, APPS_LAUNCHER_TILE_WIDTH_DIP, APPS_LAUNCHER_WIDTH_DIP,
    START_MENU_FOOTER_HEIGHT_DIP,
};

use super::menus::{jiggle_sequence, remove_badge_el, untitled_folder_name};
use super::sections::LauncherThemeCtx;
use super::state::{AppsLauncherState, FloatingTileDrag};

const SWIPE_THRESHOLD_DIP: f32 = 52.0;

#[derive(Clone, Copy)]
struct FloatingGridGeom {
    w: f32,
    h: f32,
    cols: usize,
    rows_per_page: usize,
    cell_w: f32,
    cell_h: f32,
}

impl FloatingGridGeom {
    fn for_state(s: &AppsLauncherState) -> Self {
        let w = APPS_LAUNCHER_WIDTH_DIP - APPS_LAUNCHER_PADDING_DIP * 2.0;
        let full_h = s.grid_viewport_height_dip();
        let h = if s.scroll_mode {
            full_h
        } else {
            (full_h - 24.0).max(APPS_LAUNCHER_TILE_HEIGHT_DIP)
        };
        let cell_w = APPS_LAUNCHER_TILE_WIDTH_DIP + APPS_LAUNCHER_TILE_GAP_DIP;
        let cell_h = APPS_LAUNCHER_TILE_HEIGHT_DIP + APPS_LAUNCHER_TILE_GAP_DIP;
        let rows_per_page = (((h + APPS_LAUNCHER_TILE_GAP_DIP) / cell_h).floor() as usize).max(1);
        Self {
            w,
            h,
            cols: APPS_LAUNCHER_GRID_COLUMNS,
            rows_per_page,
            cell_w,
            cell_h,
        }
    }

    fn capacity(self) -> usize {
        self.cols * self.rows_per_page
    }

    fn max_scroll_y(self, count: usize) -> f32 {
        let rows = count.div_ceil(self.cols);
        (rows as f32 * self.cell_h - self.h).max(0.0)
    }

    fn hit(self, local: [f32; 2], scroll_y: f32, icon_only: bool) -> Option<(usize, bool)> {
        if !(0.0..self.w).contains(&local[0]) || !(0.0..self.h).contains(&local[1]) {
            return None;
        }
        let col = local[0] / self.cell_w;
        let row = (local[1] + scroll_y) / self.cell_h;
        if col < 0.0 || col >= self.cols as f32 || row < 0.0 {
            return None;
        }
        if icon_only
            && ((col.fract() - 0.5).abs() >= 0.42 || (row.fract() - 0.48).abs() >= 0.44)
        {
            return None;
        }
        let center = (col.fract() - 0.5).abs() < 0.25 && (row.fract() - 0.44).abs() < 0.28;
        Some((row as usize * self.cols + col as usize, center))
    }
}

fn folder_mini_preview(s: &AppsLauncherState, members: &[String], size: f32) -> El {
    let side = size * 0.88;
    let cell = side * 0.29;
    let inset = (side - 3.0 * cell) * 0.5;
    let mut box_el = apply_glass_surface(
        el().size(side, side)
            .radius(side * 0.22)
            .continuous_corners(),
        GlassMaterialVariant::Regular,
        s.dark,
        s.reduce_transparency,
    );
    for (i, id) in members.iter().take(9).enumerate() {
        if let Some(app) = s.app_by_id(id.as_str()) {
            let x = inset + (i % 3) as f32 * cell;
            let y = inset + (i / 3) as f32 * cell;
            box_el = box_el.child(app.classic_icon(cell, "flt-fold", s.icon_tiles).absolute(x, y));
        }
    }
    el().size(size, size).center().child(box_el)
}

#[allow(clippy::too_many_arguments)]
fn build_tile_el(
    s: &AppsLauncherState,
    entry: &Tile,
    index: usize,
    merge_highlight: bool,
    show_edit: bool,
    ctx: &LauncherThemeCtx,
    prefix: &str,
) -> El {
    let (name, mut visual, app_id_opt) = match entry {
        Tile::App(id) => {
            let Some(app) = s.app_by_id(id.as_str()) else {
                return el();
            };
            (
                app.title.as_str(),
                app.classic_icon(APPS_LAUNCHER_TILE_ICON_SIZE_DIP, prefix, s.icon_tiles),
                Some(id.clone()),
            )
        }
        Tile::Folder { name, members } => (
            name.as_str(),
            folder_mini_preview(s, members, APPS_LAUNCHER_TILE_ICON_SIZE_DIP),
            None,
        ),
    };
    if merge_highlight {
        let sz = APPS_LAUNCHER_TILE_ICON_SIZE_DIP + 6.0;
        visual = el()
            .size(sz, sz)
            .radius(13.0)
            .continuous_corners()
            .center()
            .fill(accent_blue_for(ctx.dark).alpha(0.24))
            .border(2.0, accent_blue_for(ctx.dark).alpha(0.85))
            .child(visual);
    }
    if show_edit && let Some(app_id) = app_id_opt {
        let badge = remove_badge_el(format!("flt-rm-{prefix}-{app_id}"), app_id, ctx.dark)
            .absolute(-3.0, -3.0);
        visual = el()
            .size(
                APPS_LAUNCHER_TILE_ICON_SIZE_DIP,
                APPS_LAUNCHER_TILE_ICON_SIZE_DIP,
            )
            .center()
            .child(visual)
            .child(badge);
    }
    if show_edit && !s.reduce_motion {
        visual = visual.sequence(jiggle_sequence(index));
    }
    col()
        .size(APPS_LAUNCHER_TILE_WIDTH_DIP, APPS_LAUNCHER_TILE_HEIGHT_DIP)
        .px(6.0)
        .py(7.0)
        .gap(5.0)
        .center()
        .radius(10.0)
        .continuous_corners()
        .hover(ctx.hover_bg)
        .child(visual)
        .child(
            text(if s.hide_labels { "" } else { name })
                .truncate()
                .max_w(APPS_LAUNCHER_TILE_WIDTH_DIP - 10.0)
                .font(TextStyle::new(11.5, 520.0))
                .color(ctx.primary),
        )
}

fn handle_floating_drag_down(
    s: &mut AppsLauncherState,
    local: [f32; 2],
    geom: FloatingGridGeom,
    len: usize,
    now: f64,
    tx: &mut Tx,
) {
    if s.context_menu_app_id.is_some() || s.toolbar_menu_open {
        s.dismiss_tile_context_menu();
        s.floating_drag = None;
        return;
    }
    let scroll_y = if s.scroll_mode { s.scroll_offset_y } else { 0.0 };
    let page_offset = if s.scroll_mode {
        0
    } else {
        s.floating_page * geom.capacity()
    };
    let hit = geom
        .hit(local, scroll_y, true)
        .map(|(slot, _)| slot + page_offset)
        .filter(|i| *i < len);
    s.floating_entered_edit = false;
    if let Some(index) = hit {
        s.floating_long_press = Some((now, index));
        s.floating_drag = Some(FloatingTileDrag {
            index,
            in_folder: false,
            is_background: false,
            start: local,
            point: local,
            start_scroll_y: s.scroll_offset_y,
            moving: false,
        });
        if !s.editing {
            tx.wake_after(Duration::from_millis((LONG_PRESS_EDIT_SECS * 1000.0) as u64));
        }
    } else {
        s.floating_long_press = None;
        s.floating_drag = Some(FloatingTileDrag {
            index: 0,
            in_folder: false,
            is_background: true,
            start: local,
            point: local,
            start_scroll_y: s.scroll_offset_y,
            moving: false,
        });
    }
}

fn handle_floating_drag(
    s: &mut AppsLauncherState,
    d: &mut Drag,
    geom: FloatingGridGeom,
    tx: &mut Tx,
) {
    if s.renaming_app.is_some() || s.floating_folder.is_some() {
        return;
    }
    let local = [d.x, d.y];
    let len = s.floating_tiles.len();
    let now = tx.clock();
    match d.phase {
        Phase::Down => handle_floating_drag_down(s, local, geom, len, now, tx),
        Phase::Move => {
            let Some(mut g) = s.floating_drag.clone() else {
                return;
            };
            g.point = local;
            let dist = (local[0] - g.start[0]).hypot(local[1] - g.start[1]);
            if dist > 6.0 {
                g.moving = true;
                s.floating_long_press = None;
            } else if let Some((down_at, _)) = s.floating_long_press
                && !g.is_background
                && now - down_at >= LONG_PRESS_EDIT_SECS
            {
                s.floating_long_press = None;
                s.floating_entered_edit = true;
                s.editing = true;
            }
            if g.moving && g.is_background {
                if s.scroll_mode {
                    let max_y = geom.max_scroll_y(len);
                    s.scroll_offset_y = (g.start_scroll_y - (local[1] - g.start[1])).clamp(0.0, max_y);
                } else {
                    s.floating_swipe_offset = if s.vertical_pages {
                        local[1] - g.start[1]
                    } else {
                        local[0] - g.start[0]
                    };
                }
            }
            if g.moving && !g.is_background && !s.reduce_motion {
                tx.animated();
            }
            s.floating_drag = Some(g);
        }
        Phase::Up => {
            s.floating_long_press = None;
            let drag = s.floating_drag.take();
            let swipe = std::mem::take(&mut s.floating_swipe_offset);
            let entered_edit = std::mem::take(&mut s.floating_entered_edit);
            if d.cancelled() {
                return;
            }
            let Some(g) = drag else { return };
            if g.is_background {
                if g.moving {
                    if !s.scroll_mode {
                        let max_page = len.saturating_sub(1) / geom.capacity();
                        if swipe < -SWIPE_THRESHOLD_DIP {
                            s.floating_page = (s.floating_page + 1).min(max_page);
                        } else if swipe > SWIPE_THRESHOLD_DIP {
                            s.floating_page = s.floating_page.saturating_sub(1);
                        }
                    }
                    return;
                }
                if s.editing {
                    s.editing = false;
                }
                return;
            }
            if !g.moving {
                if entered_edit {
                    return;
                }
                match s.floating_tiles.get(g.index).cloned() {
                    Some(Tile::Folder { .. }) => {
                        let full_vp_h = s.grid_viewport_height_dip();
                        let (tile_cx, tile_cy) = if s.scroll_mode {
                            (
                                (g.index % geom.cols) as f32 * geom.cell_w
                                    + APPS_LAUNCHER_TILE_WIDTH_DIP * 0.5,
                                (g.index / geom.cols) as f32 * geom.cell_h
                                    - s.scroll_offset_y
                                    + APPS_LAUNCHER_TILE_HEIGHT_DIP * 0.5,
                            )
                        } else {
                            let slot = g.index % geom.capacity();
                            (
                                (slot % geom.cols) as f32 * geom.cell_w
                                    + APPS_LAUNCHER_TILE_WIDTH_DIP * 0.5,
                                (slot / geom.cols) as f32 * geom.cell_h
                                    + APPS_LAUNCHER_TILE_HEIGHT_DIP * 0.5,
                            )
                        };
                        let origin_offset = [tile_cx - geom.w * 0.5, tile_cy - full_vp_h * 0.5];
                        s.open_floating_folder(g.index, origin_offset);
                        tx.wake_after(Duration::ZERO);
                    }
                    Some(Tile::App(id)) if !s.editing => {
                        if let Some(cb) = &s.callbacks.on_launch_app {
                            cb(&id);
                        }
                    }
                    _ => {}
                }
                return;
            }
            let scroll_y = if s.scroll_mode { s.scroll_offset_y } else { 0.0 };
            let page_offset = if s.scroll_mode {
                0
            } else {
                s.floating_page * geom.capacity()
            };
            let (to, center) = geom
                .hit(local, scroll_y, false)
                .map(|(slot, c)| (slot + page_offset, c))
                .unwrap_or((len.saturating_sub(1), false));
            if s.allow_folders
                && center
                && to < len
                && to != g.index
                && matches!(s.floating_tiles.get(g.index), Some(Tile::App(_)))
            {
                let name = untitled_folder_name(s.locale).to_owned();
                s.apply_floating_edit(Edit::Merge {
                    from: g.index,
                    onto: to,
                    name,
                });
            } else {
                s.apply_floating_edit(Edit::Move { from: g.index, to });
            }
        }
    }
}

fn populate_floating_stage(
    mut stage: El,
    s: &AppsLauncherState,
    geom: FloatingGridGeom,
    lifted: Option<&FloatingTileDrag>,
    merge_target: Option<usize>,
    ctx: &LauncherThemeCtx,
) -> El {
    let len = s.floating_tiles.len();
    let spring = if s.reduce_motion {
        Spring::NONE
    } else {
        SPRING_WIDGET_GRID_SNAP
    };
    if s.scroll_mode {
        let first_row = ((s.scroll_offset_y / geom.cell_h).floor() as isize - 1).max(0) as usize;
        let vis_rows = (geom.h / geom.cell_h).ceil() as usize + 3;
        let first = first_row * geom.cols;
        let last = ((first_row + vis_rows) * geom.cols).min(len);
        for (idx, entry) in s.floating_tiles.iter().enumerate().take(last).skip(first) {
            let x = (idx % geom.cols) as f32 * geom.cell_w;
            let y = (idx / geom.cols) as f32 * geom.cell_h - s.scroll_offset_y;
            let is_lifted = lifted.is_some_and(|g| g.index == idx);
            let tile_el = build_tile_el(
                s,
                entry,
                idx,
                merge_target == Some(idx),
                s.editing && !is_lifted,
                ctx,
                "flt",
            );
            stage = stage.child(
                tile_el
                    .key(floating_tile_key(entry, idx))
                    .absolute(x, y)
                    .motion(spring)
                    .opacity(if is_lifted { 0.30 } else { 1.0 }),
            );
        }
    } else {
        let cap = geom.capacity();
        let first = s.floating_page.saturating_sub(1) * cap;
        let last = ((s.floating_page + 2) * cap).min(len);
        let swipe = s.floating_swipe_offset;
        let swipe_motion = if swipe.abs() > 0.5 {
            Spring::NONE
        } else {
            spring
        };
        for (idx, entry) in s.floating_tiles.iter().enumerate().take(last).skip(first) {
            let slot = idx % cap;
            let page_delta = (idx / cap) as f32 - s.floating_page as f32;
            let base_x = (slot % geom.cols) as f32 * geom.cell_w;
            let base_y = (slot / geom.cols) as f32 * geom.cell_h;
            let (x, y) = if s.vertical_pages {
                (base_x, base_y + geom.h * page_delta + swipe)
            } else {
                (base_x + geom.w * page_delta + swipe, base_y)
            };
            let is_lifted = lifted.is_some_and(|g| g.index == idx);
            let tile_el = build_tile_el(
                s,
                entry,
                idx,
                merge_target == Some(idx),
                s.editing && !is_lifted,
                ctx,
                "flt",
            );
            stage = stage.child(
                tile_el
                    .key(floating_tile_key(entry, idx))
                    .absolute(x, y)
                    .motion(swipe_motion)
                    .opacity(if is_lifted { 0.30 } else { 1.0 }),
            );
        }
    }
    if let Some(g) = lifted
        && let Some(entry) = s.floating_tiles.get(g.index)
    {
        stage = stage.child(
            build_tile_el(s, entry, g.index, false, false, ctx, "flt-lift")
                .absolute(
                    g.point[0] - APPS_LAUNCHER_TILE_WIDTH_DIP * 0.5,
                    g.point[1] - APPS_LAUNCHER_TILE_HEIGHT_DIP * 0.5,
                )
                .scale(1.06)
                .motion(Spring::NONE),
        );
    }
    stage
}

fn build_floating_page_dots(current: usize, total_pages: usize, dark: bool) -> El {
    let mut dots_row = row().key("flt-page-dots").w_full().h(22.0).center().gap(2.0);
    for p in 0..total_pages {
        let ink = fg_primary(dark).alpha(if current == p { 0.92 } else { 0.32 });
        dots_row = dots_row.child(
            el().size(16.0, 22.0)
                .center()
                .role("button")
                .label(format!("{} / {total_pages}", p + 1))
                .hit()
                .on_press(move |st: &mut AppsLauncherState| {
                    st.floating_page = p;
                })
                .child(el().size(6.5, 6.5).radius(3.25).fill(ink)),
        );
    }
    dots_row
}

/// Builds the interactive editable grid for Floating Launchpad (`All` category & empty query).
pub(super) fn build_floating_editable_grid(
    s: &AppsLauncherState,
    ctx: &LauncherThemeCtx,
) -> El {
    let geom = FloatingGridGeom::for_state(s);
    let len = s.floating_tiles.len();
    let bottom_reserved = APPS_LAUNCHER_PADDING_DIP
        + START_MENU_FOOTER_HEIGHT_DIP
        + 8.0
        + if s.search_bottom {
            APPS_LAUNCHER_SEARCH_HEIGHT_DIP + 8.0
        } else {
            0.0
        };
    let grid_top_in_card =
        APPS_LAUNCHER_HEIGHT_DIP - bottom_reserved - s.grid_viewport_height_dip();
    let lifted = s
        .floating_drag
        .as_ref()
        .filter(|g| g.moving && !g.is_background && !g.in_folder);
    let merge_target = lifted.and_then(|g| {
        if !s.allow_folders || !matches!(s.floating_tiles.get(g.index), Some(Tile::App(_))) {
            return None;
        }
        let scroll_y = if s.scroll_mode { s.scroll_offset_y } else { 0.0 };
        let page_offset = if s.scroll_mode {
            0
        } else {
            s.floating_page * geom.capacity()
        };
        let (slot, center) = geom.hit(g.point, scroll_y, false)?;
        let to = slot + page_offset;
        (center && to != g.index && to < len).then_some(to)
    });

    let stage = el()
        .key("apps-floating-editable-stage")
        .w_full()
        .h(geom.h)
        .clip_x()
        .clip_y()
        .hit()
        .on_drag(move |st: &mut AppsLauncherState, d, tx| handle_floating_drag(st, d, geom, tx))
        .on_wheel(move |st: &mut AppsLauncherState, ev, _| {
            if st.floating_folder.is_some() || ev.dy.abs() < 0.05 {
                return false;
            }
            st.context_menu_app_id = None;
            st.toolbar_menu_open = false;
            if st.scroll_mode {
                let max_y = geom.max_scroll_y(st.floating_tiles.len());
                st.scroll_offset_y = (st.scroll_offset_y - ev.dy * 1.2).clamp(0.0, max_y);
            } else {
                let max_page = st.floating_tiles.len().saturating_sub(1) / geom.capacity();
                if ev.dy < 0.0 {
                    st.floating_page = (st.floating_page + 1).min(max_page);
                } else {
                    st.floating_page = st.floating_page.saturating_sub(1);
                }
            }
            true
        })
        .on_secondary_press_local(move |st: &mut AppsLauncherState, pt, _| {
            let scroll_y = if st.scroll_mode { st.scroll_offset_y } else { 0.0 };
            let page_offset = if st.scroll_mode {
                0
            } else {
                st.floating_page * geom.capacity()
            };
            let hit = geom
                .hit([pt.x, pt.y], scroll_y, true)
                .map(|(slot, _)| slot + page_offset)
                .and_then(|idx| match st.floating_tiles.get(idx) {
                    Some(Tile::App(id)) => Some(id.clone()),
                    _ => None,
                });
            if let Some(id) = hit {
                st.open_tile_context_menu(
                    id,
                    APPS_LAUNCHER_PADDING_DIP + pt.x,
                    grid_top_in_card + pt.y,
                );
            } else {
                st.dismiss_tile_context_menu();
            }
        });

    let stage = populate_floating_stage(stage, s, geom, lifted, merge_target, ctx);
    let grid_layer = if s.scroll_mode {
        stage
    } else {
        let total_pages = len.div_ceil(geom.capacity()).max(1);
        col()
            .w_full()
            .h_full()
            .child(stage)
            .child(build_floating_page_dots(s.floating_page, total_pages, ctx.dark))
    };
    let folder_active = s.presented_floating_folder().is_some();
    let mut wrapped = el()
        .key("apps-floating-grid-layer")
        .w_full()
        .h_full()
        .origin(0.5, 0.5)
        .live_opacity(&s.group_grid_live_opacity)
        .live_scale(&s.group_grid_live_scale)
        .child(grid_layer);
    if folder_active {
        wrapped = wrapped.inert();
    }
    wrapped
}

#[allow(clippy::too_many_arguments)]
fn build_floating_folder_rows(
    s: &AppsLauncherState,
    members: &[String],
    cols: usize,
    gap: f32,
    pad: f32,
    panel_rect_in_card: [f32; 4],
    ctx: &LauncherThemeCtx,
) -> El {
    let [px_in_card, py_in_card, panel_w, panel_h] = panel_rect_in_card;
    let mut rows_col = col().w_full().gap(gap);
    for (r_idx, chunk) in members.chunks(cols).enumerate() {
        let mut r = row().w_full().gap(gap);
        for (c_idx, app_id) in chunk.iter().enumerate() {
            let member_idx = r_idx * cols + c_idx;
            let entry = Tile::App(app_id.clone());
            let launch_id = app_id.clone();
            let ctx_id = app_id.clone();
            let mut tile_el = build_tile_el(
                s,
                &entry,
                member_idx,
                false,
                s.editing,
                ctx,
                "flt-in-fold",
            )
            .hit()
            .on_press(move |st: &mut AppsLauncherState| {
                if !st.editing
                    && let Some(cb) = &st.callbacks.on_launch_app
                {
                    cb(&launch_id);
                }
            })
            .on_secondary_press_local(move |st: &mut AppsLauncherState, pt, _| {
                st.open_tile_context_menu(
                    ctx_id.clone(),
                    px_in_card + pad + pt.x,
                    py_in_card + 50.0 + pt.y,
                );
            });
            if s.editing {
                tile_el = tile_el.on_drag(move |st: &mut AppsLauncherState, d: &mut Drag, _| {
                    if d.phase == Phase::Up && !d.cancelled() {
                        let [wx, wy] = d.window_point();
                        let m = st.shadow_margin_dip.max(0.0);
                        let cx = wx - m;
                        let cy = wy - m;
                        let outside = cx < px_in_card
                            || cx > px_in_card + panel_w
                            || cy < py_in_card
                            || cy > py_in_card + panel_h;
                        if outside && let Some(fi) = st.floating_folder {
                            let to = st.floating_tiles.len();
                            st.apply_floating_edit(Edit::Extract {
                                folder: fi,
                                member: member_idx,
                                to,
                            });
                            st.reset_group_folder_immediate();
                            st.query.focused = true;
                        }
                    }
                });
            }
            r = r.child(tile_el);
        }
        rows_col = rows_col.child(r);
    }
    rows_col
}

/// Renders the Launchpad-style zooming expanded folder strictly inside the "All Apps" viewport
/// of the Nano Start Menu (other apps fade out; clicking blank space shrinks the folder back).
pub(super) fn build_floating_folder_overlay(
    s: &AppsLauncherState,
    ctx: &LauncherThemeCtx,
) -> Option<El> {
    let (folder_idx, is_interactive) = s.presented_floating_folder()?;
    let Tile::Folder { members, .. } = s.floating_tiles.get(folder_idx)? else {
        return None;
    };
    let vp_w = APPS_LAUNCHER_WIDTH_DIP - APPS_LAUNCHER_PADDING_DIP * 2.0;
    let vp_h = s.grid_viewport_height_dip();
    let bottom_reserved = APPS_LAUNCHER_PADDING_DIP
        + START_MENU_FOOTER_HEIGHT_DIP
        + 8.0
        + if s.search_bottom {
            APPS_LAUNCHER_SEARCH_HEIGHT_DIP + 8.0
        } else {
            0.0
        };
    let grid_top_in_card = APPS_LAUNCHER_HEIGHT_DIP - bottom_reserved - vp_h;

    const FOLDER_COLS: usize = 4;
    const FOLDER_PAD_DIP: f32 = 16.0;
    const FOLDER_GAP_DIP: f32 = 8.0;
    let panel_w = (FOLDER_COLS as f32 * APPS_LAUNCHER_TILE_WIDTH_DIP
        + (FOLDER_COLS - 1) as f32 * FOLDER_GAP_DIP
        + FOLDER_PAD_DIP * 2.0)
        .min(vp_w - 28.0);
    let max_panel_h = (vp_h - 14.0).max(176.0);
    let visible_rows = members.len().div_ceil(FOLDER_COLS).clamp(1, 3);
    let desired_h = 40.0
        + visible_rows as f32 * APPS_LAUNCHER_TILE_HEIGHT_DIP
        + (visible_rows.saturating_sub(1)) as f32 * FOLDER_GAP_DIP
        + FOLDER_PAD_DIP * 2.0;
    let panel_h = desired_h.clamp(176.0, max_panel_h);
    let px = ((vp_w - panel_w) * 0.5).max(0.0);
    let py = ((vp_h - panel_h) * 0.5).max(0.0);
    let panel_rect_in_card = [
        APPS_LAUNCHER_PADDING_DIP + px,
        grid_top_in_card + py,
        panel_w,
        panel_h,
    ];

    let title_w = (panel_w - FOLDER_PAD_DIP * 2.0).min(280.0);
    let title_input = text_input(&s.floating_folder_title, TextStyle::new(17.0, 620.0))
        .key("flt-folder-name")
        .label(untitled_folder_name(s.locale))
        .single_line()
        .w(title_w)
        .h(28.0)
        .align(rune::Align::Center)
        .color(ctx.primary)
        .on_edit(|st: &mut AppsLauncherState| &mut st.floating_folder_title)
        .on_submit(|st: &mut AppsLauncherState, _| {
            if let Some(fi) = st.floating_folder {
                let name = st.floating_folder_title.text.clone();
                st.apply_floating_edit(Edit::Rename { folder: fi, name });
            }
        });

    let rows_col = build_floating_folder_rows(
        s,
        members,
        FOLDER_COLS,
        FOLDER_GAP_DIP,
        FOLDER_PAD_DIP,
        panel_rect_in_card,
        ctx,
    );

    let panel = launchpad_glass(
        col()
            .key("flt-folder-panel")
            .absolute(px, py)
            .size(panel_w, panel_h)
            .padding(FOLDER_PAD_DIP)
            .gap(10.0)
            .radius(24.0),
        s,
        ctx.scale,
        LaunchpadGlassRole::FolderPanel,
    )
    .child(row().w_full().h(28.0).center().child(title_input))
    .child(
        col()
            .key("flt-folder-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_rounded(10.0)
            .scroll(rune::ScrollSpec::default())
            .child(rows_col),
    );

    let mut content = el()
        .key("flt-folder-content")
        .absolute(0.0, 0.0)
        .size(vp_w, vp_h)
        .origin(0.5, 0.5)
        .live_offset(&s.group_folder_live_offset)
        .live_scale(&s.group_folder_live_scale)
        .live_opacity(&s.group_folder_live_opacity)
        .child(panel);
    if !is_interactive {
        content = content.inert();
    }

    let mut overlay = el()
        .key("flt-folder-scrim")
        .absolute(0.0, 0.0)
        .size(vp_w, vp_h)
        .child(content);
    if is_interactive {
        overlay = overlay
            .hit()
            .on_press(|st: &mut AppsLauncherState, tx: &mut Tx| {
                st.close_floating_folder();
                tx.wake_after(Duration::ZERO);
            });
    } else {
        overlay = overlay.inert();
    }
    Some(overlay)
}

fn floating_tile_key(entry: &Tile, index: usize) -> String {
    match entry {
        Tile::App(id) => format!("flt-tile-{id}"),
        Tile::Folder { name, members } => {
            format!(
                "flt-folder-{}-{}",
                members.first().map_or(name.as_str(), String::as_str),
                index
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps_launcher::{AppsLauncherCategory, AppsLauncherItem};

    #[test]
    fn paged_grid_fits_three_rows_per_page_with_recent_section_visible() {
        let mut s = AppsLauncherState {
            scroll_mode: false,
            ..Default::default()
        };
        s.set_recent_apps(vec![AppsLauncherItem::new(
            "app:recent",
            "Recent",
            AppsLauncherCategory::Utilities,
        )]);
        assert!(s.should_show_recent_row());
        let geom = FloatingGridGeom::for_state(&s);
        assert_eq!(geom.rows_per_page, 3);
        assert_eq!(geom.capacity(), APPS_LAUNCHER_GRID_COLUMNS * 3);
    }
}
