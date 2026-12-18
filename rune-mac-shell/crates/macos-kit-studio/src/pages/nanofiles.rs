//! NanoFiles Specimen & Gallery Page:
//! - All 19 SF-style pure vector file-management `MacIcon` glyphs
//! - Composite Finder-style shell specimen: floating glass `MacSidebar` + recessed Drop Shelf,
//!   floating glass toolbar capsules, and a 100,000-row virtualized zebra `MacTable` driven by
//!   `compute_virtual_slice` and `type_ahead_jump`
//! - Full Light / Dark / Reduce Transparency fidelity.

use macos_kit::chrome::{
    MacSidebar, MacSidebarItem, MacSidebarSection, MacToolbarGroup, MacTrafficLights,
    SidebarPresentationMode, SidebarRowDensity, TrafficLightSize, mac_toolbar_glass_button,
    mac_toolbar_island_button,
};
use macos_kit::containers::list_table::{
    ListRowDensity, MacTable, MacTableCell, MacTableColumn, MacTableRow, VirtualViewportSlice,
    VirtualViewportSpec, compute_virtual_slice, mac_table_thumbnail_icon, type_ahead_jump,
};
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::materials::apply_material_with_radius;
use macos_kit::tokens::glass::{MaterialThickness, ScrollEdgeStyle};
use macos_kit::tokens::typography::{MacTextRole, MacTextStyleExt, MacTypography};
use macos_kit::ControlSize;
use rune::{Align, Color, El, Icon, Tx, col, el, icon, row, spacer, text};

use crate::stage::{page_header, stage_card};
use crate::state::{StudioPageId, StudioState};

const VIRTUAL_TOTAL_ROWS: usize = 100_000;
const VIRTUAL_VIEWPORT_ROWS: usize = 8;
const VIRTUAL_ROW_HEIGHT_DIP: f32 = 28.0;

/// All 19 newly introduced SF-style NanoFiles icons showcased on this page.
pub const NANOFILES_ICONS: [(&str, &str, &Icon); 19] = [
    ("TERMINAL", "Terminal", &MacIcon::TERMINAL),
    ("VIEW_GRID", "View Grid", &MacIcon::VIEW_GRID),
    ("VIEW_LIST", "View List", &MacIcon::VIEW_LIST),
    ("VIEW_COLUMNS", "View Columns", &MacIcon::VIEW_COLUMNS),
    ("ELLIPSIS_CIRCLE", "More", &MacIcon::ELLIPSIS_CIRCLE),
    ("ARROW_UP_ARROW_DOWN", "Sort", &MacIcon::ARROW_UP_ARROW_DOWN),
    ("SIDEBAR_RIGHT", "Inspector", &MacIcon::SIDEBAR_RIGHT),
    ("SPLIT_PANES", "Split Panes", &MacIcon::SPLIT_PANES),
    ("DESKTOP", "Desktop", &MacIcon::DESKTOP),
    ("DOWNLOAD_CIRCLE", "Downloads", &MacIcon::DOWNLOAD_CIRCLE),
    ("HOME", "Home", &MacIcon::HOME),
    ("FILM", "Movies", &MacIcon::FILM),
    ("MUSIC_NOTE", "Music", &MacIcon::MUSIC_NOTE),
    ("PHOTO", "Pictures", &MacIcon::PHOTO),
    ("APP_GRID", "Apps", &MacIcon::APP_GRID),
    ("CLOUD", "Cloud", &MacIcon::CLOUD),
    ("HARD_DRIVE", "Drive", &MacIcon::HARD_DRIVE),
    ("NETWORK_SERVER", "Network", &MacIcon::NETWORK_SERVER),
    ("ARCHIVE_BOX", "Archive", &MacIcon::ARCHIVE_BOX),
];

const SAMPLE_FILENAMES: [&str; 8] = [
    "Archive_2026_Build.zip",
    "Architecture_Notes.md",
    "Desktop_Wallpaper_5K.png",
    "Downloads_Manifest.json",
    "NanoDock_Release.dmg",
    "Project_Specs",
    "Studio_Recording.mp4",
    "System_Telemetry.csv",
];

