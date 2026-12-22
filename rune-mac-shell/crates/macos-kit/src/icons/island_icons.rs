//! Pure vector SF-Symbols-style Dynamic Island & NanoIsland icons for `macos-kit`.
//!
//! All 8 glyphs share a unified `24×24` canvas (`view: 24.0`), `currentColor` monochrome styling,
//! rounded caps/joins, and zero embedded rasters so they adapt cleanly to Light, Dark, Obsidian,
//! and High-Contrast themes at every DPI scale.

use super::MacIcon;
use rune::Icon;

/// Complete NanoIsland icon slice for catalog registration and studio previews.
pub const ISLAND_ICONS: &[(&str, &Icon)] = &[
    ("Island Pill", &MacIcon::ISLAND_PILL),
    ("Detach Float", &MacIcon::DETACH_FLOAT),
    ("Merge Back", &MacIcon::MERGE_BACK),
    ("Waveform Music", &MacIcon::WAVEFORM_MUSIC),
    ("Timer Ring", &MacIcon::TIMER_RING),
    ("Lyrics Quote", &MacIcon::LYRICS_QUOTE),
    ("Speed Arrow Up Down", &MacIcon::SPEED_ARROW_UP_DOWN),
    ("Store Bag", &MacIcon::STORE_BAG),
];

impl MacIcon {
    /// Dynamic Island pill capsule silhouette with active status bar and sensor lens.
    pub const ISLAND_PILL: Icon = Icon {
        name: "mac-island-pill",
        view: 24.0,
        body: r#"<rect x="2.5" y="7.5" width="19.0" height="9.0" rx="4.5" fill="currentColor" opacity="0.18"/><rect x="2.5" y="7.5" width="19.0" height="9.0" rx="4.5" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><rect x="6.2" y="10.8" width="4.8" height="2.4" rx="1.2" fill="currentColor"/><circle cx="16.8" cy="12.0" r="1.6" fill="currentColor"/>"#,
    };

    /// Detach floating pill window out of the main island (`pip.exit` / pop-out style).
    pub const DETACH_FLOAT: Icon = Icon {
        name: "mac-detach-float",
        view: 24.0,
        body: r#"<path d="M11.0 6.0H7.5A4.5 4.5 0 0 0 3.0 10.5v5.0A4.5 4.5 0 0 0 7.5 20.0h6.0a4.5 4.5 0 0 0 4.5-4.5V13.0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M13.0 11.0L20.5 3.5M15.0 3.5h5.5V9.0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Merge floating pill back into the main island (`pip.enter` / dock-back style).
    pub const MERGE_BACK: Icon = Icon {
        name: "mac-merge-back",
        view: 24.0,
        body: r#"<path d="M11.0 6.0H7.5A4.5 4.5 0 0 0 3.0 10.5v5.0A4.5 4.5 0 0 0 7.5 20.0h6.0a4.5 4.5 0 0 0 4.5-4.5V13.0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M20.5 3.5L13.0 11.0M18.5 11.0H13.0V5.5" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Audio waveform equalizer bars (`waveform` style) for Now Playing activity.
    pub const WAVEFORM_MUSIC: Icon = Icon {
        name: "mac-waveform-music",
        view: 24.0,
        body: r#"<path d="M4.0 10.0v4.0M8.0 6.5v11.0M12.0 3.5v17.0M16.0 7.5v9.0M20.0 10.5v3.0" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>"#,
    };

    /// Circular countdown timer ring with crown and hand (`timer` style).
    pub const TIMER_RING: Icon = Icon {
        name: "mac-timer-ring",
        view: 24.0,
        body: r#"<circle cx="12.0" cy="13.2" r="7.6" fill="currentColor" opacity="0.14"/><circle cx="12.0" cy="13.2" r="7.6" fill="none" stroke="currentColor" stroke-width="2.0"/><path d="M10.0 2.6h4.0M12.0 2.6v2.6M12.0 13.2l3.4-3.4" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12.0" cy="13.2" r="1.25" fill="currentColor"/>"#,
    };

    /// Lyrics speech quote bubble with opening quote accent and music lines (`quote.bubble` style).
    pub const LYRICS_QUOTE: Icon = Icon {
        name: "mac-lyrics-quote",
        view: 24.0,
        body: r#"<path d="M5.5 3.8h13.0a3.0 3.0 0 0 1 3.0 3.0v7.8a3.0 3.0 0 0 1-3.0 3.0h-7.8l-4.5 3.2v-3.2H5.5a3.0 3.0 0 0 1-3.0-3.0V6.8a3.0 3.0 0 0 1 3.0-3.0Z" fill="currentColor" opacity="0.14"/><path d="M5.5 3.8h13.0a3.0 3.0 0 0 1 3.0 3.0v7.8a3.0 3.0 0 0 1-3.0 3.0h-7.8l-4.5 3.2v-3.2H5.5a3.0 3.0 0 0 1-3.0-3.0V6.8a3.0 3.0 0 0 1 3.0-3.0Z" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.8 9.2c0-1.1.7-1.8 1.8-1.8M6.8 9.2v1.6M11.4 8.8h6.2M7.2 13.2h10.4" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Up/down network throughput arrows (`arrow.up.arrow.down` style) for live speed telemetry.
    pub const SPEED_ARROW_UP_DOWN: Icon = Icon {
        name: "mac-speed-arrow-up-down",
        view: 24.0,
        body: r#"<path d="M7.5 19.5V4.5M4.0 8.0L7.5 4.5 11.0 8.0M16.5 4.5v15.0M13.0 16.0l3.5 3.5 3.5-3.5" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Plugin workshop store shopping bag (`bag` style).
    pub const STORE_BAG: Icon = Icon {
        name: "mac-store-bag",
        view: 24.0,
        body: r#"<path d="M5.2 8.2h13.6l1.1 10.4a2.2 2.2 0 0 1-2.2 2.4H6.3a2.2 2.2 0 0 1-2.2-2.4L5.2 8.2Z" fill="currentColor" opacity="0.14"/><path d="M5.2 8.2h13.6l1.1 10.4a2.2 2.2 0 0 1-2.2 2.4H6.3a2.2 2.2 0 0 1-2.2-2.4L5.2 8.2Z" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.5 8.2V6.6a3.5 3.5 0 0 1 7.0 0v1.6" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/>"#,
    };
}
