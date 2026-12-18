//! Vector SVG icons and precise 90-degree annular sector paths for the 4-way radial menu.

use macos_kit::icons::MacIcon;
use rune::Icon;

use super::state::RadialBuiltinKind;

/// 4 symmetric 86-degree annular sector wedges on a `256×256` canvas (`R_out=120, R_in=44`).
/// Order: 0 = Top, 1 = Right, 2 = Bottom, 3 = Left.
pub const RADIAL_SECTOR_ICONS: [Icon; 4] = [
    // 0: Top (-133° .. -47°)
    Icon {
        name: "radial-sector-top",
        view: 256.0,
        body: r#"<path d="M46.16 40.24 A120 120 0 0 1 209.84 40.24 L158.01 95.82 A44 44 0 0 0 97.99 95.82 Z" fill="currentColor"/>"#,
    },
    // 1: Right (-43° .. +43°)
    Icon {
        name: "radial-sector-right",
        view: 256.0,
        body: r#"<path d="M215.76 46.16 A120 120 0 0 1 215.76 209.84 L160.18 158.01 A44 44 0 0 0 160.18 97.99 Z" fill="currentColor"/>"#,
    },
    // 2: Bottom (+47° .. +133°)
    Icon {
        name: "radial-sector-bottom",
        view: 256.0,
        body: r#"<path d="M209.84 215.76 A120 120 0 0 1 46.16 215.76 L97.99 160.18 A44 44 0 0 0 158.01 160.18 Z" fill="currentColor"/>"#,
    },
    // 3: Left (+137° .. +223°)
    Icon {
        name: "radial-sector-left",
        view: 256.0,
        body: r#"<path d="M40.24 209.84 A120 120 0 0 1 40.24 46.16 L95.82 97.99 A44 44 0 0 0 95.82 158.01 Z" fill="currentColor"/>"#,
    },
];

/// Diagonal 45-degree radial dividers between the 4 sectors.
pub const RADIAL_DIVIDERS_ICON: Icon = Icon {
    name: "radial-dividers",
    view: 256.0,
    body: concat!(
        r#"<path d="M43.15 43.15 L96.89 96.89" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
        r#"<path d="M212.85 43.15 L159.11 96.89" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
        r#"<path d="M212.85 212.85 L159.11 159.11" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
        r#"<path d="M43.15 212.85 L96.89 159.11" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
    ),
};

const ICON_EXPLORER: Icon = Icon {
    name: "radial-explorer",
    view: 24.0,
    body: r#"<path d="M3.5 6.8A2 2 0 0 1 5.5 4.8h4.2l1.8 2h7A2 2 0 0 1 20.5 8.8v8.4a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V6.8z" fill="currentColor" opacity="0.22"/><path d="M3.5 6.8A2 2 0 0 1 5.5 4.8h4.2l1.8 2h7A2 2 0 0 1 20.5 8.8v8.4a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V6.8z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>"#,
};

const ICON_TASKMGR: Icon = Icon {
    name: "radial-taskmgr",
    view: 24.0,
    body: r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.4" fill="currentColor" opacity="0.16"/><rect x="3.5" y="4.5" width="17" height="15" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.65"/><path d="M6.2 13.4h2.6l1.7-4.4 2.6 6.4 1.8-3.4h2.9" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_CONTROL: Icon = Icon {
    name: "radial-control-panel",
    view: 24.0,
    body: r#"<path d="M4.5 7.5h15M4.5 16.5h15" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="9.2" cy="7.5" r="2.6" fill="currentColor"/><circle cx="15.2" cy="16.5" r="2.6" fill="currentColor"/>"#,
};

const ICON_SETTINGS: Icon = Icon {
    name: "radial-system-settings",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="3.2" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M12 3.6v2.1M12 18.3v2.1M3.6 12h2.1M18.3 12h2.1M6.06 6.06l1.48 1.48M16.46 16.46l1.48 1.48M17.94 6.06l-1.48 1.48M7.54 16.46l-1.48 1.48" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
};

const ICON_TERMINAL: Icon = Icon {
    name: "radial-terminal",
    view: 24.0,
    body: r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5" fill="currentColor" opacity="0.16"/><rect x="3.5" y="4.5" width="17" height="15" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.65"/><path d="M7.4 9.5l3.1 2.5-3.1 2.5M12.2 14.5h4.2" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_SEARCH: Icon = Icon {
    name: "radial-search",
    view: 24.0,
    body: r#"<circle cx="10.8" cy="10.8" r="5.6" fill="currentColor" opacity="0.16"/><circle cx="10.8" cy="10.8" r="5.6" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="M15.1 15.1L19.6 19.6" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/>"#,
};

const ICON_CUSTOM_FALLBACK: Icon = Icon {
    name: "radial-custom-fallback",
    view: 24.0,
    body: r#"<rect x="4" y="4" width="16" height="16" rx="4" fill="currentColor" opacity="0.18"/><rect x="4" y="4" width="16" height="16" rx="4" fill="none" stroke="currentColor" stroke-width="1.65"/><path d="M9.5 14.5l5-5M10.5 9.5h4v4" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Returns the crisp monochrome vector icon for a built-in radial action (or custom fallback).
pub const fn radial_builtin_icon(kind: Option<RadialBuiltinKind>) -> &'static Icon {
    match kind {
        Some(RadialBuiltinKind::Explorer) => &ICON_EXPLORER,
        Some(RadialBuiltinKind::TaskManager) => &ICON_TASKMGR,
        Some(RadialBuiltinKind::ControlPanel) => &ICON_CONTROL,
        Some(RadialBuiltinKind::SystemSettings) => &ICON_SETTINGS,
        Some(RadialBuiltinKind::Terminal) => &ICON_TERMINAL,
        Some(RadialBuiltinKind::Search) => &ICON_SEARCH,
        Some(RadialBuiltinKind::AppManager) => &MacIcon::APP_BADGE,
        None => &ICON_CUSTOM_FALLBACK,
    }
}
