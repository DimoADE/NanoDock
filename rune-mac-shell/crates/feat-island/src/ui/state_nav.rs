//! Carousel page navigation, wheel paging, and embedded text-input focus guards for
//! [`super::state::NanoIslandState`].

use rune::Key;

use super::model::{
    ISLAND_PAGE_AI, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR,
    ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL,
    ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF,
    ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS, ISLAND_WHEEL_FLIP_COOLDOWN_SECS, IslandPhase,
};
use super::state::NanoIslandState;

impl NanoIslandState {
    /// Resolves the active carousel page ID against [`Self::available_page_ids`].
    pub fn active_page_id(&self) -> String {
        let pages = self.available_page_ids();
        if let Some(active) = &self.active_tab_widget_id
            && pages.iter().any(|id| id == active)
        {
            return active.clone();
        }
        pages
            .into_iter()
            .next()
            .unwrap_or_else(|| ISLAND_PAGE_MEDIA.to_owned())
    }

    /// Returns the 0-based index of the currently active carousel page.
    pub fn active_page_index(&self) -> usize {
        let pages = self.available_page_ids();
        let active = self.active_page_id();
        pages.iter().position(|id| id == &active).unwrap_or(0)
    }

    /// Selects a carousel page directly by its 0-based index. Returns `true` when changed.
    pub fn select_page_by_index(&mut self, index: usize) -> bool {
        let pages = self.available_page_ids();
        let Some(target) = pages.get(index).cloned() else {
            return false;
        };
        let prev_page = self.active_page_id();
        let prev_idx = pages.iter().position(|id| id == &prev_page).unwrap_or(0);
        let dir = if index >= prev_idx { 1.0 } else { -1.0 };
        self.select_page_with_dir(pages.len(), index, prev_page, target, dir)
    }

    /// Steps the active carousel page by `delta` (wrapping cleanly across both ends).
    pub fn step_page(&mut self, delta: isize) -> bool {
        let pages = self.available_page_ids();
        if pages.len() <= 1 || delta == 0 {
            return false;
        }
        let len = pages.len() as isize;
        let prev_page = self.active_page_id();
        let cur = pages.iter().position(|id| id == &prev_page).unwrap_or(0) as isize;
        let next = ((cur + delta).rem_euclid(len)) as usize;
        let Some(target) = pages.get(next).cloned() else {
            return false;
        };
        let dir = if delta > 0 { 1.0 } else { -1.0 };
        self.select_page_with_dir(pages.len(), next, prev_page, target, dir)
    }

    fn select_page_with_dir(
        &mut self,
        page_count: usize,
        next_idx: usize,
        prev_page: String,
        target: String,
        dir: f32,
    ) -> bool {
        let changed = self.active_tab_widget_id.as_deref() != Some(target.as_str());
        if changed {
            self.clear_text_input_focus();
        }
        self.active_tab_widget_id = Some(target.clone());
        if changed && self.phase == IslandPhase::Expanded && prev_page != target {
            self.fx
                .page_turn
                .start(prev_page, &target, dir, self.reduce_motion);
        }
        self.fx
            .pagination_dots
            .sync_targets(page_count, next_idx, self.reduce_motion);
        changed
    }

    /// Returns `true` when the currently active expanded page hosts an internal vertical scroll
    /// list (Clipboard, AI Quota, AI Agents, Shelf, Mail, Todos, Calendar, Devices, IM Messages,
    /// Performance Procs/Ports). Vertical wheel gestures over those pages scroll the list instead
    /// of flipping islands.
    pub fn active_page_has_scroll_list(&self) -> bool {
        if self.config.show_system_hud && self.system_hud.is_some() {
            return false;
        }
        match self.active_page_id().as_str() {
            ISLAND_PAGE_CLIPBOARD
            | ISLAND_PAGE_AI_QUOTA
            | ISLAND_PAGE_AI_AGENTS
            | ISLAND_PAGE_SHELF
            | ISLAND_PAGE_MAIL
            | ISLAND_PAGE_TODOS
            | ISLAND_PAGE_CALENDAR
            | ISLAND_PAGE_DEVICES
            | ISLAND_PAGE_MESSAGES
            | ISLAND_PAGE_SHELF_CLIP
            | ISLAND_PAGE_AI => true,
            ISLAND_PAGE_DAILY => self.hub.daily.active_subtab != 2,
            ISLAND_PAGE_PERFORMANCE => self.hub.perf.active_subtab == 1,
            _ => false,
        }
    }

