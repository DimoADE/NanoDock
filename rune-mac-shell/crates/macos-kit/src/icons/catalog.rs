//! Pure vector SF-Symbols-style `MacIcon` catalog (105 icons: 52 core + 19 NanoFiles + 19
//! NanoShot glyphs defined in `shot_icons` + 11 NanoMonitor telemetry glyphs + 4 NanoSearch
//! query/status glyphs, all registered in `MacIcon::ALL`).

use rune::Icon;

/// Pure vector SF-Symbols-style icon catalog for `macos-kit`.
pub struct MacIcon;

impl MacIcon {
    pub const APPLE: Icon = Icon {
        name: "mac-apple",
        view: 16.0,
        body: r#"<path d="M10.45 4.45c.58-.72.97-1.7.86-2.7-.84.04-1.88.57-2.48 1.28-.53.62-1.01 1.63-.88 2.6.94.07 1.91-.47 2.5-1.18z" fill="currentColor"/><path d="M12.66 8.48c-.02-1.66 1.36-2.46 1.42-2.5-.78-1.14-1.99-1.29-2.41-1.31-1.02-.11-2.01.61-2.53.61-.53 0-1.33-.6-2.19-.58-1.12.02-2.16.66-2.74 1.67-1.18 2.04-.3 5.06.84 6.71.56.81 1.22 1.72 2.09 1.69.84-.03 1.16-.54 2.18-.54 1.01 0 1.31.54 2.19.52.91-.02 1.48-.82 2.03-1.64.65-.94.91-1.86.93-1.91-.02-.01-1.79-.69-1.81-2.72z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 Checkbox checkmark (variable-width round-cap filled bezier,
    /// `vectors/track-2/glyphs_checkboxes.svg`).
    pub const CHECKMARK: Icon = Icon {
        name: "mac-checkmark",
        view: 16.0,
        body: r#"<path d="M6.874 13.135C7.299 13.135 7.621 12.974 7.839 12.64L13.123 4.546C13.284 4.293 13.353 4.074 13.353 3.855C13.353 3.28 12.917 2.865 12.319 2.865C11.917 2.865 11.676 3.015 11.423 3.395L6.84 10.659L4.496 7.724C4.267 7.447 4.025 7.321 3.681 7.321C3.083 7.321 2.647 7.747 2.647 8.334C2.647 8.587 2.727 8.817 2.945 9.071L5.909 12.686C6.162 12.997 6.461 13.135 6.863 13.135L6.874 13.135Z" fill="currentColor"/>"#,
    };

    pub const CHECKMARK_CIRCLE: Icon = Icon {
        name: "mac-checkmark-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M5.4 8.2l1.8 1.8 3.6-3.9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const MINUS: Icon = Icon {
        name: "mac-minus",
        view: 16.0,
        body: r#"<path d="M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
    };

    pub const PLUS: Icon = Icon {
        name: "mac-plus",
        view: 16.0,
        body: r#"<path d="M8 3.2v9.6M3.2 8h9.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
    };

    pub const XMARK: Icon = Icon {
        name: "mac-xmark",
        view: 16.0,
        body: r#"<path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round"/>"#,
    };

    /// Official macOS 27 Search clear glyph (`U+100061`, filled circle with cut-out X,
    /// `vectors/track-4/search_clear_button.svg`).
    pub const XMARK_CIRCLE_FILL: Icon = Icon {
        name: "mac-xmark-circle-fill",
        view: 16.0,
        body: r#"<path d="M8 14.557C4.382 14.557 1.443 11.618 1.443 8C1.443 4.382 4.382 1.443 8 1.443C11.618 1.443 14.557 4.382 14.557 8C14.557 11.618 11.618 14.557 8 14.557ZM5.918 10.691C6.089 10.691 6.235 10.628 6.356 10.514L8 8.857L9.657 10.514C9.765 10.628 9.917 10.691 10.088 10.691C10.425 10.691 10.691 10.425 10.691 10.082C10.691 9.923 10.628 9.777 10.514 9.663L8.857 8.006L10.52 6.343C10.641 6.223 10.691 6.083 10.691 5.924C10.691 5.588 10.431 5.328 10.101 5.328C9.93 5.328 9.796 5.385 9.676 5.505L8 7.168L6.337 5.512C6.223 5.397 6.089 5.34 5.918 5.34C5.581 5.34 5.321 5.594 5.321 5.931C5.321 6.089 5.385 6.235 5.499 6.35L7.156 8.006L5.499 9.669C5.385 9.784 5.321 9.93 5.321 10.082C5.321 10.425 5.581 10.691 5.918 10.691Z" fill="currentColor" fill-rule="evenodd"/>"#,
    };

    /// Official macOS 27 SF Symbol `chevron.left` (`U+100189`, filled bezier outline).
    pub const CHEVRON_LEFT: Icon = Icon {
        name: "mac-chevron-left",
        view: 16.0,
        body: r#"<path d="M4.847 8C4.847 7.857 4.876 7.723 4.934 7.6C4.988 7.48 5.076 7.362 5.195 7.246L9.575 2.953C9.753 2.775 9.969 2.686 10.225 2.686C10.391 2.686 10.546 2.729 10.689 2.814C10.832 2.895 10.946 3.006 11.031 3.145C11.112 3.284 11.153 3.439 11.153 3.609C11.153 3.864 11.054 4.092 10.857 4.293L7.034 8.006L10.857 11.712C11.054 11.906 11.153 12.132 11.153 12.391C11.153 12.561 11.112 12.716 11.031 12.855C10.946 12.994 10.832 13.105 10.689 13.186C10.546 13.271 10.391 13.313 10.225 13.313C9.969 13.313 9.753 13.226 9.575 13.052L5.195 8.76C5.076 8.644 4.988 8.524 4.934 8.4C4.88 8.28 4.851 8.147 4.847 8Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 SF Symbol `chevron.right` (`U+10018A`, filled bezier outline,
    /// `vectors/track-5/list_disclosure_unselected.svg`).
    pub const CHEVRON_RIGHT: Icon = Icon {
        name: "mac-chevron-right",
        view: 16.0,
        body: r#"<path d="M11.153 8C11.153 8.143 11.124 8.277 11.066 8.4C11.012 8.52 10.924 8.638 10.805 8.754L6.425 13.047C6.247 13.225 6.031 13.314 5.775 13.314C5.609 13.314 5.454 13.271 5.311 13.186C5.168 13.105 5.054 12.994 4.969 12.855C4.888 12.716 4.847 12.561 4.847 12.391C4.847 12.136 4.946 11.908 5.143 11.707L8.966 7.994L5.143 4.288C4.946 4.094 4.847 3.868 4.847 3.609C4.847 3.439 4.888 3.284 4.969 3.145C5.054 3.006 5.168 2.895 5.311 2.814C5.454 2.729 5.609 2.687 5.775 2.687C6.031 2.687 6.247 2.774 6.425 2.948L10.805 7.24C10.924 7.356 11.012 7.476 11.066 7.6C11.12 7.72 11.149 7.853 11.153 8Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 SF Symbol `chevron.up` (`U+100187`, filled bezier outline).
    pub const CHEVRON_UP: Icon = Icon {
        name: "mac-chevron-up",
        view: 16.0,
        body: r#"<path d="M7.994 4.847C8.273 4.847 8.528 4.961 8.76 5.19L13.052 9.581C13.138 9.67 13.203 9.766 13.25 9.871C13.292 9.979 13.314 10.095 13.314 10.219C13.314 10.393 13.273 10.549 13.192 10.689C13.107 10.832 12.994 10.944 12.855 11.025C12.716 11.11 12.561 11.153 12.391 11.153C12.132 11.153 11.904 11.054 11.707 10.857L7.756 6.791L8.226 6.791L4.287 10.857C4.09 11.054 3.864 11.153 3.609 11.153C3.439 11.153 3.284 11.11 3.145 11.025C3.006 10.944 2.895 10.832 2.814 10.689C2.729 10.549 2.686 10.393 2.686 10.219C2.686 9.967 2.773 9.755 2.948 9.581L7.234 5.19C7.35 5.074 7.47 4.988 7.594 4.934C7.718 4.88 7.851 4.851 7.994 4.847Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 SF Symbol `chevron.down` (`U+100188`, filled bezier outline,
    /// `vectors/track-5/list_disclosure_unselected.svg`).
    pub const CHEVRON_DOWN: Icon = Icon {
        name: "mac-chevron-down",
        view: 16.0,
        body: r#"<path d="M8.006 11.153C7.727 11.153 7.472 11.039 7.24 10.81L2.948 6.419C2.862 6.33 2.797 6.234 2.75 6.129C2.708 6.021 2.686 5.905 2.686 5.781C2.686 5.607 2.727 5.451 2.808 5.311C2.893 5.168 3.006 5.056 3.145 4.975C3.284 4.89 3.439 4.847 3.609 4.847C3.868 4.847 4.096 4.946 4.293 5.143L8.244 9.209L7.774 9.209L11.713 5.143C11.91 4.946 12.136 4.847 12.391 4.847C12.561 4.847 12.716 4.89 12.855 4.975C12.994 5.056 13.105 5.168 13.186 5.311C13.271 5.451 13.314 5.607 13.314 5.781C13.314 6.033 13.227 6.245 13.052 6.419L8.766 10.81C8.65 10.926 8.53 11.012 8.406 11.066C8.282 11.12 8.149 11.149 8.006 11.153Z" fill="currentColor"/>"#,
    };

    pub const CHEVRON_UP_DOWN: Icon = Icon {
        name: "mac-chevron-up-down",
        view: 16.0,
        body: r#"<path d="M5 6.2L8 3.2l3 3M5 9.8L8 12.8l3-3" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Official macOS 27 Search magnifying glass (`U+1002AB`, solid-outline path,
    /// `vectors/track-4/search_magnifying_glass.svg`).
    pub const SEARCH: Icon = Icon {
        name: "mac-search",
        view: 16.0,
        body: r#"<path d="M1.735 6.845C1.735 3.995 4.052 1.678 6.902 1.678C9.752 1.678 12.069 3.995 12.069 6.845C12.069 7.956 11.707 8.984 11.104 9.815L14.005 12.723C14.176 12.9 14.265 13.135 14.265 13.389C14.265 13.916 13.878 14.322 13.338 14.322C13.091 14.322 12.843 14.24 12.665 14.056L9.746 11.136C8.933 11.688 7.962 12.012 6.902 12.012C4.052 12.012 1.735 9.695 1.735 6.845ZM3.055 6.845C3.055 8.971 4.775 10.691 6.902 10.691C9.028 10.691 10.748 8.971 10.748 6.845C10.748 4.718 9.028 2.998 6.902 2.998C4.775 2.998 3.055 4.718 3.055 6.845Z" fill="currentColor" fill-rule="evenodd"/>"#,
    };

    pub const SLIDERS_HORIZONTAL: Icon = Icon {
        name: "mac-sliders-horizontal",
        view: 16.0,
        body: r#"<rect x="2.1" y="3.2" width="11.8" height="4.2" rx="2.1" fill="none" stroke="currentColor" stroke-width="1.35"/><circle cx="5.2" cy="5.3" r="1.45" fill="currentColor"/><rect x="2.1" y="8.8" width="11.8" height="4.2" rx="2.1" fill="currentColor" opacity="0.22"/><rect x="2.1" y="8.8" width="11.8" height="4.2" rx="2.1" fill="none" stroke="currentColor" stroke-width="1.35"/><circle cx="10.8" cy="10.9" r="1.45" fill="currentColor"/>"#,
    };

    pub const GEAR: Icon = Icon {
        name: "mac-gear",
        view: 16.0,
        body: r#"<path d="M6.9 2.1h2.2l.4 1.6c.4.15.8.35 1.15.6l1.55-.55 1.1 1.9-1.2 1.05c.06.42.06.88 0 1.3l1.2 1.05-1.1 1.9-1.55-.55c-.35.25-.75.45-1.15.6l-.4 1.6H6.9l-.4-1.6a4.4 4.4 0 0 1-1.15-.6l-1.55.55-1.1-1.9 1.2-1.05a4.5 4.5 0 0 1 0-1.3L2.7 5.65l1.1-1.9 1.55.55c.35-.25.75-.45 1.15-.6l.4-1.6z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/><circle cx="8" cy="7.35" r="1.95" fill="none" stroke="currentColor" stroke-width="1.35"/>"#,
    };

    pub const BELL: Icon = Icon {
        name: "mac-bell",
        view: 16.0,
        body: r#"<path d="M8 2.2v1M4.3 10.6V7a3.7 3.7 0 0 1 7.4 0v3.6c0 .6.4 1.1.95 1.35H3.35c.55-.25.95-.75.95-1.35z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.5 12.6a1.55 1.55 0 0 0 3 0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    /// Mathematically centered 2-arc crescent (`moon.fill`) on a unified `24×24` canvas
    /// (exact bounding box `[3.54, 20.46] × [3.54, 20.46]`, center `(12.00, 12.00)`).
    pub const MOON: Icon = Icon {
        name: "mac-moon",
        view: 24.0,
        body: r#"<path d="M10.89 3.54A8.5 8.5 0 1 0 20.46 13.11A6.9 6.9 0 0 1 10.89 3.54Z" fill="currentColor"/>"#,
    };

    /// Mathematically centered 8-ray sun (`sun.max`) on a unified `24×24` canvas
    /// (exact stroked bounding box `[3.00, 21.00] × [3.00, 21.00]`, center `(12.00, 12.00)`).
    pub const SUN: Icon = Icon {
        name: "mac-sun",
        view: 24.0,
        body: r#"<circle cx="12" cy="12" r="3.8" fill="currentColor" opacity="0.22"/><circle cx="12" cy="12" r="3.8" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="M12 3.9v2.0M12 18.1v2.0M3.9 12h2.0M18.1 12h2.0M6.27 6.27l1.42 1.42M16.31 16.31l1.42 1.42M17.73 6.27l-1.42 1.42M7.69 16.31l-1.42 1.42" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
    };

    pub const WIFI: Icon = Icon {
        name: "mac-wifi",
        view: 16.0,
        body: r#"<path d="M1.9 6.0a8.6 8.6 0 0 1 12.2 0M4.3 8.5a5.2 5.2 0 0 1 7.4 0M6.6 10.9a2.0 2.0 0 0 1 2.8 0" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="8" cy="13.0" r="1.15" fill="currentColor"/>"#,
    };

    pub const BLUETOOTH: Icon = Icon {
        name: "mac-bluetooth",
        view: 16.0,
        body: r#"<path d="M4.8 5.1l6.4 5.8-3.2 2.7V2.4l3.2 2.7-6.4 5.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const LOCK: Icon = Icon {
        name: "mac-lock",
        view: 16.0,
        body: r#"<rect x="3.5" y="7.2" width="9" height="6.3" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M5.4 7.2V5.3a2.6 2.6 0 0 1 5.2 0v1.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
    };

    pub const UNLOCK: Icon = Icon {
        name: "mac-unlock",
        view: 16.0,
        body: r#"<rect x="3.5" y="7.2" width="9" height="6.3" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M5.4 7.2V5.3a2.6 2.6 0 0 1 5.1-.7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
    };

    pub const EYE: Icon = Icon {
        name: "mac-eye",
        view: 16.0,
        body: r#"<path d="M1.6 8c1.4-2.5 3.7-3.9 6.4-3.9S13 5.5 14.4 8c-1.4 2.5-3.7 3.9-6.4 3.9S3 10.5 1.6 8z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/><circle cx="8" cy="8" r="1.95" fill="currentColor"/>"#,
    };

    pub const EYE_SLASH: Icon = Icon {
        name: "mac-eye-slash",
        view: 16.0,
        body: r#"<path d="M2.2 8c1.3-2.3 3.4-3.6 5.8-3.6 1.1 0 2.1.3 3 .8M13.8 8c-1.3 2.3-3.4 3.6-5.8 3.6-1.1 0-2.1-.3-3-.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M2.5 13.5L13.5 2.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };

    pub const FOLDER: Icon = Icon {
        name: "mac-folder",
        view: 16.0,
        body: r#"<path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.7l1.3 1.5h5A1.5 1.5 0 0 1 14 6v5.5A1.5 1.5 0 0 1 12.5 13h-9A1.5 1.5 0 0 1 2 11.5v-7z" fill="currentColor" opacity="0.24"/><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.7l1.3 1.5h5A1.5 1.5 0 0 1 14 6v5.5A1.5 1.5 0 0 1 12.5 13h-9A1.5 1.5 0 0 1 2 11.5v-7z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/>"#,
    };

    pub const DOC: Icon = Icon {
        name: "mac-doc",
        view: 16.0,
        body: r#"<path d="M4.2 2.2h4.7l3.3 3.3v8.1a1.2 1.2 0 0 1-1.2 1.2H4.2A1.2 1.2 0 0 1 3 13.6V3.4a1.2 1.2 0 0 1 1.2-1.2z" fill="currentColor" opacity="0.16"/><path d="M4.2 2.2h4.7l3.3 3.3v8.1a1.2 1.2 0 0 1-1.2 1.2H4.2A1.2 1.2 0 0 1 3 13.6V3.4a1.2 1.2 0 0 1 1.2-1.2z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/><path d="M8.9 2.2v3.3h3.3M5.4 8.2h4.6M5.4 10.8h3.4" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const TRASH: Icon = Icon {
        name: "mac-trash",
        view: 16.0,
        body: r#"<path d="M3.2 4.4h9.6M6 4.4V3.1a.8.8 0 0 1 .8-.8h2.4a.8.8 0 0 1 .8.8v1.3M4.4 4.4l.6 8.3a1 1 0 0 0 1 .9h4a1 1 0 0 0 1-.9l.6-8.3" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const SHARE: Icon = Icon {
        name: "mac-share",
        view: 16.0,
        body: r#"<path d="M8 2.4v7.4M5.3 5L8 2.3 10.7 5M3.5 8.6v4a1.2 1.2 0 0 0 1.2 1.2h6.6a1.2 1.2 0 0 0 1.2-1.2v-4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const REFRESH: Icon = Icon {
        name: "mac-refresh",
        view: 16.0,
        body: r#"<path d="M12.8 6.4A5 5 0 1 0 13 9.2" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M10.4 6.5h2.7V3.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const INFO_CIRCLE: Icon = Icon {
        name: "mac-info-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 7.4v3.8" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="8" cy="5.1" r="0.9" fill="currentColor"/>"#,
    };

    pub const EXCLAMATION_TRIANGLE: Icon = Icon {
        name: "mac-exclamation-triangle",
        view: 16.0,
        body: r#"<path d="M6.9 2.7L1.9 11.7a1.25 1.25 0 0 0 1.1 1.85h10a1.25 1.25 0 0 0 1.1-1.85L9.1 2.7a1.25 1.25 0 0 0-2.2 0z" fill="currentColor" opacity="0.16"/><path d="M6.9 2.7L1.9 11.7a1.25 1.25 0 0 0 1.1 1.85h10a1.25 1.25 0 0 0 1.1-1.85L9.1 2.7a1.25 1.25 0 0 0-2.2 0z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/><path d="M8 5.9v3.2" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><circle cx="8" cy="11.2" r="0.95" fill="currentColor"/>"#,
    };

    pub const STAR: Icon = Icon {
        name: "mac-star",
        view: 16.0,
        body: r#"<path d="M8 2.1l1.85 3.75 4.15.6-3 2.92.71 4.13L8 11.55l-3.71 1.95.71-4.13-3-2.92 4.15-.6L8 2.1z" fill="currentColor" opacity="0.22"/><path d="M8 2.1l1.85 3.75 4.15.6-3 2.92.71 4.13L8 11.55l-3.71 1.95.71-4.13-3-2.92 4.15-.6L8 2.1z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
    };

    pub const HEART: Icon = Icon {
        name: "mac-heart",
        view: 16.0,
        body: r#"<path d="M8 13.5s-5.3-3.35-5.3-7A3.05 3.05 0 0 1 8 4.65a3.05 3.05 0 0 1 5.3 1.85c0 3.65-5.3 7-5.3 7z" fill="currentColor" opacity="0.22"/><path d="M8 13.5s-5.3-3.35-5.3-7A3.05 3.05 0 0 1 8 4.65a3.05 3.05 0 0 1 5.3 1.85c0 3.65-5.3 7-5.3 7z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
    };

    pub const PLAY: Icon = Icon {
        name: "mac-play",
        view: 16.0,
        body: r#"<path d="M4.6 3.0l8.4 5.0-8.4 5.0V3.0z" fill="currentColor"/>"#,
    };

    pub const PAUSE: Icon = Icon {
        name: "mac-pause",
        view: 16.0,
        body: r#"<rect x="4.0" y="3.0" width="2.8" height="10.0" rx="0.8" fill="currentColor"/><rect x="9.2" y="3.0" width="2.8" height="10.0" rx="0.8" fill="currentColor"/>"#,
    };

    /// Solid double-left skip-previous transport glyph (`backward.fill`).
    pub const BACKWARD_FILL: Icon = Icon {
        name: "mac-backward-fill",
        view: 16.0,
        body: r#"<path d="M8.1 3.7a.55.55 0 0 0-.86-.45L1.55 7.55a.55.55 0 0 0 0 .9l5.69 4.3a.55.55 0 0 0 .86-.45V8.65l5.44 4.1a.55.55 0 0 0 .86-.45V3.7a.55.55 0 0 0-.86-.45L8.1 7.35V3.7z" fill="currentColor"/>"#,
    };

    /// Solid double-right skip-next transport glyph (`forward.fill`).
    pub const FORWARD_FILL: Icon = Icon {
        name: "mac-forward-fill",
        view: 16.0,
        body: r#"<path d="M7.9 3.7a.55.55 0 0 1 .86-.45l5.69 4.3a.55.55 0 0 1 0 .9l-5.69 4.3a.55.55 0 0 1-.86-.45V8.65l-5.44 4.1a.55.55 0 0 1-.86-.45V3.7a.55.55 0 0 1 .86-.45L7.9 7.35V3.7z" fill="currentColor"/>"#,
    };

    pub const SPEAKER_WAVE: Icon = Icon {
        name: "mac-speaker-wave",
        view: 16.0,
        body: r#"<path d="M2.4 6.1h2.5l3.5-2.9v9.6L4.9 9.9H2.4a.8.8 0 0 1-.8-.8V6.9a.8.8 0 0 1 .8-.8z" fill="currentColor"/><path d="M10.8 5.4a3.7 3.7 0 0 1 0 5.2M12.9 3.6a6.2 6.2 0 0 1 0 8.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    pub const SPEAKER_SLASH: Icon = Icon {
        name: "mac-speaker-slash",
        view: 16.0,
        body: r#"<path d="M2.4 6.1h2.5l3.5-2.9v9.6L4.9 9.9H2.4a.8.8 0 0 1-.8-.8V6.9a.8.8 0 0 1 .8-.8z" fill="currentColor"/><path d="M10.7 5.7l3.6 4.6M14.3 5.7l-3.6 4.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };

    pub const SIDEBAR_LEFT: Icon = Icon {
        name: "mac-sidebar-left",
        view: 16.0,
        body: r#"<rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M6.2 2.8v10.4M3.6 5.5h1.2M3.6 7.8h1.2M3.6 10.1h1.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    pub const SPARKLES: Icon = Icon {
        name: "mac-sparkles",
        view: 16.0,
        body: r#"<path d="M7.0 2.0l1.15 3.35L11.5 6.5 8.15 7.65 7.0 11.0 5.85 7.65 2.5 6.5l3.35-1.15L7.0 2.0z" fill="currentColor"/><path d="M12.1 9.1l.65 1.75 1.75.65-1.75.65-.65 1.75-.65-1.75-1.75-.65 1.75-.65.65-1.75z" fill="currentColor"/>"#,
    };

    pub const COMMAND: Icon = Icon {
        name: "mac-command",
        view: 16.0,
        body: r#"<path d="M5.7 5.7V4a1.7 1.7 0 1 0-1.7 1.7h1.7zm4.6 0V4A1.7 1.7 0 1 1 12 5.7h-1.7zM5.7 10.3V12A1.7 1.7 0 1 1 4 10.3h1.7zm4.6 0V12A1.7 1.7 0 1 0 12 10.3h-1.7zM5.7 5.7h4.6v4.6H5.7V5.7z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/>"#,
    };

    pub const OPTION: Icon = Icon {
        name: "mac-option",
        view: 16.0,
        body: r#"<path d="M2.2 4.4h3.3l4.6 7.2h3.7M9.6 4.4h4.2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const SHIFT: Icon = Icon {
        name: "mac-shift",
        view: 16.0,
        body: r#"<path d="M8 2.4L2.6 8.3h3.1v5.1h4.6V8.3h3.1L8 2.4z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/>"#,
    };

    pub const CONTROL: Icon = Icon {
        name: "mac-control",
        view: 16.0,
        body: r#"<path d="M3.4 9.9L8 4.7l4.6 5.2" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    pub const DELETE_LEFT: Icon = Icon {
        name: "mac-delete-left",
        view: 16.0,
        body: r#"<path d="M5.5 3.6h7.2a1.3 1.3 0 0 1 1.3 1.3v6.2a1.3 1.3 0 0 1-1.3 1.3H5.5L2.0 8l3.5-4.4z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linejoin="round"/><path d="M7.6 6.2l3.4 3.6M11.0 6.2L7.6 9.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    pub const RETURN_KEY: Icon = Icon {
        name: "mac-return",
        view: 16.0,
        body: r#"<path d="M12.6 4v4.4a1.2 1.2 0 0 1-1.2 1.2H3.6M6 6.8L3.3 9.6 6 12.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Official macOS 27 List/Outline collapsed disclosure triangle (`U+10018A`,
    /// `vectors/track-5/list_disclosure_unselected.svg`).
    pub const LIST_DISCLOSURE_RIGHT: Icon = Icon {
        name: "mac-list-disclosure-right",
        view: 16.0,
        body: r#"<path d="M10.866 8C10.866 8.13 10.84 8.251 10.787 8.364C10.738 8.473 10.659 8.58 10.55 8.686L6.568 12.588C6.407 12.75 6.21 12.83 5.978 12.83C5.826 12.83 5.686 12.792 5.556 12.715C5.426 12.641 5.322 12.54 5.245 12.414C5.171 12.287 5.134 12.147 5.134 11.992C5.134 11.76 5.223 11.553 5.403 11.37L8.878 7.995L5.403 4.625C5.223 4.449 5.134 4.244 5.134 4.008C5.134 3.853 5.171 3.713 5.245 3.586C5.322 3.46 5.426 3.359 5.556 3.286C5.686 3.208 5.826 3.17 5.978 3.17C6.21 3.17 6.407 3.249 6.568 3.407L10.55 7.309C10.659 7.415 10.738 7.524 10.787 7.636C10.836 7.745 10.863 7.866 10.866 8Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 List/Outline expanded disclosure triangle (`U+100188`,
    /// `vectors/track-5/list_disclosure_unselected.svg`).
    pub const LIST_DISCLOSURE_DOWN: Icon = Icon {
        name: "mac-list-disclosure-down",
        view: 16.0,
        body: r#"<path d="M8.005 10.866C7.752 10.866 7.52 10.762 7.309 10.555L3.407 6.563C3.329 6.482 3.27 6.394 3.227 6.299C3.189 6.201 3.17 6.095 3.17 5.983C3.17 5.825 3.206 5.682 3.28 5.556C3.358 5.426 3.46 5.324 3.586 5.25C3.713 5.173 3.853 5.134 4.008 5.134C4.244 5.134 4.451 5.224 4.63 5.403L8.222 9.099L7.794 9.099L11.375 5.403C11.554 5.224 11.76 5.134 11.992 5.134C12.147 5.134 12.287 5.173 12.414 5.25C12.54 5.324 12.641 5.426 12.714 5.556C12.792 5.682 12.83 5.825 12.83 5.983C12.83 6.211 12.751 6.405 12.593 6.563L8.696 10.555C8.591 10.66 8.482 10.738 8.369 10.787C8.257 10.836 8.135 10.863 8.005 10.866Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 Table header sort ascending indicator (`U+100187`,
    /// `vectors/track-5/list_sort_indicator.svg`).
    pub const LIST_SORT_ASC: Icon = Icon {
        name: "mac-list-sort-asc",
        view: 16.0,
        body: r#"<path d="M2.945 9.842L7.46 5.221C7.614 5.058 7.794 4.977 8 4.977C8.103 4.981 8.2 5.005 8.291 5.049C8.382 5.088 8.465 5.145 8.54 5.221L13.055 9.842C13.189 9.973 13.256 10.135 13.256 10.329C13.256 10.459 13.225 10.576 13.161 10.679C13.102 10.781 13.021 10.865 12.918 10.928C12.815 10.991 12.699 11.023 12.568 11.023C12.37 11.023 12.204 10.952 12.07 10.809L7.715 6.348L8.291 6.348L3.93 10.809C3.8 10.952 3.634 11.023 3.432 11.023C3.301 11.023 3.185 10.991 3.082 10.928C2.979 10.865 2.896 10.781 2.833 10.679C2.773 10.576 2.744 10.459 2.744 10.329C2.744 10.234 2.76 10.145 2.791 10.062C2.827 9.979 2.878 9.905 2.945 9.842Z" fill="currentColor"/>"#,
    };

    /// Official macOS 27 Table header sort descending indicator (`U+100188`,
    /// `vectors/track-5/list_sort_indicator.svg`).
    pub const LIST_SORT_DESC: Icon = Icon {
        name: "mac-list-sort-desc",
        view: 16.0,
        body: r#"<path d="M8 11.02C7.802 11.02 7.622 10.941 7.46 10.782L2.945 6.161C2.878 6.098 2.827 6.026 2.791 5.947C2.76 5.864 2.744 5.775 2.744 5.68C2.744 5.55 2.773 5.431 2.833 5.324C2.896 5.218 2.979 5.135 3.082 5.075C3.185 5.012 3.301 4.98 3.432 4.98C3.622 4.98 3.788 5.052 3.93 5.194L8.291 9.661L7.715 9.661L12.07 5.194C12.212 5.052 12.378 4.98 12.568 4.98C12.699 4.98 12.815 5.012 12.918 5.075C13.021 5.135 13.102 5.218 13.161 5.324C13.225 5.431 13.256 5.55 13.256 5.68C13.256 5.866 13.189 6.026 13.055 6.161L8.54 10.782C8.465 10.862 8.382 10.921 8.291 10.96C8.2 11 8.103 11.02 8 11.02Z" fill="currentColor"/>"#,
    };

    /// Pure vector rounded capsule push-button icon (SF `capsule.inset.filled` style) for Buttons nav.
    pub const BUTTON_CAPSULE: Icon = Icon {
        name: "mac-button-capsule",
        view: 16.0,
        body: r#"<rect x="1.8" y="4.2" width="12.4" height="7.6" rx="3.8" fill="currentColor" opacity="0.22"/><rect x="1.8" y="4.2" width="12.4" height="7.6" rx="3.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M5.4 8h5.2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };

    /// Pure vector rounded text-field + I-beam cursor icon (SF `character.textbox` style) for Inputs nav.
    pub const TEXT_CURSOR_FIELD: Icon = Icon {
        name: "mac-text-cursor-field",
        view: 16.0,
        body: r#"<rect x="1.8" y="3.8" width="12.4" height="8.4" rx="2.4" fill="currentColor" opacity="0.14"/><rect x="1.8" y="3.8" width="12.4" height="8.4" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M5.4 5.7v4.6M4.3 5.7h2.2M4.3 10.3h2.2M8.4 8h3.4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
    };

    /// Pure vector optical prism / ray icon for the Optical & Physics Lab nav entry.
    pub const OPTICAL_LENS: Icon = Icon {
        name: "mac-optical-lens",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.6" fill="currentColor" opacity="0.14"/><circle cx="8" cy="8" r="5.6" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M5.2 6.0a3.5 3.5 0 0 1 4.8-1.0M10.8 10.0a3.5 3.5 0 0 1-4.8 1.0" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Terminal prompt (`>_`) icon for launching a shell in the current directory.
    pub const TERMINAL: Icon = Icon {
        name: "mac-terminal",
        view: 16.0,
        body: r#"<rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="currentColor" opacity="0.14"/><rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M4.6 6.2L6.9 8.1L4.6 10.0M8.2 10.0h3.1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// 2×2 icon grid view switcher (`square.grid.2x2`).
    pub const VIEW_GRID: Icon = Icon {
        name: "mac-view-grid",
        view: 16.0,
        body: r#"<rect x="2.3" y="2.3" width="4.7" height="4.7" rx="1.2" fill="currentColor" opacity="0.18"/><rect x="9.0" y="2.3" width="4.7" height="4.7" rx="1.2" fill="currentColor" opacity="0.18"/><rect x="2.3" y="9.0" width="4.7" height="4.7" rx="1.2" fill="currentColor" opacity="0.18"/><rect x="9.0" y="9.0" width="4.7" height="4.7" rx="1.2" fill="currentColor" opacity="0.18"/><rect x="2.3" y="2.3" width="4.7" height="4.7" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="9.0" y="2.3" width="4.7" height="4.7" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="2.3" y="9.0" width="4.7" height="4.7" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="9.0" y="9.0" width="4.7" height="4.7" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/>"#,
    };

    /// Bulleted list view switcher (`list.bullet`).
    pub const VIEW_LIST: Icon = Icon {
        name: "mac-view-list",
        view: 16.0,
        body: r#"<circle cx="3.1" cy="4.3" r="0.95" fill="currentColor"/><circle cx="3.1" cy="8.0" r="0.95" fill="currentColor"/><circle cx="3.1" cy="11.7" r="0.95" fill="currentColor"/><path d="M5.7 4.3h7.6M5.7 8.0h7.6M5.7 11.7h7.6" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    /// Cascading three-column Miller view switcher (`rectangle.split.3x1`).
    pub const VIEW_COLUMNS: Icon = Icon {
        name: "mac-view-columns",
        view: 16.0,
        body: r#"<rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M6.0 2.8v10.4M10.0 2.8v10.4" fill="none" stroke="currentColor" stroke-width="1.35"/>"#,
    };

    /// Encircled horizontal ellipsis for overflow/more action menus (`ellipsis.circle`).
    pub const ELLIPSIS_CIRCLE: Icon = Icon {
        name: "mac-ellipsis-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><circle cx="5.2" cy="8" r="0.9" fill="currentColor"/><circle cx="8" cy="8" r="0.9" fill="currentColor"/><circle cx="10.8" cy="8" r="0.9" fill="currentColor"/>"#,
    };

    /// Opposing vertical sort arrows (`arrow.up.arrow.down`).
    pub const ARROW_UP_ARROW_DOWN: Icon = Icon {
        name: "mac-arrow-up-arrow-down",
        view: 16.0,
        body: r#"<path d="M5.2 12.6V3.4M3.1 5.5L5.2 3.4l2.1 2.1M10.8 3.4v9.2M8.7 10.5l2.1 2.1 2.1-2.1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Trailing inspector / preview sidebar toggle (`sidebar.right`).
    pub const SIDEBAR_RIGHT: Icon = Icon {
        name: "mac-sidebar-right",
        view: 16.0,
        body: r#"<rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M9.8 2.8v10.4M11.2 5.5h1.2M11.2 7.8h1.2M11.2 10.1h1.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Dual-pane split workspace toggle (`rectangle.split.2x1`).
    pub const SPLIT_PANES: Icon = Icon {
        name: "mac-split-panes",
        view: 16.0,
        body: r#"<rect x="8.1" y="3.1" width="5.6" height="9.8" rx="1.6" fill="currentColor" opacity="0.18"/><rect x="2" y="2.8" width="12" height="10.4" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 2.8v10.4" fill="none" stroke="currentColor" stroke-width="1.35"/>"#,
    };

    /// Desktop monitor display icon (`display`).
    pub const DESKTOP: Icon = Icon {
        name: "mac-desktop",
        view: 16.0,
        body: r#"<rect x="2" y="2.5" width="12" height="8.4" rx="1.7" fill="currentColor" opacity="0.16"/><rect x="2" y="2.5" width="12" height="8.4" rx="1.7" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M6.4 10.9v2.3M9.6 10.9v2.3M5.0 13.2h6.0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
    };

    /// Encircled downward arrow for Downloads folder (`arrow.down.circle`).
    pub const DOWNLOAD_CIRCLE: Icon = Icon {
        name: "mac-download-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="currentColor" opacity="0.14"/><circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 4.8v5.7M5.7 8.4L8 10.7l2.3-2.3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// User home directory house icon (`house`).
    pub const HOME: Icon = Icon {
        name: "mac-home",
        view: 16.0,
        body: r#"<path d="M4.0 6.8L8 3.2l4.0 3.6v5.3a1.1 1.1 0 0 1-1.1 1.1H5.1A1.1 1.1 0 0 1 4.0 12.1V6.8z" fill="currentColor" opacity="0.16"/><path d="M2.3 7.5L8 2.6l5.7 4.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.0 6.8v5.3a1.1 1.1 0 0 0 1.1 1.1h5.8a1.1 1.1 0 0 0 1.1-1.1V6.8M6.8 13.2V9.9a.7.7 0 0 1 .7-.7h1.0a.7.7 0 0 1 .7.7v3.3" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Video / Movies filmstrip icon (`film`).
    pub const FILM: Icon = Icon {
        name: "mac-film",
        view: 16.0,
        body: r#"<rect x="2.1" y="3.0" width="11.8" height="10.0" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M4.8 3.0v10.0M11.2 3.0v10.0M2.2 6.0h2.6M2.2 10.0h2.6M11.2 6.0h2.6M11.2 10.0h2.6M4.8 8.0h6.4" fill="none" stroke="currentColor" stroke-width="1.3"/>"#,
    };

    /// Audio / Music beamed note icon (`music.note`).
    pub const MUSIC_NOTE: Icon = Icon {
        name: "mac-music-note",
        view: 16.0,
        body: r#"<path d="M6.2 11.4V4.3l6.4-1.3v6.8M6.2 6.4l6.4-1.3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="4.7" cy="11.6" r="1.65" fill="currentColor"/><circle cx="11.1" cy="10.2" r="1.65" fill="currentColor"/>"#,
    };

    /// Pictures / Photo landscape frame icon (`photo`).
    pub const PHOTO: Icon = Icon {
        name: "mac-photo",
        view: 16.0,
        body: r#"<rect x="2.1" y="2.8" width="11.8" height="10.4" rx="2.0" fill="currentColor" opacity="0.14"/><rect x="2.1" y="2.8" width="11.8" height="10.4" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M2.8 11.4l3.0-3.2 2.3 2.3 1.9-2.0 3.2 3.0" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/><circle cx="5.6" cy="5.8" r="1.05" fill="currentColor"/>"#,
    };

    /// Applications 3×3 grid icon (`square.grid.3x3.fill`).
    pub const APP_GRID: Icon = Icon {
        name: "mac-app-grid",
        view: 16.0,
        body: r#"<rect x="2.4" y="2.4" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="6.7" y="2.4" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="11.0" y="2.4" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="2.4" y="6.7" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="6.7" y="6.7" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="11.0" y="6.7" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="2.4" y="11.0" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="6.7" y="11.0" width="2.6" height="2.6" rx="0.7" fill="currentColor"/><rect x="11.0" y="11.0" width="2.6" height="2.6" rx="0.7" fill="currentColor"/>"#,
    };

    /// Cloud storage / OneDrive / iCloud icon (`cloud`).
    pub const CLOUD: Icon = Icon {
        name: "mac-cloud",
        view: 16.0,
        body: r#"<path d="M4.6 12.2h7.0a2.5 2.5 0 0 0 .35-4.98A3.6 3.6 0 0 0 5.1 6.3a2.65 2.65 0 0 0-.5 5.9z" fill="currentColor" opacity="0.16"/><path d="M4.6 12.2h7.0a2.5 2.5 0 0 0 .35-4.98A3.6 3.6 0 0 0 5.1 6.3a2.65 2.65 0 0 0-.5 5.9z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
    };

    /// Local volume / internal disk drive icon (`internaldrive`).
    pub const HARD_DRIVE: Icon = Icon {
        name: "mac-hard-drive",
        view: 16.0,
        body: r#"<rect x="2" y="3.2" width="12" height="9.6" rx="2.1" fill="currentColor" opacity="0.16"/><rect x="2" y="3.2" width="12" height="9.6" rx="2.1" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M2.2 9.1h11.6M4.2 10.9h3.4" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/><circle cx="11.3" cy="10.9" r="0.85" fill="currentColor"/>"#,
    };

    /// Network / SMB server globe icon (`network`).
    pub const NETWORK_SERVER: Icon = Icon {
        name: "mac-network-server",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><ellipse cx="8" cy="8" rx="2.6" ry="5.8" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M2.3 8h11.4M3.4 5.2h9.2M3.4 10.8h9.2" fill="none" stroke="currentColor" stroke-width="1.25"/>"#,
    };

    /// Compressed archive box icon (`archivebox`).
    pub const ARCHIVE_BOX: Icon = Icon {
        name: "mac-archive-box",
        view: 16.0,
        body: r#"<rect x="2" y="2.7" width="12" height="3.1" rx="1.1" fill="currentColor" opacity="0.18"/><rect x="2" y="2.7" width="12" height="3.1" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M3.1 5.8v6.2a1.3 1.3 0 0 0 1.3 1.3h7.2a1.3 1.3 0 0 0 1.3-1.3V5.8M6.3 8.6h3.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector smart-extract tray arrow icon for NanoArchive.
    pub const ARCHIVE_EXTRACT: Icon = Icon {
        name: "mac-archive-extract",
        view: 16.0,
        body: r#"<path d="M2.6 8.4v4.0a1.3 1.3 0 0 0 1.3 1.3h8.2a1.3 1.3 0 0 0 1.3-1.3V8.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.0 2.3v7.6M5.2 7.2 8.0 10.0l2.8-2.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector archive compression box icon for NanoArchive.
    pub const ARCHIVE_COMPRESS: Icon = Icon {
        name: "mac-archive-compress",
        view: 16.0,
        body: r#"<rect x="2.2" y="2.5" width="11.6" height="11.0" rx="1.8" fill="currentColor" opacity="0.14"/><rect x="2.2" y="2.5" width="11.6" height="11.0" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M8.0 3.0v10.0" fill="none" stroke="currentColor" stroke-width="1.25" stroke-dasharray="1.6 1.5"/><path d="M5.4 6.2h5.2M5.4 9.8h5.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector codepage globe icon (`globe`) for live archive encoding switch.
    pub const GLOBE_CODEPAGE: Icon = Icon {
        name: "mac-globe-codepage",
        view: 16.0,
        body: r#"<circle cx="8.0" cy="8.0" r="5.8" fill="none" stroke="currentColor" stroke-width="1.35"/><ellipse cx="8.0" cy="8.0" rx="2.7" ry="5.8" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M2.5 6.2h11.0M2.5 9.8h11.0" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
    };

    /// Pure vector integrity/security shield checkmark icon (`checkmark.shield`).
    pub const SHIELD_CHECK: Icon = Icon {
        name: "mac-shield-check",
        view: 16.0,
        body: r#"<path d="M8.0 2.1 13.2 4.1v3.7c0 3.0-2.1 5.1-5.2 6.1-3.1-1.0-5.2-3.1-5.2-6.1V4.1L8.0 2.1Z" fill="currentColor" opacity="0.14"/><path d="M8.0 2.1 13.2 4.1v3.7c0 3.0-2.1 5.1-5.2 6.1-3.1-1.0-5.2-3.1-5.2-6.1V4.1L8.0 2.1Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/><path d="M5.7 8.1l1.6 1.6 3.1-3.3" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector split volumes icon for multi-part archive creation.
    pub const SPLIT_VOLUMES: Icon = Icon {
        name: "mac-split-volumes",
        view: 16.0,
        body: r#"<rect x="2.1" y="2.8" width="4.8" height="10.4" rx="1.2" fill="currentColor" opacity="0.14"/><rect x="2.1" y="2.8" width="4.8" height="10.4" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="9.1" y="2.8" width="4.8" height="10.4" rx="1.2" fill="currentColor" opacity="0.14"/><rect x="9.1" y="2.8" width="4.8" height="10.4" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M6.9 8.0h2.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector DPAPI password vault key icon (`key.fill`).
    pub const KEY_VAULT: Icon = Icon {
        name: "mac-key-vault",
        view: 16.0,
        body: r#"<circle cx="5.4" cy="8.0" r="2.8" fill="currentColor" opacity="0.16"/><circle cx="5.4" cy="8.0" r="2.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8.2 8.0h5.7M11.6 8.0v2.3M13.6 8.0v1.7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector CPU chip icon (SF `cpu` style) for NanoMonitor processor telemetry.
    pub const CPU_CHIP: Icon = Icon {
        name: "mac-cpu-chip",
        view: 16.0,
        body: r#"<rect x="4.1" y="4.1" width="7.8" height="7.8" rx="1.6" fill="currentColor" opacity="0.16"/><rect x="4.1" y="4.1" width="7.8" height="7.8" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="6.4" y="6.4" width="3.2" height="3.2" rx="0.6" fill="currentColor"/><path d="M6.2 1.8v2.1M9.8 1.8v2.1M6.2 12.1v2.1M9.8 12.1v2.1M1.8 6.2h2.1M1.8 9.8h2.1M12.1 6.2h2.1M12.1 9.8h2.1" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector memory module icon (SF `memorychip` style) for NanoMonitor RAM telemetry.
    pub const MEMORY_CHIP: Icon = Icon {
        name: "mac-memory-chip",
        view: 16.0,
        body: r#"<rect x="2.0" y="4.2" width="12.0" height="6.8" rx="1.5" fill="currentColor" opacity="0.16"/><rect x="2.0" y="4.2" width="12.0" height="6.8" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="4.0" y="6.2" width="1.9" height="2.8" rx="0.4" fill="currentColor"/><rect x="7.05" y="6.2" width="1.9" height="2.8" rx="0.4" fill="currentColor"/><rect x="10.1" y="6.2" width="1.9" height="2.8" rx="0.4" fill="currentColor"/><path d="M4.6 11.2v2.2M7.0 11.2v2.2M9.0 11.2v2.2M11.4 11.2v2.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector graphics card icon for NanoMonitor GPU telemetry.
    pub const GPU_CARD: Icon = Icon {
        name: "mac-gpu-card",
        view: 16.0,
        body: r#"<rect x="2.0" y="3.8" width="12.0" height="7.6" rx="1.7" fill="currentColor" opacity="0.14"/><rect x="2.0" y="3.8" width="12.0" height="7.6" rx="1.7" fill="none" stroke="currentColor" stroke-width="1.35"/><circle cx="5.9" cy="7.6" r="1.9" fill="none" stroke="currentColor" stroke-width="1.25"/><circle cx="10.4" cy="7.6" r="1.9" fill="none" stroke="currentColor" stroke-width="1.25"/><circle cx="5.9" cy="7.6" r="0.65" fill="currentColor"/><circle cx="10.4" cy="7.6" r="0.65" fill="currentColor"/><path d="M4.2 11.6v1.8M6.6 11.6v1.8M9.8 11.6v1.8" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector internal storage drive icon (SF `internaldrive` style) for Disk I/O telemetry.
    pub const INTERNAL_DRIVE: Icon = Icon {
        name: "mac-internal-drive",
        view: 16.0,
        body: r#"<rect x="2.2" y="3.6" width="11.6" height="8.8" rx="2.0" fill="currentColor" opacity="0.16"/><rect x="2.2" y="3.6" width="11.6" height="8.8" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M2.6 9.3h10.8" fill="none" stroke="currentColor" stroke-width="1.25"/><circle cx="11.2" cy="10.8" r="0.85" fill="currentColor"/><path d="M4.6 10.8h2.8" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
    };

    /// Pure vector network throughput waveform icon (SF `waveform.path.ecg` style).
    pub const NETWORK_WAVE: Icon = Icon {
        name: "mac-network-wave",
        view: 16.0,
        body: r#"<path d="M1.8 8.6h2.7l1.5-4.3 2.3 7.2 1.8-4.5 1.3 1.6h2.8" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector network/socket plug icon (SF `powerplug` style) for listening ports.
    pub const PORT_PLUG: Icon = Icon {
        name: "mac-port-plug",
        view: 16.0,
        body: r#"<path d="M5.6 2.2v3.0M10.4 2.2v3.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M3.8 5.2h8.4v2.6a4.2 4.2 0 0 1-8.4 0V5.2z" fill="currentColor" opacity="0.18"/><path d="M3.8 5.2h8.4v2.6a4.2 4.2 0 0 1-8.4 0V5.2z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/><path d="M8.0 12.0v2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    /// Pure vector speed gauge icon (SF `gauge.with.needle` style) for Resource Governor.
    pub const GAUGE_SPEED: Icon = Icon {
        name: "mac-gauge-speed",
        view: 16.0,
        body: r#"<path d="M3.1 11.4a5.8 5.8 0 1 1 9.8 0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M8.0 9.6l2.9-3.4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="8.0" cy="9.8" r="1.25" fill="currentColor"/>"#,
    };

    /// Pure vector stop octagon with X icon (SF `xmark.octagon` style) for safe force-quit.
    pub const XMARK_OCTAGON: Icon = Icon {
        name: "mac-xmark-octagon",
        view: 16.0,
        body: r#"<path d="M5.5 2.0h5.0l3.5 3.5v5.0l-3.5 3.5h-5.0L2.0 10.5v-5.0L5.5 2.0z" fill="currentColor" opacity="0.16"/><path d="M5.5 2.0h5.0l3.5 3.5v5.0l-3.5 3.5h-5.0L2.0 10.5v-5.0L5.5 2.0z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/><path d="M6.0 6.0l4.0 4.0M10.0 6.0l-4.0 4.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    /// Pure vector eco efficiency bolt icon (SF `bolt.fill` / EcoQoS style).
    pub const BOLT_ECO: Icon = Icon {
        name: "mac-bolt-eco",
        view: 16.0,
        body: r#"<path d="M9.0 1.9L3.8 8.7h3.8L6.8 14.1l5.4-6.9H8.4L9.0 1.9z" fill="currentColor" opacity="0.22"/><path d="M9.0 1.9L3.8 8.7h3.8L6.8 14.1l5.4-6.9H8.4L9.0 1.9z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
    };

    /// Pure vector process tree hierarchy icon (SF `list.bullet.indent` / tree style).
    pub const TREE_HIERARCHY: Icon = Icon {
        name: "mac-tree-hierarchy",
        view: 16.0,
        body: r#"<rect x="2.2" y="2.2" width="4.4" height="3.2" rx="0.9" fill="currentColor"/><rect x="8.8" y="6.6" width="5.0" height="3.0" rx="0.9" fill="none" stroke="currentColor" stroke-width="1.35"/><rect x="8.8" y="11.2" width="5.0" height="2.8" rx="0.9" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M4.4 5.6v7.0h4.2M4.4 8.1h4.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector pause-in-circle icon (SF `pause.circle` style) for process suspend/resume.
    pub const PAUSE_CIRCLE: Icon = Icon {
        name: "mac-pause-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M6.4 5.7v4.6M9.6 5.7v4.6" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/>"#,
    };

    /// Pure vector bolt-in-circle icon (SF `bolt.circle` style) for NanoSearch instant NTFS index status.
    pub const BOLT_CIRCLE: Icon = Icon {
        name: "mac-bolt-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="currentColor" opacity="0.14"/><circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M8.7 4.1L5.6 8.4h2.3l-.5 3.5 3.0-4.3H8.1l.6-3.5z" fill="currentColor"/>"#,
    };

    /// Pure vector regular expression toggle icon (`.*`) for NanoSearch regex query mode.
    pub const REGEX: Icon = Icon {
        name: "mac-regex",
        view: 16.0,
        body: r#"<circle cx="3.6" cy="11.2" r="1.35" fill="currentColor"/><path d="M10.2 3.8v6.2M7.5 5.35l5.4 3.1M12.9 5.35l-5.4 3.1" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/>"#,
    };

    /// Pure vector case-sensitivity toggle icon (`Aa`) for NanoSearch exact-case matching.
    pub const CASE_SENSITIVE: Icon = Icon {
        name: "mac-case-sensitive",
        view: 16.0,
        body: r#"<path d="M2.1 12.1L4.75 4.1L7.4 12.1M3.0 9.8h3.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.6 7.5c.45-.55 1.15-.85 1.95-.85 1.15 0 1.9.65 1.9 1.75v3.7M13.45 9.15c-.45-.25-1.0-.35-1.6-.35-1.2 0-2.15.65-2.15 1.65 0 .95.8 1.65 1.85 1.65.85 0 1.45-.4 1.9-1.05" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector encircled question mark icon (SF `questionmark.circle` style) for syntax help.
    pub const QUESTION_CIRCLE: Icon = Icon {
        name: "mac-question-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M6.2 6.35a1.85 1.85 0 1 1 2.75 1.6c-.65.35-.95.65-.95 1.3v.3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/><circle cx="8" cy="11.55" r="0.9" fill="currentColor"/>"#,
    };

    /// Pure vector app package badge icon for NanoAppManager.
    pub const APP_BADGE: Icon = Icon {
        name: "mac-app-badge",
        view: 16.0,
        body: r#"<rect x="2.2" y="2.2" width="11.6" height="11.6" rx="2.8" fill="currentColor" opacity="0.14"/><rect x="2.2" y="2.2" width="11.6" height="11.6" rx="2.8" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M5.5 8.2l1.8 1.8 3.3-3.6" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector funnel filter icon for NanoAppManager filter dropdown.
    pub const FILTER_FUNNEL: Icon = Icon {
        name: "mac-filter-funnel",
        view: 16.0,
        body: r#"<path d="M2.4 3.2h11.2L9.4 8.2v4.1l-2.8 1.3V8.2L2.4 3.2Z" fill="currentColor" opacity="0.14"/><path d="M2.4 3.2h11.2L9.4 8.2v4.1l-2.8 1.3V8.2L2.4 3.2Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
    };

    /// Pure vector cache broom / sweep cleanup icon for NanoAppManager.
    pub const BROOM_CLEAN: Icon = Icon {
        name: "mac-broom-clean",
        view: 16.0,
        body: r#"<path d="M10.8 2.2L6.8 6.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M4.6 6.8h4.8l1.6 6.2H3.0l1.6-6.2Z" fill="currentColor" opacity="0.16"/><path d="M4.6 6.8h4.8l1.6 6.2H3.0l1.6-6.2Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/><path d="M5.6 10.6v2.2M8.4 10.6v2.2" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
    };

    /// Pure vector disk migration arrow icon for NanoAppManager data relocation.
    pub const ARROW_MOVE_DISK: Icon = Icon {
        name: "mac-arrow-move-disk",
        view: 16.0,
        body: r#"<rect x="2.0" y="9.2" width="12.0" height="4.4" rx="1.4" fill="currentColor" opacity="0.16"/><rect x="2.0" y="9.2" width="12.0" height="4.4" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.35"/><circle cx="11.2" cy="11.4" r="0.8" fill="currentColor"/><path d="M4.2 5.4h7.4M9.1 3.1l2.5 2.3-2.5 2.3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector privacy shield icon for NanoAppManager privacy & firewall view.
    pub const SHIELD_PRIVACY: Icon = Icon {
        name: "mac-shield-privacy",
        view: 16.0,
        body: r#"<path d="M8.0 2.0 13.3 4.0v3.8c0 3.1-2.1 5.2-5.3 6.2-3.2-1.0-5.3-3.1-5.3-6.2V4.0L8.0 2.0Z" fill="currentColor" opacity="0.14"/><path d="M8.0 2.0 13.3 4.0v3.8c0 3.1-2.1 5.2-5.3 6.2-3.2-1.0-5.3-3.1-5.3-6.2V4.0L8.0 2.0Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/><circle cx="8.0" cy="7.6" r="1.6" fill="currentColor"/>"#,
    };

    /// Pure vector video camera icon for NanoAppManager webcam permission audit.
    pub const CAMERA_VIDEO: Icon = Icon {
        name: "mac-camera-video",
        view: 16.0,
        body: r#"<rect x="2.0" y="4.2" width="8.2" height="7.6" rx="1.7" fill="currentColor" opacity="0.16"/><rect x="2.0" y="4.2" width="8.2" height="7.6" rx="1.7" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M10.4 6.7l3.6-2.0v6.6l-3.6-2.0" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/>"#,
    };

    /// Pure vector microphone icon for NanoAppManager audio permission audit.
    pub const MIC_PRIVACY: Icon = Icon {
        name: "mac-mic-privacy",
        view: 16.0,
        body: r#"<rect x="5.8" y="2.2" width="4.4" height="6.8" rx="2.2" fill="currentColor" opacity="0.18"/><rect x="5.8" y="2.2" width="4.4" height="6.8" rx="2.2" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M3.8 7.8a4.2 4.2 0 0 0 8.4 0M8.0 12.0v2.0M5.8 14.0h4.4" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/>"#,
    };

    /// Pure vector counterclockwise restore arrow icon for quarantine recovery.
    pub const ARROW_COUNTERCLOCKWISE: Icon = Icon {
        name: "mac-arrow-counterclockwise",
        view: 16.0,
        body: r#"<path d="M3.2 6.4A5.0 5.0 0 1 1 3.0 9.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"/><path d="M5.6 6.5H2.9V3.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector startup launch icon for NanoAppManager login items.
    pub const ROCKET_STARTUP: Icon = Icon {
        name: "mac-rocket-startup",
        view: 16.0,
        body: r#"<path d="M8.0 2.0c2.2 1.4 3.4 3.6 3.4 6.2l-1.6 1.8H6.2L4.6 8.2C4.6 5.6 5.8 3.4 8.0 2.0Z" fill="currentColor" opacity="0.16"/><path d="M8.0 2.0c2.2 1.4 3.4 3.6 3.4 6.2l-1.6 1.8H6.2L4.6 8.2C4.6 5.6 5.8 3.4 8.0 2.0Z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/><circle cx="8.0" cy="6.4" r="1.05" fill="currentColor"/><path d="M4.6 8.2l-2.0 1.4v1.8l2.5-.9M11.4 8.2l2.0 1.4v1.8l-2.5-.9M6.7 12.2l1.3 1.8 1.3-1.8" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Pure vector network-blocked icon (`wifi.slash` style) for firewall toggle.
    pub const WIFI_SLASH: Icon = Icon {
        name: "mac-wifi-slash",
        view: 16.0,
        body: r#"<path d="M2.0 6.2a8.5 8.5 0 0 1 12.0 0M4.5 8.6a5.0 5.0 0 0 1 7.0 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/><circle cx="8.0" cy="12.7" r="1.05" fill="currentColor"/><path d="M2.6 13.4L13.4 2.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };

    /// Complete catalog of all `MacIcon` SF-Symbols-style pure vector icons.
    pub const ALL: &'static [(&'static str, &'static Icon)] = &[
        ("Apple", &Self::APPLE),
        ("Checkmark", &Self::CHECKMARK),
        ("Checkmark Circle", &Self::CHECKMARK_CIRCLE),
        ("Minus", &Self::MINUS),
        ("Plus", &Self::PLUS),
        ("Xmark", &Self::XMARK),
        ("Xmark Circle", &Self::XMARK_CIRCLE_FILL),
        ("Chevron Left", &Self::CHEVRON_LEFT),
        ("Chevron Right", &Self::CHEVRON_RIGHT),
        ("Chevron Up", &Self::CHEVRON_UP),
        ("Chevron Down", &Self::CHEVRON_DOWN),
        ("Chevron Up Down", &Self::CHEVRON_UP_DOWN),
        ("Search", &Self::SEARCH),
        ("Sliders", &Self::SLIDERS_HORIZONTAL),
        ("Gear", &Self::GEAR),
        ("Bell", &Self::BELL),
        ("Moon", &Self::MOON),
        ("Sun", &Self::SUN),
        ("Wi-Fi", &Self::WIFI),
        ("Bluetooth", &Self::BLUETOOTH),
        ("Lock", &Self::LOCK),
        ("Unlock", &Self::UNLOCK),
        ("Eye", &Self::EYE),
        ("Eye Slash", &Self::EYE_SLASH),
        ("Folder", &Self::FOLDER),
        ("Document", &Self::DOC),
        ("Trash", &Self::TRASH),
        ("Share", &Self::SHARE),
        ("Refresh", &Self::REFRESH),
        ("Info Circle", &Self::INFO_CIRCLE),
        ("Warning", &Self::EXCLAMATION_TRIANGLE),
        ("Star", &Self::STAR),
        ("Heart", &Self::HEART),
        ("Play", &Self::PLAY),
        ("Pause", &Self::PAUSE),
        ("Backward Fill", &Self::BACKWARD_FILL),
        ("Forward Fill", &Self::FORWARD_FILL),
        ("Speaker Wave", &Self::SPEAKER_WAVE),
        ("Speaker Slash", &Self::SPEAKER_SLASH),
        ("Sidebar Left", &Self::SIDEBAR_LEFT),
        ("Sparkles", &Self::SPARKLES),
        ("Command", &Self::COMMAND),
        ("Option", &Self::OPTION),
        ("Shift", &Self::SHIFT),
        ("Control", &Self::CONTROL),
        ("Delete Left", &Self::DELETE_LEFT),
        ("Return", &Self::RETURN_KEY),
        ("List Disclosure Right", &Self::LIST_DISCLOSURE_RIGHT),
        ("List Disclosure Down", &Self::LIST_DISCLOSURE_DOWN),
        ("List Sort Asc", &Self::LIST_SORT_ASC),
        ("List Sort Desc", &Self::LIST_SORT_DESC),
        ("Button Capsule", &Self::BUTTON_CAPSULE),
        ("Text Cursor Field", &Self::TEXT_CURSOR_FIELD),
        ("Optical Lens", &Self::OPTICAL_LENS),
        ("Terminal", &Self::TERMINAL),
        ("View Grid", &Self::VIEW_GRID),
        ("View List", &Self::VIEW_LIST),
        ("View Columns", &Self::VIEW_COLUMNS),
        ("Ellipsis Circle", &Self::ELLIPSIS_CIRCLE),
        ("Sort Arrows", &Self::ARROW_UP_ARROW_DOWN),
        ("Sidebar Right", &Self::SIDEBAR_RIGHT),
        ("Split Panes", &Self::SPLIT_PANES),
        ("Desktop", &Self::DESKTOP),
        ("Download Circle", &Self::DOWNLOAD_CIRCLE),
        ("Home", &Self::HOME),
        ("Film", &Self::FILM),
        ("Music Note", &Self::MUSIC_NOTE),
        ("Photo", &Self::PHOTO),
        ("App Grid", &Self::APP_GRID),
        ("Cloud", &Self::CLOUD),
        ("Hard Drive", &Self::HARD_DRIVE),
        ("Network Server", &Self::NETWORK_SERVER),
        ("Archive Box", &Self::ARCHIVE_BOX),
        ("Archive Extract", &Self::ARCHIVE_EXTRACT),
        ("Archive Compress", &Self::ARCHIVE_COMPRESS),
        ("Globe Codepage", &Self::GLOBE_CODEPAGE),
        ("Shield Check", &Self::SHIELD_CHECK),
        ("Split Volumes", &Self::SPLIT_VOLUMES),
        ("Key Vault", &Self::KEY_VAULT),
        ("CPU Chip", &Self::CPU_CHIP),
        ("Memory Chip", &Self::MEMORY_CHIP),
        ("GPU Card", &Self::GPU_CARD),
        ("Internal Drive", &Self::INTERNAL_DRIVE),
        ("Network Wave", &Self::NETWORK_WAVE),
        ("Port Plug", &Self::PORT_PLUG),
        ("Gauge Speed", &Self::GAUGE_SPEED),
        ("Xmark Octagon", &Self::XMARK_OCTAGON),
        ("Bolt Eco", &Self::BOLT_ECO),
        ("Tree Hierarchy", &Self::TREE_HIERARCHY),
        ("Pause Circle", &Self::PAUSE_CIRCLE),
        ("Rectangle", &Self::RECTANGLE),
        ("Circle", &Self::CIRCLE),
        ("Arrow Up Right", &Self::ARROW_UP_RIGHT),
        ("Pencil", &Self::PENCIL),
        ("Line Diagonal", &Self::LINE_DIAGONAL),
        ("Number Circle", &Self::NUMBER_CIRCLE),
        ("Text Format", &Self::TEXTFORMAT),
        ("Highlighter", &Self::HIGHLIGHTER),
        ("Spotlight Sun", &Self::SPOTLIGHT_SUN),
        ("Mosaic Grid", &Self::MOSAIC_GRID),
        ("Redact Fill", &Self::REDACT_FILL),
        ("Loupe Magnify", &Self::LOUPE_MAGNIFY),
        ("Undo", &Self::UNDO),
        ("Redo", &Self::REDO),
        ("OCR Text Viewfinder", &Self::OCR_TEXT_VIEWFINDER),
        ("Pin", &Self::PIN),
        ("Floppy Save", &Self::FLOPPY_SAVE),
        ("Ellipsis Vertical", &Self::ELLIPSIS_VERTICAL),
        ("History Clock", &Self::HISTORY_CLOCK),
        ("Bolt Circle", &Self::BOLT_CIRCLE),
        ("Regex", &Self::REGEX),
        ("Case Sensitive", &Self::CASE_SENSITIVE),
        ("Question Circle", &Self::QUESTION_CIRCLE),
        ("App Badge", &Self::APP_BADGE),
        ("Filter Funnel", &Self::FILTER_FUNNEL),
        ("Broom Clean", &Self::BROOM_CLEAN),
        ("Arrow Move Disk", &Self::ARROW_MOVE_DISK),
        ("Shield Privacy", &Self::SHIELD_PRIVACY),
        ("Camera Video", &Self::CAMERA_VIDEO),
        ("Mic Privacy", &Self::MIC_PRIVACY),
        ("Arrow Counterclockwise", &Self::ARROW_COUNTERCLOCKWISE),
        ("Rocket Startup", &Self::ROCKET_STARTUP),
        ("Wi-Fi Slash", &Self::WIFI_SLASH),
        ("Island Pill", &Self::ISLAND_PILL),
        ("Detach Float", &Self::DETACH_FLOAT),
        ("Merge Back", &Self::MERGE_BACK),
        ("Waveform Music", &Self::WAVEFORM_MUSIC),
        ("Timer Ring", &Self::TIMER_RING),
        ("Lyrics Quote", &Self::LYRICS_QUOTE),
        ("Speed Arrow Up Down", &Self::SPEED_ARROW_UP_DOWN),
        ("Store Bag", &Self::STORE_BAG),
    ];
}
