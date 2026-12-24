//! Collapsible Explorer left sidebar: internal archive directory tree (15pt/level)
//! and quick filter list with live counts.

use macos_kit::chrome::{
    MacSidebar, MacSidebarItem, MacSidebarSection, SidebarPresentationMode, SidebarRowDensity,
};
use macos_kit::icons::MacIcon;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use super::model::{
    ARCHIVE_SIDEBAR_WIDTH_DIP, ARCHIVE_TREE_INDENT_DIP, ArchiveAction, ArchiveQuickFilter,
    ArchiveTabState, ArchiveTreeNode,
};
use super::state::NanoArchiveState;

/// Builds the Explorer left sidebar respecting `state.tiled_sidebar`.
pub fn build_tree_sidebar(
    state: &NanoArchiveState,
    tab: &ArchiveTabState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = archive_strings(state.locale);
    let mode = if state.tiled_sidebar {
        SidebarPresentationMode::EdgeToEdge
    } else {
        SidebarPresentationMode::FloatingGlass
    };

    let tree_block = build_tree_section(tab, s, theme, colors);
    let filter_sec = build_filter_section(state, tab, s);

    MacSidebar::new()
        .key("archive-explorer-sidebar")
        .width(ARCHIVE_SIDEBAR_WIDTH_DIP)
        .mode(mode)
        .floating_surface(shell_ui::win_controls::settings_floating_sidebar_surface)
        .edge_surface(shell_ui::win_controls::settings_tiled_sidebar_surface)
        .density(SidebarRowDensity::Medium)
        .window_active(state.window_active)
        .top_inset(14.0)
        .header_window_drag(true)
        .child(tree_block)
        .child(
            el().w_full()
                .my(8.0)
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
        .section(filter_sec)
        .build(theme)
        .h_full()
        .min_h(0.0)
}

fn build_tree_section(
    tab: &ArchiveTabState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let mut tree_col = col()
        .key("archive-tree-section")
        .w_full()
        .gap(2.0)
        .child(
            row()
                .w_full()
                .px(8.0)
                .pt(2.0)
                .pb(5.0)
                .child(
                    text(s.sidebar_tree)
                        .font(TextStyle::new(11.0, 620.0))
                        .color(palette.label_secondary),
                ),
        );

    let visible_nodes = visible_tree_nodes(&tab.tree_nodes);
    for (idx, node) in visible_nodes.into_iter().enumerate() {
        let selected = tab.current_dir == node.path;
        tree_col = tree_col.child(build_tree_row(node, idx, selected, theme, colors));
    }

    tree_col
}

fn visible_tree_nodes(nodes: &[ArchiveTreeNode]) -> Vec<&ArchiveTreeNode> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut collapsed_depth: Option<u16> = None;

    for node in nodes {
        if let Some(cd) = collapsed_depth {
            if node.depth > cd {
                continue;
            }
            collapsed_depth = None;
        }
        out.push(node);
        if node.has_children && !node.expanded {
            collapsed_depth = Some(node.depth);
        }
    }
    out
}

fn build_tree_row(
    node: &ArchiveTreeNode,
    idx: usize,
    selected: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let indent = f32::from(node.depth) * ARCHIVE_TREE_INDENT_DIP;
    let is_root = node.path.is_empty();
    let select_path = node.path.clone();
    let toggle_path = node.path.clone();

    let bg = if selected {
        colors.status_pill_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if selected {
        theme.accent_color()
    } else {
        palette.label_primary
    };

    let disclosure = if node.has_children {
        let glyph = if node.expanded {
            &MacIcon::LIST_DISCLOSURE_DOWN
        } else {
            &MacIcon::LIST_DISCLOSURE_RIGHT
        };
        el().key(format!("archive-tree-disc-{idx}"))
            .role("button")
            .label(&node.name)
            .size(16.0, 16.0)
            .radius(4.0)
            .center()
            .hover(colors.row_hover_bg)
            .hit()
            .on_press(move |st: &mut NanoArchiveState| {
                st.toggle_tree_node(&toggle_path);
            })
            .child(
                icon(glyph, 9.5)
                    .color(palette.label_secondary)
                    .a11y_hidden(),
            )
    } else {
        el().size(16.0, 16.0).a11y_hidden()
    };

    let folder_icon = if is_root {
        &MacIcon::ARCHIVE_BOX
    } else {
        &MacIcon::FOLDER
    };
    let icon_color = if selected {
        theme.accent_color()
    } else if is_root {
        colors.icon_archive
    } else {
        colors.icon_folder
    };

    row()
        .key(format!("archive-tree-row-{idx}"))
        .role("treeitem")
        .label(&node.name)
        .w_full()
        .h(26.0)
        .pl(6.0 + indent)
        .pr(8.0)
        .gap(4.0)
        .radius(7.0)
        .continuous_corners()
        .center_y()
        .fill(bg)
        .hover(if selected { bg } else { colors.row_hover_bg })
        .hit()
        .on_press(move |st: &mut NanoArchiveState| {
            st.select_tree_dir(select_path.clone());
        })
        .child(disclosure)
        .child(icon(folder_icon, 13.5).color(icon_color).a11y_hidden())
        .child(
            text(&node.name)
                .font(TextStyle::new(12.5, if selected { 600.0 } else { 460.0 }))
                .color(fg)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(spacer())
        .child(
            text(node.item_count.to_string())
                .font(TextStyle::new(11.0, 480.0).tabular_nums())
                .color(palette.label_tertiary),
        )
}

fn build_filter_section(
    state: &NanoArchiveState,
    tab: &ArchiveTabState,
    s: &ArchiveStrings,
) -> MacSidebarSection {
    let (all_n, doc_n, img_n, enc_n) = state.filter_counts();
    let specs = [
        (
            "archive-filter-all",
            s.filter_all,
            &MacIcon::ARCHIVE_BOX,
            ArchiveQuickFilter::All,
            all_n,
        ),
        (
            "archive-filter-docs",
            s.filter_docs,
            &MacIcon::DOC,
            ArchiveQuickFilter::Documents,
            doc_n,
        ),
        (
            "archive-filter-images",
            s.filter_images,
            &MacIcon::PHOTO,
            ArchiveQuickFilter::Images,
            img_n,
        ),
        (
            "archive-filter-encrypted",
            s.filter_encrypted,
            &MacIcon::LOCK,
            ArchiveQuickFilter::Encrypted,
            enc_n,
        ),
    ];

    let mut sec = MacSidebarSection::new(s.sidebar_filters)
        .key("archive-sec-filters")
        .first_section(false)
        .reveal_chevron(false);

    for (key, label, glyph, filter, count) in specs {
        sec = sec.item(
            MacSidebarItem::new(key, label)
                .icon(glyph)
                .badge(count.to_string())
                .selected(tab.quick_filter == filter)
                .window_active(state.window_active)
                .on_select(move |st: &mut NanoArchiveState| {
                    st.dismiss_popups();
                    if let Some(t) = st.active_tab_mut() {
                        t.quick_filter = filter;
                        t.scroll_offset = 0.0;
                    }
                    st.emit(ArchiveAction::SetQuickFilter(filter));
                }),
        );
    }

    sec
}
