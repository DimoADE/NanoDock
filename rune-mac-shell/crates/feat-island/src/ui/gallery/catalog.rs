//! Page ordering, enablement toggles, and `NanoIslandV2Config` projection helpers for the
//! 14 dedicated NanoIsland v3 pages inside Widget Gallery.

use shell_island_core::{DEFAULT_PAGE_ORDER, expand_legacy_page_order};
use shell_ui::popover::gallery_island::GalleryIslandSettings;

pub use shell_ui::popover::gallery_island_catalog::IslandCatalogCategory;

use crate::ui::{
    ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS, NanoIslandV2Config,
};

/// Projects all 14 island switches, resident slots, and normalized ordering from
/// [`GalleryIslandSettings`] into [`NanoIslandV2Config`].
pub(super) fn gallery_settings_to_v2_config(settings: &GalleryIslandSettings) -> NanoIslandV2Config {
    let mut v2 = NanoIslandV2Config::from_preferences(settings);
    v2.page_order = normalized_builtin_page_order(settings);
    v2
}

/// Returns all 14 canonical NanoIsland page IDs ordered by `settings.page_order` (expanding any
/// legacy v2 keys and appending missing pages in `DEFAULT_PAGE_ORDER`).
pub fn normalized_builtin_page_order(settings: &GalleryIslandSettings) -> Vec<String> {
    let expanded = expand_legacy_page_order(&settings.page_order);
    let mut ordered = Vec::with_capacity(DEFAULT_PAGE_ORDER.len());
    for id in expanded {
        if IslandCatalogCategory::from_page_id(&id).is_some()
            && !ordered.iter().any(|existing| existing == &id)
        {
            ordered.push(id);
        }
    }
    for &id in DEFAULT_PAGE_ORDER {
        if !ordered.iter().any(|existing| existing == id) {
            ordered.push(id.to_owned());
        }
    }
    ordered
}

/// Returns `true` when the given dedicated NanoIsland page is currently enabled in `settings`.
pub fn is_builtin_page_enabled(settings: &GalleryIslandSettings, page_id: &str) -> bool {
    match page_id {
        ISLAND_PAGE_MEDIA => settings.show_media_lyrics,
        ISLAND_PAGE_CALENDAR => settings.enable_calendar,
        ISLAND_PAGE_TODOS => settings.enable_todos,
        ISLAND_PAGE_HEALTH => settings.enable_health,
        ISLAND_PAGE_SHELF => settings.enable_shelf,
        ISLAND_PAGE_CLIPBOARD => settings.enable_clipboard,
        ISLAND_PAGE_MAIL => settings.enable_mail,
        ISLAND_PAGE_AI_QUOTA => settings.enable_ai_quota,
        ISLAND_PAGE_AI_AGENTS => settings.enable_ai_agents,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance,
        ISLAND_PAGE_DEVICES => settings.enable_devices,
        ISLAND_PAGE_NETWORK => settings.enable_network,
        ISLAND_PAGE_MESSAGES => settings.enable_messages,
        ISLAND_PAGE_PRIVACY => settings.enable_privacy,
        _ => false,
    }
}

/// Sets a dedicated NanoIsland page enabled/disabled and synchronizes legacy derived flags.
pub fn set_builtin_page_enabled(
    settings: &mut GalleryIslandSettings,
    page_id: &str,
    enabled: bool,
) -> bool {
    match page_id {
        ISLAND_PAGE_MEDIA => settings.show_media_lyrics = enabled,
        ISLAND_PAGE_CALENDAR => settings.enable_calendar = enabled,
        ISLAND_PAGE_TODOS => settings.enable_todos = enabled,
        ISLAND_PAGE_HEALTH => settings.enable_health = enabled,
        ISLAND_PAGE_SHELF => settings.enable_shelf = enabled,
        ISLAND_PAGE_CLIPBOARD => settings.enable_clipboard = enabled,
        ISLAND_PAGE_MAIL => settings.enable_mail = enabled,
        ISLAND_PAGE_AI_QUOTA => settings.enable_ai_quota = enabled,
        ISLAND_PAGE_AI_AGENTS => settings.enable_ai_agents = enabled,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance = enabled,
        ISLAND_PAGE_DEVICES => settings.enable_devices = enabled,
        ISLAND_PAGE_NETWORK => settings.enable_network = enabled,
        ISLAND_PAGE_MESSAGES => settings.enable_messages = enabled,
        ISLAND_PAGE_PRIVACY => settings.enable_privacy = enabled,
        _ => return false,
    }
    settings.sync_derived_switches();
    enabled
}

/// Toggles a dedicated NanoIsland page on or off and synchronizes derived compatibility switches.
pub fn toggle_builtin_page(settings: &mut GalleryIslandSettings, page_id: &str) -> bool {
    let next = !is_builtin_page_enabled(settings, page_id);
    set_builtin_page_enabled(settings, page_id, next)
}

/// Moves a dedicated NanoIsland page up (`delta = -1`) or down (`delta = 1`) in `settings.page_order`.
pub fn move_builtin_page(
    settings: &mut GalleryIslandSettings,
    page_id: &str,
    delta: isize,
) -> bool {
    let mut order = normalized_builtin_page_order(settings);
    let Some(pos) = order.iter().position(|id| id == page_id) else {
        return false;
    };
    let next = pos as isize + delta;
    if next < 0 || (next as usize) >= order.len() {
        return false;
    }
    order.swap(pos, next as usize);
    settings.page_order = order;
    true
}

/// Returns currently enabled built-in NanoIsland pages ordered by `settings.page_order`.
pub(super) fn active_enabled_pages(settings: &GalleryIslandSettings) -> Vec<String> {
    normalized_builtin_page_order(settings)
        .into_iter()
        .filter(|id| is_builtin_page_enabled(settings, id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nano_i18n::UiLocale;

    #[test]
    fn all_fourteen_categories_map_strictly_one_to_one_with_default_page_order() {
        assert_eq!(IslandCatalogCategory::ALL.len(), 14);
        assert_eq!(DEFAULT_PAGE_ORDER.len(), 14);
        let mut slugs = std::collections::HashSet::new();
        for (cat, &expected_page) in IslandCatalogCategory::ALL.iter().zip(DEFAULT_PAGE_ORDER) {
            assert_eq!(cat.page_id(), expected_page);
            assert_eq!(IslandCatalogCategory::from_page_id(expected_page), Some(*cat));
            assert!(slugs.insert(cat.key_slug()));
            for &locale in UiLocale::ALL {
                assert!(!cat.label(locale).trim().is_empty());
                assert!(!cat.short_label(locale).trim().is_empty());
                assert!(!cat.description(locale).trim().is_empty());
            }
        }
    }

    #[test]
    fn toggle_and_reorder_sync_derived_switches_cleanly() {
        let mut settings = GalleryIslandSettings::default();
        assert!(settings.mounted_plugins.is_empty());
        assert!(settings.enable_daily && settings.enable_shelf_clip && settings.enable_ai);

        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR));
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_TODOS));
        assert!(settings.enable_daily);
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_HEALTH));
        assert!(!settings.enable_daily);
        assert!(toggle_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR));
        assert!(settings.enable_daily);

        assert_eq!(settings.page_order[0], ISLAND_PAGE_MEDIA);
        assert!(move_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR, -1));
        assert_eq!(settings.page_order[0], ISLAND_PAGE_CALENDAR);
        assert_eq!(settings.page_order[1], ISLAND_PAGE_MEDIA);
    }
}
