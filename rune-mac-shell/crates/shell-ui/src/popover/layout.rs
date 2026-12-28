use crate::tokens::{
    ABOUT_PC_HEIGHT_DIP, ABOUT_PC_WIDTH_DIP, BATTERY_POPOVER_WIDTH_DIP,
    CC_CONNECTIVITY_ROW_HEIGHT_DIP, CC_FULL_CARD_HEIGHT_DIP,
    CC_GAP_DIP, CC_PAD_DIP, CC_TOGGLE_CARD_HEIGHT_DIP,
    CONTROL_CENTER_WIDTH_DIP, DOWNLOADS_STACK_FOOTER_HEIGHT_DIP, DOWNLOADS_STACK_HEADER_HEIGHT_DIP,
    DOWNLOADS_STACK_MAX_ITEMS, DOWNLOADS_STACK_POPOVER_WIDTH_DIP, DOWNLOADS_STACK_ROW_HEIGHT_DIP,
    NETWORK_POPOVER_HEIGHT_DIP, NETWORK_POPOVER_WIDTH_DIP, POPOVER_MENU_FONT_SIZE_DIP,
    POPOVER_MENU_HEADER_HEIGHT_DIP, POPOVER_MENU_ICON_SLOT_WIDTH_DIP, POPOVER_MENU_ITEM_GAP_DIP,
    POPOVER_MENU_MAX_WIDTH_DIP, POPOVER_MENU_MIN_WIDTH_DIP, POPOVER_MENU_PADDING_DIP,
    POPOVER_MENU_ROW_HEIGHT_DIP, POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP,
    POPOVER_MENU_SHORTCUT_FONT_SIZE_DIP, POPOVER_MENU_TITLE_HEIGHT_DIP, VOLUME_HUD_HEIGHT_DIP,
    VOLUME_HUD_WIDTH_DIP,
};

use super::battery::compute_battery_popover_height_dip;
use super::ime::{IME_POPOVER_WIDTH_DIP, compute_ime_popover_height_dip};
use super::menu::MENU_SHORTCUT_KEYCAP_W_DIP;
use super::model::{
    ControlCenterSheetKind, MenuSubmenuLayoutDip, MenuSubmenuSide, PopoverContent, PopoverMenuItem,
};
use super::notification::{
    NC_FOOTER_HEIGHT_DIP, NOTIFICATION_CENTER_WIDTH_DIP,
    compute_notification_center_list_height_dip,
};
use super::notification_widgets::compute_nc_accessory_section_height_dip;
use super::safely_remove::{
    SAFELY_REMOVE_POPOVER_WIDTH_DIP, compute_safely_remove_popover_height_dip,
};
use super::stack_editor::stack_editor_size_dip;
use super::tray_overflow::compute_tray_overflow_size_dip;
use super::widget_gallery::{WIDGET_GALLERY_HEIGHT_DIP, WIDGET_GALLERY_WIDTH_DIP};
use super::widget_inspector::{WIDGET_INSPECTOR_HEIGHT_DIP, WIDGET_INSPECTOR_WIDTH_DIP};
use super::widget_settings::{WIDGET_SETTINGS_HEIGHT_DIP, WIDGET_SETTINGS_WIDTH_DIP};
use super::window_fan_layout::compute_window_fan_arc_layout;

#[inline]
pub(super) fn default_cc_sheet_origin_rect(kind: ControlCenterSheetKind) -> [f32; 4] {
    match kind {
        ControlCenterSheetKind::Wired => [14.0, 14.0, 138.0, CC_CONNECTIVITY_ROW_HEIGHT_DIP],
        ControlCenterSheetKind::Wifi => [14.0, 72.0, 138.0, CC_CONNECTIVITY_ROW_HEIGHT_DIP],
        ControlCenterSheetKind::Bluetooth => [14.0, 130.0, 138.0, CC_CONNECTIVITY_ROW_HEIGHT_DIP],
        ControlCenterSheetKind::Sound => [10.0, 258.0, 300.0, CC_FULL_CARD_HEIGHT_DIP],
        ControlCenterSheetKind::StageManager => [164.0, 260.0, 146.0, CC_TOGGLE_CARD_HEIGHT_DIP],
        ControlCenterSheetKind::Screenshot => [216.0, 260.0, 40.0, 40.0],
    }
}

/// Estimates display text width in DIPs, accounting for fullwidth CJK ideographs (`~1.08 * font_px`)
/// vs proportional Latin/ASCII glyphs (`~0.62 * font_px`).
pub(super) fn estimate_text_width_dip(s: &str, font_px: f32) -> f32 {
    s.chars()
        .map(|ch| {
            if u32::from(ch) >= 0x2E80 {
                font_px * 1.08
            } else {
                font_px * 0.62
            }
        })
        .sum()
}

