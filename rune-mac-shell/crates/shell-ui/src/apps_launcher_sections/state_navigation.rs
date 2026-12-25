//! Keyboard navigation, wheel scrolling, tile context menu, rename dialog, and floating-grid
//! edit helpers for [`AppsLauncherState`].

use rune::TextEdit;

use crate::apps_launcher_classic::{Edit, EditHandler, Tile};
use crate::tokens::{
    APPS_LAUNCHER_GRID_COLUMNS, APPS_LAUNCHER_TILE_GAP_DIP, APPS_LAUNCHER_TILE_HEIGHT_DIP,
};

use super::model::{AppsLauncherCategory, StartSearchAction, StartSearchResultKind};
use super::state::AppsLauncherState;
use crate::tokens::APPS_LAUNCHER_CHIPS_HEIGHT_DIP;

impl AppsLauncherState {
    /// Maximum valid vertical scroll offset (DIPs) for the application grid (`>= 0.0`).
    #[inline]
    pub fn max_scroll_offset_y(&self) -> f32 {
        (self.grid_content_height_dip() - self.grid_viewport_height_dip()).max(0.0)
    }

    /// Scrolls the application grid vertically by `wheel_dy` logical points (DIPs, matching Rune's
    /// `WheelEvent::dy`: positive scrolls up toward `0.0`, negative scrolls down toward
    /// `max_scroll_offset_y()`).
    pub fn scroll_by_wheel(&mut self, wheel_dy: f32) {
        if !wheel_dy.is_finite() || wheel_dy.abs() < 1e-4 {
            return;
        }
        let prev_idx = self.first_visible_item_index();
        let max_scroll = self.max_scroll_offset_y();
        self.scroll_offset_y = (self.scroll_offset_y - wheel_dy).clamp(0.0, max_scroll);
        if let Ok(mut pos) = self.live_scroll_pos.lock() {
            pos.offset[1] = self.scroll_offset_y;
        }
        self.context_menu_app_id = None;
        self.sync_scrollbar_visuals(true);
        if self.first_visible_item_index() != prev_idx {
            self.notify_visible_range_changed();
        }
    }

    /// Moves keyboard selection one tile left in the application grid.
    pub fn move_left(&mut self) {
        let count = self.visible_apps().len();
        if count == 0 {
            return;
        }
        self.keyboard_nav_active = true;
        self.context_menu_app_id = None;
        self.selected_index = self.selected_index.saturating_sub(1).min(count - 1);
        self.ensure_selected_visible();
    }

    /// Moves keyboard selection one tile right in the application grid.
    pub fn move_right(&mut self) {
        let count = self.visible_apps().len();
        if count == 0 {
            return;
        }
        self.keyboard_nav_active = true;
        self.context_menu_app_id = None;
        self.selected_index = (self.selected_index + 1).min(count - 1);
        self.ensure_selected_visible();
    }

    /// Moves keyboard selection one grid row up (`-APPS_LAUNCHER_GRID_COLUMNS`), or one item up
    /// inside Start Menu local search results.
    pub fn move_up(&mut self) {
        if self.is_start_search_active() {
            let len = self.filtered_start_search_indices().len();
            if len > 0 {
                self.start_search_selected =
                    self.start_search_selected.saturating_sub(1).min(len - 1);
            }
            return;
        }
        let count = self.visible_apps().len();
        if count == 0 {
            return;
        }
        self.keyboard_nav_active = true;
        self.context_menu_app_id = None;
        self.selected_index = self
            .selected_index
            .saturating_sub(APPS_LAUNCHER_GRID_COLUMNS)
            .min(count - 1);
        self.ensure_selected_visible();
    }

    /// Moves keyboard selection one grid row down (`+APPS_LAUNCHER_GRID_COLUMNS`), or one item down
    /// inside Start Menu local search results.
    pub fn move_down(&mut self) {
        if self.is_start_search_active() {
            let len = self.filtered_start_search_indices().len();
            if len > 0 {
                self.start_search_selected = (self.start_search_selected + 1).min(len - 1);
            }
            return;
        }
        let count = self.visible_apps().len();
        if count == 0 {
            return;
        }
        self.keyboard_nav_active = true;
        self.context_menu_app_id = None;
        self.selected_index = (self.selected_index + APPS_LAUNCHER_GRID_COLUMNS).min(count - 1);
        self.ensure_selected_visible();
    }