    /// Routes wheel gestures reaching the expanded island shell (outside any inner scroll list, or
    /// horizontal / `Shift + wheel` gestures bubbled from a scroll list):
    /// - When `config.wheel_switch_enabled` is `false` (default), wheel gestures never flip pages.
    /// - When `config.wheel_switch_enabled` is `true`, wheel gestures outside the list viewport
    ///   (header, top toolbar, side margins, pagination dots, non-list pages) and explicit
    ///   horizontal / `Shift + wheel` gestures flip pages cleanly.
    pub fn handle_expanded_shell_wheel(
        &mut self,
        dx: f32,
        dy: f32,
        _shift: bool,
        now: f64,
    ) -> bool {
        if !self.config.wheel_switch_enabled {
            return false;
        }
        let safe_dx = if dx.is_finite() { dx } else { 0.0 };
        let safe_dy = if dy.is_finite() { dy } else { 0.0 };
        let delta = if safe_dx.abs() > safe_dy.abs() {
            safe_dx
        } else {
            safe_dy
        };
        self.handle_wheel_page_flip(delta, now)
    }

    /// Handles a mouse-wheel / precision-trackpad scroll gesture (`delta_y`) to step pages
    /// with a `180 ms` cooldown preventing high-resolution trackpad multi-skips.
    ///
    /// Respects [`super::state::NanoIslandConfig::wheel_switch_enabled`]: returns `false` when disabled.
    pub fn handle_wheel_page_flip(&mut self, delta_y: f32, now: f64) -> bool {
        if !self.config.wheel_switch_enabled {
            return false;
        }
        if !delta_y.is_finite() || delta_y.abs() < 0.1 {
            return false;
        }
        if self
            .last_wheel_flip_at
            .is_some_and(|prev| now >= prev && (now - prev) < ISLAND_WHEEL_FLIP_COOLDOWN_SECS)
        {
            return false;
        }
        let step = if delta_y < 0.0 { 1 } else { -1 };
        if self.step_page(step) {
            self.last_wheel_flip_at = Some(now);
            true
        } else {
            false
        }
    }

    /// Returns `true` when any embedded NanoIsland text input (Todos or Calendar quick-add)
    /// currently holds keyboard focus.
    #[inline]
    pub fn has_focused_text_input(&self) -> bool {
        self.todo_draft.focused || self.calendar_draft.focused
    }

    /// Blurs all embedded NanoIsland text inputs so Win32 `WS_EX_NOACTIVATE` is restored cleanly.
    #[inline]
    pub fn clear_text_input_focus(&mut self) {
        self.todo_draft.focused = false;
        self.calendar_draft.focused = false;
    }

    /// Handles keyboard page navigation (`Left`/`Right` arrows, `1..=9` direct jump, `Escape`
    /// collapse when expanded). Returns `true` if handled.
    ///
    /// While an embedded text input is focused, all typing/navigation keys pass through to the
    /// `text_input`, and `Escape` cleanly blurs the input without collapsing the island.
    pub fn handle_key_page_nav(&mut self, key: &Key) -> bool {
        if self.has_focused_text_input() {
            if matches!(key, Key::Escape) {
                self.clear_text_input_focus();
                return true;
            }
            return false;
        }
        match key {
            Key::Left => self.step_page(-1),
            Key::Right => self.step_page(1),
            Key::Escape if self.phase == IslandPhase::Expanded => {
                self.collapse();
                true
            }
            Key::Text(txt) if txt.chars().count() == 1 => {
                if let Some(ch) = txt.chars().next()
                    && ('1'..='9').contains(&ch)
                {
                    let idx = (ch as usize) - ('1' as usize);
                    return self.select_page_by_index(idx);
                }
                false
            }
            _ => false,
        }
    }
}
