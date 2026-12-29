//! NanoFiles Liquid Glass sidebar: recessed Drop Shelf card, built-in & custom navigation
//! sections, and compact bottom options trigger.

use macos_kit::MacTheme;
use macos_kit::chrome::{
    MacSidebar, MacSidebarItem, MacSidebarSection, SidebarPresentationMode, SidebarRowDensity,
};
use macos_kit::icons::MacIcon;
use macos_kit::materials::apply_material_with_radius;
use macos_kit::tokens::MaterialThickness;
use rune::{El, PointerPress, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::drag::{
    OUTBOUND_DRAG_SOURCE_OPACITY, attach_shelf_item_drag, basename_of, is_droppable_sidebar_dir,
    is_outbound_dragging_path,
};
use super::entry_icon::{entry_glyph_and_color, sidebar_mac_icon};
use super::model::{
    FilesAction, FilesFileOpAction, FilesNavAction, FilesShelfAction, FilesViewAction, FilesContextMenuState, FilesCustomSidebarGroup, FilesDiskUsage, FilesShelfItem,
    FilesSidebarEntry, FilesSidebarSectionKind,
};
use super::state::NanoFilesState;
use super::win_controls::WIN_CTRL_BTN_H_DIP;

const SIDEBAR_TOP_INSET_DIP: f32 = 12.0;
const DROP_SHELF_RADIUS_DIP: f32 = 12.0;
const DROP_SHELF_EMPTY_HEIGHT_DIP: f32 = 66.0;
const DROP_SHELF_MAX_LIST_HEIGHT_DIP: f32 = 168.0;
const DROP_SHELF_ROW_HEIGHT_DIP: f32 = 26.0;
const SIDEBAR_MORE_BTN_SIZE_DIP: f32 = 28.0;

/// Builds the full-height NanoFiles sidebar.
pub fn build_sidebar(state: &NanoFilesState, theme: &MacTheme, colors: &FilesColors) -> El {
    state.drop_bounds.begin_sidebar();
    let s = files_strings(state.locale);
    let active_path = state
        .active_tab()
        .map(|tab| tab.path.as_str())
        .unwrap_or("");
    let mode = if state.tiled_sidebar {
        SidebarPresentationMode::EdgeToEdge
    } else {
        SidebarPresentationMode::FloatingGlass
    };
    let top_inset = if state.sidebar_on_right {
        WIN_CTRL_BTN_H_DIP + 19.0
    } else {
        SIDEBAR_TOP_INSET_DIP
    };

    let mut sidebar = MacSidebar::new()
        .key("nanofiles-sidebar")
        .width(state.sidebar_width)
        .mode(mode)
        .floating_surface(shell_ui::win_controls::settings_floating_sidebar_surface)
        .edge_surface(shell_ui::win_controls::settings_tiled_sidebar_surface)
        .density(SidebarRowDensity::Medium)
        .window_active(state.window_active)
        .top_inset(top_inset)
        .header_window_drag(true);

    if state.show_drop_shelf {
        sidebar = sidebar.header(build_drop_shelf(state, s, theme, colors));
    }

    sidebar = sidebar.item(
        MacSidebarItem::new("nanofiles-home", s.home_folder)
            .icon(&MacIcon::HOME)
            .selected(state.active_tab().is_some_and(|tab| tab.is_home))
            .on_select(|st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(0, super::home::HOME_PATH.into())));
            }),
    );
    sidebar = sidebar.child(el().h(8.0).a11y_hidden());
    let mut first = true;
    if state.show_quick_access && !state.quick_access.is_empty() {
        sidebar = sidebar.section(build_quick_access_section(state, s.quick_access, active_path, theme));
        first = false;
    }
    if state.show_bookmarks_section
        && let Some(sec) = build_builtin_section(
            state,
            FilesSidebarSectionKind::Bookmarks,
            s.section_bookmarks,
            "bookmarks",
            active_path,
            first,
            theme,
            colors,
        )
    {
        first = false;
        sidebar = sidebar.section(sec);
    }

    for group in &state.custom_sidebar_groups {
        sidebar = sidebar.child(build_custom_group_child(
            group,
            active_path,
            state,
            first,
            theme,
            colors,
        ));
        first = false;
    }

    let remaining: [(FilesSidebarSectionKind, &str, &str, bool); 3] = [
        (
            FilesSidebarSectionKind::Cloud,
            s.section_cloud,
            "cloud",
            state.show_cloud,
        ),
        (
            FilesSidebarSectionKind::Locations,
            s.section_locations,
            "locations",
            state.show_locations_section,
        ),
        (
            FilesSidebarSectionKind::Network,
            s.section_network,
            "network",
            true,
        ),
    ];

    for (kind, title, slug, visible) in remaining {
        if !visible {
            continue;
        }
        if let Some(sec) =
            build_builtin_section(state, kind, title, slug, active_path, first, theme, colors)
        {
            first = false;
            sidebar = sidebar.section(sec);
        }
    }

    if let Some(smart_sec) =
        super::search_highlight::build_smart_folders_sidebar_section(state, active_path, first, theme)
    {
        first = false;
        sidebar = sidebar.section(smart_sec);
    }

    if let Some(tags_sec) =
        super::fs_badges::build_tags_sidebar_section(state, active_path, first, theme, colors)
    {
        sidebar = sidebar.section(tags_sec);
    }

    sidebar = sidebar.footer(build_sidebar_footer(state, s, theme, colors));
    sidebar.build(theme).h_full().min_h(0.0)
        .on_secondary_press(|st: &mut NanoFilesState, press: PointerPress, _| {
            st.dismiss_popups();
            st.sidebar_menu_point = Some([press.x, press.y]);
            st.open_toolbar_menu = Some(super::model::FilesToolbarMenu::SidebarMore);
        })
}

