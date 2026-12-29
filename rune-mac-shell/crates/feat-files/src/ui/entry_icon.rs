//! Shared pure-vector & thumbnail icon helpers for NanoFiles list, grid, column, sidebar,
//! and Quick Look views.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Pixels, SurfaceFit, el, icon};

use shell_ui::colors::FilesColors;

use super::model::{FilesEntryIconKind, FilesSidebarIcon};

/// Maps a semantic sidebar icon enum onto `macos-kit`'s unified `MacIcon` vector catalog.
#[inline]
pub fn sidebar_mac_icon(kind: FilesSidebarIcon) -> &'static Icon {
    match kind {
        FilesSidebarIcon::Desktop => &MacIcon::DESKTOP,
        FilesSidebarIcon::Downloads => &MacIcon::DOWNLOAD_CIRCLE,
        FilesSidebarIcon::Documents => &MacIcon::DOC,
        FilesSidebarIcon::Pictures => &MacIcon::PHOTO,
        FilesSidebarIcon::Music => &MacIcon::MUSIC_NOTE,
        FilesSidebarIcon::Videos => &MacIcon::FILM,
        FilesSidebarIcon::Home => &MacIcon::HOME,
        FilesSidebarIcon::Trash => &MacIcon::TRASH,
        FilesSidebarIcon::Cloud => &MacIcon::CLOUD,
        FilesSidebarIcon::HardDrive | FilesSidebarIcon::RemovableDrive => &MacIcon::HARD_DRIVE,
        FilesSidebarIcon::WslLinux => &MacIcon::TERMINAL,
        FilesSidebarIcon::PortableDevice => &MacIcon::PORT_PLUG,
        FilesSidebarIcon::Network | FilesSidebarIcon::RemoteServer => &MacIcon::NETWORK_SERVER,
        FilesSidebarIcon::Folder => &MacIcon::FOLDER,
        FilesSidebarIcon::Applications => &MacIcon::APP_GRID,
    }
}

const ICON_FILE_PDF: Icon = Icon {
    name: "nf-file-pdf",
    view: 16.0,
    body: r#"<path d="M3.2 2.2A1.2 1.2 0 0 1 4.4 1h5.1l3.3 3.3v9.5A1.2 1.2 0 0 1 11.6 15H4.4a1.2 1.2 0 0 1-1.2-1.2V2.2z" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M9.4 1.2v3.2h3.2" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round"/><path d="M5.4 11.6c1.1-2.2 2.2-4.6 2.6-6 .3 1.9 1.3 3.7 2.8 4.6-1.8-.3-3.7.3-5.4 1.4z" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_WORD: Icon = Icon {
    name: "nf-file-word",
    view: 16.0,
    body: r#"<path d="M3.2 2.2A1.2 1.2 0 0 1 4.4 1h5.1l3.3 3.3v9.5A1.2 1.2 0 0 1 11.6 15H4.4a1.2 1.2 0 0 1-1.2-1.2V2.2z" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M9.4 1.2v3.2h3.2" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round"/><path d="M5.2 7.2l1.1 4.5 1.7-3.4 1.7 3.4 1.1-4.5" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_SPREADSHEET: Icon = Icon {
    name: "nf-file-sheet",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.0" width="11.6" height="12.0" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M2.4 5.8h11.2M2.4 9.6h11.2M6.4 5.8v8.0M10.2 5.8v8.0" fill="none" stroke="currentColor" stroke-width="1.15"/>"#,
};

