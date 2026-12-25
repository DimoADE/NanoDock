//! Hover-expanded frosted-glass row of overflow System Tray icons collected inside the MenuBar's
//! `[ ⊞ ]` Icon Collection button when [`nano_config::TrayIslandAvoidanceMode::IconCollection`]
//! avoids a visible top-edge NanoIsland.

use std::sync::Arc;

use rune::{Color, El, Spring, SurfaceFit, TextStyle, Transition, Tx, col, el, row, text};

use crate::colors::{
    fallback_monogram, fg_secondary, menubar_tray_hover_border, menubar_tray_hover_fill,
    menubar_tray_press_border, menubar_tray_press_fill,
};
use crate::i18n::UiLocale;
use crate::motion::{GLASS_PRESS_PILL_SCALE, ShellMotionProfile, glass_press_motion_pair};
use crate::state::TrayClickEvent;

use super::model::{PopoverAction, PopoverState, RgbaImage};

/// Horizontal and vertical padding (DIP) around the overflow tray icon grid.
pub const TRAY_OVERFLOW_PAD_X_DIP: f32 = 8.0;
pub const TRAY_OVERFLOW_PAD_Y_DIP: f32 = 6.0;
/// Slot size (DIP) for each icon inside the overflow collection popover.
pub const TRAY_OVERFLOW_SLOT_W_DIP: f32 = 28.0;
pub const TRAY_OVERFLOW_SLOT_H_DIP: f32 = 26.0;
/// Gap (DIP) between adjacent slots in the overflow collection row.
pub const TRAY_OVERFLOW_GAP_DIP: f32 = 4.0;
/// Maximum number of icons per horizontal row before wrapping to a second row.
pub const TRAY_OVERFLOW_MAX_PER_ROW: usize = 10;
/// Corner radius (DIP) of the overflow tray collection card (concentric `12/6` with 6pt pad).
pub const TRAY_OVERFLOW_CORNER_RADIUS_DIP: f32 = 12.0;

/// Serializable/comparable snapshot of one tray icon displayed inside [`super::PopoverContent::TrayOverflow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayOverflowItem {
    pub id: String,
    pub tooltip: String,
    pub icon: Option<RgbaImage>,
    pub is_blank_frame: bool,
}

impl TrayOverflowItem {
    pub fn new(id: impl Into<String>, tooltip: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            tooltip: tooltip.into(),
            icon: None,
            is_blank_frame: false,
        }
    }

    pub fn with_icon(mut self, icon: Option<RgbaImage>) -> Self {
        self.icon = icon;
        self
    }
}

/// Callback invoked when the user clicks or right-clicks a tray icon inside [`super::PopoverContent::TrayOverflow`].
/// Parameters: `(tray_id, click_event, local_rect_in_card_dip)`.
pub type TrayOverflowClickCallback = Arc<dyn Fn(&str, TrayClickEvent, [f32; 4]) + Send + Sync>;

/// Computes the exact `(width_dip, height_dip)` of the `TrayOverflow` popover card.
#[must_use]
pub fn compute_tray_overflow_size_dip(item_count: usize) -> (f32, f32) {
    let count = item_count.max(1);
    let cols = count.min(TRAY_OVERFLOW_MAX_PER_ROW);
    let rows = count.div_ceil(TRAY_OVERFLOW_MAX_PER_ROW);
    let w = TRAY_OVERFLOW_PAD_X_DIP * 2.0
        + (cols as f32) * TRAY_OVERFLOW_SLOT_W_DIP
        + (cols.saturating_sub(1) as f32) * TRAY_OVERFLOW_GAP_DIP;
    let h = TRAY_OVERFLOW_PAD_Y_DIP * 2.0
        + (rows as f32) * TRAY_OVERFLOW_SLOT_H_DIP
        + (rows.saturating_sub(1) as f32) * TRAY_OVERFLOW_GAP_DIP;
    (w, h)
}

/// Computes the card-local `[x, y, w, h]` DIP rect for item `index` inside `TrayOverflow`.
#[must_use]
pub fn tray_overflow_slot_rect_dip(index: usize) -> [f32; 4] {
    let col_idx = index % TRAY_OVERFLOW_MAX_PER_ROW;
    let row_idx = index / TRAY_OVERFLOW_MAX_PER_ROW;
    let x = TRAY_OVERFLOW_PAD_X_DIP
        + (col_idx as f32) * (TRAY_OVERFLOW_SLOT_W_DIP + TRAY_OVERFLOW_GAP_DIP);
    let y = TRAY_OVERFLOW_PAD_Y_DIP
        + (row_idx as f32) * (TRAY_OVERFLOW_SLOT_H_DIP + TRAY_OVERFLOW_GAP_DIP);
    [x, y, TRAY_OVERFLOW_SLOT_W_DIP, TRAY_OVERFLOW_SLOT_H_DIP]
}