#[allow(clippy::too_many_arguments)]
fn build_builtin_section(
    state: &NanoFilesState,
    kind: FilesSidebarSectionKind,
    title: &str,
    slug: &str,
    active_path: &str,
    first: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<MacSidebarSection> {
    let items: Vec<&FilesSidebarEntry> = state
        .sidebar_items
        .iter()
        .filter(|entry| entry.section == kind)
        .collect();
    if items.is_empty() {
        return None;
    }
    let mut section = MacSidebarSection::new(title)
        .key(format!("nanofiles-sec-{slug}"))
        .first_section(first)
        .reveal_chevron(false);
    if kind == FilesSidebarSectionKind::Network {
        let s_net = files_strings(state.locale);
        section = section.trailing(sidebar_button(
            "nf-add-remote-server".to_owned(),
            s_net.remote_add_server,
            &MacIcon::PLUS,
            |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dialog = super::model::FilesDialogState::AddRemoteConnection {
                    protocol: super::model::FilesRemoteProtocol::WebDav,
                    allow_insecure_plaintext: false,
                };
                st.sync_dialog_edits();
            },
        ));
    }

    for entry in items {
        let nav_path = entry.path.clone();
        let selected = paths_equal_ignore_case(active_path, &entry.path);
        let mut item = MacSidebarItem::new(format!("nanofiles-sb-{}", entry.id), &entry.label)
            .icon(sidebar_mac_icon(entry.icon))
            .selected(selected)
            .density(SidebarRowDensity::Medium)
            .window_active(state.window_active)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                let pane = st.active_pane;
                st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(pane, nav_path.clone())));
            });
        if entry.icon == super::model::FilesSidebarIcon::RemovableDrive {
            let path = entry.path.clone();
            item = item.trailing(sidebar_button(
                format!("nf-eject-{}", entry.id),
                files_strings(state.locale).sb_eject,
                &MacIcon::CHEVRON_UP,
                move |st| {
                    st.dismiss_popups();
                    if st.confirm_eject_disk {
                        st.dialog = super::model::FilesDialogState::ConfirmEject(path.clone());
                    } else {
                        st.dispatch(FilesAction::Nav(FilesNavAction::EjectDisk(path.clone())));
                    }
                },
            ));
        } else if entry.icon == super::model::FilesSidebarIcon::RemoteServer
            && let Some(conn_id) = entry.id.strip_prefix("remote-")
        {
            let remove_id = conn_id.to_owned();
            item = item.trailing(sidebar_button(
                format!("nf-rm-remote-{conn_id}"),
                files_strings(state.locale).remote_remove_server,
                &MacIcon::XMARK,
                move |st| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Nav(FilesNavAction::RemoveRemoteConnection(
                        remove_id.clone(),
                    )));
                },
            ));
        } else if let Some(badge) = &entry.badge {
            item = item.badge(badge.clone());
        }
        let built_item = wrap_droppable_sidebar_item(state, item.build(theme), &entry.path, theme);
        section = section.child(built_item);
        if kind == FilesSidebarSectionKind::Locations
            && selected
            && let Some(usage) = &entry.disk_usage
        {
            section = section.child(build_selected_disk_usage_bar(entry, usage, theme, colors));
        }
    }
    Some(section)
}

