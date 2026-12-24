//! 36pt multi-tab titlebar, 46pt Liquid Glass Explorer toolbar, and dropdown overlays.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacToolbarGroup, mac_toolbar_glass_button};
use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuItem};
use macos_kit::tokens::MacAccent;
use rune::{
    Color, El, Icon, Key, KeyEvent, Spring, TextStyle, Transition, Tx, col, el, icon, row, spacer,
    text, text_input,
};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};
use shell_ui::win_controls::{WinControlsStyle, build_caption_controls};

use super::model::{
    ARCHIVE_SIDEBAR_WIDTH_DIP, ARCHIVE_TITLEBAR_HEIGHT_DIP, ARCHIVE_TOOLBAR_HEIGHT_DIP,
    ArchiveAction, ArchiveCodepageOption, ArchiveHubTab, ArchiveTabState, ArchiveToolbarMenu,
    ArchiveWindowControl, ArchiveWindowMode,
};
use super::state::NanoArchiveState;

const MENU_WIDTH_DIP: f32 = 224.0;
const MENU_EDGE_MARGIN_DIP: f32 = 10.0;

/// Builds the 36pt seamless white/content-bg titlebar inside the right pane.
///
/// Hub mode intentionally omits any redundant top-left logo or title text so the full-height
/// sidebar sits cleanly with equal top/bottom margins and the top bar stays airy and minimal.
pub fn build_titlebar(state: &NanoArchiveState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = archive_strings(state.locale);
    let left_strip = match state.mode {
        ArchiveWindowMode::Explorer => build_explorer_tabs(state, s, theme, colors),
        ArchiveWindowMode::Hub | ArchiveWindowMode::CompressWizard => {
            el().key("archive-titlebar-drag-spacer")
                .grow(1.0)
                .h_full()
                .window_drag()
                .a11y_hidden()
        }
    };
    let win_ctrls = build_caption_controls(
        "archive",
        WinControlsStyle {
            locale: state.locale,
            dark: state.dark,
            reduce_transparency: state.reduce_transparency,
            window_active: state.window_active,
        },
        |st: &mut NanoArchiveState, tx: &mut Tx| { st.emit_window_control(ArchiveWindowControl::Minimize); tx.minimize(); },
        |st: &mut NanoArchiveState, tx: &mut Tx| { st.emit_window_control(ArchiveWindowControl::ToggleMaximize); tx.toggle_maximized(); },
        |st: &mut NanoArchiveState, tx: &mut Tx| { st.emit_window_control(ArchiveWindowControl::Close); tx.close_window(); },
    );

    let bar = row()
        .key("archive-titlebar")
        .w_full()
        .h(ARCHIVE_TITLEBAR_HEIGHT_DIP)
        .pl(12.0)
        .gap(8.0)
        .center_y()
        .fill(colors.content_bg)
        .window_drag()
        .child(left_strip)
        .child(build_titlebar_actions(state, s, theme, colors))
        .child(win_ctrls);

    if state.mode == ArchiveWindowMode::Explorer {
        col()
            .key("archive-titlebar-wrap")
            .w_full()
            .child(bar)
            .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
    } else {
        col().key("archive-titlebar-wrap").w_full().child(bar)
    }
}

fn build_explorer_tabs(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let active_idx = state.active_tab.min(state.tabs.len().saturating_sub(1));
    let mut strip = row()
        .key("archive-tab-strip")
        .grow(1.0).shrink().min_w(0.0).h_full().gap(4.0).center_y().clip_x().window_drag()
        .child(titlebar_icon_btn(
            "archive-tab-home", &MacIcon::HOME, s.nav_workspace, false,
            |st| {
                st.dismiss_popups();
                st.mode = ArchiveWindowMode::Hub;
                st.hub_tab = ArchiveHubTab::Workspace;
                st.emit(ArchiveAction::SelectHubTab(ArchiveHubTab::Workspace));
            },
            theme, colors,
        ));
    for (idx, tab) in state.tabs.iter().enumerate() {
        strip = strip.child(build_tab_pill(tab, idx, idx == active_idx, theme, colors));
    }
    strip.child(el().grow(1.0).min_w(0.0).h_full().window_drag().a11y_hidden())
}

