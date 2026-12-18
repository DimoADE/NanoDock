//! Slot assembly (localized titles + custom `.lnk`/`.exe` icons) and action execution for the
//! 4-sector radial quick menu.

use std::collections::HashMap;
use std::path::Path;

use rune::Pixels;
use shell_ui::settings_window::Label;
use shell_ui::{RadialBuiltinKind, RadialSectorSlot, UiLocale};
use shell_win32::{
    RADIAL_BUILTIN_APPMGR, RADIAL_BUILTIN_ARCHIVE, RADIAL_BUILTIN_CONTROL, RADIAL_BUILTIN_EXPLORER,
    RADIAL_BUILTIN_SEARCH,
    RADIAL_BUILTIN_SETTINGS, RADIAL_BUILTIN_TASKMGR, RADIAL_BUILTIN_TERMINAL, RadialMenuConfig,
    StraightIconRgba, allow_set_foreground_window_any, open_control_panel, open_file_explorer,
    open_path_safely, open_system_settings, open_task_manager, open_terminal,
};

/// Returns the localized title for a built-in radial menu action ID.
pub fn radial_builtin_title(id: &str, locale: UiLocale) -> Option<&'static str> {
    let label = match id {
        RADIAL_BUILTIN_EXPLORER => Label::RadialExplorer,
        RADIAL_BUILTIN_TASKMGR => Label::RadialTaskManager,
        RADIAL_BUILTIN_CONTROL => Label::RadialControlPanel,
        RADIAL_BUILTIN_SETTINGS => Label::RadialSystemSettings,
        RADIAL_BUILTIN_TERMINAL => Label::RadialTerminal,
        RADIAL_BUILTIN_SEARCH => Label::RadialSearch,
        RADIAL_BUILTIN_ARCHIVE => Label::RadialBuiltinArchive,
        RADIAL_BUILTIN_APPMGR => Label::RadialBuiltinAppManager,
        _ => return None,
    };
    Some(label.text(locale))
}

fn load_custom_icon_pixels(path: &str) -> Option<Pixels> {
    let icon = shell_win32::icons::extract_icon_from_path(Path::new(path), 64).ok()?;
    let straight = StraightIconRgba::from_premultiplied(&icon);
    if straight.width == 0 || straight.height == 0 {
        return None;
    }
    Some(Pixels::from_rgba(straight.width, straight.height, straight.pixels))
}

/// Builds the 4 directional sector slots (`[Top, Right, Bottom, Left]`) from `config`, reusing
/// `icon_cache` to avoid re-extracting custom `.lnk`/`.exe` icons on every summon.
pub fn build_radial_slots(
    config: &RadialMenuConfig,
    locale: UiLocale,
    icon_cache: &mut HashMap<String, Option<Pixels>>,
) -> [Option<RadialSectorSlot>; 4] {
    let mut slots: [Option<RadialSectorSlot>; 4] = [None, None, None, None];
    for (idx, id) in config.selected_ids.iter().take(4).enumerate() {
        if let Some(title) = radial_builtin_title(id, locale) {
            slots[idx] = Some(RadialSectorSlot {
                id: id.clone(),
                title: title.to_owned(),
                builtin: RadialBuiltinKind::from_id(id),
                icon_pixels: None,
            });
            continue;
        }
        if let Some(custom) = config.custom_items.iter().find(|item| item.id == *id) {
            let pixels = icon_cache
                .entry(custom.path.clone())
                .or_insert_with(|| load_custom_icon_pixels(&custom.path))
                .clone();
            slots[idx] = Some(RadialSectorSlot {
                id: custom.id.clone(),
                title: custom.title.clone(),
                builtin: None,
                icon_pixels: pixels,
            });
        }
    }
    slots
}

/// Returns `Some(dir)` if `action_id` refers to a custom radial menu item pointing to an existing
/// local directory.
pub fn radial_custom_local_dir(
    action_id: &str,
    config: &RadialMenuConfig,
) -> Option<std::path::PathBuf> {
    let item = config.custom_items.iter().find(|c| c.id == action_id)?;
    let path = Path::new(&item.path);
    path.is_dir().then(|| path.to_path_buf())
}

/// Executes the selected radial menu action ID on a background thread so Win32 shell launches never
/// block the UI or input loop.
pub fn execute_radial_action(action_id: String, config: RadialMenuConfig) {
    let _ = std::thread::Builder::new()
        .name("shell-radial-launch".into())
        .spawn(move || {
            allow_set_foreground_window_any();
            let result = match action_id.as_str() {
                RADIAL_BUILTIN_EXPLORER => open_file_explorer(),
                RADIAL_BUILTIN_TASKMGR => open_task_manager(),
                RADIAL_BUILTIN_CONTROL => open_control_panel(),
                RADIAL_BUILTIN_SETTINGS => open_system_settings(),
                RADIAL_BUILTIN_TERMINAL => open_terminal(false),
                custom_id => {
                    if let Some(item) = config.custom_items.iter().find(|c| c.id == custom_id) {
                        open_path_safely(Path::new(&item.path))
                    } else {
                        return;
                    }
                }
            };
            if let Err(err) = result {
                eprintln!("[shell-app] radial action `{action_id}` failed: {err}");
            }
        });
}