/// Horizontal breathing gap (in DIPs) separating a parent menu card from its cascading submenu card.
pub const POPOVER_SUBMENU_GAP_DIP: f32 = 4.0;

/// Reserved trailing chevron width + gap (in DIPs) for [`PopoverMenuItem::Submenu`] rows.
const MENU_SUBMENU_CHEVRON_RESERVE_DIP: f32 = 24.0;

/// Computes exact `(width_dip, height_dip)` for a single menu card slice (`title` + `items`).
pub(super) fn compute_single_menu_size_dip(
    title: Option<&str>,
    items: &[PopoverMenuItem],
) -> (f32, f32) {
    let has_check_gutter = items
        .iter()
        .any(|it| matches!(it, PopoverMenuItem::Action { checked: true, .. }));
    let check_w = if has_check_gutter {
        POPOVER_MENU_ICON_SLOT_WIDTH_DIP
    } else {
        8.0
    };
    let mut max_text_w = 0.0_f32;
    if let Some(t) = title {
        max_text_w = max_text_w.max(check_w + estimate_text_width_dip(t, 12.0) + 28.0);
    }
    for item in items {
        match item {
            PopoverMenuItem::Action {
                label, shortcut, ..
            } => {
                let label_w = estimate_text_width_dip(label, POPOVER_MENU_FONT_SIZE_DIP);
                let shortcut_w = shortcut.as_ref().map_or(0.0, |s| {
                    if !s.contains('+') && s.chars().count() <= 4 {
                        (s.chars().count() as f32) * (MENU_SHORTCUT_KEYCAP_W_DIP + 1.0) + 18.0
                    } else {
                        estimate_text_width_dip(s, POPOVER_MENU_SHORTCUT_FONT_SIZE_DIP) + 22.0
                    }
                });
                max_text_w = max_text_w.max(check_w + 38.0 + label_w + shortcut_w);
            }
            PopoverMenuItem::Submenu { label, .. } => {
                let label_w = estimate_text_width_dip(label, POPOVER_MENU_FONT_SIZE_DIP);
                max_text_w =
                    max_text_w.max(check_w + 38.0 + label_w + MENU_SUBMENU_CHEVRON_RESERVE_DIP);
            }
            PopoverMenuItem::Header(text) => {
                max_text_w =
                    max_text_w.max(32.0 + estimate_text_width_dip(text, POPOVER_MENU_FONT_SIZE_DIP));
            }
            PopoverMenuItem::Separator => {}
        }
    }
    let width = max_text_w
        .ceil()
        .clamp(POPOVER_MENU_MIN_WIDTH_DIP, POPOVER_MENU_MAX_WIDTH_DIP);

    let mut row_count = items.len();
    let mut height = POPOVER_MENU_PADDING_DIP * 2.0;
    if title.is_some() {
        height += POPOVER_MENU_TITLE_HEIGHT_DIP;
        row_count += 1;
    }
    for item in items {
        height += match item {
            PopoverMenuItem::Action { .. } | PopoverMenuItem::Submenu { .. } => {
                POPOVER_MENU_ROW_HEIGHT_DIP
            }
            PopoverMenuItem::Header(_) => POPOVER_MENU_HEADER_HEIGHT_DIP,
            PopoverMenuItem::Separator => POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP,
        };
    }
    if row_count > 1 {
        height += (row_count - 1) as f32 * POPOVER_MENU_ITEM_GAP_DIP;
    }
    (width, height.max(40.0))
}

/// Returns the maximum width (in DIPs) among all child [`PopoverMenuItem::Submenu`] panels inside
/// `content` (or `0.0` if `content` contains no submenus), allowing callers to pick Left/Right
/// expansion direction up front without mid-interaction jitter.
pub fn compute_max_submenu_width_dip(content: &PopoverContent) -> f32 {
    let PopoverContent::Menu { items, .. } = content else {
        return 0.0;
    };
    items
        .iter()
        .filter_map(|item| match item {
            PopoverMenuItem::Submenu {
                items: sub_items,
                enabled: true,
                ..
            } if !sub_items.is_empty() => Some(compute_single_menu_size_dip(None, sub_items).0),
            _ => None,
        })
        .fold(0.0_f32, f32::max)
}

#[inline]
fn menu_item_row_height_dip(item: &PopoverMenuItem) -> f32 {
    match item {
        PopoverMenuItem::Action { .. } | PopoverMenuItem::Submenu { .. } => {
            POPOVER_MENU_ROW_HEIGHT_DIP
        }
        PopoverMenuItem::Header(_) => POPOVER_MENU_HEADER_HEIGHT_DIP,
        PopoverMenuItem::Separator => POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP,
    }
}