const ICON_FILE_PRESENTATION: Icon = Icon {
    name: "nf-file-slide",
    view: 16.0,
    body: r#"<rect x="1.8" y="2.4" width="12.4" height="8.6" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M8.0 11.0v3.0M5.4 14.0h5.2" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/><path d="M5.2 8.2V6.6M8.0 8.2V5.0M10.8 8.2V6.0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

const ICON_FILE_MARKDOWN: Icon = Icon {
    name: "nf-file-md",
    view: 16.0,
    body: r#"<rect x="1.8" y="3.2" width="12.4" height="9.6" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M4.2 10.2V5.8l2.0 2.3 2.0-2.3v4.4M11.4 5.8v4.2M9.9 8.6l1.5 1.6 1.5-1.6" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_TEXT: Icon = Icon {
    name: "nf-file-text",
    view: 16.0,
    body: r#"<path d="M3.2 2.2A1.2 1.2 0 0 1 4.4 1h5.1l3.3 3.3v9.5A1.2 1.2 0 0 1 11.6 15H4.4a1.2 1.2 0 0 1-1.2-1.2V2.2z" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M9.4 1.2v3.2h3.2M5.4 7.4h5.2M5.4 9.8h5.2M5.4 12.2h3.4" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_CONFIG: Icon = Icon {
    name: "nf-file-config",
    view: 16.0,
    body: r#"<path d="M6.0 2.8c-1.2 0-1.6.6-1.6 1.6v1.9c0 .8-.5 1.4-1.3 1.7.8.3 1.3.9 1.3 1.7v1.9c0 1.0.4 1.6 1.6 1.6M10.0 2.8c1.2 0 1.6.6 1.6 1.6v1.9c0 .8.5 1.4 1.3 1.7-.8.3-1.3.9-1.3 1.7v1.9c0 1.0-.4 1.6-1.6 1.6" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/><circle cx="8.0" cy="8.0" r="1.1" fill="currentColor"/>"#,
};

const ICON_FILE_CODE: Icon = Icon {
    name: "nf-file-code",
    view: 16.0,
    body: r#"<path d="M5.6 4.4L2.0 8.0l3.6 3.6M10.4 4.4L14.0 8.0l-3.6 3.6M9.0 3.0L7.0 13.0" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_WEB: Icon = Icon {
    name: "nf-file-web",
    view: 16.0,
    body: r#"<circle cx="8.0" cy="8.0" r="5.8" fill="none" stroke="currentColor" stroke-width="1.25"/><ellipse cx="8.0" cy="8.0" rx="2.6" ry="5.8" fill="none" stroke="currentColor" stroke-width="1.15"/><path d="M2.5 6.2h11.0M2.5 9.8h11.0" fill="none" stroke="currentColor" stroke-width="1.15"/>"#,
};

const ICON_FILE_DATABASE: Icon = Icon {
    name: "nf-file-db",
    view: 16.0,
    body: r#"<ellipse cx="8.0" cy="3.8" rx="4.8" ry="1.8" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M3.2 3.8v8.4c0 1.0 2.15 1.8 4.8 1.8s4.8-.8 4.8-1.8V3.8M3.2 8.0c0 1.0 2.15 1.8 4.8 1.8s4.8-.8 4.8-1.8" fill="none" stroke="currentColor" stroke-width="1.25"/>"#,
};

const ICON_FILE_FONT: Icon = Icon {
    name: "nf-file-font",
    view: 16.0,
    body: r#"<path d="M2.6 12.6L5.7 3.8l3.1 8.8M3.6 9.8h4.2M13.2 8.8v3.8M13.2 10.6a1.7 1.7 0 1 1-3.4 0 1.7 1.7 0 0 1 3.4 0z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_VECTOR: Icon = Icon {
    name: "nf-file-vector",
    view: 16.0,
    body: r#"<path d="M8.0 2.0l4.4 6.2-2.0 4.6H5.6L3.6 8.2 8.0 2.0zM8.0 2.0v5.0" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><circle cx="8.0" cy="8.2" r="1.2" fill="currentColor"/><path d="M5.2 14.2h5.6" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};

const ICON_FILE_INSTALLER: Icon = Icon {
    name: "nf-file-installer",
    view: 16.0,
    body: r#"<path d="M8.0 1.8l5.4 3.0v6.4L8.0 14.2 2.6 11.2V4.8L8.0 1.8zM2.6 4.8L8.0 7.8l5.4-3.0M8.0 7.8v6.4" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/>"#,
};

const ICON_FILE_SHORTCUT: Icon = Icon {
    name: "nf-file-shortcut",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.2" width="11.6" height="11.6" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M5.6 10.4l4.8-4.8M6.6 5.6h3.8v3.8" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const ICON_FILE_BOOK: Icon = Icon {
    name: "nf-file-book",
    view: 16.0,
    body: r#"<path d="M2.2 3.4c1.8-.6 4.0-.4 5.8.8 1.8-1.2 4.0-1.4 5.8-.8v9.4c-1.8-.6-4.0-.4-5.8.8-1.8-1.2-4.0-1.4-5.8-.8V3.4zM8.0 4.2v9.4" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/>"#,
};

/// Maps a file/folder entry kind onto its canonical vector glyph and semantic tint color.
#[inline]
pub fn entry_glyph_and_color(
    kind: FilesEntryIconKind,
    colors: &FilesColors,
    selected_on_accent: bool,
) -> (&'static Icon, Color) {
    let glyph = match kind {
        FilesEntryIconKind::Folder => &MacIcon::FOLDER,
        FilesEntryIconKind::Archive => &MacIcon::ARCHIVE_BOX,
        FilesEntryIconKind::DiskImage => &MacIcon::HARD_DRIVE,
        FilesEntryIconKind::Pdf => &ICON_FILE_PDF,
        FilesEntryIconKind::Word => &ICON_FILE_WORD,
        FilesEntryIconKind::Spreadsheet => &ICON_FILE_SPREADSHEET,
        FilesEntryIconKind::Presentation => &ICON_FILE_PRESENTATION,
        FilesEntryIconKind::Markdown => &ICON_FILE_MARKDOWN,
        FilesEntryIconKind::Text => &ICON_FILE_TEXT,
        FilesEntryIconKind::Config => &ICON_FILE_CONFIG,
        FilesEntryIconKind::Code => &ICON_FILE_CODE,
        FilesEntryIconKind::Web => &ICON_FILE_WEB,
        FilesEntryIconKind::Script => &MacIcon::TERMINAL,
        FilesEntryIconKind::Database => &ICON_FILE_DATABASE,
        FilesEntryIconKind::Font => &ICON_FILE_FONT,
        FilesEntryIconKind::Vector => &ICON_FILE_VECTOR,
        FilesEntryIconKind::Image => &MacIcon::PHOTO,
        FilesEntryIconKind::Audio => &MacIcon::MUSIC_NOTE,
        FilesEntryIconKind::Video => &MacIcon::FILM,
        FilesEntryIconKind::Executable => &MacIcon::APP_GRID,
        FilesEntryIconKind::Installer => &ICON_FILE_INSTALLER,
        FilesEntryIconKind::Shortcut => &ICON_FILE_SHORTCUT,
        FilesEntryIconKind::Book => &ICON_FILE_BOOK,
        FilesEntryIconKind::Document => &MacIcon::DOC,
    };
    if selected_on_accent {
        return (glyph, Color::WHITE);
    }
    let tint = match kind {
        FilesEntryIconKind::Folder => colors.icon_folder,
        FilesEntryIconKind::Archive => colors.icon_archive,
        FilesEntryIconKind::DiskImage => colors.icon_disk_image,
        FilesEntryIconKind::Pdf => colors.icon_pdf,
        FilesEntryIconKind::Word => colors.icon_word,
        FilesEntryIconKind::Spreadsheet => colors.icon_spreadsheet,
        FilesEntryIconKind::Presentation => colors.icon_presentation,
        FilesEntryIconKind::Markdown => colors.icon_markdown,
        FilesEntryIconKind::Text => colors.icon_text,
        FilesEntryIconKind::Config => colors.icon_config,
        FilesEntryIconKind::Code => colors.icon_code,
        FilesEntryIconKind::Web => colors.icon_web,
        FilesEntryIconKind::Script => colors.icon_script,
        FilesEntryIconKind::Database => colors.icon_database,
        FilesEntryIconKind::Font => colors.icon_font,
        FilesEntryIconKind::Vector => colors.icon_vector,
        FilesEntryIconKind::Image => colors.icon_image,
        FilesEntryIconKind::Audio => colors.icon_audio,
        FilesEntryIconKind::Video => colors.icon_video,
        FilesEntryIconKind::Executable => colors.icon_executable,
        FilesEntryIconKind::Installer => colors.icon_installer,
        FilesEntryIconKind::Shortcut => colors.icon_shortcut,
        FilesEntryIconKind::Book => colors.icon_book,
        FilesEntryIconKind::Document => colors.icon_document,
    };
    (glyph, tint)
}

/// Builds a compact `size × size` icon/thumbnail slot for list rows and column rows.
pub fn build_entry_icon_slot(
    thumbnail: Option<&Pixels>,
    kind: FilesEntryIconKind,
    size: f32,
    selected_on_accent: bool,
    colors: &FilesColors,
    _theme: &MacTheme,
) -> El {
    if let Some(px) = thumbnail {
        let radius = (size * 0.18).clamp(2.0, 8.0);
        return el()
            .size(size, size)
            .radius(radius)
            .clip_rounded(radius)
            .pixels_fit(px, SurfaceFit::Fit)
            .a11y_hidden();
    }
    let (glyph, tint) = entry_glyph_and_color(kind, colors, selected_on_accent);
    let glyph_sz = (size * 0.88).clamp(15.0, 48.0);
    el()
        .size(size, size)
        .center()
        .a11y_hidden()
        .child(icon(glyph, glyph_sz).color(tint).a11y_hidden())
}