fn build_tab_pill(tab: &ArchiveTabState, idx: usize, active: bool, theme: &MacTheme, colors: &FilesColors) -> El {
    let p = theme.palette();
    let badge = tab.format_badge.as_str();
    let bg = if active { colors.tab_active_bg } else { Color::TRANSPARENT };
    let badge_c = if tab.encryption_badge.is_some() {
        MacAccent::Purple.color(theme.dark, theme.high_contrast)
    } else {
        theme.accent_color()
    };

    let mut pill = row()
        .key(format!("archive-tab-{idx}")).role("tab").label(&tab.title)
        .h(26.0).min_w(84.0).max_w(200.0).shrink().px(8.0).gap(5.0).radius(7.0).continuous_corners().center_y()
        .fill(bg).hover(if active { bg } else { colors.tab_hover_bg }).no_window_drag().hit()
        .on_press(move |st: &mut NanoArchiveState| {
            st.dismiss_popups();
            st.active_tab = idx;
            st.mode = ArchiveWindowMode::Explorer;
            st.emit(ArchiveAction::SwitchTab(idx));
        })
        .child(icon(&MacIcon::ARCHIVE_BOX, 12.5).color(if active { theme.accent_color() } else { p.label_secondary }).a11y_hidden())
        .child(text(&tab.title).font(TextStyle::new(12.0, if active { 600.0 } else { 460.0 })).color(if active { p.label_primary } else { p.label_secondary }).truncate().shrink());

    if active && !badge.is_empty() {
        pill = pill.child(
            row().key(format!("archive-tab-badge-{idx}")).h(17.0).px(5.0).radius(8.5)
                .fill(badge_c.alpha(if theme.dark { 0.22 } else { 0.13 })).center()
                .child(text(badge).font(TextStyle::new(10.0, 620.0)).color(badge_c)),
        );
    }

    pill.child(
        el().key(format!("archive-tab-close-{idx}")).role("button").label("Close")
            .size(16.0, 16.0).radius(8.0).center().hover(colors.row_hover_bg).no_window_drag().hit()
            .on_press(move |st: &mut NanoArchiveState| {
                st.dismiss_popups();
                if idx < st.tabs.len() {
                    st.tabs.remove(idx);
                    if st.tabs.is_empty() { st.mode = ArchiveWindowMode::Hub; }
                    else if st.active_tab >= st.tabs.len() { st.active_tab = st.tabs.len() - 1; }
                }
                st.emit(ArchiveAction::CloseTab(idx));
            })
            .child(icon(&MacIcon::XMARK, 8.5).color(p.label_secondary).a11y_hidden()),
    )
}