    /// Launches the currently selected item (Start Menu local search hit or visible app tile).
    pub fn activate_selected(&self) {
        if self.is_start_search_active() {
            let indices = self.filtered_start_search_indices();
            if let Some(&idx) = indices.get(self.start_search_selected)
                && let Some(item) = self.start_search_results.get(idx)
                && let Some(cb) = &self.callbacks.on_start_search_action
            {
                let act = if item.kind == StartSearchResultKind::Calculator {
                    StartSearchAction::CopyText
                } else {
                    StartSearchAction::Open
                };
                cb(&item.id, act);
            }
            return;
        }
        let visible = self.visible_apps();
        if let Some(item) = visible.get(self.selected_index)
            && let Some(cb) = &self.callbacks.on_launch_app
        {
            cb(&item.id);
        }
    }

    /// Opens the in-card right-click "Pin to Dock" / "Unpin from Dock" action menu for `app_id`
    /// clamped safely inside the Apps Launcher card bounds.
    pub fn open_tile_context_menu(
        &mut self,
        app_id: impl Into<String>,
        anchor_x_dip: f32,
        anchor_y_dip: f32,
    ) {
        self.toolbar_menu_open = false;
        self.context_menu_app_id = Some(app_id.into());
        self.context_menu_anchor_dip = [anchor_x_dip, anchor_y_dip];
    }

    /// Dismisses any open in-card tile context menu without closing the Apps Launcher window.
    pub fn dismiss_tile_context_menu(&mut self) {
        self.context_menu_app_id = None;
        self.toolbar_menu_open = false;
        self.power_menu_open = false;
        self.query.focused = true;
    }

    pub fn effective_scroll_mode(&self) -> bool {
        self.scroll_mode
    }

    pub fn set_floating_layout(&mut self, tiles: Vec<Tile>, edit: Option<EditHandler>) {
        self.floating_tiles = tiles;
        self.floating_edit = edit;
        if let Some(folder) = self.floating_folder
            && !matches!(self.floating_tiles.get(folder), Some(Tile::Folder { .. }))
        {
            self.reset_group_folder_immediate();
        }
        if let Some(closing) = self.closing_floating_folder
            && !matches!(self.floating_tiles.get(closing), Some(Tile::Folder { .. }))
        {
            self.closing_floating_folder = None;
        }
    }

    pub fn apply_floating_edit(&mut self, edit: Edit) {
        if let Some(handler) = &self.floating_edit
            && let Some(tiles) = handler(edit)
        {
            self.floating_tiles = tiles;
            if let Some(folder) = self.floating_folder
                && !matches!(self.floating_tiles.get(folder), Some(Tile::Folder { .. }))
            {
                self.reset_group_folder_immediate();
            }
            if let Some(closing) = self.closing_floating_folder
                && !matches!(self.floating_tiles.get(closing), Some(Tile::Folder { .. }))
            {
                self.closing_floating_folder = None;
            }
        }
    }

    /// Available logical viewport height (DIPs) for the "All Apps" body area in `Grouped` mode
    /// (where the category filter chips row is omitted).
    #[inline]
    pub fn grouped_viewport_height_dip(&self) -> f32 {
        self.grid_viewport_height_dip() + APPS_LAUNCHER_CHIPS_HEIGHT_DIP + 8.0
    }

    /// Opens a custom folder in Nano Start Menu `Grid` mode with the exact Launchpad spring zoom
    /// animation originating from `origin_offset` relative to the "All Apps" viewport center.
    pub fn open_floating_folder(&mut self, folder_idx: usize, origin_offset: [f32; 2]) {
        let Some(Tile::Folder { name, .. }) = self.floating_tiles.get(folder_idx) else {
            return;
        };
        self.floating_folder_title = TextEdit::new(name);
        self.floating_folder = Some(folder_idx);
        self.closing_floating_folder = None;
        self.expanded_category_group = None;
        self.closing_category_group = None;
        self.group_folder_origin_offset = origin_offset;
        self.last_group_folder_poll_at = None;
        self.context_menu_app_id = None;
        self.toolbar_menu_open = false;
        self.power_menu_open = false;
        self.query.focused = false;
        self.group_folder_anim.snap(0.0);
        self.group_folder_anim
            .set_target_with_motion(1.0, self.reduce_motion);
        self.sync_group_folder_live();
    }

