//! Settings sidebar navigation groups and page icon mapping.
use super::*;

pub(super) const NAVIGATION: [(Label, &[usize]); 10] = [
    (GlobalSettings, &[0, 9, 10, 17]),
    (Dock, &[1, 4, 16, 3]),
    (Menu, &[2, 11, 5, 12]),
    (NanoFiles, &[18, 19, 20]),
    (ShotGroup, &[21, 22]),
    (NanoMonitor, &[PAGE_MONITOR_GENERAL, PAGE_MONITOR_GOVERNOR]),
    (NanoSearch, &[PAGE_SEARCH_GENERAL, PAGE_SEARCH_INDEX]),
    (NanoArchive, &[PAGE_ARCHIVE_GENERAL, PAGE_ARCHIVE_ASSOCIATION]),
    (NanoAppManager, &[PAGE_APPMGR_GENERAL]),
    (Other, &[7, 13]),
];

pub(super) fn navigation_sections(s: &SettingsState, mut list: El, theme: &MacTheme) -> El {
    let locale = s.data.locale;
    let icons: [&rune::Icon; PAGES.len()] = [
        &MacIcon::SUN,
        &MacIcon::BUTTON_CAPSULE,
        &MacIcon::SIDEBAR_LEFT,
        &MacIcon::SEARCH,
        &MacIcon::SLIDERS_HORIZONTAL,
        &MacIcon::BELL,
        &MacIcon::EYE_SLASH,
        &MacIcon::INFO_CIRCLE,
        &MacIcon::FOLDER,
        &MacIcon::GEAR,
        &MacIcon::SPARKLES,
        &MacIcon::SLIDERS_HORIZONTAL,
        &MacIcon::REFRESH,
        &MacIcon::TRASH,
        &MacIcon::EYE_SLASH,
        &MacIcon::BELL,
        &MacIcon::LIST_DISCLOSURE_RIGHT,
        &MacIcon::COMMAND,
        &MacIcon::FOLDER,
        &MacIcon::EYE,
        &MacIcon::SLIDERS_HORIZONTAL,
        &MacIcon::OCR_TEXT_VIEWFINDER,
        &MacIcon::PENCIL,
        &MacIcon::CPU_CHIP,
        &MacIcon::GAUGE_SPEED,
        &MacIcon::SEARCH,
        &MacIcon::BOLT_CIRCLE,
        &MacIcon::ARCHIVE_BOX,
        &MacIcon::SHIELD_CHECK,
        &MacIcon::APP_BADGE,
    ];
    let page = s.page.min(PAGES.len() - 1);
    let selected = parent(page).unwrap_or(page);
    for (index, (group, pages)) in NAVIGATION.iter().enumerate() {
        let mut section = MacSidebarSection::new(group.text(locale))
            .key(format!("settings-nav-{group:?}"))
            .first_section(index == 0)
            .reveal_chevron(false);
        for &i in *pages {
            section = section.item(
                MacSidebarItem::new(format!("settings-tab-{i}"), PAGES[i].text(locale))
                    .icon(icons[i])
                    .selected(selected == i)
                    .on_select(move |s: &mut SettingsState| s.navigate(i)),
            );
        }
        list = list.child(section.build(theme));
    }
    list
}