fn build_selected_disk_usage_bar(
    entry: &FilesSidebarEntry,
    usage: &FilesDiskUsage,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let ratio = usage.used_ratio();
    let pct = usage.used_percent();
    let fill_color = if ratio >= 0.90 {
        colors.disk_bar_fill_high
    } else if ratio >= 0.80 {
        colors.disk_bar_fill_warn
    } else {
        colors.disk_bar_fill_normal
    };
    let used_weight = ratio.max(0.02);
    let free_weight = (1.0 - used_weight).max(0.0);

    let mut track = row()
        .key(format!("nanofiles-disk-track-{}", entry.id))
        .w_full()
        .h(5.0)
        .radius(2.5)
        .clip_rounded(2.5)
        .fill(colors.disk_bar_track);
    if ratio > 0.0 {
        track = track.child(
            el().key(format!("nanofiles-disk-fill-{}", entry.id))
                .w(0.0)
                .grow(used_weight)
                .h_full()
                .radius(2.5)
                .fill(fill_color)
                .a11y_hidden(),
        );
    }
    if free_weight > 0.0 {
        track = track.child(
            el().w(0.0)
                .grow(free_weight)
                .h_full()
                .a11y_hidden(),
        );
    }

    col()
        .key(format!("nanofiles-disk-usage-{}", entry.id))
        .w_full()
        .px(10.0)
        .pt(3.0)
        .pb(6.0)
        .gap(4.0)
        .child(track)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(&usage.summary_label)
                        .font(TextStyle::new(10.5, 450.0))
                        .color(palette.label_secondary)
                        .truncate()
                        .shrink(),
                )
                .child(spacer())
                .child(
                    text(format!("{pct}%"))
                        .font(TextStyle::new(10.5, 580.0))
                        .color(palette.label_secondary),
                ),
        )
}

fn sidebar_button(
    key: String,
    label: &'static str,
    glyph: &'static rune::Icon,
    action: impl Fn(&mut NanoFilesState) + 'static,
) -> El {
    el().key(key)
        .label(label)
        .help(label)
        .w(20.0)
        .h(20.0)
        .center()
        .on_press(action)
        .child(icon(glyph, 11.0).a11y_hidden())
}

fn build_quick_access_section(
    state: &NanoFilesState,
    title: &str,
    active_path: &str,
    theme: &MacTheme,
) -> MacSidebarSection {
    let mut section = MacSidebarSection::new(title)
        .key("nanofiles-sec-quick")
        .reveal_chevron(false);
    for (idx, path) in state.quick_access.iter().take(5).enumerate() {
        let target = path.clone();
        let item = MacSidebarItem::new(format!("nanofiles-quick-{idx}"), basename_of(path))
            .icon(&MacIcon::FOLDER)
            .selected(paths_equal_ignore_case(active_path, path))
            .density(SidebarRowDensity::Medium)
            .window_active(state.window_active)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(st.active_pane, target.clone())));
            })
            .build(theme);
        section = section.child(wrap_droppable_sidebar_item(state, item, path, theme));
    }
    section
}

fn build_custom_group_child(
    group: &FilesCustomSidebarGroup,
    active_path: &str,
    state: &NanoFilesState,
    first: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let mut section = build_custom_group_section(group, active_path, state, first, theme)
        .window_active(state.window_active)
        .build(theme);
    let id = group.id.clone();
    let hover_id = id.clone();
    if state.group_hover.as_ref() == Some(&id) && state.sidebar_drop_hover_path.is_none() {
        section = section
            .radius(8.0)
            .fill(colors.shelf_drag_bg)
            .border(1.5, colors.shelf_drag_border);
    }
    let target = id.clone();
    section
        .on_drawn_layout_tx(move |st: &mut NanoFilesState, rect, tx| {
            st.drop_bounds.set_group(&id, rect, tx.scale());
            tx.live_only();
        })
        .on_drop_hover(move |st: &mut NanoFilesState, hovered, _| {
            if hovered {
                st.sidebar_drop_hover_path = None;
                st.group_hover = Some(hover_id.clone());
            } else if st.group_hover.as_deref() == Some(hover_id.as_str()) {
                st.group_hover = None;
            }
        })
        .on_drop_files(move |st: &mut NanoFilesState, paths, _| {
            st.group_hover = None;
            st.dispatch(FilesAction::Nav(FilesNavAction::PinFolders {
                group: target.clone(),
                paths: paths
                    .iter()
                    .filter(|p| p.is_dir())
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
            }));
        })
}