    /// Commits any title edit and shrinks the active custom folder back toward its tile origin
    /// inside the "All Apps" area (`1.0 -> 0.0`).
    pub fn close_floating_folder(&mut self) {
        if let Some(fi) = self.floating_folder.take() {
            let name = self.floating_folder_title.text.clone();
            self.apply_floating_edit(Edit::Rename { folder: fi, name });
            self.query.focused = true;
            self.last_group_folder_poll_at = None;
            if self.reduce_motion {
                self.closing_floating_folder = None;
                self.group_folder_anim.snap(0.0);
            } else {
                self.closing_floating_folder = Some(fi);
                self.group_folder_anim.retarget(0.0);
            }
            self.sync_group_folder_live();
        }
    }

    /// Opens a category folder in `Grouped` view with the exact Launchpad spring zoom animation
    /// originating from `origin_offset` relative to the "All Apps" viewport center.
    pub fn open_category_group(&mut self, cat: AppsLauncherCategory, origin_offset: [f32; 2]) {
        self.category_group_title = TextEdit::new(self.category_group_display_name(cat));
        self.expanded_category_group = Some(cat);
        self.closing_category_group = None;
        self.floating_folder = None;
        self.closing_floating_folder = None;
        self.group_folder_origin_offset = origin_offset;
        self.last_group_folder_poll_at = None;
        self.context_menu_app_id = None;
        self.toolbar_menu_open = false;
        self.power_menu_open = false;
        self.query.focused = false;
        self.group_folder_anim.snap(0.0);
        self.group_folder_anim
            .set_target_with_motion(1.0, self.reduce_motion);
        self.sync_group_folder_live();
    }

    /// Opens a category folder in `Grouped` view and focuses its inline title editor immediately.
    pub fn open_category_group_for_rename(
        &mut self,
        cat: AppsLauncherCategory,
        origin_offset: [f32; 2],
    ) {
        self.open_category_group(cat, origin_offset);
        self.category_group_title.focused = true;
    }

    /// Commits the current inline title edit for `cat` (clearing custom name back to default when
    /// blank or identical to the localized default) and notifies the host persistence callback.
    pub fn commit_category_group_rename(&mut self, cat: AppsLauncherCategory) {
        let trimmed = self.category_group_title.text.trim().to_owned();
        let default_label = cat.label(self.locale);
        let stored = if trimmed.is_empty() || trimmed == default_label {
            self.category_group_names.remove(&cat);
            String::new()
        } else {
            self.category_group_names.insert(cat, trimmed.clone());
            trimmed
        };
        let resolved = self.category_group_display_name(cat);
        self.category_group_title.replace_text(resolved);
        self.category_group_title.focused = false;
        if let Some(cb) = &self.callbacks.on_rename_category_group {
            cb(cat, &stored);
        }
    }

    /// Commits any title edit and closes the expanded category folder in `Grouped` view with
    /// Launchpad reverse-zoom animation.
    pub fn close_category_group(&mut self) {
        if let Some(active) = self.expanded_category_group.take() {
            self.commit_category_group_rename(active);
            self.query.focused = true;
            self.last_group_folder_poll_at = None;
            if self.reduce_motion {
                self.closing_category_group = None;
                self.group_folder_anim.snap(0.0);
            } else {
                self.closing_category_group = Some(active);
                self.group_folder_anim.retarget(0.0);
            }
            self.sync_group_folder_live();
        }
    }

    /// Resets any open/closing Start Menu folder (Grid custom or Grouped category) immediately.
    pub(crate) fn reset_group_folder_immediate(&mut self) {
        self.expanded_category_group = None;
        self.closing_category_group = None;
        self.floating_folder = None;
        self.closing_floating_folder = None;
        self.group_folder_origin_offset = [0.0, 0.0];
        self.last_group_folder_poll_at = None;
        self.group_folder_anim.snap(0.0);
        self.sync_group_folder_live();
    }

