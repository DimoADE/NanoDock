//! Dynamic Island avoidance geometry for the top MenuBar System Tray strip:
//! - [`TrayIslandAvoidanceMode::SkipIsland`]: lays out tray slots right-to-left from
//!   `tray_right_edge`, jumping cleanly past `[island_left_rel, island_right_rel]` so zero icons,
//!   dividers, or chevrons ever overlap a visible top-edge NanoIsland.
//! - [`TrayIslandAvoidanceMode::IconCollection`]: splits overflowing leftmost icons that would
//!   approach NanoIsland into a `[ ⊞ ]` Icon Collection button inside the tray strip to the left
//!   of the Wi-Fi icon.

use crate::tokens::{
    MENUBAR_TRAY_CHEVRON_GAP_DIP, MENUBAR_TRAY_CHEVRON_W_DIP, MENUBAR_TRAY_DIVIDER_H_DIP,
    MENUBAR_TRAY_DIVIDER_SIDE_MARGIN_DIP, MENUBAR_TRAY_DIVIDER_SLOT_SPAN_DIP,
    MENUBAR_TRAY_DIVIDER_W_DIP, MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP, MENUBAR_TRAY_ITEM_H_DIP,
    MENUBAR_TRAY_ITEM_W_DIP,
};
use crate::tray_strip::{TrayStripGeometry, compute_dual_zone_tray_geometry_ex};

/// Places a slot of width `slot_w` ending at `right_edge`, jumping its right edge to `il`
/// whenever `[right_edge - slot_w, right_edge]` overlaps `[il, ir]`.
#[inline]
pub fn place_slot_skipping_island(right_edge: f32, slot_w: f32, island: Option<[f32; 2]>) -> f32 {
    let mut x = right_edge - slot_w;
    if let Some([il, ir]) = island
        && il.is_finite()
        && ir.is_finite()
        && il < ir
        && x < ir
        && x + slot_w > il
    {
        x = il - slot_w;
    }
    x
}

