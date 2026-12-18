//! Pure vector SF-Symbols-style annotation & screenshot icons for NanoShot.
//!
//! All 18 glyphs share a unified `16×16` canvas (`view: 16.0`), `currentColor` monochrome styling,
//! `stroke-width="1.45"`, `stroke-linecap="round"`, and `stroke-linejoin="round"`.

use super::MacIcon;
use rune::Icon;

impl MacIcon {
    /// Pointer selection cursor (`cursorarrow`) for picking and moving annotations.
    pub const CURSOR_ARROW: Icon = Icon {
        name: "mac-cursor-arrow",
        view: 16.0,
        body: r#"<path d="M3.4 2.4l8.8 6.4-3.8.7 1.8 3.6-1.6.8-1.8-3.6-2.8 2.4z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Rounded hollow rectangle annotation tool (`rectangle`).
    pub const RECTANGLE: Icon = Icon {
        name: "mac-rectangle",
        view: 16.0,
        body: r#"<rect x="2.2" y="3.3" width="11.6" height="9.4" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Hollow circle / ellipse annotation tool (`circle`).
    pub const CIRCLE: Icon = Icon {
        name: "mac-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.6" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Diagonal top-right callout arrow annotation tool (`arrow.up.right`).
    pub const ARROW_UP_RIGHT: Icon = Icon {
        name: "mac-arrow-up-right",
        view: 16.0,
        body: r#"<path d="M3.4 12.6L12.6 3.4M6.8 3.4h5.8v5.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Freehand pencil annotation tool (`pencil`).
    pub const PENCIL: Icon = Icon {
        name: "mac-pencil",
        view: 16.0,
        body: r#"<path d="M10.7 3.3a1.42 1.42 0 0 1 2.0 2.0L5.4 12.6l-2.8.8.8-2.8L10.7 3.3zM9.4 4.6l2.0 2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Diagonal straight line annotation tool with endpoint markers (`line.diagonal`).
    pub const LINE_DIAGONAL: Icon = Icon {
        name: "mac-line-diagonal",
        view: 16.0,
        body: r#"<path d="M4.55 11.45L11.45 4.55" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><circle cx="3.5" cy="12.5" r="1.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12.5" cy="3.5" r="1.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Sequential numbered step stamp (`1.circle`).
    pub const NUMBER_CIRCLE: Icon = Icon {
        name: "mac-number-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.8 6.3L8.2 5.2v5.6M6.8 10.8h2.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Text annotation tool (`textformat` / serif T glyph).
    pub const TEXTFORMAT: Icon = Icon {
        name: "mac-textformat",
        view: 16.0,
        body: r#"<path d="M3.0 5.0V3.5h10.0V5.0M8.0 3.5v9.2M5.9 12.7h4.2" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Chisel-tip fluorescent highlighter annotation tool (`highlighter`).
    pub const HIGHLIGHTER: Icon = Icon {
        name: "mac-highlighter",
        view: 16.0,
        body: r#"<path d="M10.1 2.5l3.0 3.0-4.7 4.7-3.0-3.0 4.7-4.7zM5.4 7.2L3.8 10.5l1.3 1.3 3.3-1.6M2.9 13.3h8.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Spotlight / focus highlight sun glyph (`sun.max` 16×16 variant).
    pub const SPOTLIGHT_SUN: Icon = Icon {
        name: "mac-spotlight-sun",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="2.7" fill="currentColor" opacity="0.22"/><circle cx="8" cy="8" r="2.7" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 2.1v1.3M8 12.6v1.3M2.1 8h1.3M12.6 8h1.3M3.83 3.83l.92.92M11.25 11.25l.92.92M12.17 3.83l-.92.92M4.75 11.25l-.92.92" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// 3×3 staggered mosaic privacy redaction grid (`checkerboard.rectangle` style).
    pub const MOSAIC_GRID: Icon = Icon {
        name: "mac-mosaic-grid",
        view: 16.0,
        body: r#"<rect x="2.4" y="2.4" width="11.2" height="11.2" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><rect x="3.7" y="3.7" width="2.6" height="2.6" rx="0.4" fill="currentColor"/><rect x="9.7" y="3.7" width="2.6" height="2.6" rx="0.4" fill="currentColor"/><rect x="6.7" y="6.7" width="2.6" height="2.6" rx="0.4" fill="currentColor"/><rect x="3.7" y="9.7" width="2.6" height="2.6" rx="0.4" fill="currentColor"/><rect x="9.7" y="9.7" width="2.6" height="2.6" rx="0.4" fill="currentColor"/>"#,
    };

    /// Solid hatched block redaction tool for masking sensitive content.
    pub const REDACT_FILL: Icon = Icon {
        name: "mac-redact-fill",
        view: 16.0,
        body: r#"<rect x="2.2" y="3.3" width="11.6" height="9.4" rx="2.0" fill="currentColor" opacity="0.28"/><rect x="2.2" y="3.3" width="11.6" height="9.4" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.0 10.2L6.8 5.8M6.6 10.2L9.4 5.8M9.2 10.2L12.0 5.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Magnifying loupe with interior plus (`plus.magnifyingglass`).
    pub const LOUPE_MAGNIFY: Icon = Icon {
        name: "mac-loupe-magnify",
        view: 16.0,
        body: r#"<circle cx="7.0" cy="7.0" r="4.7" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.4 10.4L13.6 13.6M7.0 5.2v3.6M5.2 7.0h3.6" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Curved undo arrow (`arrow.uturn.backward`).
    pub const UNDO: Icon = Icon {
        name: "mac-undo",
        view: 16.0,
        body: r#"<path d="M5.2 3.2L2.6 5.8l2.6 2.6M2.8 5.8h7.0a3.4 3.4 0 1 1 0 6.8H5.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Curved redo arrow (`arrow.uturn.forward`).
    pub const REDO: Icon = Icon {
        name: "mac-redo",
        view: 16.0,
        body: r#"<path d="M10.8 3.2l2.6 2.6-2.6 2.6M13.2 5.8H6.2a3.4 3.4 0 1 0 0 6.8h4.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Live Text / OCR four-corner viewfinder with interior text lines (`text.viewfinder`).
    pub const OCR_TEXT_VIEWFINDER: Icon = Icon {
        name: "mac-ocr-text-viewfinder",
        view: 16.0,
        body: r#"<path d="M2.3 5.5V3.9a1.6 1.6 0 0 1 1.6-1.6h1.6M10.5 2.3h1.6a1.6 1.6 0 0 1 1.6 1.6v1.6M13.7 10.5v1.6a1.6 1.6 0 0 1-1.6 1.6h-1.6M5.5 13.7H3.9a1.6 1.6 0 0 1-1.6-1.6v-1.6M5.2 5.7h5.6M5.2 8.0h5.6M5.2 10.3h3.6" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Diagonal desktop pin (`pin`).
    pub const PIN: Icon = Icon {
        name: "mac-pin",
        view: 16.0,
        body: r#"<path d="M9.1 2.5l4.4 4.4M9.8 3.2L7.5 5.5l-2.2.5 4.7 4.7.5-2.2 2.3-2.3M7.65 8.35L2.6 13.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Floppy disk save glyph.
    pub const FLOPPY_SAVE: Icon = Icon {
        name: "mac-floppy-save",
        view: 16.0,
        body: r#"<path d="M3.8 2.4h7.0l2.8 2.8v7.0a1.4 1.4 0 0 1-1.4 1.4H3.8a1.4 1.4 0 0 1-1.4-1.4V3.8a1.4 1.4 0 0 1 1.4-1.4zM5.4 2.4v3.4h4.6V2.4M4.8 13.6V9.3a.8.8 0 0 1 .8-.8h4.8a.8.8 0 0 1 .8.8v4.3" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Counter-clockwise history clock (`clock.arrow.trianglehead.counterclockwise.rotate.90`).
    pub const HISTORY_CLOCK: Icon = Icon {
        name: "mac-history-clock",
        view: 16.0,
        body: r#"<path d="M3.0 2.7v2.6h2.6M3.2 5.3A5.5 5.5 0 1 1 2.6 9.1M8.0 5.1V8.0l2.2 1.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Multi-segment polyline annotation tool with vertex nodes (`point.topleft.down.to.point.bottomright.curvepath`).
    pub const POLYLINE: Icon = Icon {
        name: "mac-polyline",
        view: 16.0,
        body: r#"<path d="M3.2 11.8L6.2 5.2L10.0 9.6L12.8 4.2" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><circle cx="3.2" cy="11.8" r="1.2" fill="currentColor"/><circle cx="6.2" cy="5.2" r="1.2" fill="currentColor"/><circle cx="10.0" cy="9.6" r="1.2" fill="currentColor"/><circle cx="12.8" cy="4.2" r="1.2" fill="currentColor"/>"#,
    };

    /// Diagonal tiled watermark stamp tool.
    pub const WATERMARK: Icon = Icon {
        name: "mac-watermark",
        view: 16.0,
        body: r#"<rect x="2.2" y="2.8" width="11.6" height="10.4" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.3 9.2L8.4 5.1M7.6 10.9L11.7 6.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Gaussian blur droplet tool (`drop.halffull`).
    pub const BLUR_DROP: Icon = Icon {
        name: "mac-blur-drop",
        view: 16.0,
        body: r#"<path d="M8.0 2.3C8.0 2.3 3.7 7.1 3.7 10.0a4.3 4.3 0 0 0 8.6 0C12.3 7.1 8.0 2.3 8.0 2.3z" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.0 4.8v7.6a2.6 2.6 0 0 0 2.5-2.4c0-1.6-1.4-3.7-2.5-5.2z" fill="currentColor" opacity="0.28"/>"#,
    };

    /// Annotation eraser tool (`eraser`).
    pub const ERASER: Icon = Icon {
        name: "mac-eraser",
        view: 16.0,
        body: r#"<path d="M3.2 10.2l4.8-4.8a1.5 1.5 0 0 1 2.1 0l2.6 2.6a1.5 1.5 0 0 1 0 2.1l-2.7 2.7H5.4L3.2 10.2zM6.4 7.0l4.3 4.3M4.8 12.8h8.2" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Bidirectional scroll long-screenshot stitching glyph.
    pub const SCROLL_CAPTURE: Icon = Icon {
        name: "mac-scroll-capture",
        view: 16.0,
        body: r#"<rect x="3.2" y="2.2" width="9.6" height="11.6" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.0 4.6v6.8M6.2 6.4L8.0 4.6l1.8 1.8M6.2 9.6L8.0 11.4l1.8-1.8" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Region screen recording target (`record.circle`).
    pub const RECORD_CIRCLE: Icon = Icon {
        name: "mac-record-circle",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="5.6" fill="none" stroke="currentColor" stroke-width="1.45"/><circle cx="8" cy="8" r="2.7" fill="currentColor"/>"#,
    };

    /// On-demand OCR translation glyph (`translate`).
    pub const TRANSLATE: Icon = Icon {
        name: "mac-translate",
        view: 16.0,
        body: r#"<path d="M2.6 4.4h5.6M5.4 3.0v1.4M6.9 4.4c-.5 2.0-1.9 3.7-3.8 4.6M4.2 6.2c.8 1.1 2.0 2.1 3.4 2.7M9.0 12.8l2.1-5.4 2.1 5.4M9.7 11.0h2.8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Rotate 90 degrees clockwise (`rotate.right`).
    pub const ROTATE_CW: Icon = Icon {
        name: "mac-rotate-cw",
        view: 16.0,
        body: r#"<path d="M12.6 4.4v2.8H9.8M12.3 7.0A4.9 4.9 0 1 0 11.8 11.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Horizontal mirror flip (`arrow.left.and.right.righttriangle.left.righttriangle.right`).
    pub const FLIP_HORIZONTAL: Icon = Icon {
        name: "mac-flip-horizontal",
        view: 16.0,
        body: r#"<path d="M8.0 2.6v10.8M6.0 4.6L2.6 11.2h3.4V4.6zM10.0 4.6l3.4 6.6h-3.4V4.6z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Screen pixel ruler (`ruler`).
    pub const RULER: Icon = Icon {
        name: "mac-ruler",
        view: 16.0,
        body: r#"<rect x="2.2" y="5.0" width="11.6" height="6.0" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><path d="M5.0 5.0v2.4M8.0 5.0v3.2M11.0 5.0v2.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
    };

    /// Custom color palette / eyedropper (`eyedropper`).
    pub const EYEDROPPER: Icon = Icon {
        name: "mac-eyedropper",
        view: 16.0,
        body: r#"<path d="M10.6 2.8a1.8 1.8 0 0 1 2.6 2.6l-1.5 1.5.7.7-1.1 1.1-.7-.7-4.3 4.3-2.9.9.9-2.9 4.3-4.3-.7-.7 1.1-1.1.7.7 1.5-1.5z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Fold/collapse pin into compact thumbnail (`arrow.down.right.and.arrow.up.left`).
    pub const FOLD_COLLAPSE: Icon = Icon {
        name: "mac-fold-collapse",
        view: 16.0,
        body: r#"<path d="M3.0 3.0l3.6 3.6M6.6 3.6v3.0H3.6M13.0 13.0L9.4 9.4M9.4 12.4V9.4h3.0" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };

    /// Vertical 3-dot more menu trigger (`ellipsis.vertical`).
    pub const ELLIPSIS_VERTICAL: Icon = Icon {
        name: "mac-ellipsis-vertical",
        view: 16.0,
        body: r#"<circle cx="8.0" cy="3.6" r="1.25" fill="currentColor"/><circle cx="8.0" cy="8.0" r="1.25" fill="currentColor"/><circle cx="8.0" cy="12.4" r="1.25" fill="currentColor"/>"#,
    };
}