    /// Returns `(folder_idx, is_interactive)` while a custom Grid folder is open or animating out.
    #[inline]
    pub(crate) fn presented_floating_folder(&self) -> Option<(usize, bool)> {
        let idx = self.floating_folder.or(self.closing_floating_folder)?;
        let progress = self.group_folder_anim.pos.clamp(0.0, 1.0);
        if self.floating_folder.is_none() && progress <= 0.002 {
            return None;
        }
        matches!(self.floating_tiles.get(idx), Some(Tile::Folder { .. }))
            .then_some((idx, self.floating_folder.is_some()))
    }

    /// Returns `(category, is_interactive)` while a Grouped category folder is open or animating out.
    #[inline]
    pub(crate) fn presented_category_group(&self) -> Option<(AppsLauncherCategory, bool)> {
        let cat = self.expanded_category_group.or(self.closing_category_group)?;
        let progress = self.group_folder_anim.pos.clamp(0.0, 1.0);
        if self.expanded_category_group.is_none() && progress <= 0.002 {
            return None;
        }
        Some((cat, self.expanded_category_group.is_some()))
    }

    /// Synchronizes GPU `Live` handles for Start Menu folder zoom/fade inside the "All Apps" area
    /// (identical curve to fullscreen Launchpad `ClassicState::sync_folder_live`).
    #[inline]
    pub(crate) fn sync_group_folder_live(&self) {
        let progress = self.group_folder_anim.pos.clamp(0.0, 1.0);
        let (scale, offset, grid_scale) = if self.reduce_motion {
            (1.0, [0.0, 0.0], 1.0)
        } else {
            let inv = 1.0 - progress;
            (
                0.24 + 0.76 * progress,
                [
                    self.group_folder_origin_offset[0] * inv,
                    self.group_folder_origin_offset[1] * inv,
                ],
                1.0 + 0.035 * progress,
            )
        };
        let folder_alpha = (progress * 1.45).clamp(0.0, 1.0);
        // Hide underlying apps early so they disappear cleanly as the folder expands.
        let grid_alpha = (1.0 - progress * 2.0).clamp(0.0, 1.0);
        self.group_folder_live_opacity.snap(folder_alpha);
        self.group_folder_live_scale.snap(scale);
        self.group_folder_live_offset.snap(offset);
        self.group_folder_backdrop_live_opacity.snap(folder_alpha);
        self.group_grid_live_opacity.snap(grid_alpha);
        self.group_grid_live_scale.snap(grid_scale);
    }

    pub fn open_rename_dialog(&mut self, app_id: &str) {
        self.context_menu_app_id = None;
        self.toolbar_menu_open = false;
        let current = self
            .all_apps
            .iter()
            .find(|a| a.id == app_id)
            .map(|a| a.title.clone())
            .unwrap_or_default();
        let mut edit = TextEdit::new(current);
        edit.focused = true;
        self.query.focused = false;
        self.renaming_app = Some((app_id.to_owned(), edit));
    }

    pub(super) fn ensure_selected_visible(&mut self) {
        let prev_idx = self.first_visible_item_index();
        let row_idx = self.selected_index / APPS_LAUNCHER_GRID_COLUMNS;
        let row_pitch = APPS_LAUNCHER_TILE_HEIGHT_DIP + APPS_LAUNCHER_TILE_GAP_DIP;
        let row_top = (row_idx as f32) * row_pitch;
        let row_bottom = row_top + APPS_LAUNCHER_TILE_HEIGHT_DIP;
        let viewport_h = self.grid_viewport_height_dip();
        if row_top < self.scroll_offset_y {
            self.scroll_offset_y = row_top;
        } else if row_bottom > self.scroll_offset_y + viewport_h {
            self.scroll_offset_y = (row_bottom - viewport_h).max(0.0);
        }
        self.scroll_offset_y = self.scroll_offset_y.clamp(0.0, self.max_scroll_offset_y());
        if self.first_visible_item_index() != prev_idx {
            self.notify_visible_range_changed();
        }
    }

    pub(super) fn clamp_selection_and_scroll(&mut self) {
        let count = self.visible_apps_count();
        if count == 0 {
            self.selected_index = 0;
        } else if self.selected_index >= count {
            self.selected_index = count - 1;
        }
        self.scroll_offset_y = self.scroll_offset_y.clamp(0.0, self.max_scroll_offset_y());
        let _ = self.sync_virtual_row_window();
        self.sync_scrollbar_visuals(true);
    }
}
