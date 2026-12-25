//! Full 4-locale localization (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for all `shell-ui`
//! surfaces and helper menu/clock/Spotlight strings for `shell-app`.

pub mod archive;
pub mod dock_menu;
pub mod files;
mod menus;
pub mod settings;
mod settings_island;
mod settings_stage;
pub use menus::{
    build_apple_menu_items, build_apple_menu_items_with_search_hotkey,
    build_apps_launcher_dock_menu, build_dock_settings_menu, build_dock_settings_menu_full,
    build_downloads_stack_menu, build_trash_menu, build_widget_card_context_menu,
    build_widgets_menu_items, build_window_menu_items, build_workspace_menu_items,
};
pub use nano_i18n::{
    AppUserError, EN_US_STRINGS, I18nStrings, UiLocale, ZH_CN_STRINGS, ZH_HK_STRINGS,
    ZH_TW_STRINGS, format_duration, format_localized_clock, format_menubar_network_tooltip,
    format_relative_file_time, format_wifi_join_error,
};

#[cfg(test)]
mod tests;