fn build_titlebar_actions(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let mut actions = row().key("archive-titlebar-actions").gap(5.0).center_y().no_window_drag();
    if state.mode == ArchiveWindowMode::Explorer {
        actions = actions
            .child(titlebar_icon_btn(
                "archive-tb-new", &MacIcon::PLUS, s.new_archive, false,
                |st| {
                    st.dismiss_popups();
                    st.emit(ArchiveAction::OpenCompressWizard);
                },
                theme, colors,
            ))
            .child(titlebar_icon_btn(
                "archive-tb-tasks", &MacIcon::BOLT_ECO, s.tasks, false,
                |st| {
                    st.dismiss_popups();
                    st.mode = ArchiveWindowMode::Hub;
                    st.hub_tab = ArchiveHubTab::Queue;
                    st.emit(ArchiveAction::SelectHubTab(ArchiveHubTab::Queue));
                },
                theme, colors,
            ))
            .child(titlebar_icon_btn(
                "archive-tb-sidebar-toggle", &MacIcon::SIDEBAR_LEFT, s.sidebar_tree, state.sidebar_visible,
                |st| st.sidebar_visible = !st.sidebar_visible,
                theme, colors,
            ));
    } else {
        let task_label = format!("{} ({})", s.tasks, state.active_task_count());
        actions = actions
            .child(titlebar_pill("archive-tb-new", &MacIcon::PLUS, s.new_archive, state.mode == ArchiveWindowMode::CompressWizard, |st| {
                st.dismiss_popups();
                st.emit(ArchiveAction::OpenCompressWizard);
            }, theme, colors))
            .child(titlebar_pill("archive-tb-tasks", &MacIcon::BOLT_ECO, &task_label, state.mode == ArchiveWindowMode::Hub && state.hub_tab == ArchiveHubTab::Queue, |st| {
                st.dismiss_popups();
                st.mode = ArchiveWindowMode::Hub;
                st.hub_tab = ArchiveHubTab::Queue;
                st.emit(ArchiveAction::SelectHubTab(ArchiveHubTab::Queue));
            }, theme, colors));
    }
    actions.child(titlebar_icon_btn(
        "archive-tb-settings", &MacIcon::GEAR, s.settings, false,
        |st| { st.dismiss_popups(); st.emit(ArchiveAction::OpenSettings); },
        theme, colors,
    ))
}

#[allow(clippy::too_many_arguments)]
fn titlebar_icon_btn(
    key: &'static str, glyph: &'static Icon, label: &'static str, active: bool,
    on_press: impl Fn(&mut NanoArchiveState) + 'static, theme: &MacTheme, colors: &FilesColors,
) -> El {
    el().key(key).role("button").label(label).help(label)
        .size(26.0, 26.0).radius(7.0).center()
        .fill(if active { colors.status_pill_bg } else { Color::TRANSPARENT })
        .hover(colors.row_hover_bg).no_window_drag().hit().on_press(on_press)
        .child(icon(glyph, 13.5).color(if active { theme.accent_color() } else { theme.palette().label_secondary }).a11y_hidden())
}

fn titlebar_pill(
    key: &'static str, glyph: &'static Icon, label: &str, active: bool,
    on_press: impl Fn(&mut NanoArchiveState) + 'static, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    row().key(key).role("button").label(label).h(24.0).px(8.0).gap(5.0).radius(12.0).continuous_corners().center_y()
        .fill(if active { colors.status_pill_bg } else { p.fill_tertiary })
        .hover(colors.row_hover_bg).no_window_drag().hit().on_press(on_press)
        .child(icon(glyph, 11.5).color(if active { theme.accent_color() } else { p.label_secondary }).a11y_hidden())
        .child(text(label).font(TextStyle::new(11.5, 540.0)).color(if active { theme.accent_color() } else { p.label_primary }))
}

