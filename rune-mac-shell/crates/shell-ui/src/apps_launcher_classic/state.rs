use std::sync::Arc;
use std::time::Duration;

use super::{gestures, view};
use rune::{Cx, El, Live, TextEdit, Tx};

use crate::motion::{AnalyticSpring1D, SPRING_LAUNCHPAD_FOLDER, SPRING_LAUNCHPAD_SCROLL};
use crate::{AppsLauncherState, UiLocale, apps_launcher_view};

pub(crate) const LONG_PRESS_EDIT_SECS: f64 = 0.45;
pub(super) const EDGE_FLIP_DWELL_SECS: f64 = 0.42;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    App(String),
    Folder { name: String, members: Vec<String> },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Move {
        from: usize,
        to: usize,
    },
    MoveInFolder {
        folder: usize,
        from: usize,
        to: usize,
    },
    Merge {
        from: usize,
        onto: usize,
        name: String,
    },
    Rename {
        folder: usize,
        name: String,
    },
    Extract {
        folder: usize,
        member: usize,
        to: usize,
    },
    RemoveApp {
        id: String,
    },
}

pub type EditHandler = Arc<dyn Fn(Edit) -> Option<Vec<Tile>> + Send + Sync>;

pub struct ClassicState {
    pub(super) columns: usize,
    pub(super) rows: usize,
    pub(super) tiles: Vec<Tile>,
    pub(super) edit: Option<EditHandler>,
    pub(super) page: usize,
    pub(super) folder: Option<usize>,
    pub(super) closing_folder: Option<usize>,
    pub(super) folder_anim: AnalyticSpring1D,
    pub(super) folder_page: usize,
    pub(super) title: TextEdit,
    pub(super) drag: Option<gestures::Gesture>,
    pub(super) wheel_at: Option<f64>,
    pub(super) scroll_y: f32,
    pub(super) scroll_spring: AnalyticSpring1D,
    pub(super) scroll_velocity: f32,
    pub(super) scroll_max_y: f32,
    pub(super) scroll_edge_rate: f32,
    pub(super) scroll_cell_h: f32,
    pub(super) scroll_viewport_h: f32,
    pub(super) scroll_visible_rows: (usize, usize),
    pub(super) scroll_live_offset: Live<[f32; 2]>,
    pub(super) folder_live_opacity: Live<f32>,
    pub(super) folder_live_scale: Live<f32>,
    pub(super) folder_backdrop_live_opacity: Live<f32>,
    pub(super) grid_live_opacity: Live<f32>,
    pub(super) last_visible_reported: usize,
    pub(super) swipe_offset: f32,
    pub(super) just_dropped_key: Option<String>,
    pub(super) clock_now: f64,
    pub(super) last_poll_at: Option<f64>,
}

impl ClassicState {
    /// On grid changes retain the active selection and transient folder rename.
    pub fn reflow(&mut self, previous: &Self, selected: usize) {
        self.page = previous.folder.unwrap_or(selected) / self.capacity();
        self.scroll_y = previous.scroll_y;
        self.scroll_spring.snap(previous.scroll_y);
        self.scroll_viewport_h = previous.scroll_viewport_h;
        self.scroll_cell_h = previous.scroll_cell_h;
        self.sync_scroll_live();
        if let Some(index) = previous.folder
            && previous.tiles.get(index) == self.tiles.get(index)
        {
            self.open_folder(index);
            self.folder_page = previous.folder_page;
            self.title.replace_text(previous.title.text.clone());
        }
    }