const SAMPLE_KINDS: [&str; 8] = [
    "ZIP Archive",
    "Markdown",
    "PNG Image",
    "JSON",
    "Disk Image",
    "Folder",
    "MPEG-4 Movie",
    "CSV Document",
];

const SAMPLE_SIZES: [&str; 8] = [
    "48.2 MB", "18 KB", "6.4 MB", "42 KB", "254 MB", "--", "1.18 GB", "312 KB",
];

/// Renders the NanoFiles component specimen & 19-icon gallery page.
pub fn build(state: &StudioState) -> El {
    let theme = &state.theme;
    let mode_label = match (theme.dark, theme.reduce_transparency) {
        (true, true) => theme.tr("Dark · Reduce Transparency", "暗色 · 减弱透明"),
        (true, false) => theme.tr("Dark · Liquid Glass", "暗色 · 液态玻璃"),
        (false, true) => theme.tr("Light · Reduce Transparency", "亮色 · 减弱透明"),
        (false, false) => theme.tr("Light · Liquid Glass", "亮色 · 液态玻璃"),
    };
    let readout = text(mode_label)
        .font(MacTypography::single_line(MacTextRole::Caption1, true))
        .color(theme.palette().label_secondary);

    let header = page_header(StudioPageId::NanoFiles, theme, state.backdrop, Some(readout));

    col()
        .w_full()
        .gap(16.0)
        .child(header)
        .child(icons_gallery_card(state))
        .child(composite_specimen_card(state))
}