/// Builds the 46pt Liquid Glass Explorer toolbar.
pub fn build_explorer_toolbar(state: &NanoArchiveState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = archive_strings(state.locale);
    let tab = state.active_tab();
    let has_sel = tab.is_some_and(|t| !t.selected_ids.is_empty());
    let readonly = tab.is_some_and(|t| t.is_readonly);

    col()
        .key("archive-explorer-toolbar-wrap")
        .w_full()
        .child(
            row()
                .key("archive-explorer-toolbar").role("toolbar")
                .w_full().h(ARCHIVE_TOOLBAR_HEIGHT_DIP).px(12.0).gap(8.0).center_y()
                .fill(colors.command_bar_bg)
                .child(build_smart_extract_pill(state, s, theme))
                .child(build_action_cluster(has_sel, readonly, s, theme))
                .child(spacer())
                .child(build_codepage_capsule(state, s, theme, colors))
                .child(build_search_box(state, s, theme, colors)),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

fn build_smart_extract_pill(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme) -> El {
    let open = state.open_toolbar_menu == Some(ArchiveToolbarMenu::Extract);
    row()
        .key("archive-tb-extract-split").h(30.0).radius(15.0).continuous_corners().clip_rounded(15.0)
        .fill(theme.accent_color()).center_y().no_window_drag()
        .child(
            row().key("archive-tb-smart-extract").role("button").label(s.smart_extract).help("Ctrl+E")
                .h_full().pl(12.0).pr(8.0).gap(5.0).center_y().hover(Color::WHITE.alpha(0.14)).hit()
                .on_press(|st: &mut NanoArchiveState| { st.dismiss_popups(); st.emit(ArchiveAction::SmartExtract); })
                .child(icon(&MacIcon::ARCHIVE_EXTRACT, 13.0).color(Color::WHITE).a11y_hidden())
                .child(text(s.smart_extract).font(TextStyle::new(12.5, 600.0)).color(Color::WHITE)),
        )
        .child(el().w(theme.hairline_dip()).h(16.0).fill(Color::WHITE.alpha(0.32)).a11y_hidden())
        .child(
            el().key("archive-tb-extract-menu").role("button").label(s.extract_to_dir)
                .w(26.0).h_full().center()
                .fill(if open { Color::BLACK.alpha(0.14) } else { Color::TRANSPARENT })
                .hover(Color::WHITE.alpha(0.16)).hit()
                .on_press(|st: &mut NanoArchiveState| {
                    st.open_toolbar_menu = (st.open_toolbar_menu != Some(ArchiveToolbarMenu::Extract))
                        .then_some(ArchiveToolbarMenu::Extract);
                })
                .child(icon(&MacIcon::CHEVRON_DOWN, 10.0).color(Color::WHITE).a11y_hidden()),
        )
}

fn build_action_cluster(has_sel: bool, readonly: bool, s: &ArchiveStrings, theme: &MacTheme) -> El {
    let btn = |k, g, l, en, f: fn(&mut NanoArchiveState, &mut Tx)| {
        let el_btn = mac_toolbar_glass_button(k, g, l, false, f, theme).help(l);
        if en { el_btn } else { el_btn.opacity(0.32).inert() }
    };
    let (surface, stroke) = if theme.dark {
        (Color::WHITE.alpha(0.08), Color::WHITE.alpha(0.16))
    } else {
        (Color::WHITE, Color::BLACK.alpha(0.13))
    };
    MacToolbarGroup::new()
        .key("archive-tb-ops-group").island_height().glass(false)
        .item(btn("archive-tb-add", &MacIcon::PLUS, s.add_files, !readonly, |st, _| { st.dismiss_popups(); st.emit(ArchiveAction::AddFilesDialog); }))
        .separator()
        .item(btn("archive-tb-delete", &MacIcon::TRASH, s.delete_item, has_sel && !readonly, |st, _| { st.dismiss_popups(); st.emit(ArchiveAction::DeleteSelected); }))
        .separator()
        .item(btn("archive-tb-test", &MacIcon::SHIELD_CHECK, s.test_archive, true, |st, _| { st.dismiss_popups(); st.emit(ArchiveAction::TestArchive); }))
        .separator()
        .item(btn("archive-tb-preview", &MacIcon::EYE, s.preview, has_sel, |st, _| {
            st.dismiss_popups();
            if let Some(e) = st.first_selected_entry().cloned() { st.emit(ArchiveAction::QuickLook(e.full_path)); }
        }))
        .build(theme).radius(14.0).fill(surface).border(theme.hairline_dip(), stroke)
}

fn build_codepage_capsule(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let p = theme.palette();
    let (cp, det) = state.active_tab()
        .map(|t| (t.codepage, t.detected_codepage_label.as_str()))
        .unwrap_or((ArchiveCodepageOption::Auto, "UTF-8"));
    let label = match cp {
        ArchiveCodepageOption::Auto if !det.is_empty() => format!("{}({det})", s.codepage_auto),
        ArchiveCodepageOption::Auto => s.codepage_auto.to_owned(),
        other => other.short_label().to_owned(),
    };
    let open = state.open_toolbar_menu == Some(ArchiveToolbarMenu::Codepage);

    row()
        .key("archive-tb-codepage").role("button").label(&label)
        .h(28.0).px(10.0).gap(5.0).radius(14.0).continuous_corners().center_y()
        .fill(if open { colors.status_pill_bg } else { colors.path_bar_bg })
        .border(theme.hairline_dip(), if open { theme.accent_color().alpha(0.5) } else { colors.path_bar_border })
        .hover(colors.path_bar_hover_bg).no_window_drag().hit()
        .on_press(|st: &mut NanoArchiveState| {
            st.open_toolbar_menu = (st.open_toolbar_menu != Some(ArchiveToolbarMenu::Codepage))
                .then_some(ArchiveToolbarMenu::Codepage);
        })
        .child(icon(&MacIcon::GLOBE_CODEPAGE, 13.0).color(theme.accent_color()).a11y_hidden())
        .child(text(label).font(TextStyle::new(12.0, 540.0)).color(p.label_primary))
        .child(icon(&MacIcon::CHEVRON_DOWN, 9.5).color(p.label_secondary).a11y_hidden())
}

fn build_search_box(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let p = theme.palette();
    let mut box_row = row()
        .key("archive-toolbar-search").grow(1.0).shrink().min_w(100.0).max_w(210.0).h(28.0).px(9.0).gap(6.0).radius(14.0).continuous_corners().center_y()
        .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border).no_window_drag()
        .child(icon(&MacIcon::SEARCH, 12.5).color(p.label_secondary).a11y_hidden())
        .child(
            text_input(&state.search, TextStyle::new(12.0, 440.0))
                .key("archive-toolbar-search-input").label(s.search_placeholder)
                .single_line().grow(1.0).shrink().color(p.label_primary)
                .placeholder(s.search_placeholder, p.label_tertiary)
                .on_edit(|st: &mut NanoArchiveState| &mut st.search)
                .on_input_change(|st: &mut NanoArchiveState, _| {
                    let q = st.search.text.clone();
                    st.emit(ArchiveAction::SetSearchQuery(q));
                })
                .on_key(|st: &mut NanoArchiveState, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape {
                        st.search = rune::TextEdit::default();
                        st.emit(ArchiveAction::SetSearchQuery(String::new()));
                        tx.focus("nanoarchive-root", false);
                        true
                    } else { false }
                }),
        );
    if !state.search.text.is_empty() {
        box_row = box_row.child(
            el().key("archive-toolbar-search-clear").role("button").label("Clear")
                .size(16.0, 16.0).center().hit()
                .on_press(|st: &mut NanoArchiveState| {
                    st.search = rune::TextEdit::default();
                    st.emit(ArchiveAction::SetSearchQuery(String::new()));
                })
                .child(icon(&MacIcon::XMARK_CIRCLE_FILL, 12.0).color(p.label_tertiary).a11y_hidden()),
        );
    }
    box_row
}

