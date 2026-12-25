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
        FilesSidebarIcon::Network => &MacIcon::NETWORK_SERVER,
        FilesSidebarIcon::Folder => &MacIcon::FOLDER,
        FilesSidebarIcon::Applications => &MacIcon::APP_GRID,
    }
}

/// Maps a file/folder entry kind onto its canonical `MacIcon` glyph and semantic tint color.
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
        FilesEntryIconKind::Code => &MacIcon::TERMINAL,
        FilesEntryIconKind::Image => &MacIcon::PHOTO,
        FilesEntryIconKind::Audio => &MacIcon::MUSIC_NOTE,
        FilesEntryIconKind::Video => &MacIcon::FILM,
        FilesEntryIconKind::Executable => &MacIcon::APP_GRID,
        FilesEntryIconKind::Document => &MacIcon::DOC,
    };
    if selected_on_accent {
        return (glyph, Color::WHITE);
    }
    let tint = match kind {
        FilesEntryIconKind::Folder => colors.icon_folder,
        FilesEntryIconKind::Archive => colors.icon_archive,
        FilesEntryIconKind::DiskImage => colors.icon_disk_image,
        FilesEntryIconKind::Code => colors.icon_code,
        FilesEntryIconKind::Image => colors.icon_image,
        FilesEntryIconKind::Audio => colors.icon_audio,
        FilesEntryIconKind::Video => colors.icon_video,
        FilesEntryIconKind::Executable => colors.icon_executable,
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