/// Computes `(max_submenu_width_dip, max_combined_height_dip)` across every enabled non-empty
/// cascading submenu in `items` so menus containing submenus pre-allocate their full transparent
/// outer canvas up front and never resize their native HWND/SwapChain when expanding, switching,
/// or collapsing submenus.
fn compute_menu_submenu_envelope(
    title: Option<&str>,
    items: &[PopoverMenuItem],
    parent_h: f32,
) -> (f32, f32) {
    let mut row_y = POPOVER_MENU_PADDING_DIP;
    if title.is_some() {
        row_y += POPOVER_MENU_TITLE_HEIGHT_DIP + POPOVER_MENU_ITEM_GAP_DIP;
    }
    let mut max_sub_w = 0.0_f32;
    let mut max_total_h = parent_h;
    for item in items {
        if let PopoverMenuItem::Submenu {
            items: sub_items,
            enabled: true,
            ..
        } = item
            && !sub_items.is_empty()
        {
            let (sw, sh) = compute_single_menu_size_dip(None, sub_items);
            let raw_sub_y = (row_y - POPOVER_MENU_PADDING_DIP).max(0.0);
            let sub_y = if parent_h >= sh {
                raw_sub_y.min(parent_h - sh)
            } else {
                0.0
            };
            max_sub_w = max_sub_w.max(sw);
            max_total_h = max_total_h.max(sub_y + sh);
        }
        row_y += menu_item_row_height_dip(item) + POPOVER_MENU_ITEM_GAP_DIP;
    }
    (max_sub_w, max_total_h)
}

/// Computes parent + optional cascading submenu rectangles, bridge corridor, and combined canvas
/// dimensions in card-local DIPs for [`PopoverContent::Menu`].
///
/// When `content` contains at least one enabled non-empty [`PopoverMenuItem::Submenu`], the
/// returned `total_size` and `parent_rect` stay invariant across collapsed (`None`) and expanded
/// (`Some(idx)`) states by pre-allocating the maximum submenu width and vertical headroom on the
/// active `side`, preventing mid-frame HWND/SwapChain resize races on first submenu hover.
/// Menus without submenus reserve zero extra space.
pub fn compute_menu_submenu_layout_dip(
    content: &PopoverContent,
    open_submenu_index: Option<usize>,
    side: MenuSubmenuSide,
) -> Option<MenuSubmenuLayoutDip> {
    let PopoverContent::Menu { title, items } = content else {
        return None;
    };
    let (pw, ph) = compute_single_menu_size_dip(title.as_deref(), items);
    let (max_sub_w, max_total_h) = compute_menu_submenu_envelope(title.as_deref(), items, ph);
    let has_submenus = max_sub_w > 0.0;
    let total_w = if has_submenus {
        pw + POPOVER_SUBMENU_GAP_DIP + max_sub_w
    } else {
        pw
    };
    let total_h = if has_submenus { max_total_h } else { ph };
    let parent_x = if has_submenus && side == MenuSubmenuSide::Left {
        max_sub_w + POPOVER_SUBMENU_GAP_DIP
    } else {
        0.0
    };
    let parent_rect = [parent_x, 0.0, pw, ph];

    let mut trigger_row_y = POPOVER_MENU_PADDING_DIP;
    if title.is_some() {
        trigger_row_y += POPOVER_MENU_TITLE_HEIGHT_DIP + POPOVER_MENU_ITEM_GAP_DIP;
    }

    if let Some(target_idx) = open_submenu_index
        && let Some(PopoverMenuItem::Submenu {
            items: sub_items,
            enabled: true,
            ..
        }) = items.get(target_idx)
        && !sub_items.is_empty()
    {
        for item in &items[..target_idx] {
            trigger_row_y += menu_item_row_height_dip(item) + POPOVER_MENU_ITEM_GAP_DIP;
        }
        let (sw, sh) = compute_single_menu_size_dip(None, sub_items);
        let raw_sub_y = (trigger_row_y - POPOVER_MENU_PADDING_DIP).max(0.0);
        let sub_y = if ph >= sh {
            raw_sub_y.min(ph - sh)
        } else {
            0.0
        };
        let bridge_top = trigger_row_y.min(sub_y);
        let bridge_bottom = (trigger_row_y + POPOVER_MENU_ROW_HEIGHT_DIP).max(sub_y + sh);
        let bridge_h = (bridge_bottom - bridge_top).max(POPOVER_MENU_ROW_HEIGHT_DIP);

        let (submenu_x, bridge_x) = match side {
            MenuSubmenuSide::Right => (pw + POPOVER_SUBMENU_GAP_DIP, pw),
            MenuSubmenuSide::Left => ((max_sub_w - sw).max(0.0), max_sub_w),
        };
        return Some(MenuSubmenuLayoutDip {
            parent_rect,
            submenu_rect: Some([submenu_x, sub_y, sw, sh]),
            bridge_rect: Some([bridge_x, bridge_top, POPOVER_SUBMENU_GAP_DIP, bridge_h]),
            total_size: (
                total_w.max(pw + POPOVER_SUBMENU_GAP_DIP + sw),
                total_h.max(sub_y + sh),
            ),
            trigger_row_y,
            side,
        });
    }

    Some(MenuSubmenuLayoutDip {
        parent_rect,
        submenu_rect: None,
        bridge_rect: None,
        total_size: (total_w, total_h),
        trigger_row_y,
        side,
    })
}