fn wrap_droppable_sidebar_item(
    state: &NanoFilesState,
    mut item_el: El,
    path: &str,
    theme: &MacTheme,
) -> El {
    if !is_droppable_sidebar_dir(path) {
        return item_el;
    }
    let is_drop_hover = state
        .sidebar_drop_hover_path
        .as_deref()
        .is_some_and(|p| paths_equal_ignore_case(p, path));
    if is_drop_hover {
        item_el = item_el
            .radius(8.0)
            .continuous_corners()
            .fill(theme.accent_color().alpha(if theme.dark { 0.28 } else { 0.18 }))
            .border(1.5, theme.accent_color());
    }
    let hover_path = path.to_owned();
    let drop_path = path.to_owned();
    let item_el = item_el
        .on_drop_hover(move |st: &mut NanoFilesState, hovered, _| {
            if hovered {
                st.group_hover = None;
                st.sidebar_drop_hover_path = Some(hover_path.clone());
            } else if st
                .sidebar_drop_hover_path
                .as_deref()
                .is_some_and(|p| paths_equal_ignore_case(p, &hover_path))
            {
                st.sidebar_drop_hover_path = None;
            }
        })
        .on_drop_files(move |st: &mut NanoFilesState, paths, tx| {
            st.sidebar_drop_hover_path = None;
            st.group_hover = None;
            let list: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            if !list.is_empty() {
                let mods = tx.mods();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::DropFilesIntoPath {
                    target_path: drop_path.clone(),
                    paths: list,
                    is_move: mods.shift && !mods.ctrl,
                }));
            }
        });
    state.drop_bounds.sidebar_folder(item_el, path)
}

fn build_custom_group_section(
    group: &FilesCustomSidebarGroup,
    active_path: &str,
    state: &NanoFilesState,
    first: bool,
    theme: &MacTheme,
) -> MacSidebarSection {
    let s = files_strings(state.locale);
    let add_id = group.id.clone();
    let remove_id = group.id.clone();
    let controls = row()
        .center_y()
        .child(sidebar_button(
            format!("nf-group-add-{}", group.id),
            s.sb_add_current,
            &MacIcon::PLUS,
            move |st| st.dispatch(FilesAction::Nav(FilesNavAction::AddCurrentFolderToGroup(add_id.clone()))),
        ))
        .child(sidebar_button(
            format!("nf-group-remove-{}", group.id),
            s.sb_remove_group,
            &MacIcon::XMARK,
            move |st| st.dispatch(FilesAction::Nav(FilesNavAction::RemoveSidebarGroup(remove_id.clone()))),
        ));
    let mut section = MacSidebarSection::new(&group.title)
        .key(format!("nanofiles-sec-custom-{}", group.id))
        .trailing(controls)
        .first_section(first)
        .reveal_chevron(false);

    for (idx, path) in group.paths.iter().enumerate() {
        let nav_path = path.clone();
        let label = basename_of(path);
        let remove_path = path.clone();
        let remove_id = group.id.clone();
        let selected = paths_equal_ignore_case(active_path, path);
        let item = MacSidebarItem::new(format!("nanofiles-sb-cg-{}-{idx}", group.id), label)
            .icon(&MacIcon::FOLDER)
            .selected(selected)
            .density(SidebarRowDensity::Medium)
            .window_active(state.window_active)
            .trailing(sidebar_button(
                format!("nf-remove-{}-{idx}", group.id),
                s.sb_remove_path,
                &MacIcon::MINUS,
                move |st| {
                    st.dispatch(FilesAction::Nav(FilesNavAction::RemoveGroupPath {
                        group: remove_id.clone(),
                        path: remove_path.clone(),
                    }))
                },
            ))
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                let pane = st.active_pane;
                st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(pane, nav_path.clone())));
            })
            .build(theme);
        section = section.child(wrap_droppable_sidebar_item(state, item, path, theme));
    }
    section
}

