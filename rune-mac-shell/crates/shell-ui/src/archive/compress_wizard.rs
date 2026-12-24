//! Simplified standalone New Archive Wizard (`compress_wizard_window_view`):
//! drop files or folders -> instant archive content preview -> one-click Compress,
//! with a dedicated right-side collapsible Advanced Settings drawer for power users.

use macos_kit::controls::{ButtonRole, MacButton, MacSlider, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, Cx, El, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text, text_input};

use crate::colors::{FilesColors, MonitorPalette, files_colors, monitor_palette};
use crate::i18n::archive::{ArchiveStrings, archive_strings};
use crate::win_controls::{WinControlsStyle, build_caption_controls};

use super::model::{
    ARCHIVE_TITLEBAR_HEIGHT_DIP, ArchiveAction, ArchiveFormatPreset, ArchiveSplitPreset,
    ArchiveWindowControl, CompressWizardState, CompressWizardWindowState, WizardSourceItem,
    format_bytes, password_strength_score,
};
use super::state::NanoArchiveState;

const DRAWER_WIDTH_DIP: f32 = 276.0;

/// Standalone New Archive Wizard window view (`"archive_wizard"`).
pub fn compress_wizard_window_view(
    state: &CompressWizardWindowState,
    cx: &mut Cx<CompressWizardWindowState>,
) -> El {
    cx.zoom(crate::tokens::shell_scale() as f32);
    let theme = MacTheme {
        dark: state.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: state.reduce_transparency,
        ..Default::default()
    };
    let s = archive_strings(state.locale);
    let colors = files_colors(state.dark, state.reduce_transparency);
    let mon = monitor_palette(state.dark, state.reduce_transparency);

    let titlebar = build_wizard_titlebar(state, s, &theme, &colors);
    let left_pane = build_simple_main_pane(state, s, &theme, &colors, &mon);

    let mut split = row()
        .key("archive-wiz-split")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(left_pane);
    if state.wizard.advanced_open {
        split = split
            .child(
                el().key("archive-wiz-drawer-sep")
                    .w(theme.hairline_dip())
                    .h_full()
                    .fill(colors.hairline)
                    .a11y_hidden(),
            )
            .child(build_advanced_drawer(state, s, &theme, &colors, &mon));
    }

    let shell = col()
        .key("archive-wizard-standalone-shell")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .fill(colors.content_bg)
        .child(titlebar)
        .child(split);

    crate::settings_window::window_frame(shell, Vec::new(), &theme).key("archive-wizard-root")
}

/// Embedded fallback when `NanoArchiveState::mode == CompressWizard`.
pub fn build_compress_wizard_view(
    state: &NanoArchiveState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = archive_strings(state.locale);
    let mon = monitor_palette(state.dark, state.reduce_transparency);
    col()
        .key("archive-wizard-embedded")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(colors.content_bg)
        .px(20.0)
        .py(18.0)
        .gap(12.0)
        .center()
        .child(
            col()
                .max_w(420.0)
                .px(20.0)
                .py(20.0)
                .gap(10.0)
                .radius(14.0)
                .continuous_corners()
                .fill(mon.card_fill)
                .border(theme.hairline_dip(), mon.card_border)
                .center()
                .child(icon(&MacIcon::ARCHIVE_COMPRESS, 24.0).color(theme.accent_color()).a11y_hidden())
                .child(text(s.wizard_title).font(TextStyle::new(15.0, 620.0)).color(theme.palette().label_primary))
                .child(text(s.wizard_drop_sub).font(TextStyle::new(12.0, 440.0)).color(theme.palette().label_secondary))
                .child(
                    MacButton::new(s.new_archive)
                        .key("archive-wizard-open-standalone")
                        .role(ButtonRole::Prominent)
                        .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::OpenCompressWizard))
                        .build(theme),
                ),
        )
}

