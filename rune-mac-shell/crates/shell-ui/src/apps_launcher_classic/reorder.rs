//! Flicker-free drag-reorder and folder-merge state machine for fullscreen Launchpad.
//!
//! Key invariants:
//! 1. **Visual-order bijection**: while a tile `from` is lifted, every sibling `idx != from`
//!    occupies a unique visual slot `visual_slot_index(idx, from, Some(reorder_slot))`, and
//!    `occupant_at_visual_slot` resolves the exact original tile standing visually under the cursor.
//! 2. **Frozen hole while merging**: entering an icon's merge zone locks onto its visual occupant
//!    without resetting `reorder_slot`, so neighboring icons never jump back and flicker.
//! 3. **Hysteresis & directional crossing**: merge uses an inner enter box and wider exit box, and
//!    adjacent-slot reorder only triggers once the pointer crosses past the neighbor's center,
//!    preventing edge ping-pong oscillation.

use super::grid::{FolderLayout, Grid, tile_icon_side};
use super::{ClassicState, Tile};

/// Minimum dwell (seconds) before engaging merge highlight while sweeping rapidly across an icon.
pub(super) const MERGE_SWEEP_DWELL_SECS: f64 = 0.085;
/// Pointer speed (DIP/s) below which hovering over an icon center immediately engages merge.
pub(super) const MERGE_SLOW_SPEED_DIP_S: f32 = 520.0;

