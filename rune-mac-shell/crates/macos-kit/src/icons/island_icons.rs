//! Pure vector SF-Symbols-style Dynamic Island & NanoIsland icons for `macos-kit`.
//!
//! All glyphs share a unified `24×24` canvas (`view: 24.0`), `currentColor` monochrome styling,
//! rounded caps/joins, and zero embedded rasters so they adapt cleanly to Light, Dark, Obsidian,
//! CreamWarm, FloatingCloud, and High-Contrast themes at every DPI scale.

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
    ("Pin Tack", &MacIcon::PIN_TACK),
    ("Shelf Tray", &MacIcon::SHELF_TRAY),
    ("Clipboard Text", &MacIcon::CLIPBOARD_TEXT),
    ("Mail Envelope", &MacIcon::MAIL_ENVELOPE),
    ("Key OTP", &MacIcon::KEY_OTP),
    ("Calendar Day", &MacIcon::CALENDAR_DAY),
    ("Water Drop", &MacIcon::WATER_DROP),
    ("Sparkles AI", &MacIcon::SPARKLES_AI),
    ("CPU Perf", &MacIcon::CPU_PERF),
    ("Headphones BT", &MacIcon::HEADPHONES_BT),
    ("Message Dot", &MacIcon::MESSAGE_DOT),
    ("Shield Privacy", &MacIcon::SHIELD_PRIVACY),
    ("Copy Doc", &MacIcon::COPY_DOC),
    ("Camera Lens", &MacIcon::CAMERA_LENS),
    ("Mic Capsule", &MacIcon::MIC_CAPSULE),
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

    /// Push-pin tack (`pin` style) for "Keep Expanded" & pinned clipboard entries.
    pub const PIN_TACK: Icon = Icon {
        name: "mac-pin-tack",
        view: 24.0,
        body: r#"<path d="M14.5 4.2L19.8 9.5l-2.4 2.4-2.2-.6-3.2 3.2.6 2.6-1.4 1.4-4.2-4.2-3.5 3.5M14.5 4.2l-2.4 2.4.6 2.2-3.2 3.2-2.6-.6-1.4 1.4 4.2 4.2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// File drop shelf tray (`tray.and.arrow.down` style).
    pub const SHELF_TRAY: Icon = Icon {
        name: "mac-shelf-tray",
        view: 24.0,
        body: r#"<path d="M4.0 13.0l1.6-6.2A2.2 2.2 0 0 1 7.7 5.2h8.6a2.2 2.2 0 0 1 2.1 1.6L20.0 13.0v5.0a2.0 2.0 0 0 1-2.0 2.0H6.0a2.0 2.0 0 0 1-2.0-2.0v-5.0Z" fill="currentColor" opacity="0.14"/><path d="M4.0 13.0h4.5l1.5 2.4h4.0l1.5-2.4H20.0M4.0 13.0l1.6-6.2A2.2 2.2 0 0 1 7.7 5.2h8.6a2.2 2.2 0 0 1 2.1 1.6L20.0 13.0v5.0a2.0 2.0 0 0 1-2.0 2.0H6.0a2.0 2.0 0 0 1-2.0-2.0v-5.0Z" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Clipboard document list (`doc.on.clipboard` style).
    pub const CLIPBOARD_TEXT: Icon = Icon {
        name: "mac-clipboard-text",
        view: 24.0,
        body: r#"<rect x="5.2" y="5.0" width="13.6" height="15.8" rx="2.6" fill="currentColor" opacity="0.14"/><rect x="5.2" y="5.0" width="13.6" height="15.8" rx="2.6" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M9.0 3.2h6.0a1.4 1.4 0 0 1 1.4 1.4v1.4H7.6V4.6a1.4 1.4 0 0 1 1.4-1.4ZM8.6 11.0h6.8M8.6 15.0h4.6" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };

    /// Mail envelope (`envelope` style).
    pub const MAIL_ENVELOPE: Icon = Icon {
        name: "mac-mail-envelope",
        view: 24.0,
        body: r#"<rect x="3.2" y="5.5" width="17.6" height="13.0" rx="2.6" fill="currentColor" opacity="0.14"/><rect x="3.2" y="5.5" width="17.6" height="13.0" rx="2.6" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M4.2 7.2L12.0 12.8l7.8-5.6" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Security OTP key (`key` style).
    pub const KEY_OTP: Icon = Icon {
        name: "mac-key-otp",
        view: 24.0,
        body: r#"<circle cx="8.2" cy="12.0" r="4.0" fill="currentColor" opacity="0.16"/><circle cx="8.2" cy="12.0" r="4.0" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M12.2 12.0h8.4M17.4 12.0v3.0M20.4 12.0v2.2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };

    /// Calendar day sheet (`calendar` style).
    pub const CALENDAR_DAY: Icon = Icon {
        name: "mac-calendar-day",
        view: 24.0,
        body: r#"<rect x="3.6" y="5.0" width="16.8" height="15.4" rx="3.0" fill="currentColor" opacity="0.14"/><rect x="3.6" y="5.0" width="16.8" height="15.4" rx="3.0" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M3.6 9.6h16.8M8.2 3.0v3.2M15.8 3.0v3.2M8.4 14.0h2.4M13.2 14.0h2.4" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };

    /// Hydration water drop (`drop` style).
    pub const WATER_DROP: Icon = Icon {
        name: "mac-water-drop",
        view: 24.0,
        body: r#"<path d="M12.0 3.2C9.2 7.2 5.6 10.8 5.6 14.6a6.4 6.4 0 0 0 12.8 0c0-3.8-3.6-7.4-6.4-11.4Z" fill="currentColor" opacity="0.18"/><path d="M12.0 3.2C9.2 7.2 5.6 10.8 5.6 14.6a6.4 6.4 0 0 0 12.8 0c0-3.8-3.6-7.4-6.4-11.4Z" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round"/>"#,
    };

    /// AI quota sparkles (`sparkles` style).
    pub const SPARKLES_AI: Icon = Icon {
        name: "mac-sparkles-ai",
        view: 24.0,
        body: r#"<path d="M12.0 3.0l2.1 5.9L20.0 11.0l-5.9 2.1L12.0 19.0l-2.1-5.9L4.0 11.0l5.9-2.1L12.0 3.0Z" fill="currentColor" opacity="0.18"/><path d="M12.0 3.0l2.1 5.9L20.0 11.0l-5.9 2.1L12.0 19.0l-2.1-5.9L4.0 11.0l5.9-2.1L12.0 3.0ZM18.4 4.2v3.2M16.8 5.8h3.2" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// System performance chip (`cpu` style).
    pub const CPU_PERF: Icon = Icon {
        name: "mac-cpu-perf",
        view: 24.0,
        body: r#"<rect x="6.5" y="6.5" width="11.0" height="11.0" rx="2.4" fill="currentColor" opacity="0.16"/><rect x="6.5" y="6.5" width="11.0" height="11.0" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M9.5 3.2v3.3M14.5 3.2v3.3M9.5 17.5v3.3M14.5 17.5v3.3M3.2 9.5h3.3M3.2 14.5h3.3M17.5 9.5h3.3M17.5 14.5h3.3" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };

    /// Wireless headphones (`headphones` style).
    pub const HEADPHONES_BT: Icon = Icon {
        name: "mac-headphones-bt",
        view: 24.0,
        body: r#"<path d="M4.2 14.0v-2.0a7.8 7.8 0 0 1 15.6 0v2.0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/><rect x="3.5" y="13.2" width="3.8" height="6.4" rx="1.8" fill="currentColor" opacity="0.22" stroke="currentColor" stroke-width="1.8"/><rect x="16.7" y="13.2" width="3.8" height="6.4" rx="1.8" fill="currentColor" opacity="0.22" stroke="currentColor" stroke-width="1.8"/>"#,
    };

    /// IM chat bubble with unread badge (`message.badge` style).
    pub const MESSAGE_DOT: Icon = Icon {
        name: "mac-message-dot",
        view: 24.0,
        body: r#"<path d="M5.2 5.2h11.0a3.0 3.0 0 0 1 3.0 3.0v6.6a3.0 3.0 0 0 1-3.0 3.0H9.4l-4.2 3.0v-3.0H5.2a2.6 2.6 0 0 1-2.6-2.6V8.2a3.0 3.0 0 0 1 2.6-3.0Z" fill="currentColor" opacity="0.14"/><path d="M14.2 5.2H5.6a3.0 3.0 0 0 0-3.0 3.0v6.6a3.0 3.0 0 0 0 3.0 3.0h.4v3.0l4.2-3.0h6.0a3.0 3.0 0 0 0 3.0-3.0v-3.6" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="18.6" cy="5.8" r="2.6" fill="currentColor"/>"#,
    };

    /// Copy document (`doc.on.doc` style).
    pub const COPY_DOC: Icon = Icon {
        name: "mac-copy-doc",
        view: 24.0,
        body: r#"<rect x="8.6" y="7.4" width="10.4" height="12.8" rx="2.2" fill="currentColor" opacity="0.14" stroke="currentColor" stroke-width="1.9"/><path d="M15.4 7.4V5.6a2.0 2.0 0 0 0-2.0-2.0H6.6a2.0 2.0 0 0 0-2.0 2.0v10.0a2.0 2.0 0 0 0 2.0 2.0h2.0" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };

    /// Webcam lens (`video` style) for privacy indicator.
    pub const CAMERA_LENS: Icon = Icon {
        name: "mac-camera-lens",
        view: 24.0,
        body: r#"<rect x="3.2" y="6.8" width="12.4" height="10.4" rx="2.4" fill="currentColor" opacity="0.16" stroke="currentColor" stroke-width="1.9"/><path d="M15.6 10.2l5.0-2.8v9.2l-5.0-2.8" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round"/>"#,
    };

    /// Microphone capsule (`mic` style) for privacy indicator.
    pub const MIC_CAPSULE: Icon = Icon {
        name: "mac-mic-capsule",
        view: 24.0,
        body: r#"<rect x="8.8" y="3.5" width="6.4" height="10.4" rx="3.2" fill="currentColor" opacity="0.18" stroke="currentColor" stroke-width="1.9"/><path d="M6.2 11.4a5.8 5.8 0 0 0 11.6 0M12.0 17.2v3.4M9.0 20.6h6.0" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
    };
}