fn build_wizard_titlebar(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let adv_open = state.wizard.advanced_open;
    let adv_bg = if adv_open {
        theme.accent_color().alpha(if theme.dark { 0.24 } else { 0.14 })
    } else {
        p.fill_tertiary
    };
    let adv_fg = if adv_open { theme.accent_color() } else { p.label_primary };
    let win_ctrls = build_caption_controls(
        "archive-wizard",
        WinControlsStyle {
            locale: state.locale,
            dark: state.dark,
            reduce_transparency: state.reduce_transparency,
            window_active: state.window_active,
        },
        |st: &mut CompressWizardWindowState, tx: &mut Tx| {
            st.emit_window_control(ArchiveWindowControl::Minimize);
            tx.minimize();
        },
        |st: &mut CompressWizardWindowState, tx: &mut Tx| {
            st.emit_window_control(ArchiveWindowControl::ToggleMaximize);
            tx.toggle_maximized();
        },
        |st: &mut CompressWizardWindowState, tx: &mut Tx| {
            st.emit_window_control(ArchiveWindowControl::Close);
            tx.close_window();
        },
    );

    col()
        .key("archive-wiz-titlebar-wrap")
        .w_full()
        .child(
            row()
                .key("archive-wiz-titlebar")
                .w_full()
                .h(ARCHIVE_TITLEBAR_HEIGHT_DIP)
                .pl(14.0)
                .gap(8.0)
                .center_y()
                .fill(colors.content_bg)
                .window_drag()
                .child(
                    text(s.wizard_title)
                        .font(TextStyle::new(13.5, 620.0))
                        .color(p.label_primary),
                )
                .child(el().grow(1.0).h_full().window_drag().a11y_hidden())
                .child(
                    row()
                        .key("archive-wiz-adv-toggle")
                        .role("button")
                        .label(s.wizard_advanced)
                        .h(24.0)
                        .px(9.0)
                        .gap(5.0)
                        .radius(12.0)
                        .continuous_corners()
                        .center_y()
                        .fill(adv_bg)
                        .hover(colors.row_hover_bg)
                        .no_window_drag()
                        .hit()
                        .on_press(|st: &mut CompressWizardWindowState| {
                            st.wizard.advanced_open = !st.wizard.advanced_open;
                            let next = st.wizard.advanced_open;
                            st.emit(ArchiveAction::WizardToggleAdvanced(next));
                        })
                        .child(icon(&MacIcon::SLIDERS_HORIZONTAL, 12.0).color(adv_fg).a11y_hidden())
                        .child(text(s.wizard_advanced).font(TextStyle::new(11.5, 560.0)).color(adv_fg)),
                )
                .child(win_ctrls),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

fn build_simple_main_pane(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let preview_area = if state.wizard.preview_items.is_empty() && state.wizard.source_paths.is_empty() {
        build_empty_dropzone(state.drag_over_active, s, theme, colors, mon)
    } else {
        build_preview_list_card(state, s, theme, colors, mon)
    };

    col()
        .key("archive-wiz-main")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(16.0)
                .py(14.0)
                .child(preview_area),
        )
        .child(build_simple_footer(state, s, theme, colors))
}

fn build_empty_dropzone(
    drag: bool,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    col()
        .key("archive-wiz-empty-drop")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(20.0)
        .py(24.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .fill(if drag { colors.shelf_drag_bg } else { mon.card_fill })
        .border(if drag { 1.5 } else { 1.0 }, if drag { theme.accent_color() } else { mon.card_border })
        .center()
        .on_drop_hover(|st: &mut CompressWizardWindowState, h, _| st.drag_over_active = h)
        .on_drop_files(|st: &mut CompressWizardWindowState, paths, _| {
            st.drag_over_active = false;
            let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            if !list.is_empty() { st.emit(ArchiveAction::WizardDropPaths(list)); }
        })
        .child(
            el().size(48.0, 48.0).radius(13.0).continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.22 } else { 0.12 })).center()
                .child(icon(&MacIcon::ARCHIVE_COMPRESS, 24.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(text(s.wizard_drop_hint).font(TextStyle::new(15.0, 620.0)).color(p.label_primary))
        .child(text(s.wizard_drop_sub).font(TextStyle::new(12.0, 440.0)).color(p.label_secondary))
        .child(
            row().pt(6.0).gap(8.0).center_y()
                .child(MacButton::new(s.wizard_add_files).key("archive-wiz-empty-add-files").icon(&MacIcon::DOC)
                    .on_press(|st: &mut CompressWizardWindowState| st.emit(ArchiveAction::WizardAddFilesDialog)).build(theme))
                .child(MacButton::new(s.wizard_add_folder).key("archive-wiz-empty-add-dir").icon(&MacIcon::FOLDER)
                    .on_press(|st: &mut CompressWizardWindowState| st.emit(ArchiveAction::WizardAddFolderDialog)).build(theme)),
        )
}

fn build_preview_list_card(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let drag = state.drag_over_active;
    let items: Vec<WizardSourceItem> = if !state.wizard.preview_items.is_empty() {
        state.wizard.preview_items.clone()
    } else {
        state.wizard.source_paths.iter().map(|path| WizardSourceItem {
            name: path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned(),
            path: path.clone(),
            is_dir: false,
            size_bytes: 0,
        }).collect()
    };
    let summary = format!("{} {} · {}", items.len(), s.items_unit, format_bytes(state.wizard.source_total_bytes));

    let header = row()
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(8.0)
        .center_y()
        .child(icon(&MacIcon::ARCHIVE_BOX, 14.0).color(theme.accent_color()).a11y_hidden())
        .child(text(s.wizard_preview_header).font(TextStyle::new(12.5, 620.0)).color(p.label_primary))
        .child(spacer())
        .child(text(summary).font(TextStyle::new(11.5, 520.0).tabular_nums()).color(p.label_secondary));

    let mut list_col = col().key("archive-wiz-preview-list").w_full().px(6.0).py(6.0).gap(2.0);
    for (idx, item) in items.iter().enumerate() {
        let remove_path = item.path.clone();
        let glyph = if item.is_dir { &MacIcon::FOLDER } else { &MacIcon::DOC };
        let glyph_c = if item.is_dir { theme.accent_color() } else { p.label_secondary };
        let size_str = if item.is_dir { "--".to_owned() } else { format_bytes(item.size_bytes) };
        list_col = list_col.child(
            row()
                .key(format!("archive-wiz-item-{idx}"))
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(8.0)
                .radius(7.0)
                .center_y()
                .hover(colors.row_hover_bg)
                .child(icon(glyph, 13.5).color(glyph_c).a11y_hidden())
                .child(
                    text(&item.name)
                        .font(TextStyle::new(12.5, 480.0))
                        .color(p.label_primary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(text(size_str).font(TextStyle::new(11.5, 440.0).tabular_nums()).color(p.label_tertiary))
                .child(
                    el().key(format!("archive-wiz-rm-{idx}")).role("button").label(s.delete_item)
                        .size(18.0, 18.0).radius(9.0).center().hover(p.fill_secondary).hit()
                        .on_press(move |st: &mut CompressWizardWindowState| {
                            st.wizard.source_paths.retain(|x| x != &remove_path);
                            st.wizard.preview_items.retain(|x| x.path != remove_path);
                            st.emit(ArchiveAction::WizardRemoveSource(remove_path.clone()));
                        })
                        .child(icon(&MacIcon::XMARK, 9.0).color(p.label_secondary).a11y_hidden()),
                ),
        );
    }

    let add_strip = row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .center_y()
        .child(text(s.wizard_drop_hint).font(TextStyle::new(11.0, 440.0)).color(p.label_tertiary).truncate())
        .child(spacer())
        .child(MacButton::new(s.wizard_add_files).key("archive-wiz-add-files").icon(&MacIcon::PLUS)
            .on_press(|st: &mut CompressWizardWindowState| st.emit(ArchiveAction::WizardAddFilesDialog)).build(theme))
        .child(MacButton::new(s.wizard_add_folder).key("archive-wiz-add-dir").icon(&MacIcon::FOLDER)
            .on_press(|st: &mut CompressWizardWindowState| st.emit(ArchiveAction::WizardAddFolderDialog)).build(theme));

    col()
        .key("archive-wiz-preview-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(12.0)
        .continuous_corners()
        .fill(if drag { colors.shelf_drag_bg } else { mon.card_fill })
        .border(if drag { 1.5 } else { theme.hairline_dip() }, if drag { theme.accent_color() } else { mon.card_border })
        .on_drop_hover(|st: &mut CompressWizardWindowState, h, _| st.drag_over_active = h)
        .on_drop_files(|st: &mut CompressWizardWindowState, paths, _| {
            st.drag_over_active = false;
            let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            if !list.is_empty() { st.emit(ArchiveAction::WizardDropPaths(list)); }
        })
        .child(header)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(list_col))
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(add_strip)
}

fn build_simple_footer(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let has_sources = !state.wizard.source_paths.is_empty() || !state.wizard.preview_items.is_empty();
    let fmt_row = build_quick_format_bar(state, s, theme, colors);

    col()
        .key("archive-wiz-footer")
        .w_full()
        .fill(colors.content_bg)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(10.0)
                .gap(8.0)
                .child(fmt_row)
                .child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .center_y()
                        .child(
                            row()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .h(30.0)
                                .px(10.0)
                                .gap(6.0)
                                .radius(8.0)
                                .center_y()
                                .fill(colors.input_well_bg)
                                .border(theme.hairline_dip(), colors.input_well_border)
                                .child(
                                    text_input(&state.wizard.output_name, TextStyle::new(12.5, 480.0))
                                        .key("archive-wizard-name-input")
                                        .label(s.wizard_output_name)
                                        .single_line()
                                        .grow(1.0)
                                        .shrink()
                                        .color(p.label_primary)
                                        .on_edit(|st: &mut CompressWizardWindowState| &mut st.wizard.output_name),
                                )
                                .child(
                                    text(state.wizard.format.ext())
                                        .font(TextStyle::new(12.0, 620.0))
                                        .color(format_preset_accent(state.wizard.format, theme)),
                                ),
                        )
                        .child(
                            MacButton::new(s.wizard_compress_now)
                                .key("archive-wizard-start")
                                .icon(&MacIcon::ARCHIVE_COMPRESS)
                                .role(ButtonRole::Prominent)
                                .default_button(true)
                                .disabled(!has_sources)
                                .on_press(|st: &mut CompressWizardWindowState| st.emit(ArchiveAction::WizardStartCompress))
                                .build(theme),
                        ),
                ),
        )
}

fn build_quick_format_bar(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let mut quick_fmts = row().key("archive-wiz-quick-format-bar").gap(5.0).center_y();
    for fmt in ArchiveFormatPreset::ALL {
        let active = state.wizard.format == fmt;
        let accent = format_preset_accent(fmt, theme);
        quick_fmts = quick_fmts.child(
            row()
                .key(format!("archive-wiz-quick-fmt-{}", fmt.badge()))
                .role("radio")
                .label(fmt.badge())
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .continuous_corners()
                .center()
                .fill(if active {
                    accent.alpha(if theme.dark { 0.24 } else { 0.14 })
                } else {
                    p.fill_tertiary
                })
                .border(
                    if active { 1.0 } else { theme.hairline_dip() },
                    if active { accent } else { Color::TRANSPARENT },
                )
                .hover(colors.row_hover_bg)
                .hit()
                .on_press(move |st: &mut CompressWizardWindowState| {
                    st.wizard.format = fmt;
                    st.emit(ArchiveAction::WizardFormatChanged(fmt));
                })
                .child(
                    text(fmt.badge())
                        .font(TextStyle::new(11.0, if active { 640.0 } else { 500.0 }))
                        .color(if active { accent } else { p.label_secondary }),
                ),
        );
    }

    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(s.wizard_format)
                .font(TextStyle::new(11.5, 580.0))
                .color(p.label_secondary),
        )
        .child(quick_fmts)
        .child(spacer())
        .child(
            text(state.wizard.format.subtitle(state.locale))
                .font(TextStyle::new(11.0, 440.0))
                .color(p.label_tertiary)
                .truncate()
                .shrink(),
        )
}

fn format_preset_accent(fmt: ArchiveFormatPreset, theme: &MacTheme) -> Color {
    match fmt {
        ArchiveFormatPreset::Zip => MacAccent::Blue.color(theme.dark, theme.high_contrast),
        ArchiveFormatPreset::SevenZ => MacAccent::Purple.color(theme.dark, theme.high_contrast),
        ArchiveFormatPreset::TarXz => MacAccent::Teal.color(theme.dark, theme.high_contrast),
        ArchiveFormatPreset::TarGz => MacAccent::Orange.color(theme.dark, theme.high_contrast),
    }
}

fn build_advanced_drawer(
    state: &CompressWizardWindowState,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let wiz = &state.wizard;
    let p = theme.palette();
    let est = format!("≈ {} · {}", format_bytes(wiz.estimated_size_bytes()), wiz.estimated_ram_label());
    let levels = [s.level_store, s.level_fast, s.level_normal, s.level_high, s.level_ultra];

    let mut fmt_grid = col().w_full().gap(6.0);
    for pair in ArchiveFormatPreset::ALL.chunks(2) {
        let mut r = row().w_full().gap(6.0);
        for &fmt in pair {
            let active = wiz.format == fmt;
            let accent = format_preset_accent(fmt, theme);
            r = r.child(
                row()
                    .key(format!("archive-wiz-fmt-{}", fmt.badge()))
                    .role("button").label(fmt.badge())
                    .grow(1.0).h(30.0).px(8.0).gap(5.0).radius(8.0).center_y()
                    .fill(if active { accent.alpha(if theme.dark { 0.24 } else { 0.13 }) } else { mon.card_fill })
                    .border(if active { 1.25 } else { theme.hairline_dip() }, if active { accent } else { mon.card_border })
                    .hover(colors.row_hover_bg).hit()
                    .on_press(move |st: &mut CompressWizardWindowState| {
                        st.wizard.format = fmt;
                        st.emit(ArchiveAction::WizardFormatChanged(fmt));
                    })
                    .child(icon(&MacIcon::ARCHIVE_COMPRESS, 12.0).color(accent).a11y_hidden())
                    .child(text(fmt.badge()).font(TextStyle::new(11.5, 620.0)).color(if active { accent } else { p.label_primary })),
            );
        }
        fmt_grid = fmt_grid.child(r);
    }

    let mut split_row = row().w_full().gap(4.0).wrap();
    for preset in ArchiveSplitPreset::ALL {
        let sel = wiz.split_preset == preset;
        split_row = split_row.child(
            row().key(format!("archive-wiz-split-{preset:?}")).role("button").label(preset.label(s))
                .h(22.0).px(7.0).radius(11.0).center()
                .fill(if sel { theme.accent_color().alpha(if theme.dark { 0.26 } else { 0.14 }) } else { p.fill_tertiary })
                .border(theme.hairline_dip(), if sel { theme.accent_color() } else { Color::TRANSPARENT })
                .hit().on_press(move |st: &mut CompressWizardWindowState| st.wizard.split_preset = preset)
                .child(text(preset.label(s)).font(TextStyle::new(10.5, if sel { 600.0 } else { 460.0 })).color(if sel { theme.accent_color() } else { p.label_primary })),
        );
    }

    let is_7z = wiz.format == ArchiveFormatPreset::SevenZ;
    let pw_score = password_strength_score(&wiz.password.text);
    let bar_c = match pw_score {
        0 => p.fill_tertiary,
        1 => MacAccent::Red.color(theme.dark, theme.high_contrast),
        2 => MacAccent::Orange.color(theme.dark, theme.high_contrast),
        _ => MacAccent::Green.color(theme.dark, theme.high_contrast),
    };
    let mut meter = row().w_full().gap(3.0);
    for seg in 1..=4u8 {
        meter = meter.child(el().grow(1.0).h(3.0).radius(1.5).fill(if pw_score >= seg { bar_c } else { p.fill_tertiary }));
    }

    let content = col()
        .key("archive-wiz-drawer-content")
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(12.0)
        .child(drawer_section(s.wizard_format, fmt_grid, theme))
        .child(drawer_section(
            s.wizard_level,
            col().w_full().gap(4.0)
                .child(
                    row().w_full().center_y()
                        .child(text(levels[wiz.level.min(4) as usize]).font(TextStyle::new(11.5, 600.0)).color(theme.accent_color()))
                        .child(spacer())
                        .child(text(est).font(TextStyle::new(10.5, 480.0).tabular_nums()).color(p.label_secondary)),
                )
                .child(
                    MacSlider::new("archive-wizard-level-slider", f32::from(wiz.level.min(4)))
                        .range(0.0..=4.0)
                        .step(1.0)
                        .ticks(Some(5))
                        .width(236.0)
                        .label(s.wizard_level)
                        .hide_label()
                        .on_change(|st: &mut CompressWizardWindowState, v, _done| {
                            let lv = v.round().clamp(0.0, 4.0) as u8;
                            st.wizard.level = lv;
                            st.emit(ArchiveAction::WizardLevelChanged(lv));
                        })
                        .build(theme),
                ),
            theme,
        ))
        .child(drawer_section(
            s.wizard_password,
            col().w_full().gap(6.0)
                .child(
                    row().w_full().h(26.0).px(8.0).gap(5.0).radius(7.0).center_y()
                        .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border)
                        .child(
                            text_input(&wiz.password, TextStyle::new(12.0, 440.0))
                                .key("archive-wizard-password-input").label(s.wizard_password)
                                .single_line().grow(1.0).shrink().color(p.label_primary)
                                .placeholder(s.wizard_password_placeholder, p.label_tertiary)
                                .on_edit(|st: &mut CompressWizardWindowState| &mut st.wizard.password),
                        )
                        .child(
                            el().key("archive-wizard-pw-eye").role("button").label(s.preview)
                                .size(20.0, 20.0).radius(5.0).center().hover(colors.row_hover_bg).hit()
                                .on_press(|st: &mut CompressWizardWindowState| st.wizard.show_password = !st.wizard.show_password)
                                .child(icon(if wiz.show_password { &MacIcon::EYE_SLASH } else { &MacIcon::EYE }, 11.5).color(p.label_secondary).a11y_hidden()),
                        ),
                )
                .child(meter)
                .child(drawer_switch("archive-wizard-encrypt-names", s.wizard_encrypt_names, wiz.encrypt_names && is_7z, !is_7z, |st| st.wizard.encrypt_names = !st.wizard.encrypt_names, theme)),
            theme,
        ))
        .child(drawer_section(s.wizard_split, split_row, theme))
        .child(
            col().w_full().gap(6.0)
                .child(drawer_switch("archive-wizard-opt-junk", s.wizard_exclude_junk, wiz.exclude_junk, false, |st| st.wizard.exclude_junk = !st.wizard.exclude_junk, theme))
                .child(drawer_switch("archive-wizard-opt-dev", s.wizard_exclude_dev, wiz.exclude_dev, false, |st| st.wizard.exclude_dev = !st.wizard.exclude_dev, theme))
                .child(drawer_switch("archive-wizard-opt-del", s.wizard_delete_sources, wiz.delete_sources, false, |st| st.wizard.delete_sources = !st.wizard.delete_sources, theme)),
        );

    col()
        .key("archive-wiz-drawer")
        .w(DRAWER_WIDTH_DIP)
        .h_full()
        .min_h(0.0)
        .fill(colors.tab_strip_bg)
        .scroll(ScrollSpec::default())
        .child(content)
}

fn drawer_section(title: &str, body: El, theme: &MacTheme) -> El {
    col().w_full().gap(6.0)
        .child(text(title).font(TextStyle::new(11.0, 620.0)).color(theme.palette().label_secondary))
        .child(body)
}

fn drawer_switch(
    key: &'static str,
    label: &'static str,
    on: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut CompressWizardWindowState) + 'static,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    row().w_full().gap(6.0).center_y()
        .child(text(label).font(TextStyle::new(11.5, 460.0)).color(if disabled { p.label_tertiary } else { p.label_primary }).truncate().grow(1.0).shrink())
        .child(MacSwitch::new(on).key(key).label(label).hide_label().disabled(disabled).on_toggle(on_toggle).build(theme))
}

#[allow(dead_code)]
fn _keep_state_import(_: &CompressWizardState) {}