    pub fn new(columns: u32, rows: u32, tiles: Vec<Tile>, edit: Option<EditHandler>) -> Self {
        Self {
            columns: columns.clamp(4, 10) as usize,
            rows: rows.clamp(3, 8) as usize,
            tiles,
            edit,
            page: 0,
            folder: None,
            closing_folder: None,
            folder_anim: AnalyticSpring1D::normalized(0.0),
            folder_page: 0,
            title: TextEdit::new(""),
            drag: None,
            wheel_at: None,
            scroll_y: 0.0,
            scroll_spring: AnalyticSpring1D::new(0.0),
            scroll_velocity: 0.0,
            scroll_max_y: 0.0,
            scroll_edge_rate: 0.0,
            scroll_cell_h: 138.0,
            scroll_viewport_h: 720.0,
            scroll_visible_rows: (0, 8),
            scroll_live_offset: Live::new([0.0, 0.0]),
            folder_live_opacity: Live::new(0.0),
            folder_live_scale: Live::new(0.86),
            folder_backdrop_live_opacity: Live::new(0.0),
            grid_live_opacity: Live::new(1.0),
            last_visible_reported: 0,
            swipe_offset: 0.0,
            just_dropped_key: None,
            clock_now: 0.0,
            last_poll_at: None,
        }
    }

    /// Computes the virtualized row slice `(first_row, end_row)` for the current `scroll_y`.
    #[inline]
    pub(super) fn compute_scroll_row_window(&self) -> (usize, usize) {
        let cell_h = self.scroll_cell_h.max(1.0);
        let first_row = ((self.scroll_y / cell_h).floor() as isize - 1).max(0) as usize;
        let visible_rows = (self.scroll_viewport_h.max(cell_h) / cell_h).ceil() as usize + 3;
        (first_row, first_row + visible_rows)
    }

    /// Snaps the GPU `Live` scroll offset and returns `true` only when the virtualized row window
    /// changed (so smooth scrolling within a row skips full tree rebuilds).
    #[inline]
    pub(super) fn sync_scroll_live(&mut self) -> bool {
        self.scroll_live_offset.snap([0.0, -self.scroll_y]);
        let next = self.compute_scroll_row_window();
        if next != self.scroll_visible_rows {
            self.scroll_visible_rows = next;
            true
        } else {
            false
        }
    }

    /// Snaps GPU `Live` folder fade/scale/backdrop-veil handles from `folder_anim.pos`.
    #[inline]
    pub(super) fn sync_folder_live(&self, reduce_motion: bool) {
        let progress = self.folder_anim.pos.clamp(0.0, 1.0);
        let scale = if reduce_motion {
            1.0
        } else {
            0.86 + 0.14 * progress
        };
        self.folder_live_opacity.snap(progress);
        self.folder_live_scale.snap(scale);
        self.folder_backdrop_live_opacity.snap(progress);
        self.grid_live_opacity.snap(1.0 - 0.75 * progress);
    }

    /// Snaps all in-flight classic springs to their target values (for deterministic snapshots).
    pub(crate) fn snap_settled(&mut self) {
        self.scroll_velocity = 0.0;
        self.scroll_edge_rate = 0.0;
        self.scroll_spring.snap(self.scroll_y);
        let _ = self.sync_scroll_live();
        if self.folder.is_some() {
            self.folder_anim.snap(1.0);
            self.closing_folder = None;
        } else {
            self.folder_anim.snap(0.0);
            self.closing_folder = None;
        }
        self.sync_folder_live(false);
        self.last_poll_at = None;
    }

    pub(crate) fn reset_navigation(&mut self) {
        self.page = 0;
        self.scroll_y = 0.0;
        self.scroll_spring.snap(0.0);
        let _ = self.sync_scroll_live();
        self.scroll_velocity = 0.0;
        self.scroll_edge_rate = 0.0;
        self.last_visible_reported = 0;
        self.swipe_offset = 0.0;
        self.just_dropped_key = None;
    }