/// Pure helper computing the exact `(width_dip, height_dip)` for any [`PopoverContent`] so
/// `shell-app` and `shell-compositor` size `PopoverWindow` and its `HostBackdrop` clip cleanly
/// with zero vertical clipping or slack.
pub fn compute_popover_size_dip(content: &PopoverContent) -> (f32, f32) {
    match content {
        PopoverContent::Menu { title, items } => {
            compute_single_menu_size_dip(title.as_deref(), items)
        }
        PopoverContent::ControlCenter(cc) => {
            (CONTROL_CENTER_WIDTH_DIP, super::floating_panels::control_height(cc))
        }
        PopoverContent::NetworkMenu(_) => (NETWORK_POPOVER_WIDTH_DIP, NETWORK_POPOVER_HEIGHT_DIP),
        PopoverContent::NotificationCenter(nc) => {
            let (list_h, _) = compute_notification_center_list_height_dip(nc);
            let acc_h = compute_nc_accessory_section_height_dip(nc);
            let height = CC_PAD_DIP * 2.0 + acc_h + list_h + CC_GAP_DIP + NC_FOOTER_HEIGHT_DIP;
            (NOTIFICATION_CENTER_WIDTH_DIP, height)
        }
        PopoverContent::Battery(b) => (
            BATTERY_POPOVER_WIDTH_DIP,
            compute_battery_popover_height_dip(b),
        ),
        PopoverContent::Ime(ime) => (IME_POPOVER_WIDTH_DIP, compute_ime_popover_height_dip(ime)),
        PopoverContent::SafelyRemove(sr) => (
            SAFELY_REMOVE_POPOVER_WIDTH_DIP,
            compute_safely_remove_popover_height_dip(sr),
        ),
        PopoverContent::AboutPc(_) => (ABOUT_PC_WIDTH_DIP, ABOUT_PC_HEIGHT_DIP),
        PopoverContent::Tooltip(label) => {
            let width = (estimate_text_width_dip(label, 12.0) + 22.0)
                .ceil()
                .clamp(48.0, 280.0);
            (width, 26.0)
        }
        PopoverContent::TrayOverflow { items, .. } => compute_tray_overflow_size_dip(items.len()),
        PopoverContent::VolumeHud { .. } => (VOLUME_HUD_WIDTH_DIP, VOLUME_HUD_HEIGHT_DIP),
        PopoverContent::DownloadsStack { items, presentation, .. } => {
            let visible_rows = items.len().clamp(1, DOWNLOADS_STACK_MAX_ITEMS);
            let body_height = if !items.is_empty() && *presentation == super::FolderPresentation::Grid {
                visible_rows.div_ceil(3) as f32 * 72.0
            } else if !items.is_empty() && *presentation == super::FolderPresentation::Fan {
                visible_rows as f32 * 38.0
            } else {
                visible_rows as f32 * DOWNLOADS_STACK_ROW_HEIGHT_DIP
            };
            let height = POPOVER_MENU_PADDING_DIP * 2.0
                + DOWNLOADS_STACK_HEADER_HEIGHT_DIP
                + POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP * 2.0
                + body_height
                + DOWNLOADS_STACK_FOOTER_HEIGHT_DIP;
            (DOWNLOADS_STACK_POPOVER_WIDTH_DIP, height)
        }
        PopoverContent::WindowFan { windows, .. } => {
            let layout = compute_window_fan_arc_layout(windows);
            (layout.stage_w, layout.stage_h)
        }
        PopoverContent::WidgetGallery(_) => (WIDGET_GALLERY_WIDTH_DIP, WIDGET_GALLERY_HEIGHT_DIP),
        PopoverContent::StackEditor(ed) => stack_editor_size_dip(ed),
        PopoverContent::WidgetInspector(_) => {
            (WIDGET_INSPECTOR_WIDTH_DIP, WIDGET_INSPECTOR_HEIGHT_DIP)
        }
        PopoverContent::WidgetSettings(_) => {
            (WIDGET_SETTINGS_WIDTH_DIP, WIDGET_SETTINGS_HEIGHT_DIP)
        }
        PopoverContent::WidgetInlineEditor(ed) => {
            super::widget_inline_editor::widget_inline_editor_size_dip(ed)
        }
    }
}