pub(super) fn tray_overflow_body(
    s: &PopoverState,
    items: &[TrayOverflowItem],
    color_icons: bool,
    _locale: UiLocale,
    dark: bool,
    motion_profile: ShellMotionProfile,
) -> El {
    let secondary = fg_secondary(dark);
    let hover_bg = menubar_tray_hover_fill(dark);
    let hover_border = menubar_tray_hover_border(dark);
    let press_bg = menubar_tray_press_fill(dark);
    let press_border = menubar_tray_press_border(dark);
    let monogram_bg = if dark {
        Color::WHITE.alpha(0.14)
    } else {
        Color::BLACK.alpha(0.10)
    };
    let press_motion = glass_press_motion_pair(motion_profile);
    let reduce_motion = motion_profile.reduce_motion;

    let mut grid = col()
        .key("popover-tray-overflow")
        .w_full()
        .h_full()
        .px(TRAY_OVERFLOW_PAD_X_DIP)
        .py(TRAY_OVERFLOW_PAD_Y_DIP)
        .gap(TRAY_OVERFLOW_GAP_DIP)
        .items_center();

    for (row_idx, chunk) in items.chunks(TRAY_OVERFLOW_MAX_PER_ROW).enumerate() {
        let mut line = row()
            .key(format!("tray-overflow-row-{row_idx}"))
            .gap(TRAY_OVERFLOW_GAP_DIP)
            .center_y();
        for (col_idx, item) in chunk.iter().enumerate() {
            let flat_idx = row_idx * TRAY_OVERFLOW_MAX_PER_ROW + col_idx;
            let slot_rect = tray_overflow_slot_rect_dip(flat_idx);
            let id_left: Arc<str> = Arc::from(item.id.as_str());
            let id_right = Arc::clone(&id_left);
            let label = if item.tooltip.trim().is_empty() {
                item.id.clone()
            } else {
                item.tooltip.clone()
            };

            let glyph = if item.is_blank_frame {
                None
            } else if let Some(pixels) = s.tray_overflow_icons.get(&item.id) {
                let img = el()
                    .key("glyph-img")
                    .size(16.0, 16.0)
                    .radius(3.5)
                    .continuous_corners()
                    .clip_rounded(3.5)
                    .pixels_fit(pixels, SurfaceFit::Fit);
                Some(if color_icons { img } else { img.grayscale(1.0) })
            } else {
                Some(
                    el().key("glyph-monogram")
                        .size(16.0, 16.0)
                        .center()
                        .radius(4.0)
                        .motion(Spring::NONE)
                        .transition(Transition::none())
                        .fill(monogram_bg)
                        .child(
                            text(fallback_monogram(&item.tooltip, &item.id))
                                .motion(Spring::NONE)
                                .transition(Transition::none())
                                .font(TextStyle::new(9.5, 650.0))
                                .color(secondary),
                        ),
                )
            };

            let mut btn = row()
                .key(format!("tray-overflow-item-{}", item.id))
                .role("button")
                .label(label)
                .size(TRAY_OVERFLOW_SLOT_W_DIP, TRAY_OVERFLOW_SLOT_H_DIP)
                .center()
                .radius(6.0)
                .continuous_corners()
                .fill(Color::TRANSPARENT)
                .hover(hover_bg)
                .hover_border(hover_border)
                .hover_scale(if reduce_motion { 1.0 } else { 1.05 })
                .press_fill(press_bg)
                .border(1.0, Color::TRANSPARENT)
                .press_border(press_border)
                .press_scale(if reduce_motion {
                    1.0
                } else {
                    GLASS_PRESS_PILL_SCALE
                })
                .press_motion(press_motion.0, press_motion.1)
                .no_focus_ring()
                .on_press(move |state: &mut PopoverState, _tx: &mut Tx| {
                    state.callbacks.emit_action(PopoverAction::TrayOverflowClick {
                        tray_id: id_left.to_string(),
                        event: TrayClickEvent::LeftClick,
                        slot_rect_dip: slot_rect,
                    });
                })
                .on_secondary_press(move |state: &mut PopoverState, _pt, _tx: &mut Tx| {
                    state.callbacks.emit_action(PopoverAction::TrayOverflowClick {
                        tray_id: id_right.to_string(),
                        event: TrayClickEvent::RightClick,
                        slot_rect_dip: slot_rect,
                    });
                });
            if let Some(g) = glyph {
                btn = btn.child(g);
            }
            line = line.child(btn);
        }
        grid = grid.child(line);
    }

    grid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_size_scales_cleanly_for_single_and_wrapped_rows() {
        let (w1, h1) = compute_tray_overflow_size_dip(1);
        assert_eq!(w1, TRAY_OVERFLOW_PAD_X_DIP * 2.0 + TRAY_OVERFLOW_SLOT_W_DIP);
        assert_eq!(h1, TRAY_OVERFLOW_PAD_Y_DIP * 2.0 + TRAY_OVERFLOW_SLOT_H_DIP);

        let (w5, h5) = compute_tray_overflow_size_dip(5);
        assert!(w5 > w1);
        assert_eq!(h5, h1);

        let (w12, h12) = compute_tray_overflow_size_dip(12);
        assert_eq!(
            w12,
            TRAY_OVERFLOW_PAD_X_DIP * 2.0
                + (TRAY_OVERFLOW_MAX_PER_ROW as f32) * TRAY_OVERFLOW_SLOT_W_DIP
                + ((TRAY_OVERFLOW_MAX_PER_ROW - 1) as f32) * TRAY_OVERFLOW_GAP_DIP
        );
        assert!(h12 > h1);
    }
}