/// Builds the floating dropdown menu overlay for `[Smart Extract ▾]` and `[🌐 Codepage ▾]`.
pub fn build_toolbar_menu_overlay(state: &NanoArchiveState, win_w: f32, win_h: f32, theme: &MacTheme) -> Option<El> {
    let which = state.open_toolbar_menu?;
    let s = archive_strings(state.locale);
    let y = ARCHIVE_TITLEBAR_HEIGHT_DIP + ARCHIVE_TOOLBAR_HEIGHT_DIP + 4.0;
    let sb_w = if state.sidebar_visible { ARCHIVE_SIDEBAR_WIDTH_DIP } else { 0.0 };

    let (menu, raw_x) = match which {
        ArchiveToolbarMenu::Extract => (build_extract_menu(state, s), sb_w + 12.0),
        ArchiveToolbarMenu::Codepage => (build_codepage_menu(state, s), (win_w - MENU_WIDTH_DIP - 230.0).max(12.0)),
    };
    let x = raw_x.clamp(MENU_EDGE_MARGIN_DIP, (win_w - MENU_WIDTH_DIP - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP));
    let max_h = (win_h - y - MENU_EDGE_MARGIN_DIP).max(100.0);

    let panel = menu.width(MENU_WIDTH_DIP).min_width(MENU_WIDTH_DIP).max_width(MENU_WIDTH_DIP)
        .max_height(max_h).no_shadow_margin().liquid_glass(true).animated(false).build(theme);

    Some(
        el().key("archive-tb-menu-backdrop").w_full().h_full()
            .transition(Transition::none()).motion(Spring::NONE).instant_changes()
            .on_background_press(|st: &mut NanoArchiveState| st.open_toolbar_menu = None)
            .child(el().absolute(x, y).transition(Transition::none()).motion(Spring::NONE).child(panel)),
    )
}