/// Computes dual-zone System Tray strip geometry with optional Dynamic Island exclusion span
/// `island_skip_rel = Some([left_rel, right_rel])` in `tray_right_edge`-relative coordinates.
///
/// When `island_skip_rel` is `None` (or degenerate), delegates directly to
/// [`compute_dual_zone_tray_geometry_ex`]. When `Some([il, ir])` is provided, every pinned icon,
/// empty drop zone, vertical divider `│`, collapsible icon, and chevron skips across `[il, ir]`
/// so zero tray elements ever sit behind a visible top-edge NanoIsland.
#[allow(clippy::too_many_arguments)]
pub fn compute_dual_zone_tray_geometry_avoiding_island(
    tray_right_edge: f32,
    pinned_count: usize,
    collapsible_count: usize,
    has_chevron: bool,
    progress: f32,
    px_scale: f32,
    dragging: bool,
    allow_empty_drop_zones: bool,
    island_skip_rel: Option<[f32; 2]>,
) -> TrayStripGeometry {
    let valid_island = island_skip_rel
        .filter(|&[il, ir]| il.is_finite() && ir.is_finite() && ir - il > 0.5);
    let Some(island) = valid_island else {
        return compute_dual_zone_tray_geometry_ex(
            tray_right_edge,
            pinned_count,
            collapsible_count,
            has_chevron,
            progress,
            px_scale,
            dragging,
            allow_empty_drop_zones,
        );
    };

    let w = MENUBAR_TRAY_ITEM_W_DIP;
    let h = MENUBAR_TRAY_ITEM_H_DIP;
    let gap = crate::tokens::tray_gap();
    let empty_w = MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP;
    let div_w = MENUBAR_TRAY_DIVIDER_W_DIP;
    let div_h = MENUBAR_TRAY_DIVIDER_H_DIP;
    let div_margin = MENUBAR_TRAY_DIVIDER_SIDE_MARGIN_DIP;
    let div_slot_w = MENUBAR_TRAY_DIVIDER_SLOT_SPAN_DIP;

    let raw_p = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let p = if dragging && raw_p <= 0.0 { 1.0 } else { raw_p };
    let reserve_empty = allow_empty_drop_zones && dragging;

    // 1. Lay out Pinned items right-to-left (index `pinned_count - 1` down to `0`).
    let mut pinned = vec![[0.0; 4]; pinned_count];
    let mut cursor_r = tray_right_edge;
    for i in (0..pinned_count).rev() {
        let x = place_slot_skipping_island(cursor_r, w, Some(island));
        pinned[i] = [x, 0.0, w, h];
        cursor_r = x - gap;
    }

    let (pinned_left_edge, empty_pinned_zone) = if pinned_count > 0 {
        (pinned[0][0], None)
    } else if reserve_empty {
        let mut ep_w = empty_w * p;
        if px_scale.is_finite() && px_scale > 0.0 {
            ep_w = ((ep_w * px_scale).round() / px_scale).min(empty_w);
        }
        let x = place_slot_skipping_island(tray_right_edge, ep_w, Some(island));
        let zone = (ep_w > 0.0).then_some([x, 0.0, ep_w, h]);
        (x, zone)
    } else {
        (tray_right_edge, None)
    };

    let has_empty_collapsible = collapsible_count == 0 && reserve_empty;
    let show_divider =
        collapsible_count > 0 || has_empty_collapsible || empty_pinned_zone.is_some();

    // 2. Lay out divider `│` + Collapsible zone right-to-left when progress > 0.
    let mut overflow = Vec::new();
    let mut divider = None;
    let mut divider_slot = None;
    let mut empty_collapsible_zone = None;
    let mut left_content_edge = pinned_left_edge;
    let mut collapsible_clip_right = pinned_left_edge;

    if p > 0.0 {
        let mut left_cursor_r = pinned_left_edge;
        if show_divider {
            let slot_x = place_slot_skipping_island(left_cursor_r, div_slot_w, Some(island));
            let line_x = slot_x + div_margin;
            let line_y = (h - div_h) * 0.5;
            divider = Some([line_x, line_y, div_w, div_h]);
            divider_slot = Some([slot_x, 0.0, div_slot_w, h]);
            collapsible_clip_right = slot_x;
            left_cursor_r = slot_x;
            left_content_edge = slot_x;
        }

        if collapsible_count > 0 {
            // Reveal collapsible icons smoothly right-to-left as `p` advances from `0.0 -> 1.0`
            // without ever placing an icon inside `[island[0], island[1]]`.
            let full_visual_w =
                (collapsible_count as f32) * w + ((collapsible_count - 1) as f32) * gap;
            let revealed_visual_w = full_visual_w * p;

            let mut placed_full = vec![[0.0; 4]; collapsible_count];
            let mut c_r = left_cursor_r;
            for j in (0..collapsible_count).rev() {
                let x = place_slot_skipping_island(c_r, w, Some(island));
                placed_full[j] = [x, 0.0, w, h];
                c_r = x - gap;
            }

            if p >= 0.999 {
                overflow = placed_full;
                if let Some(first) = overflow.first() {
                    left_content_edge = first[0];
                }
            } else {
                // Keep every collapsible item whose right-to-left cumulative offset fits inside
                // `revealed_visual_w`, maintaining left-to-right index alignment via zero-width
                // sentinel skipping at render time or direct subset placement.
                let mut visible_count = 0usize;
                let mut acc_w = 0.0_f32;
                for j in (0..collapsible_count).rev() {
                    let step = if j + 1 == collapsible_count { w } else { w + gap };
                    if acc_w + w * 0.15 <= revealed_visual_w {
                        visible_count += 1;
                    }
                    acc_w += step;
                }
                let start_idx = collapsible_count.saturating_sub(visible_count);
                overflow = placed_full;
                if start_idx < collapsible_count {
                    left_content_edge = overflow[start_idx][0];
                }
            }
        } else if has_empty_collapsible {
            let x = place_slot_skipping_island(left_cursor_r, empty_w, Some(island));
            empty_collapsible_zone = Some([x, 0.0, empty_w, h]);
            left_content_edge = x;
        }
    }

    let viewport_x = left_content_edge;
    let viewport_w = (pinned_left_edge - viewport_x).max(0.0);

    let (chevron, left_edge) = if has_chevron {
        let cx = place_slot_skipping_island(
            viewport_x - MENUBAR_TRAY_CHEVRON_GAP_DIP,
            MENUBAR_TRAY_CHEVRON_W_DIP,
            Some(island),
        );
        (Some([cx, 0.0, MENUBAR_TRAY_CHEVRON_W_DIP, h]), cx)
    } else {
        (None, viewport_x)
    };

    TrayStripGeometry {
        tray_right_edge,
        pinned_left_edge,
        viewport_x,
        viewport_w,
        collapsible_clip_right,
        divider,
        divider_slot,
        empty_collapsible_zone,
        empty_pinned_zone,
        collection_btn: None,
        island_skip_rel: Some(island),
        chevron,
        pinned,
        overflow,
        left_edge,
    }
}

