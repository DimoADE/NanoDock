#[path = "cc_sheets/bluetooth.rs"]
mod bluetooth;
#[path = "cc_sheets/screenshot.rs"]
mod screenshot;
#[path = "cc_sheets/sound.rs"]
mod sound;
#[path = "cc_sheets/stage_manager.rs"]
mod stage_manager;
#[path = "cc_sheets/wifi.rs"]
mod wifi;
#[path = "cc_sheets/wired.rs"]
mod wired;

pub(super) use bluetooth::build_bluetooth_sheet_content;
pub(in crate::popover) use screenshot::build_screenshot_sheet_content;
pub(super) use sound::build_sound_sheet_content;
pub(in crate::popover) use stage_manager::build_stage_manager_sheet_content;
pub(super) use wifi::build_wifi_sheet_content;
pub(super) use wired::build_wired_sheet_content;

mod palette {
    use rune::Color;

    use crate::colors::srgb_rgba;

    #[inline]
    pub(super) fn item_card_bg(dark: bool, reduce_transparency: bool) -> Color {
        if dark {
            Color::WHITE.alpha(if reduce_transparency { 0.10 } else { 0.075 })
        } else {
            srgb_rgba(0, 0, 0, if reduce_transparency { 0.07 } else { 0.045 })
        }
    }

    #[inline]
    pub(super) fn seg_trough(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.09)
        } else {
            srgb_rgba(0, 0, 0, 0.065)
        }
    }

    #[inline]
    pub(super) fn wired_perm_banner_fill(dark: bool) -> Color {
        srgb_rgba(255, 189, 46, if dark { 0.16 } else { 0.14 })
    }

    #[inline]
    pub(super) fn wired_perm_banner_border() -> Color {
        srgb_rgba(255, 189, 46, 0.30)
    }

    #[inline]
    pub(super) fn wired_perm_banner_text(dark: bool) -> Color {
        if dark {
            srgb_rgba(255, 224, 140, 0.96)
        } else {
            srgb_rgba(148, 92, 0, 0.96)
        }
    }

    #[inline]
    pub(super) fn wired_speed_text(dark: bool) -> Color {
        if dark {
            srgb_rgba(116, 240, 148, 0.98)
        } else {
            srgb_rgba(20, 132, 54, 0.98)
        }
    }

    #[inline]
    pub(super) fn wired_copy_idle_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.11)
        } else {
            srgb_rgba(0, 0, 0, 0.07)
        }
    }

    #[inline]
    pub(super) fn wired_copied_text(dark: bool) -> Color {
        if dark {
            srgb_rgba(120, 242, 152, 0.98)
        } else {
            srgb_rgba(20, 132, 54, 0.98)
        }
    }

    #[inline]
    pub(super) fn wired_mode_badge_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.09)
        } else {
            srgb_rgba(0, 0, 0, 0.06)
        }
    }

    #[inline]
    pub(super) fn wifi_row_circle_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.11)
        } else {
            srgb_rgba(0, 0, 0, 0.07)
        }
    }

    #[inline]
    pub(super) fn wifi_disconnect_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.13)
        } else {
            srgb_rgba(0, 0, 0, 0.08)
        }
    }

    #[inline]
    pub(super) fn pw_input_box_fill(dark: bool) -> Color {
        if dark {
            srgb_rgba(16, 18, 24, 0.88)
        } else {
            srgb_rgba(255, 255, 255, 0.96)
        }
    }

    #[inline]
    pub(super) fn pw_cancel_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.12)
        } else {
            srgb_rgba(0, 0, 0, 0.08)
        }
    }

    #[inline]
    pub(super) fn pw_drawer_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.065)
        } else {
            srgb_rgba(0, 0, 0, 0.04)
        }
    }

    #[inline]
    pub(super) fn bt_pair_btn_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.12)
        } else {
            srgb_rgba(0, 0, 0, 0.07)
        }
    }
}
