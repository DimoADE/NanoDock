//! Virtual start page. Every shortcut carries its real Windows target.
use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use super::drag::basename_of;
use super::entry_icon::{entry_glyph_and_color, sidebar_mac_icon};
use super::{
    FilesAction, FilesNavAction, FilesEntryIconKind, FilesSidebarIcon, FilesSidebarSectionKind, HomeItem,
    HomeSection, NanoFilesState,
};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::files_strings;

pub const HOME_PATH: &str = "nanofiles:home";

pub(super) fn build_home(
    state: &NanoFilesState,
    width: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(state.locale);
    let palette = theme.palette();
    let mut folders: Vec<_> = state
        .sidebar_items
        .iter()
        .filter(|entry| {
            entry.section == FilesSidebarSectionKind::Bookmarks
                && entry.icon != FilesSidebarIcon::Trash
        })
        .map(|entry| (entry.label.as_str(), entry.path.as_str(), entry.icon))
        .collect();
    for path in &state.quick_access {
        if !folders.iter().any(|(_, p, _)| p.eq_ignore_ascii_case(path)) {
            folders.push((basename_of(path), path, FilesSidebarIcon::Folder));
        }
    }

    let columns = (((width - 40.0) / 158.0) as usize).clamp(2, 5);
    let mut shortcuts = col().w_full().gap(6.0);
    for (i, chunk) in folders.chunks(columns).enumerate() {
        let mut line = row().w_full().gap(8.0);
        for (j, &(title, path, glyph)) in chunk.iter().enumerate() {
            let target = path.to_owned();
            let subtitle = if glyph == FilesSidebarIcon::Folder {
                path.rsplit_once(['\\', '/'])
                    .map_or(s.local_storage, |(parent, _)| parent)
            } else {
                s.local_storage
            };
            let shortcut = row()
                .key(format!("nanofiles-home-shortcut-{}", i * columns + j))
                .role("button")
                .label(title)
                .help(path)
                .w(0.0)
                .grow(1.0)
                .min_w(0.0)
                .h(58.0)
                .px(9.0)
                .gap(10.0)
                .center_y()
                .radius(10.0)
                .hover(colors.row_hover_bg)
                .on_press(move |st: &mut NanoFilesState| {
                    st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(0, target.clone())))
                })
                .child(
                    el().size(36.0, 36.0)
                        .radius(10.0)
                        .fill(theme.accent_color().alpha(0.10))
                        .center()
                        .child(icon(sidebar_mac_icon(glyph), 21.0).color(theme.accent_color())),
                )
                .child(two_lines(title, subtitle, theme));
            line = line.child(state.drop_bounds.folder(shortcut, path, true));
        }
        for _ in chunk.len()..columns {
            line = line.child(el().w(0.0).grow(1.0));
        }
        shortcuts = shortcuts.child(line);
    }
    let mut tabs = row().w_full().gap(5.0).center_y();
    for (section, label) in [
        (HomeSection::Recent, s.recent_files),
        (HomeSection::Favorites, s.favorites),
        (HomeSection::Shared, s.shared),
    ] {
        let selected = section == state.home_section;
        tabs = tabs.child(
            row()
                .key(format!("nanofiles-home-{section:?}"))
                .role("tab")
                .label(label)
                .center()
                .h(29.0)
                .px(12.0)
                .radius(14.5)
                .fill(if selected {
                    theme.accent_color().alpha(0.14)
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(colors.row_hover_bg)
                .on_press(move |st: &mut NanoFilesState| st.home_section = section)
                .child(
                    text(label)
                        .font(TextStyle::new(13.0, 560.0))
                        .color(if selected {
                            theme.accent_color()
                        } else {
                            palette.label_secondary
                        }),
                ),
        );
    }
    let body = col()
        .w_full()
        .padding(20.0)
        .gap(14.0)
        .child(
            row()
                .center_y()
                .gap(7.0)
                .child(icon(&MacIcon::HOME, 18.0).color(theme.accent_color()))
                .child(
                    text(s.home_folder)
                        .font(TextStyle::new(21.0, 660.0))
                        .color(palette.label_primary),
                ),
        )
        .child(
            text(s.quick_access)
                .font(TextStyle::new(13.0, 600.0))
                .color(palette.label_secondary),
        )
        .child(shortcuts)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline))
        .child(tabs)
        .child(home_list(state, theme, colors));

    col()
        .key("nanofiles-home-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(colors.content_bg)
        .scroll(ScrollSpec::default())
        .child(body)
}