/// Computes the visual slot index for `index` while dragging an item from `from` with the empty
/// hole sitting at `reorder_slot`.
#[inline]
pub(super) fn visual_slot_index(
    index: usize,
    from: usize,
    reorder_slot: Option<usize>,
) -> usize {
    let Some(target) = reorder_slot else {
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

/// Inverse of [`visual_slot_index`]: returns the original tile index standing visually in
/// `visual_slot`, or `None` when `visual_slot` is the empty hole (`hole`) or out of range.
#[inline]
pub(super) fn occupant_at_visual_slot(
    visual_slot: usize,
    from: usize,
    hole: usize,
    len: usize,
) -> Option<usize> {
    if visual_slot >= len || visual_slot == hole {
        return None;
    }
    let orig = if from < hole {
        if visual_slot >= from && visual_slot < hole {
            visual_slot + 1
        } else {
            visual_slot
        }
    } else if hole < from {
        if visual_slot > hole && visual_slot <= from {
            visual_slot - 1
        } else {
            visual_slot
        }
    } else {
        visual_slot
    };
    (orig < len && orig != from).then_some(orig)
}

/// Pointer hit sample inside a grid cell in visual-slot coordinates.
#[derive(Clone, Copy, Debug)]
pub(super) struct CellHit {
    pub slot: usize,
    pub fx: f32,
    pub fy: f32,
    pub cell_w: f32,
    pub cell_h: f32,
}

impl CellHit {
    /// Returns `true` when the pointer lies inside the icon's merge drop target.
    ///
    /// Uses an inner enter box and a wider exit box (`exit_hysteresis = true`) so hand jitter
    /// near the icon boundary never flickers between merge and reorder. Existing folder targets
    /// use a slightly more generous footprint so dropping an app into a folder feels effortless.
    #[inline]
    pub fn in_merge_zone(self, exit_hysteresis: bool, is_folder_target: bool) -> bool {
        let side = tile_icon_side((self.cell_w, self.cell_h));
        let local_x = self.fx * self.cell_w;
        let local_y = self.fy * self.cell_h;
        let icon_cx = self.cell_w * 0.5;
        // Mirrors `view::tile`: icon square centered horizontally, offset upward by 24 DIP label stack.
        let icon_cy = (self.cell_h - 24.0) * 0.5;
        let factor = match (exit_hysteresis, is_folder_target) {
            (true, true) => 0.58,
            (true, false) => 0.52,
            (false, true) => 0.48,
            (false, false) => 0.43,
        };
        let max_x = self.cell_w * if exit_hysteresis { 0.36 } else { 0.31 };
        let half = (side * factor).min(max_x).max(12.0);
        (local_x - icon_cx).abs() <= half && (local_y - icon_cy).abs() <= half
    }
}

/// Persistent drag-reorder / folder-merge state tracked across pointer moves for one gesture.
#[derive(Clone, Debug)]
pub(super) struct DragPlan {
    /// Current empty hole slot in visual order (starts at `from`).
    pub reorder_slot: usize,
    /// Visually locked merge target (original index in `tiles`).
    pub merge_target: Option<usize>,
    /// Pending merge candidate `(orig_idx, entered_at)` while sweeping quickly across an icon.
    pub merge_candidate: Option<(usize, f64)>,
}

impl DragPlan {
    #[inline]
    pub fn new(from: usize) -> Self {
        Self {
            reorder_slot: from,
            merge_target: None,
            merge_candidate: None,
        }
    }

    /// Clears transient merge state (e.g. after an edge-hold page flip).
    #[inline]
    pub fn clear_merge(&mut self) {
        self.merge_target = None;
        self.merge_candidate = None;
    }

    /// Promotes a pending fast-sweep merge candidate once `MERGE_SWEEP_DWELL_SECS` has elapsed.
    /// Returns `true` if `merge_target` changed.
    #[inline]
    pub fn poll_dwell(&mut self, now: f64) -> Option<f64> {
        let (occ, entered_at) = self.merge_candidate?;
        if now - entered_at >= MERGE_SWEEP_DWELL_SECS {
            self.merge_target = Some(occ);
            self.merge_candidate = None;
            None
        } else {
            Some(entered_at + MERGE_SWEEP_DWELL_SECS)
        }
    }

    /// Updates `reorder_slot` and `merge_target` from the latest pointer `hit`.
    /// Returns an optional wakeup timestamp if a fast-sweep merge dwell timer is armed.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        hit: Option<CellHit>,
        from: usize,
        len: usize,
        can_merge: bool,
        is_folder_at: impl Fn(usize) -> bool,
        speed_dip_s: f32,
        now: f64,
    ) -> Option<f64> {
        if len == 0 {
            self.clear_merge();
            self.reorder_slot = 0;
            return None;
        }
        self.reorder_slot = self.reorder_slot.min(len - 1);
        let Some(h) = hit else {
            self.clear_merge();
            return None;
        };

        let hole = self.reorder_slot;
        let slot = h.slot;
        if slot == hole {
            self.clear_merge();
            return None;
        }
        if slot >= len {
            self.clear_merge();
            self.reorder_slot = len - 1;
            return None;
        }

        if let Some(occ) = occupant_at_visual_slot(slot, from, hole, len)
            && can_merge
        {
            let is_folder = is_folder_at(occ);
            let already_locked = self.merge_target == Some(occ);
            if h.in_merge_zone(already_locked, is_folder) {
                // Keep `reorder_slot` strictly frozen while hovering in the merge zone so no
                // sibling icon jumps or flickers under the pointer.
                if already_locked {
                    self.merge_candidate = None;
                    return None;
                }
                if speed_dip_s <= MERGE_SLOW_SPEED_DIP_S {
                    self.merge_target = Some(occ);
                    self.merge_candidate = None;
                    return None;
                }
                let entered_at = match self.merge_candidate {
                    Some((prev_occ, t0)) if prev_occ == occ => t0,
                    _ => {
                        self.merge_candidate = Some((occ, now));
                        now
                    }
                };
                if now - entered_at >= MERGE_SWEEP_DWELL_SECS {
                    self.merge_target = Some(occ);
                    self.merge_candidate = None;
                    return None;
                }
                return Some(entered_at + MERGE_SWEEP_DWELL_SECS);
            }
        }

        // Pointer is in a reorder zone outside any merge target -> clear merge and advance hole
        // using directional crossing hysteresis so adjacent slots never ping-pong.
        self.clear_merge();
        let cross = if can_merge { 0.58 } else { 0.52 };
        let next_hole = if slot > hole {
            if slot == hole + 1 {
                if h.fx >= cross { slot } else { hole }
            } else if h.fx >= 0.5 {
                slot.min(len - 1)
            } else {
                slot.saturating_sub(1).max(hole)
            }
        } else if slot + 1 == hole {
            if h.fx <= 1.0 - cross { slot } else { hole }
        } else if h.fx <= 0.5 {
            slot
        } else {
            (slot + 1).min(hole)
        };
        self.reorder_slot = next_hole.min(len - 1);
        None
    }

    /// Resolves the final drop merge target on `Phase::Up`: honors an already-locked `merge_target`,
    /// or a pending fast-drop directly inside a visual occupant's merge enter zone.
    pub fn resolve_drop_merge(
        &self,
        hit: Option<CellHit>,
        from: usize,
        len: usize,
        can_merge: bool,
        is_folder_at: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        if !can_merge || len == 0 {
            return None;
        }
        if let Some(onto) = self.merge_target
            && onto < len
            && onto != from
        {
            return Some(onto);
        }
        let h = hit?;
        let occ = occupant_at_visual_slot(h.slot, from, self.reorder_slot.min(len - 1), len)?;
        let is_folder = is_folder_at(occ);
        h.in_merge_zone(false, is_folder).then_some(occ)
    }
}

pub(super) fn hit_drag_cell(
    c: &ClassicState,
    desktop: Grid,
    folder_layout: Option<FolderLayout>,
    scroll_mode: bool,
    point: [f32; 2],
) -> Option<CellHit> {
    if let Some(fl) = folder_layout {
        fl.grid.hit_scroll_cell(point, c.folder_scroll.y)
    } else if scroll_mode {
        desktop.hit_scroll_cell(point, c.scroll.y)
    } else {
        desktop.hit_cell(point).map(|mut h| {
            h.slot += c.page * c.capacity();
            h
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_icon_drag_plan(
    c: &mut ClassicState,
    desktop: Grid,
    point: [f32; 2],
    size: (f32, f32),
    len: usize,
    scroll_mode: bool,
    search_bottom: bool,
    allow_folders: bool,
    inst_speed_dip_s: f32,
    now: f64,
) -> (bool, Option<f64>) {
    let in_folder = c.folder.is_some();
    let folder_layout = in_folder.then(|| Grid::folder_layout(size, c, len, search_bottom));
    let dragging_icon = c
        .drag
        .as_ref()
        .is_some_and(|g| g.moving && !g.is_background);
    if !dragging_icon {
        return (false, None);
    }
    let hit = hit_drag_cell(c, desktop, folder_layout, scroll_mode, point);
    let drag_idx = c.drag.as_ref().map_or(0, |g| g.index);
    let can_merge =
        allow_folders && !in_folder && matches!(c.tiles.get(drag_idx), Some(Tile::App(_)));
    let is_folder_flags: Vec<bool> = if can_merge {
        c.tiles
            .iter()
            .map(|t| matches!(t, Tile::Folder { .. }))
            .collect()
    } else {
        Vec::new()
    };
    let mut dwell_wake_at = None;
    if let Some(g) = &mut c.drag {
        dwell_wake_at = g.plan.update(
            hit,
            g.index,
            len,
            can_merge,
            |idx| is_folder_flags.get(idx).copied().unwrap_or(false),
            inst_speed_dip_s,
            now,
        );
        g.preview_target = (len > 0).then(|| g.plan.reorder_slot.min(len - 1));
    }
    (true, dwell_wake_at)
}