fn build_drop_shelf(
    state: &NanoFilesState,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let border_color = if state.shelf_drag_hover {
        colors.shelf_drag_border
    } else {
        colors.shelf_border
    };
    let surface_fill = if state.shelf_drag_hover {
        colors.shelf_drag_bg
    } else {
        colors.shelf_bg
    };

    let inner = if state.shelf_items.is_empty() {
        col()
            .key("nanofiles-shelf-empty")
            .w_full()
            .h(DROP_SHELF_EMPTY_HEIGHT_DIP)
            .center()
            .child(
                text(s.shelf_empty_hint)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(if state.shelf_drag_hover {
                        theme.accent_color()
                    } else {
                        palette.label_tertiary
                    }),
            )
    } else {
        build_populated_shelf_list(state, theme, colors)
    };

    let base_card = el()
        .key("nanofiles-drop-shelf")
        .role("region")
        .label(s.shelf_title)
        .w_full()
        .radius(DROP_SHELF_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(DROP_SHELF_RADIUS_DIP)
        .fill(surface_fill)
        .border(if state.shelf_drag_hover { 1.5 } else { 1.0 }, border_color)
        .no_window_drag()
        .hit()
        .on_layout_tx(|st: &mut NanoFilesState, rect, tx: &mut Tx| {
            st.drop_bounds.set_shelf(rect, tx.scale());
            tx.live_only();
        })
        .on_drop_hover(|st: &mut NanoFilesState, hovered, _tx: &mut Tx| {
            st.shelf_drag_hover = hovered;
        })
        .on_drop_files(|st: &mut NanoFilesState, paths, _tx: &mut Tx| {
            st.shelf_drag_hover = false;
            let list: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            if !list.is_empty() {
                st.dispatch(FilesAction::Shelf(FilesShelfAction::DropPaths(list)));
            }
        })
        .on_secondary_press(
            |st: &mut NanoFilesState, press: PointerPress, _tx: &mut Tx| {
                st.open_toolbar_menu = None;
                st.show_transfer_popover = false;
                let ctx = FilesContextMenuState {
                    open: true,
                    x_dip: press.x,
                    y_dip: press.y,
                    target_paths: Vec::new(),
                    is_background: true,
                    is_shelf_background: true,
                    from_shelf: true,
                    ..Default::default()
                };
                st.context_menu = ctx.clone();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenContextMenu(ctx)));
            },
        )
        .child(inner);

    if theme.reduce_transparency {
        base_card
    } else {
        apply_material_with_radius(
            base_card,
            theme,
            MaterialThickness::UltraThin,
            DROP_SHELF_RADIUS_DIP,
        )
    }
}

fn build_populated_shelf_list(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let mut list = col()
        .key("nanofiles-shelf-list")
        .role("list")
        .w_full()
        .min_w(0.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0);

    for (idx, item) in state.shelf_items.iter().enumerate() {
        list = list.child(build_shelf_item_row(state, idx, item, theme, colors));
    }

    col()
        .key("nanofiles-shelf-populated")
        .w_full()
        .min_w(0.0)
        .min_h(DROP_SHELF_EMPTY_HEIGHT_DIP)
        .max_h(DROP_SHELF_MAX_LIST_HEIGHT_DIP)
        .scroll(ScrollSpec::default())
        .child(list)
}

