//! Settings sidebar navigation groups and page icon mapping.
use super::*;

impl Default for SettingsData {
    fn default() -> Self {
        Self {
            locale: UiLocale::default(),
            tiled_sidebar: false,
            dark: false,
            reduce_transparency: false,
            components: crate::onboarding::OnboardingSelection::default(),
            onboarding_completed: false,
            pages: std::array::from_fn(|_| Vec::new()),
        }
    }
}

pub(super) const NAVIGATION: [(Label, &[usize]); 11] = [
    (GlobalSettings, &[PAGE_COMPONENTS, 0, 9, 10, 17]),
    (Dock, &[1, 4, 16, 3, PAGE_DOCK_STAGE_MANAGER]),
    (Menu, &[2, 11, 5, 12]),
    (
        NanoIslandGroup,
        &[
            PAGE_ISLAND_GENERAL,
            PAGE_ISLAND_APPEARANCE,
            PAGE_ISLAND_ADVANCED,
        ],
    ),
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
        &MacIcon::APP_GRID,
        &MacIcon::ISLAND_PILL,
        &MacIcon::SUN,
        &MacIcon::SLIDERS_HORIZONTAL,
        &MacIcon::SIDEBAR_LEFT,
    ];
    let page = s.page.min(PAGES.len() - 1);
    let selected = parent(page).unwrap_or(page);
    for (index, (group, pages)) in NAVIGATION.iter().enumerate() {
        let mut section = MacSidebarSection::new(group.text(locale))
            .key(format!("settings-nav-{group:?}"))
            .first_section(index == 0)
            .reveal_chevron(false);
        for &i in *pages {
            let locked = s.first_run_setup_locked && i != PAGE_COMPONENTS;
            let mut item = MacSidebarItem::new(format!("settings-tab-{i}"), PAGES[i].text(locale))
                .icon(icons[i])
                .selected(selected == i)
                .on_select(move |s: &mut SettingsState| s.navigate(i));
            if locked {
                item = item.trailing(
                    rune::icon(&MacIcon::LOCK, 11.5).color(theme.palette().label_tertiary),
                );
            }
            section = section.item(item);
        }
        list = list.child(section.build(theme));
    }
    list
}

pub(super) fn navigation(s: &SettingsState, theme: &MacTheme) -> El {
    use macos_kit::chrome::sidebar::{
        SIDEBAR_SEARCH_BOTTOM_GAP_DIP, SIDEBAR_SEARCH_HEIGHT_DIP, SIDEBAR_SEARCH_MARGIN_X_DIP,
    };
    use macos_kit::tokens::glass::SCROLL_EDGE_SOFT_FEATHER_DIP;
    use macos_optical::{MacosOpticalElExt, ProgressiveBlurSpec};
    use rune::{Live, ScrollFade, el};

    const SEARCH_TOP_Y: f32 = 12.;
    const HEADER: f32 = SEARCH_TOP_Y + SIDEBAR_SEARCH_HEIGHT_DIP;
    const LIST_TOP: f32 = HEADER + SIDEBAR_SEARCH_BOTTOM_GAP_DIP;
    let list = col()
        .key("settings-sidebar-list")
        .role("list")
        .focus_group()
        .w_full()
        .px(14.)
        .pt(LIST_TOP)
        .pb(10.);
    let list = if s.query.text.trim().is_empty() {
        navigation_sections(s, list, theme)
    } else {
        search::results(s, list, theme)
    };
    // Only the rows fade. Keep the window controls clear and the search field sharp.
    let stops = if theme.reduce_transparency {
        [(0.72, 0.), (0.82, 0.04), (0.90, 0.62)]
    } else {
        [(0.30, 0.), (0.70, 0.18), (0.86, 0.56)]
    };
    let fade = ScrollFade::strength(LIST_TOP)
        .stops(&stops)
        .with_end(ScrollFade::feather(SCROLL_EDGE_SOFT_FEATHER_DIP));
    let mut scroll = col()
        .key("settings-sidebar-scroll")
        .w_full()
        .h_full()
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_margin(LIST_TOP)
        .scroll_fade(fade)
        .child(list);
    // The entire fixed header owns pointer presses, including the margins around the input.
    let header = col()
        .key("settings-sidebar-header")
        .absolute(0., 0.)
        .w_full()
        .h(LIST_TOP)
        .pt(SEARCH_TOP_Y)
        .px(SIDEBAR_SEARCH_MARGIN_X_DIP)
        .window_drag()
        .wheel_passes_below()
        .child(search::field(s, theme).no_window_drag());
    let mut panel = el()
        .key("settings-sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.)
        .fill(theme.window_bg());
    if !theme.reduce_transparency {
        // Sample only behind the header. A SCREEN glow here would tint the empty space.
        let opacity = Live::new(0.);
        let blur = el()
            .pin(Some(10.), Some(0.), Some(10.), None)
            .h(LIST_TOP)
            .live_opacity(&opacity)
            .progressive_blur(ProgressiveBlurSpec {
                axis_end_frac: [0.5, 0.3],
                end_sigma: 7.,
                screen_alpha: 0.,
                ..Default::default()
            })
            .a11y_hidden();
        scroll = scroll.on_scroll_offset(move |pos| {
            opacity.snap((pos.offset[1] / SIDEBAR_SEARCH_BOTTOM_GAP_DIP).clamp(0., 1.));
        });
        panel = panel.child(scroll).child(blur);
    } else {
        panel = panel.child(scroll);
    }
    let panel = panel.child(header);
    let sidebar = el().key("settings-sidebar").w(216.);
    if s.data.tiled_sidebar {
        return sidebar.child(crate::win_controls::settings_tiled_sidebar_surface(
            panel, theme, true,
        ));
    }
    let island = crate::win_controls::settings_floating_sidebar_surface(panel, theme, 14.);
    sidebar.padding(8.).child(island)
}

fn window_outline(theme: &MacTheme) -> El {
    use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
    let ink = if theme.dark { rune::Color::WHITE } else { rune::Color::BLACK };
    let opacity = if theme.high_contrast { 0.42 } else if theme.dark { 0.24 } else { 0.20 };
    rune::el()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .border(1.0, ink.alpha(opacity))
        .inert()
        .a11y_hidden()
}

pub fn window_frame(chrome: El, layer: Vec<El>, theme: &MacTheme) -> El {
    use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
    rune::el()
        .w_full()
        .h_full()
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .child(chrome)
        .children(layer)
        .child(window_outline(theme))
}

pub fn window_frame_with_controls(
    chrome: El,
    controls: El,
    layer: Vec<El>,
    theme: &MacTheme,
) -> El {
    use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
    rune::el()
        .w_full()
        .h_full()
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .child(chrome)
        .child(controls)
        .children(layer)
        .child(window_outline(theme))
}