fn build_extract_menu(state: &NanoArchiveState, s: &ArchiveStrings) -> MacMenu {
    let has_sel = state.active_tab().is_some_and(|t| !t.selected_ids.is_empty());
    let drawer_open = state.extract_panel.open;
    MacMenu::new().key("archive-extract-menu").item_key_prefix("arc-ext").reserve_icon_gutter(true)
        .item(MacMenuItem::new("smart", s.smart_extract).icon(&MacIcon::ARCHIVE_EXTRACT).shortcut("Ctrl+E")
            .on_select(|st: &mut NanoArchiveState| { st.open_toolbar_menu = None; st.emit(ArchiveAction::SmartExtract); }))
        .item(MacMenuItem::new("drawer", s.extract_drawer_title).icon(&MacIcon::SLIDERS_HORIZONTAL)
            .on_select(move |st: &mut NanoArchiveState| {
                st.open_toolbar_menu = None;
                let next = !drawer_open;
                st.extract_panel.open = next;
                st.emit(ArchiveAction::ExtractDrawerToggle(next));
            }))
        .separator()
        .item(MacMenuItem::new("here", s.extract_here).icon(&MacIcon::FOLDER)
            .on_select(|st: &mut NanoArchiveState| { st.open_toolbar_menu = None; st.emit(ArchiveAction::ExtractHere); }))
        .item(MacMenuItem::new("to-dir", s.extract_to_dir).icon(&MacIcon::DOWNLOAD_CIRCLE)
            .on_select(|st: &mut NanoArchiveState| { st.open_toolbar_menu = None; st.emit(ArchiveAction::ExtractToDir); }))
        .item(MacMenuItem::new("selected", s.extract_selected).icon(&MacIcon::CHECKMARK_CIRCLE).enabled(has_sel)
            .on_select(|st: &mut NanoArchiveState| { st.open_toolbar_menu = None; st.emit(ArchiveAction::ExtractSelected); }))
}

fn build_codepage_menu(state: &NanoArchiveState, s: &ArchiveStrings) -> MacMenu {
    let (active_cp, det) = state.active_tab()
        .map(|t| (t.codepage, t.detected_codepage_label.as_str()))
        .unwrap_or((ArchiveCodepageOption::Auto, "UTF-8"));
    let mut menu = MacMenu::new().key("archive-codepage-menu").item_key_prefix("arc-cp").reserve_check_gutter(true);
    for opt in ArchiveCodepageOption::ALL {
        let lbl = opt.display_label(s.codepage_auto, det);
        menu = menu.item(MacMenuItem::new(opt.short_label(), lbl).checked(active_cp == opt)
            .on_select(move |st: &mut NanoArchiveState| st.switch_codepage(opt)));
    }
    menu
}