fn build_shelf_item_row(
    state: &NanoFilesState,
    idx: usize,
    item: &FilesShelfItem,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let (glyph, tint) = entry_glyph_and_color(item.icon, colors, false);
    let ctx_path = item.path.clone();
    let drag_path = item.path.clone();
    let is_dir = item.is_dir;
    let is_dragging = is_outbound_dragging_path(state, &item.path);

    attach_shelf_item_drag(
        row()
            .key(format!("nanofiles-shelf-item-{idx}"))
            .role("listitem")
            .label(&item.name)
            .help(item.path.clone())
            .w_full()
            .min_w(0.0)
            .h(DROP_SHELF_ROW_HEIGHT_DIP)
            .px(6.0)
            .gap(6.0)
            .radius(6.0)
            .continuous_corners()
            .center_y()
            .opacity(if is_dragging {
                OUTBOUND_DRAG_SOURCE_OPACITY
            } else {
                1.0
            })
            .hover(colors.shelf_item_hover_bg)
            .no_window_drag()
            .hit(),
        drag_path,
        is_dir,
    )
        .on_secondary_press(
            move |st: &mut NanoFilesState, press: PointerPress, _tx: &mut Tx| {
                st.open_toolbar_menu = None;
                st.show_transfer_popover = false;
                let ctx = FilesContextMenuState {
                    open: true,
                    x_dip: press.x,
                    y_dip: press.y,
                    target_paths: vec![ctx_path.clone()],
                    is_background: false,
                    is_shelf_background: false,
                    from_shelf: true,
                    ..Default::default()
                };
                st.context_menu = ctx.clone();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenContextMenu(ctx)));
            },
        )
        .child(icon(glyph, 15.0).color(tint).a11y_hidden())
        .child(
            text(&item.name)
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
}

fn build_sidebar_footer(
    state: &NanoFilesState,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let collapse_glyph = if state.sidebar_on_right {
        &MacIcon::CHEVRON_RIGHT
    } else {
        &MacIcon::CHEVRON_LEFT
    };
    let collapse_btn = el()
        .key("nanofiles-sidebar-collapse")
        .role("button")
        .label(s.sidebar_collapse)
        .help(s.sidebar_collapse)
        .size(SIDEBAR_MORE_BTN_SIZE_DIP, SIDEBAR_MORE_BTN_SIZE_DIP)
        .radius(8.0)
        .center()
        .hover(colors.row_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(|st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.sidebar_collapsed = true;
            st.dispatch(FilesAction::View(FilesViewAction::ToggleSidebarCollapsed));
        })
        .child(
            icon(collapse_glyph, 14.0)
                .color(palette.label_secondary)
                .a11y_hidden(),
        );

    let more_btn = el()
        .key("nanofiles-sidebar-more")
        .role("button")
        .label(s.sidebar_more)
        .help(s.sidebar_more)
        .size(SIDEBAR_MORE_BTN_SIZE_DIP, SIDEBAR_MORE_BTN_SIZE_DIP)
        .radius(8.0)
        .center()
        .hover(colors.row_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(|st: &mut NanoFilesState| {
            st.sidebar_menu_point = None;
            st.dispatch(FilesAction::View(FilesViewAction::ToggleSidebarMoreMenu));
        })
        .child(
            icon(&MacIcon::ELLIPSIS_CIRCLE, 15.0)
                .color(palette.label_secondary)
                .a11y_hidden(),
        );

    let footer_row = if state.sidebar_on_right {
        row()
            .w_full()
            .center_y()
            .child(more_btn)
            .child(spacer())
            .child(collapse_btn)
    } else {
        row()
            .w_full()
            .center_y()
            .child(collapse_btn)
            .child(spacer())
            .child(more_btn)
    };

    col()
        .key("nanofiles-sidebar-footer")
        .w_full()
        .gap(6.0)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline))
        .child(footer_row)
}

/// Builds the corner floating expand button shown when the sidebar is collapsed.
pub fn build_sidebar_expand_button(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(state.locale);
    let palette = theme.palette();
    let expand_glyph = if state.sidebar_on_right {
        &MacIcon::CHEVRON_LEFT
    } else {
        &MacIcon::CHEVRON_RIGHT
    };
    el()
        .key("nanofiles-sidebar-expand")
        .role("button")
        .label(s.sidebar_expand)
        .help(s.sidebar_expand)
        .size(SIDEBAR_MORE_BTN_SIZE_DIP, SIDEBAR_MORE_BTN_SIZE_DIP)
        .radius(8.0)
        .continuous_corners()
        .center()
        .fill(colors.shelf_bg)
        .border(theme.hairline_dip(), colors.hairline)
        .hover(colors.row_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(|st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.sidebar_collapsed = false;
            st.dispatch(FilesAction::View(FilesViewAction::ToggleSidebarCollapsed));
        })
        .child(
            icon(expand_glyph, 14.0)
                .color(palette.label_secondary)
                .a11y_hidden(),
        )
}

fn paths_equal_ignore_case(a: &str, b: &str) -> bool {
    let a = a.trim_end_matches(['\\', '/']);
    let b = b.trim_end_matches(['\\', '/']);
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}