    pub fn set_tiles(&mut self, tiles: Vec<Tile>) {
        self.tiles = tiles;
        if let Some(folder) = self.folder
            && !matches!(self.tiles.get(folder), Some(Tile::Folder { .. }))
        {
            self.folder = None;
            self.closing_folder = None;
            self.folder_anim.snap(0.0);
            self.sync_folder_live(false);
        }
        if let Some(closing) = self.closing_folder
            && !matches!(self.tiles.get(closing), Some(Tile::Folder { .. }))
        {
            self.closing_folder = None;
            self.folder_anim.snap(0.0);
            self.sync_folder_live(false);
        }
        self.page = self
            .page
            .min(self.tiles.len().saturating_sub(1) / self.capacity());
    }

    /// Opens a folder immediately settled at `1.0` (used by tests, snapshots, and `reflow`).
    pub fn open_folder(&mut self, index: usize) {
        self.open_folder_with_motion(index, true);
    }

    /// Opens a folder, animating `0.0 -> 1.0` unless `reduce_motion` is active.
    pub(super) fn open_folder_with_motion(&mut self, index: usize, reduce_motion: bool) {
        if let Some(Tile::Folder { name, .. }) = self.tiles.get(index) {
            self.title = TextEdit::new(name);
            self.folder = Some(index);
            self.closing_folder = None;
            self.folder_page = 0;
            self.swipe_offset = 0.0;
            self.folder_anim.set_target_with_motion(1.0, reduce_motion);
            self.sync_folder_live(reduce_motion);
        }
    }

    /// Closes the active folder, smoothly fading/zooming `1.0 -> 0.0` unless `reduce_motion` is active.
    pub(super) fn close_folder_with_motion(&mut self, reduce_motion: bool) -> Option<usize> {
        let index = self.folder?;
        self.commit_title();
        self.folder = None;
        self.swipe_offset = 0.0;
        if reduce_motion {
            self.closing_folder = None;
            self.folder_anim.snap(0.0);
        } else {
            self.closing_folder = Some(index);
            self.folder_anim.retarget(0.0);
        }
        self.sync_folder_live(reduce_motion);
        Some(index)
    }

    pub(crate) fn apply(&mut self, edit: Edit) {
        if let Some(handler) = &self.edit
            && let Some(tiles) = handler(edit)
        {
            self.set_tiles(tiles);
        }
    }

    pub(super) fn commit_title(&mut self) {
        if let Some(folder) = self.folder {
            self.apply(Edit::Rename {
                folder,
                name: self.title.text.clone(),
            });
            if let Some(Tile::Folder { name, .. }) = self.tiles.get(folder) {
                self.title = TextEdit::new(name);
            }
        }
    }

    pub(super) fn capacity(&self) -> usize {
        self.columns * self.rows
    }

    pub(super) fn folder_members(&self) -> Option<&[String]> {
        match self.tiles.get(self.folder?)? {
            Tile::Folder { members, .. } => Some(members),
            _ => None,
        }
    }

    /// Returns `(folder_index, members, progress)` while a folder is open or animating closed.
    pub(super) fn presented_folder(&self) -> Option<(usize, &[String], f32)> {
        let idx = self.folder.or(self.closing_folder)?;
        let progress = self.folder_anim.pos.clamp(0.0, 1.0);
        if self.folder.is_none() && progress <= 0.002 {
            return None;
        }
        match self.tiles.get(idx)? {
            Tile::Folder { members, .. } => Some((idx, members, progress)),
            _ => None,
        }
    }
}

pub(super) fn folder_name(locale: UiLocale) -> &'static str {
    crate::apps_launcher::menus::untitled_folder_name(locale)
}