/// Partitioning result for [`TrayIslandAvoidanceMode::IconCollection`] when the tray strip
/// approaches a visible top-edge NanoIsland.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrayCollectionSplit {
    /// Leading `displayed_left_items[0..overflow_left_count]` are moved into `[ ⊞ ]`.
    pub overflow_left_count: usize,
    /// Leading `pinned_items[0..overflow_pinned_count]` are moved into `[ ⊞ ]`.
    pub overflow_pinned_count: usize,
    /// `true` when at least one icon overflowed and the `[ ⊞ ]` Icon Collection button is shown.
    pub show_collection_btn: bool,
}

impl TrayCollectionSplit {
    #[inline]
    pub const fn total_overflow_count(&self) -> usize {
        self.overflow_left_count + self.overflow_pinned_count
    }
}

/// Computes how many leftmost icons in `(displayed_left_count, pinned_count)` must be collected
/// into the `[ ⊞ ]` Icon Collection button so the rendered tray strip stays strictly to the right
/// of NanoIsland (within `available_right_of_island_w` DIPs).
#[allow(clippy::too_many_arguments)]
pub fn split_tray_for_icon_collection(
    available_right_of_island_w: f32,
    pinned_count: usize,
    displayed_left_count: usize,
    has_chevron: bool,
    left_zone_progress: f32,
    px_scale: f32,
    allow_empty_drop_zones: bool,
) -> TrayCollectionSplit {
    if !available_right_of_island_w.is_finite() {
        return TrayCollectionSplit::default();
    }
    let avail = available_right_of_island_w.max(0.0);
    let normal_geom = compute_dual_zone_tray_geometry_ex(
        0.0,
        pinned_count,
        displayed_left_count,
        has_chevron,
        left_zone_progress,
        px_scale,
        false,
        allow_empty_drop_zones,
    );
    if normal_geom.total_w() <= avail + 0.5 {
        return TrayCollectionSplit::default();
    }

    let w = MENUBAR_TRAY_ITEM_W_DIP;
    let gap = crate::tokens::tray_gap();
    let pitch = w + gap;
    let div_slot_w = MENUBAR_TRAY_DIVIDER_SLOT_SPAN_DIP;
    let chevron_span = if has_chevron {
        MENUBAR_TRAY_CHEVRON_W_DIP + MENUBAR_TRAY_CHEVRON_GAP_DIP
    } else {
        0.0
    };
    let collection_w = w;

    // Reserve space for the `[ ⊞ ]` Icon Collection button (plus `[ ‹ ]` chevron when present).
    let mut remaining = (avail - chevron_span - collection_w).max(0.0);

    // 1. Fit as many rightmost Pinned items as possible.
    let mut keep_pinned = 0usize;
    if pinned_count > 0 && remaining >= pitch {
        keep_pinned = ((remaining / pitch).floor() as usize).min(pinned_count);
        remaining = (remaining - (keep_pinned as f32) * pitch).max(0.0);
    }

    // 2. Only if every Pinned item fits and the collapsible zone is visible, fit rightmost
    //    displayed collapsible items left of the `│` divider.
    let mut keep_left = 0usize;
    let left_visible = displayed_left_count > 0 && left_zone_progress > 0.0;
    if keep_pinned == pinned_count && left_visible && remaining > div_slot_w {
        let left_budget = (remaining - div_slot_w).max(0.0);
        keep_left = ((left_budget / pitch).floor() as usize).min(displayed_left_count);
    }

    let overflow_pinned_count = pinned_count.saturating_sub(keep_pinned);
    let overflow_left_count = if left_visible {
        displayed_left_count.saturating_sub(keep_left)
    } else {
        0
    };
    let show_collection_btn = overflow_pinned_count > 0 || overflow_left_count > 0;

    TrayCollectionSplit {
        overflow_left_count,
        overflow_pinned_count,
        show_collection_btn,
    }
}