fn two_lines(title: &str, detail: &str, theme: &MacTheme) -> El {
    let palette = theme.palette();
    col()
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .gap(2.0)
        .child(
            text(title)
                .font(TextStyle::new(13.0, 540.0))
                .truncate()
                .color(palette.label_primary),
        )
        .child(
            text(detail)
                .font(TextStyle::new(11.5, 420.0))
                .truncate()
                .color(palette.label_secondary),
        )
}

fn home_list(state: &NanoFilesState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = files_strings(state.locale);
    let palette = theme.palette();
    let mut list = col().w_full();
    let mut folders = Vec::new();
    let (items, empty) = match state.home_section {
        HomeSection::Recent => (&state.recent_files, s.no_recent),
        HomeSection::Favorites => {
            let bookmarks = state
                .sidebar_items
                .iter()
                .filter(|item| item.id.starts_with("custom-bm-"))
                .map(|entry| &entry.path);
            for path in bookmarks.chain(state.custom_sidebar_groups.iter().flat_map(|g| &g.paths)) {
                if !folders
                    .iter()
                    .any(|item: &HomeItem| item.path.eq_ignore_ascii_case(path))
                {
                    folders.push(HomeItem {
                        name: basename_of(path).to_owned(),
                        path: path.clone(),
                        accessed: String::new(),
                        icon: FilesEntryIconKind::Folder,
                    });
                }
            }
            (&folders, s.no_favorites)
        }
        HomeSection::Shared => {
            for entry in state
                .sidebar_items
                .iter()
                .filter(|item| item.section == FilesSidebarSectionKind::Network)
            {
                folders.push(HomeItem {
                    name: entry.label.clone(),
                    path: entry.path.clone(),
                    accessed: String::new(),
                    icon: FilesEntryIconKind::Folder,
                });
            }
            (&folders, s.no_shared)
        }
    };
    if items.is_empty() {
        return el().w_full().h(92.0).center().child(
            text(empty)
                .font(TextStyle::new(13.0, 460.0))
                .color(palette.label_secondary),
        );
    }
    let mut header = row()
        .w_full()
        .px(9.0)
        .h(26.0)
        .center_y()
        .child(
            text(s.col_name)
                .font(TextStyle::new(12.0, 520.0))
                .color(palette.label_secondary),
        )
        .child(spacer());
    if state.home_section == HomeSection::Recent {
        header = header.child(
            text(s.accessed)
                .w(132.0)
                .font(TextStyle::new(12.0, 520.0))
                .color(palette.label_secondary),
        );
    }
    list = list.child(header);
    for (idx, item) in items.iter().enumerate() {
        let (glyph, tint) = entry_glyph_and_color(item.icon, colors, false);
        let target = item.path.clone();
        let folder = item.icon == FilesEntryIconKind::Folder;
        let detail = if folder {
            &item.path
        } else {
            item.path
                .rsplit_once(['\\', '/'])
                .map_or(item.path.as_str(), |(p, _)| p)
        };
        let mut line = row()
            .key(format!("nanofiles-home-item-{idx}"))
            .role("button")
            .label(&item.name)
            .help(&item.path)
            .w_full()
            .h(if state.compact_rows { 40.0 } else { 48.0 })
            .px(9.0)
            .gap(10.0)
            .radius(8.0)
            .center_y()
            .hover(colors.row_hover_bg)
            .on_press(move |st: &mut NanoFilesState| {
                st.dispatch(if folder {
                    FilesAction::Nav(FilesNavAction::Navigate(0, target.clone()))
                } else {
                    FilesAction::Nav(FilesNavAction::OpenEntry(0, target.clone()))
                });
            })
            .child(icon(glyph, 23.0).color(tint))
            .child(two_lines(&item.name, detail, theme));
        if !item.accessed.is_empty() {
            line = line.child(
                text(&item.accessed)
                    .w(132.0)
                    .font(TextStyle::new(12.0, 440.0))
                    .color(palette.label_secondary),
            );
        }
        list = list.child(state.drop_bounds.folder(line, &item.path, folder));
    }
    list
}