/// Steps scroll-mode edge auto-scroll, drag-release momentum coasting, and wheel/overscroll spring.
/// Returns `(needs_rebuild, live_updated, needs_frame, visible_range_update)`.
fn step_classic_scroll_physics(
    c: &mut ClassicState,
    dt: f32,
    reduce_motion: bool,
) -> (bool, bool, bool, Option<usize>) {
    let mut moved = false;
    let mut needs_frame = false;
    let dragging_bg_scroll = c
        .drag
        .as_ref()
        .is_some_and(|g| g.moving && g.is_background);
    let prev_scroll_y = c.scroll_y;

    if c.scroll_edge_rate.abs() > 1.0
        && c.drag.as_ref().is_some_and(|g| g.moving && !g.is_background)
    {
        let next_y = (c.scroll_y + c.scroll_edge_rate * dt).clamp(0.0, c.scroll_max_y);
        if (next_y - c.scroll_y).abs() > 0.01 {
            c.scroll_y = next_y;
            c.scroll_spring.snap(next_y);
            moved = true;
        }
        if (c.scroll_edge_rate < 0.0 && c.scroll_y > 0.0)
            || (c.scroll_edge_rate > 0.0 && c.scroll_y < c.scroll_max_y)
        {
            needs_frame = true;
        }
    } else if !dragging_bg_scroll {
        if c.scroll_velocity.abs() > 1.0 {
            if reduce_motion {
                c.scroll_velocity = 0.0;
                c.scroll_y = c.scroll_y.clamp(0.0, c.scroll_max_y);
                c.scroll_spring.snap(c.scroll_y);
                moved = true;
            } else {
                c.scroll_y += c.scroll_velocity * dt;
                c.scroll_velocity *= (-4.8 * dt).exp();
                if c.scroll_y < 0.0 || c.scroll_y > c.scroll_max_y {
                    let clamped = c.scroll_y.clamp(-72.0, c.scroll_max_y + 72.0);
                    c.scroll_y = clamped;
                    c.scroll_spring.pos = clamped;
                    c.scroll_spring.vel = c.scroll_velocity * 0.25;
                    c.scroll_spring.retarget(clamped.clamp(0.0, c.scroll_max_y));
                    c.scroll_velocity = 0.0;
                } else if c.scroll_velocity.abs() < 10.0 {
                    c.scroll_velocity = 0.0;
                    c.scroll_spring.snap(c.scroll_y);
                }
                moved = true;
                needs_frame = true;
            }
        } else if !c.scroll_spring.settled {
            if c.scroll_spring
                .step_with_motion(SPRING_LAUNCHPAD_SCROLL, dt, reduce_motion)
            {
                c.scroll_y = c.scroll_spring.pos;
                moved = true;
            }
            if !c.scroll_spring.settled {
                needs_frame = true;
            }
        }
    }

    let mut rebuilt = false;
    if moved {
        // Dragging an icon with edge-autoscroll needs its lifted Y rebuilt; pure coasting/wheel
        // only rebuilds when the virtualized row window crosses a row boundary.
        let dragging_icon = c.drag.as_ref().is_some_and(|g| g.moving && !g.is_background);
        rebuilt = c.sync_scroll_live() || dragging_icon;
    }

    let mut report_visible_idx = None;
    if (c.scroll_y - prev_scroll_y).abs() > 0.5 && c.scroll_cell_h > 1.0 {
        let first_row = (c.scroll_y.max(0.0) / c.scroll_cell_h).floor() as usize;
        let vis_idx = first_row * c.columns;
        if vis_idx != c.last_visible_reported {
            c.last_visible_reported = vis_idx;
            report_visible_idx = Some(vis_idx);
        }
    }
    (rebuilt, moved, needs_frame, report_visible_idx)
}