fn icons_gallery_card(state: &StudioState) -> El {
    let theme = &state.theme;
    let palette = theme.palette();
    let sel_idx = state.nanofiles_selected_icon.min(NANOFILES_ICONS.len() - 1);
    let (sel_const, sel_label, sel_ic) = NANOFILES_ICONS[sel_idx];

    let mut grid = row().w_full().gaps(8.0, 8.0).flex_wrap();
    for (idx, (_const_name, label, ic)) in NANOFILES_ICONS.iter().enumerate() {
        let selected = idx == sel_idx;
        let glyph_color = if selected {
            theme.accent_color()
        } else {
            palette.label_primary
        };
        grid = grid.child(
            col()
                .key(format!("nf-icon-{idx}"))
                .role("button")
                .label(*label)
                .w(104.0)
                .py(9.0)
                .px(6.0)
                .gap(5.0)
                .items_center()
                .radius(8.0)
                .fill(if selected {
                    theme.accent_color().alpha(0.18)
                } else {
                    palette.fill_quinary
                })
                .border(
                    theme.hairline_dip(),
                    if selected {
                        theme.accent_color()
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hit()
                .on_press(move |s: &mut StudioState| s.nanofiles_selected_icon = idx)
                .child(icon(ic, 18.0).color(glyph_color))
                .child(
                    text(*label)
                        .font(MacTypography::single_line(MacTextRole::Caption2, selected))
                        .color(if selected {
                            palette.label_primary
                        } else {
                            palette.label_secondary
                        })
                        .truncate(),
                ),
        );
    }

    stage_card(
        theme.tr(
            "19 Pure Vector File-Management MacIcons (16pt · currentColor)",
            "19 枚纯矢量文件管理图标（16pt · currentColor）",
        ),
        Some(&format!(
            "{}: MacIcon::{sel_const} ({sel_label} · \"{}\")",
            theme.tr("Selected", "当前选中"),
            sel_ic.name
        )),
        theme,
        grid,
    )
}

fn composite_specimen_card(state: &StudioState) -> El {
    let theme = &state.theme;
    let palette = theme.palette();
    let slice = compute_virtual_slice(
        VirtualViewportSpec::new(
            VIRTUAL_TOTAL_ROWS,
            VIRTUAL_ROW_HEIGHT_DIP,
            (state.nanofiles_virtual_scroll_row as f32) * VIRTUAL_ROW_HEIGHT_DIP,
            (VIRTUAL_VIEWPORT_ROWS as f32) * VIRTUAL_ROW_HEIGHT_DIP,
        )
        .with_overscan(0),
    );

    let shell_frame = row()
        .key("nf-composite-shell")
        .w_full()
        .h(388.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .fill(theme.window_bg())
        .border(theme.hairline_dip(), palette.table_column_separator)
        .child(build_specimen_sidebar(state))
        .child(build_specimen_main_pane(state, slice));

    let ctx_text = match state.nanofiles_last_context_row {
        Some(idx) => format!(
            " | {} #{idx}",
            theme.tr("Last Right-Click Row", "最近右键行")
        ),
        None => String::new(),
    };
    let subtitle = format!(
        "slice={}..{} / {} · top={:.0}pt · bottom={:.0}pt · total={:.0}pt{ctx_text}",
        slice.start_index,
        slice.end_index,
        VIRTUAL_TOTAL_ROWS,
        slice.top_spacer_height,
        slice.bottom_spacer_height,
        slice.total_content_height,
    );

    stage_card(
        theme.tr(
            "NanoFiles Composite Specimen (Drop Shelf + Virtualized 100k Zebra Table)",
            "NanoFiles 组合样本（侧栏暂存架 + 10 万行虚拟化斑马纹表格）",
        ),
        Some(&subtitle),
        theme,
        col()
            .w_full()
            .gap(12.0)
            .child(build_virtual_controls_bar(state))
            .child(shell_frame),
    )
}

fn build_virtual_controls_bar(state: &StudioState) -> El {
    let theme = &state.theme;
    let ui_theme = theme.with_size(ControlSize::Small);

    let jump_btn = |key: &str, label: &str, target_row: usize| {
        let active = state.nanofiles_virtual_scroll_row == target_row;
        MacButton::new(label)
            .key(key)
            .role(if active {
                ButtonRole::Prominent
            } else {
                ButtonRole::Default
            })
            .on_press(move |s: &mut StudioState| {
                s.nanofiles_virtual_scroll_row = target_row;
                s.nanofiles_selected_row = target_row;
            })
            .build(&ui_theme)
    };

    let type_ahead_btn = MacButton::new(theme.tr("Type-Ahead \"S\"", "首字母跳转 \"S\""))
        .key("nf-type-ahead-s")
        .role(ButtonRole::Tinted)
        .on_press(|s: &mut StudioState| {
            let local_anchor = Some(s.nanofiles_selected_row % SAMPLE_FILENAMES.len());
            if let Some(hit) = type_ahead_jump(SAMPLE_FILENAMES, "s", local_anchor) {
                let base = s.nanofiles_virtual_scroll_row - (s.nanofiles_virtual_scroll_row % 8);
                let target = (base + hit).min(VIRTUAL_TOTAL_ROWS - 1);
                s.nanofiles_selected_row = target;
            }
        })
        .build(&ui_theme);

    let shelf_toggle_btn = MacButton::new(if state.nanofiles_shelf_count > 0 {
        theme.tr("Clear Shelf", "清空暂存架")
    } else {
        theme.tr("Stage 3 Files", "暂存 3 项")
    })
    .key("nf-shelf-toggle")
    .role(ButtonRole::Default)
    .on_press(|s: &mut StudioState| {
        s.nanofiles_shelf_count = if s.nanofiles_shelf_count > 0 { 0 } else { 3 };
    })
    .build(&ui_theme);

    row()
        .w_full()
        .gaps(8.0, 8.0)
        .flex_wrap()
        .center_y()
        .child(jump_btn("nf-jump-0", "Row 0 (Even)", 0))
        .child(jump_btn("nf-jump-25001", "Row 25,001 (Odd)", 25_001))
        .child(jump_btn("nf-jump-50000", "Row 50,000 (Even)", 50_000))
        .child(jump_btn("nf-jump-99992", "Row 99,992 (Tail)", 99_992))
        .child(type_ahead_btn)
        .child(shelf_toggle_btn)
}

fn build_drop_shelf(state: &StudioState) -> El {
    let theme = &state.theme;
    let palette = theme.palette();
    let count = state.nanofiles_shelf_count;

    let body = if count == 0 {
        row().w_full().h(46.0).center().child(
            text(theme.tr("Drop Shelf", "暂存架"))
                .font(MacTypography::single_line(MacTextRole::Footnote, false))
                .color(palette.label_tertiary),
        )
    } else {
        row()
            .w_full()
            .h(46.0)
            .px(10.0)
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .size(26.0, 26.0)
                    .radius(7.0)
                    .center()
                    .fill(theme.accent_color().alpha(0.18))
                    .child(icon(&MacIcon::ARCHIVE_BOX, 14.0).color(theme.accent_color())),
            )
            .child(
                col()
                    .grow(1.0)
                    .gap(1.0)
                    .child(
                        text(theme.tr("Drop Shelf", "暂存架"))
                            .font(MacTypography::single_line(MacTextRole::Caption1, true))
                            .color(palette.label_primary),
                    )
                    .child(
                        text(format!("{count} {}", theme.tr("staged items", "项暂存文件")))
                            .font(MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums())
                            .color(palette.label_secondary),
                    ),
            )
    };

    let shelf_card = apply_material_with_radius(
        el().key("nf-drop-shelf")
            .w_full()
            .radius(10.0)
            .continuous_corners()
            .border(theme.hairline_dip(), palette.table_column_separator)
            .hit()
            .on_press(|s: &mut StudioState| {
                s.nanofiles_shelf_count = (s.nanofiles_shelf_count + 1) % 5;
            })
            .child(body),
        theme,
        MaterialThickness::Thin,
        10.0,
    );

    col()
        .w_full()
        .px(10.0)
        .pb(6.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .pl(4.0)
                .pt(2.0)
                .child(
                    MacTrafficLights::new()
                        .size(TrafficLightSize::Classic12)
                        .window_active(state.window_active)
                        .build(theme),
                ),
        )
        .child(shelf_card)
}

fn build_specimen_sidebar(state: &StudioState) -> El {
    let theme = &state.theme;

    let bookmarks = MacSidebarSection::new(theme.tr("Bookmarks", "书签"))
        .key("nf-sb-bookmarks")
        .density(SidebarRowDensity::Small)
        .window_active(state.window_active)
        .item(sidebar_row(state, 0, "nf-sb-desktop", theme.tr("Desktop", "桌面"), &MacIcon::DESKTOP))
        .item(sidebar_row(state, 1, "nf-sb-downloads", theme.tr("Downloads", "下载"), &MacIcon::DOWNLOAD_CIRCLE))
        .item(sidebar_row(state, 2, "nf-sb-home", theme.tr("Home", "个人目录"), &MacIcon::HOME))
        .item(sidebar_row(state, 3, "nf-sb-pictures", theme.tr("Pictures", "图片"), &MacIcon::PHOTO))
        .item(sidebar_row(state, 4, "nf-sb-music", theme.tr("Music", "音乐"), &MacIcon::MUSIC_NOTE))
        .item(sidebar_row(state, 5, "nf-sb-movies", theme.tr("Movies", "视频"), &MacIcon::FILM));

    let locations = MacSidebarSection::new(theme.tr("Locations", "位置"))
        .key("nf-sb-locations")
        .density(SidebarRowDensity::Small)
        .window_active(state.window_active)
        .item(sidebar_row(state, 6, "nf-sb-cloud", "OneDrive", &MacIcon::CLOUD))
        .item(sidebar_row(state, 7, "nf-sb-drive", "Local Disk (C:)", &MacIcon::HARD_DRIVE))
        .item(sidebar_row(state, 8, "nf-sb-net", theme.tr("Network", "网络"), &MacIcon::NETWORK_SERVER));

    el().w(208.0)
        .h_full()
        .padding(8.0)
        .child(
            MacSidebar::new()
                .key("nf-specimen-sidebar")
                .width(192.0)
                .top_inset(8.0)
                .mode(SidebarPresentationMode::FloatingGlass)
                .density(SidebarRowDensity::Small)
                .scroll_edge(ScrollEdgeStyle::Soft)
                .window_active(state.window_active)
                .child(build_drop_shelf(state))
                .section(bookmarks)
                .section(locations)
                .build(theme),
        )
}

fn sidebar_row(
    state: &StudioState,
    idx: usize,
    key: &str,
    label: &str,
    glyph: &'static Icon,
) -> MacSidebarItem {
    MacSidebarItem::new(key, label)
        .icon(glyph)
        .selected(state.nanofiles_sidebar_idx == idx)
        .window_active(state.window_active)
        .on_select(move |s: &mut StudioState| s.nanofiles_sidebar_idx = idx)
}

fn build_specimen_toolbar(state: &StudioState) -> El {
    let theme = &state.theme;
    let ui_theme = theme.with_size(ControlSize::Small);
    let palette = ui_theme.palette();

    let nav_group = MacToolbarGroup::new()
        .item(mac_toolbar_glass_button(
            "nf-tb-back",
            &MacIcon::CHEVRON_LEFT,
            "Back",
            false,
            |s: &mut StudioState, _| {
                s.nanofiles_virtual_scroll_row = s.nanofiles_virtual_scroll_row.saturating_sub(1);
            },
            &ui_theme,
        ))
        .item(mac_toolbar_glass_button(
            "nf-tb-fwd",
            &MacIcon::CHEVRON_RIGHT,
            "Forward",
            false,
            |s: &mut StudioState, _| {
                s.nanofiles_virtual_scroll_row =
                    (s.nanofiles_virtual_scroll_row + 1).min(VIRTUAL_TOTAL_ROWS - 1);
            },
            &ui_theme,
        ))
        .build(&ui_theme);

    let view_group = MacToolbarGroup::new()
        .item(mac_toolbar_glass_button(
            "nf-tb-grid",
            &MacIcon::VIEW_GRID,
            "Grid View",
            state.nanofiles_view_mode == 0,
            |s: &mut StudioState, _| s.nanofiles_view_mode = 0,
            &ui_theme,
        ))
        .item(mac_toolbar_glass_button(
            "nf-tb-list",
            &MacIcon::VIEW_LIST,
            "List View",
            state.nanofiles_view_mode == 1,
            |s: &mut StudioState, _| s.nanofiles_view_mode = 1,
            &ui_theme,
        ))
        .item(mac_toolbar_glass_button(
            "nf-tb-cols",
            &MacIcon::VIEW_COLUMNS,
            "Column View",
            state.nanofiles_view_mode == 2,
            |s: &mut StudioState, _| s.nanofiles_view_mode = 2,
            &ui_theme,
        ))
        .item(mac_toolbar_glass_button(
            "nf-tb-more",
            &MacIcon::ELLIPSIS_CIRCLE,
            "More",
            false,
            |_: &mut StudioState, _| {},
            &ui_theme,
        ))
        .build(&ui_theme);

    let term_btn = mac_toolbar_island_button(
        "nf-tb-term",
        &MacIcon::TERMINAL,
        "Open in Terminal",
        false,
        state.window_active,
        |_: &mut StudioState, _| {},
        &ui_theme,
    );

    let sort_preview = MacToolbarGroup::new()
        .item(mac_toolbar_glass_button(
            "nf-tb-sort",
            &MacIcon::ARROW_UP_ARROW_DOWN,
            "Sort",
            false,
            |_: &mut StudioState, _| {},
            &ui_theme,
        ))
        .item(mac_toolbar_glass_button(
            "nf-tb-inspector",
            &MacIcon::SIDEBAR_RIGHT,
            "Preview Pane",
            false,
            |_: &mut StudioState, _| {},
            &ui_theme,
        ))
        .build(&ui_theme);

    let split_btn = mac_toolbar_island_button(
        "nf-tb-split",
        &MacIcon::SPLIT_PANES,
        "Split Panes",
        false,
        state.window_active,
        |_: &mut StudioState, _| {},
        &ui_theme,
    );

    row()
        .key("nf-specimen-toolbar")
        .w_full()
        .h(46.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .border_sides(
            [0.0, 0.0, theme.hairline_dip(), 0.0],
            palette.table_column_separator,
        )
        .child(nav_group)
        .child(
            text(theme.tr("Downloads", "下载"))
                .font(MacTypography::single_line(MacTextRole::Headline, true))
                .color(palette.label_primary),
        )
        .child(spacer())
        .child(term_btn)
        .child(view_group)
        .child(sort_preview)
        .child(split_btn)
}

fn build_specimen_main_pane(state: &StudioState, slice: VirtualViewportSlice) -> El {
    let theme = &state.theme;
    let palette = theme.palette();

    let rows = slice.range().map(|global_idx| {
        let sample_idx = global_idx % SAMPLE_FILENAMES.len();
        let file_icon = match sample_idx {
            0 => &MacIcon::ARCHIVE_BOX,
            2 => &MacIcon::PHOTO,
            4 => &MacIcon::HARD_DRIVE,
            5 => &MacIcon::FOLDER,
            6 => &MacIcon::FILM,
            _ => &MacIcon::DOC,
        };
        let label = format!("{} #{global_idx:05}", SAMPLE_FILENAMES[sample_idx]);
        let parity_tag = if global_idx % 2 == 1 { "zebra" } else { "clear" };
        MacTableRow::new(
            format!("nf-vrow-{global_idx}"),
            vec![
                MacTableCell::text(label),
                MacTableCell::text(format!("{} ({parity_tag})", SAMPLE_KINDS[sample_idx])),
                MacTableCell::tabular(SAMPLE_SIZES[sample_idx]),
            ],
        )
        .thumbnail(mac_table_thumbnail_icon(
            file_icon,
            theme.accent_color(),
            theme,
        ))
        .zebra_index(global_idx)
        .selected(state.nanofiles_selected_row == global_idx)
        .on_press_tx(move |s: &mut StudioState, tx: &mut Tx| {
            s.set_widget_focus(Some("nf-virtual-table"));
            tx.focus("nf-virtual-table", false);
            s.nanofiles_selected_row = global_idx;
        })
        .on_secondary_press(move |s: &mut StudioState, _press, _tx| {
            s.nanofiles_selected_row = global_idx;
            s.nanofiles_last_context_row = Some(global_idx);
        })
    });

    // Display the materialized virtual slice directly inside the fixed specimen window (spacers
    // are verified in `compute_virtual_slice` and live subtitle readout; setting `row_index_offset`
    // + `zebra_index` proves alternating zebra stability across any global scroll offset).
    let table = MacTable::new()
        .key("nf-virtual-table")
        .focus_manager(&state.focus)
        .row_density(ListRowDensity::Standard)
        .row_index_offset(slice.start_index)
        .column(MacTableColumn::new("name", theme.tr("Name", "名称")).flex(1.8))
        .column(MacTableColumn::new("kind", theme.tr("Kind", "种类")).width(184.0))
        .column(
            MacTableColumn::new("size", theme.tr("Size", "大小"))
                .width(86.0)
                .align(Align::End),
        )
        .alternating_rows(true)
        .column_separators(true)
        .window_active(state.window_active)
        .rows(rows)
        .build(theme);

    let bottom_bar = row()
        .key("nf-specimen-pathbar")
        .w_full()
        .h(28.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .border_sides(
            [theme.hairline_dip(), 0.0, 0.0, 0.0],
            palette.table_column_separator,
        )
        .child(icon(&MacIcon::HARD_DRIVE, 12.0).color(palette.label_secondary))
        .child(
            text("C:  ▸  Users  ▸  Downloads")
                .font(MacTypography::single_line(MacTextRole::Caption1, false))
                .color(palette.label_secondary),
        )
        .child(spacer())
        .child(
            text(format!(
                "{} {} · #{} {}",
                VIRTUAL_TOTAL_ROWS,
                theme.tr("items", "项"),
                state.nanofiles_selected_row,
                theme.tr("selected", "已选中"),
            ))
            .font(MacTypography::single_line(MacTextRole::Caption1, false).tabular_nums())
            .color(palette.label_tertiary),
        );

    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(build_specimen_toolbar(state))
        .child(el().grow(1.0).w_full().min_h(0.0).clip_rounded(0.0).child(table))
        .child(bottom_bar)
}