/// Attaches the `[ ⊞ ]` Icon Collection button to a [`TrayStripGeometry`] at its leftmost edge
/// (immediately right of the optional `[ ‹ ]` chevron) and shifts `chevron` & `left_edge` cleanly.
pub fn attach_icon_collection_button(mut geom: TrayStripGeometry) -> TrayStripGeometry {
    let w = MENUBAR_TRAY_ITEM_W_DIP;
    let h = MENUBAR_TRAY_ITEM_H_DIP;
    let gap = crate::tokens::tray_gap();
    let has_content_right = !geom.pinned.is_empty()
        || geom.viewport_w > 0.0
        || geom.empty_pinned_zone.is_some();
    let btn_x = if has_content_right {
        geom.viewport_x - gap - w
    } else {
        geom.tray_right_edge - w
    };
    geom.collection_btn = Some([btn_x, 0.0, w, h]);
    if let Some(ref mut chev) = geom.chevron {
        let cx = btn_x - MENUBAR_TRAY_CHEVRON_GAP_DIP - MENUBAR_TRAY_CHEVRON_W_DIP;
        chev[0] = cx;
        geom.left_edge = cx;
    } else {
        geom.left_edge = btn_x;
    }
    geom
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap_span(rect: [f32; 4], span: [f32; 2]) -> bool {
        rect[0] < span[1] - 1e-3 && rect[0] + rect[2] > span[0] + 1e-3
    }

    #[test]
    fn skip_island_pushes_pinned_and_collapsible_icons_cleanly_past_island() {
        let island = [-300.0_f32, -120.0_f32];
        let geom = compute_dual_zone_tray_geometry_avoiding_island(
            0.0,
            6,
            4,
            true,
            1.0,
            1.0,
            false,
            true,
            Some(island),
        );
        assert_eq!(geom.pinned.len(), 6);
        assert_eq!(geom.overflow.len(), 4);
        assert_eq!(geom.island_skip_rel, Some(island));

        for r in &geom.pinned {
            assert!(
                !rects_overlap_span(*r, island),
                "pinned rect {r:?} overlapped island {island:?}"
            );
        }
        for r in &geom.overflow {
            assert!(
                !rects_overlap_span(*r, island),
                "collapsible rect {r:?} overlapped island {island:?}"
            );
        }
        if let Some(div) = geom.divider {
            assert!(!rects_overlap_span(div, island), "divider overlapped island");
        }
        if let Some(chev) = geom.chevron {
            assert!(!rects_overlap_span(chev, island), "chevron overlapped island");
        }
        // Rightmost pinned icons remain to the right of the island; overflowed ones jump left.
        assert!(geom.pinned[5][0] >= island[1]);
        assert!(geom.pinned[0][0] + geom.pinned[0][2] <= island[0] + 1e-3);
        // Left-to-right ordering strictly preserved.
        for pair in geom.pinned.windows(2) {
            assert!(pair[0][0] + pair[0][2] <= pair[1][0] + 1e-3);
        }
        for pair in geom.overflow.windows(2) {
            assert!(pair[0][0] + pair[0][2] <= pair[1][0] + 1e-3);
        }
    }

    #[test]
    fn skip_island_none_matches_standard_geometry() {
        let a = compute_dual_zone_tray_geometry_avoiding_island(
            0.0, 4, 3, true, 1.0, 1.0, false, true, None,
        );
        let b = compute_dual_zone_tray_geometry_ex(0.0, 4, 3, true, 1.0, 1.0, false, true);
        assert_eq!(a, b);
    }

    #[test]
    fn icon_collection_split_keeps_visible_strip_within_right_of_island_budget() {
        // 10 pinned icons need ~285 DIP, but only 150 DIP is free right of NanoIsland.
        let split = split_tray_for_icon_collection(150.0, 10, 0, false, 0.0, 1.0, true);
        assert!(split.show_collection_btn);
        assert!(split.overflow_pinned_count > 0);
        assert_eq!(split.overflow_left_count, 0);

        let keep_pinned = 10 - split.overflow_pinned_count;
        let base = compute_dual_zone_tray_geometry_ex(0.0, keep_pinned, 0, false, 0.0, 1.0, false, true);
        let geom = attach_icon_collection_button(base);
        assert!(geom.collection_btn.is_some());
        assert!(
            geom.total_w() <= 150.5,
            "strip with collection btn ({}) exceeded budget 150.0",
            geom.total_w()
        );
    }

    #[test]
    fn icon_collection_split_noop_when_all_icons_fit() {
        let split = split_tray_for_icon_collection(400.0, 4, 0, false, 0.0, 1.0, true);
        assert!(!split.show_collection_btn);
        assert_eq!(split.total_overflow_count(), 0);
    }

    #[test]
    fn skip_island_expanded_idle_omits_empty_drop_zones_and_orphan_divider() {
        let island = [-300.0_f32, -120.0_f32];

        // 1. Expanded at rest with empty collapsible zone: no 22 DIP placeholder, no orphan divider.
        let collapsed = compute_dual_zone_tray_geometry_avoiding_island(
            0.0,
            4,
            0,
            false,
            0.0,
            1.0,
            false,
            true,
            Some(island),
        );
        let expanded_empty_c = compute_dual_zone_tray_geometry_avoiding_island(
            0.0,
            4,
            0,
            false,
            1.0,
            1.0,
            false,
            true,
            Some(island),
        );
        assert!(expanded_empty_c.empty_collapsible_zone.is_none());
        assert!(expanded_empty_c.empty_pinned_zone.is_none());
        assert!(expanded_empty_c.divider.is_none());
        assert_eq!(expanded_empty_c.viewport_w, 0.0);
        assert!((expanded_empty_c.total_w() - collapsed.total_w()).abs() < 1e-5);

        // 2. Expanded at rest with empty pinned zone: no 22 DIP empty pinned box.
        let expanded_empty_p = compute_dual_zone_tray_geometry_avoiding_island(
            0.0,
            0,
            3,
            true,
            1.0,
            1.0,
            false,
            true,
            Some(island),
        );
        assert!(expanded_empty_p.empty_pinned_zone.is_none());
        assert!(expanded_empty_p.empty_collapsible_zone.is_none());
        assert!(expanded_empty_p.pinned_left_edge.abs() < 1e-5);
        assert_eq!(expanded_empty_p.overflow.len(), 3);
    }

    #[test]
    fn skip_island_dragging_reserves_22dip_empty_drop_zones_avoiding_island() {
        let island = [-300.0_f32, -120.0_f32];

        // 1. Dragging with empty collapsible zone reserves 22 DIP target + divider cleanly avoiding island.
        for progress in [0.0_f32, 1.0_f32] {
            let geom = compute_dual_zone_tray_geometry_avoiding_island(
                0.0,
                4,
                0,
                true,
                progress,
                1.0,
                true,
                true,
                Some(island),
            );
            let empty_c = geom
                .empty_collapsible_zone
                .expect("dragging with 0 collapsible must reserve empty drop zone");
            assert!((empty_c[2] - MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP).abs() < 1e-5);
            assert!(!rects_overlap_span(empty_c, island));
            assert!(geom.empty_pinned_zone.is_none());
            let div = geom.divider.expect("dragging must show divider");
            assert!(!rects_overlap_span(div, island));
            assert!(empty_c[0] + empty_c[2] <= div[0] + 1e-3);
        }

        // 2. Dragging with empty pinned zone reserves 22 DIP target + divider cleanly avoiding island.
        for progress in [0.0_f32, 1.0_f32] {
            let geom = compute_dual_zone_tray_geometry_avoiding_island(
                0.0,
                0,
                3,
                true,
                progress,
                1.0,
                true,
                true,
                Some(island),
            );
            let empty_p = geom
                .empty_pinned_zone
                .expect("dragging with 0 pinned must reserve empty drop zone");
            assert!((empty_p[2] - MENUBAR_TRAY_EMPTY_DROP_ZONE_W_DIP).abs() < 1e-5);
            assert!(!rects_overlap_span(empty_p, island));
            assert!(geom.empty_collapsible_zone.is_none());
            let div = geom.divider.expect("dragging must show divider");
            assert!(!rects_overlap_span(div, island));
            assert!(div[0] + div[2] <= empty_p[0] + 1e-3);
        }
    }
}
