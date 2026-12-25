//! Sample preview telemetry and headless snapshot scene facade for `feat-widgets`.
//!
//! [`sample_scene_telemetry_for_locale`] remains always compiled because runtime Gallery, Smart
//! Stack, and Workshop previews evaluate built-in/custom `.rn` widgets against it. The heavy
//! offline `--snap` / `--desktop` scene constructors live in `scenes_dev` and are gated behind
//! `#[cfg(any(test, feature = "dev-tooling"))]` so Release builds strip them cleanly while keeping
//! `shell-app` bridge signatures intact.

use nano_i18n::{UiLocale, loc3};
use shell_widgets::{
    BatteryDeviceTelemetry, HostTelemetrySnapshot, format_date_label, format_weekday_label,
    localize_city_name,
};

use crate::ui::DesktopWidgetsState;

/// Named headless desktop widget scene descriptor (`(name, initializer)`).
pub type DesktopWidgetSceneEntry = (&'static str, fn(&mut DesktopWidgetsState));

#[cfg(any(test, feature = "dev-tooling"))]
pub(super) use super::scenes_dev::{
    build_scene_accessory_items_on_worker, build_scene_cards_on_worker,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use super::scenes_dev::{
    DESKTOP_WIDGET_SCENES, popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light,
    popover_scene_nc_widgets_rt, popover_scene_stack_editor_dark,
    popover_scene_stack_editor_light, popover_scene_stack_editor_rt,
    popover_scene_widget_gallery_dark, popover_scene_widget_gallery_drag_dark,
    popover_scene_widget_gallery_drag_light, popover_scene_widget_gallery_drag_rt,
    popover_scene_widget_gallery_en, popover_scene_widget_gallery_light,
    popover_scene_widget_gallery_rt, popover_scene_widget_settings_dark,
    popover_scene_widget_settings_en, popover_scene_widget_settings_light,
    popover_scene_widget_settings_rt,
};

/// Sample host telemetry localized for `locale` across runtime widget previews and `--widget-audit`.
pub fn sample_scene_telemetry_for_locale(locale: UiLocale) -> HostTelemetrySnapshot {
    HostTelemetrySnapshot {
        year: 2026,
        month: 12,
        day: 10,
        weekday_sun0: 4,
        hour: 10,
        minute: 30,
        second: 37,
        date_label: format_date_label(locale, 12, 10),
        weekday_label: format_weekday_label(locale, 4).to_string(),
        time_label: "10:30".to_string(),
        locale: locale.code().to_string(),
        unix_secs: 1_796_902_060,
        cpu_percent: 24,
        ram_percent: 48,
        ram_used_gb: 15.4,
        ram_total_gb: 32.0,
        disk_c_percent: 62,
        disk_c_used_gb: 312.4,
        disk_c_total_gb: 500.0,
        cpu_history: vec![18, 22, 31, 26, 24, 38, 34, 28, 21, 25, 29, 24],
        net_down_kbps: 2400,
        net_up_kbps: 480,
        batteries: vec![
            BatteryDeviceTelemetry {
                name: loc3(locale, "工作站笔记本", "工作站筆電", "Studio Laptop").to_string(),
                kind: "laptop".to_string(),
                percent: 88,
                charging: true,
            },
            BatteryDeviceTelemetry {
                name: "AirPods Pro".to_string(),
                kind: "airpods".to_string(),
                percent: 72,
                charging: false,
            },
        ],
        audio_volume_percent: 64,
        audio_muted: false,
        media_title: "Midnight City".to_string(),
        media_artist: "M83".to_string(),
        media_album: "Hurry Up, We're Dreaming".to_string(),
        media_playing: true,
        media_progress_01: 0.42,
        clipboard_char_count: 28,
        clipboard_preview: "cargo gc clippy --workspace".to_string(),
        clipboard_mime: "text/plain".to_string(),
        clipboard_seq: 1,
        desktop_focused: true,
        location_name: localize_city_name("上海", locale),
        dark_mode: true,
        reduce_transparency: false,
    }
}

#[cfg(not(any(test, feature = "dev-tooling")))]
mod release_stubs {
    use nano_i18n::UiLocale;
    use shell_ui::PopoverState;

    use crate::ui::{DesktopWidgetCardView, DesktopWidgetItemView};

    use super::DesktopWidgetSceneEntry;

    /// Empty desktop widget scene slice when `dev-tooling` is disabled in Release builds.
    pub const DESKTOP_WIDGET_SCENES: &[DesktopWidgetSceneEntry] = &[];

    pub(in crate::host) fn build_scene_cards_on_worker(
        _dev_mode: bool,
        _locale: UiLocale,
    ) -> Vec<DesktopWidgetCardView> {
        Vec::new()
    }

    pub(in crate::host) fn build_scene_accessory_items_on_worker(
        _locale: UiLocale,
    ) -> Vec<DesktopWidgetItemView> {
        Vec::new()
    }

    pub fn popover_scene_nc_widgets_dark(_state: &mut PopoverState) {}
    pub fn popover_scene_nc_widgets_light(_state: &mut PopoverState) {}
    pub fn popover_scene_nc_widgets_rt(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_settings_dark(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_settings_light(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_settings_rt(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_settings_en(_state: &mut PopoverState) {}
    pub fn popover_scene_stack_editor_dark(_state: &mut PopoverState) {}
    pub fn popover_scene_stack_editor_light(_state: &mut PopoverState) {}
    pub fn popover_scene_stack_editor_rt(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_dark(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_light(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_rt(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_en(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_drag_dark(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_drag_light(_state: &mut PopoverState) {}
    pub fn popover_scene_widget_gallery_drag_rt(_state: &mut PopoverState) {}
}

#[cfg(not(any(test, feature = "dev-tooling")))]
pub(super) use release_stubs::{
    build_scene_accessory_items_on_worker, build_scene_cards_on_worker,
};
#[cfg(not(any(test, feature = "dev-tooling")))]
pub use release_stubs::{
    DESKTOP_WIDGET_SCENES, popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light,
    popover_scene_nc_widgets_rt, popover_scene_stack_editor_dark,
    popover_scene_stack_editor_light, popover_scene_stack_editor_rt,
    popover_scene_widget_gallery_dark, popover_scene_widget_gallery_drag_dark,
    popover_scene_widget_gallery_drag_light, popover_scene_widget_gallery_drag_rt,
    popover_scene_widget_gallery_en, popover_scene_widget_gallery_light,
    popover_scene_widget_gallery_rt, popover_scene_widget_settings_dark,
    popover_scene_widget_settings_en, popover_scene_widget_settings_light,
    popover_scene_widget_settings_rt,
};