/// Frame poll hook driving 450ms long-press edit mode, edge-hold page flipping, smooth scroll &
/// drag-scroll momentum physics, and folder open/close springs — with strictly zero idle wakeups.
pub fn launcher_poll(s: &mut AppsLauncherState, now: f64, tx: &mut Tx) -> bool {
    let mut rebuilt = false;
    let mut live_updated = false;
    let mut needs_frame = false;
    let mut flip_to: Option<usize> = None;
    let mut report_visible_idx: Option<usize> = None;
    let reduce_motion = s.reduce_motion;
    let scroll_mode = s.scroll_mode;

    if let Some(c) = &mut s.classic {
        c.clock_now = now;
        let dt = c
            .last_poll_at
            .map_or(1.0 / 120.0, |prev| (now - prev).clamp(1.0 / 240.0, 1.0 / 20.0) as f32);

        // 1. Long-press edit mode activation & repeatable edge-hold page flip.
        if let Some(g) = &mut c.drag {
            if let Some(down_at) = g.long_press_at
                && !g.moving
                && !g.is_background
            {
                if now - down_at >= LONG_PRESS_EDIT_SECS {
                    g.long_press_at = None;
                    g.entered_edit = true;
                    if !s.editing {
                        s.editing = true;
                        s.context_menu_app_id = None;
                        s.toolbar_menu_open = false;
                        rebuilt = true;
                    }
                } else {
                    tx.wake_at(down_at + LONG_PRESS_EDIT_SECS);
                }
            }
            if g.moving
                && !g.is_background
                && let Some(edge_at) = g.edge_enter_at
                && g.edge != 0
            {
                if now - edge_at >= EDGE_FLIP_DWELL_SECS {
                    g.edge_enter_at = Some(now);
                    flip_to = Some(c.page.saturating_add_signed(g.edge));
                    tx.wake_at(now + EDGE_FLIP_DWELL_SECS);
                    rebuilt = true;
                } else {
                    tx.wake_at(edge_at + EDGE_FLIP_DWELL_SECS);
                }
            }
        }

        // 2. Scroll-mode edge auto-scroll, drag-scroll momentum coasting, & smooth wheel/rebound spring.
        if scroll_mode && c.folder.is_none() {
            let (scroll_rebuilt, scroll_moved, scroll_more, vis) =
                step_classic_scroll_physics(c, dt, reduce_motion);
            rebuilt |= scroll_rebuilt;
            live_updated |= scroll_moved;
            needs_frame |= scroll_more;
            report_visible_idx = vis;
        }

        // 3. Folder open / close spring transition (GPU Live opacity/scale/fixed-blur-veil fade).
        if !c.folder_anim.settled {
            if c.folder_anim
                .step_with_motion(SPRING_LAUNCHPAD_FOLDER, dt, reduce_motion)
            {
                c.folder_anim.pos = c.folder_anim.pos.clamp(0.0, 1.0);
                c.sync_folder_live(reduce_motion);
                live_updated = true;
            }
            if c.folder_anim.settled && c.folder.is_none() {
                c.closing_folder = None;
                rebuilt = true;
            }
            if !c.folder_anim.settled {
                needs_frame = true;
            }
        }

        if needs_frame {
            c.last_poll_at = Some(now);
            tx.wake_after(Duration::ZERO);
        } else {
            c.last_poll_at = None;
        }
    }

    if let Some(next_page) = flip_to {
        gestures::page(s, next_page);
        rebuilt = true;
    }
    if let Some(vis_idx) = report_visible_idx
        && let Some(cb) = &s.callbacks.on_visible_range_change
    {
        cb(vis_idx);
    }

    if let Some((down_at, _)) = s.floating_long_press {
        if now - down_at >= LONG_PRESS_EDIT_SECS {
            s.floating_long_press = None;
            s.floating_entered_edit = true;
            if !s.editing {
                s.editing = true;
                s.context_menu_app_id = None;
                s.toolbar_menu_open = false;
                rebuilt = true;
            }
        } else {
            tx.wake_at(down_at + LONG_PRESS_EDIT_SECS);
        }
    }
    if !rebuilt && live_updated {
        tx.live_only();
    }
    rebuilt
}

/// Entry point for the shared Rune window. Existing floating snapshots use the original view.
pub fn launcher_view(s: &AppsLauncherState, cx: &mut Cx<AppsLauncherState>) -> El {
    match &s.classic {
        Some(classic) => view::fullscreen(s, classic, cx),
        None => apps_launcher_view(s, cx),
    }
}
