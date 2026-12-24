//! Archive Hub view: 6-item sidebar (Workspace, Recents, Queue, Convert, Vault, Associations)
//! and interactive Liquid Glass management panels.

use macos_kit::chrome::{MacSidebar, MacSidebarItem, SidebarPresentationMode, SidebarRowDensity};
use macos_kit::controls::{ButtonRole, MacButton, MacProgressBar, ProgressBarSize};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text, text_input};
use shell_ui::colors::{FilesColors, MonitorPalette, monitor_palette};
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use super::model::{
    ARCHIVE_SIDEBAR_WIDTH_DIP, ArchiveAction, ArchiveFormatPreset, ArchiveHubTab, ArchiveQueueCard,
    ArchiveTaskStatus, RecentArchiveCard,
};
use super::state::NanoArchiveState;

/// Builds the scrollable right-pane content for the active Archive Hub section.
pub fn build_hub_content(state: &NanoArchiveState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = archive_strings(state.locale);
    let mon = monitor_palette(state.dark, state.reduce_transparency);
    let body = match state.hub_tab {
        ArchiveHubTab::Workspace => build_workspace_page(state, s, theme, colors, &mon),
        ArchiveHubTab::Recents => build_recents_page(state, s, theme, colors, &mon),
        ArchiveHubTab::Queue => build_queue_page(state, s, theme, &mon),
        ArchiveHubTab::Convert => build_convert_page(state, s, theme, colors, &mon),
        ArchiveHubTab::Vault => build_vault_page(state, s, theme, colors, &mon),
        ArchiveHubTab::Associations => build_assoc_page(state, s, theme, colors, &mon),
    };

    col()
        .key("archive-hub-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(colors.content_bg)
        .scroll(ScrollSpec::default())
        .child(body)
}

/// Builds the full-height Archive Hub navigation sidebar with symmetrical top/bottom margins.
pub fn build_hub_sidebar(state: &NanoArchiveState, theme: &MacTheme) -> El {
    let s = archive_strings(state.locale);
    let mode = if state.tiled_sidebar { SidebarPresentationMode::EdgeToEdge } else { SidebarPresentationMode::FloatingGlass };
    let active_tasks = state.active_task_count();
    let specs = [
        ("archive-hub-nav-workspace", s.nav_workspace, &MacIcon::HOME, ArchiveHubTab::Workspace, None),
        ("archive-hub-nav-recents", s.nav_recents, &MacIcon::HISTORY_CLOCK, ArchiveHubTab::Recents, None),
        ("archive-hub-nav-queue", s.nav_queue, &MacIcon::BOLT_ECO, ArchiveHubTab::Queue, (active_tasks > 0).then(|| active_tasks.to_string())),
        ("archive-hub-nav-convert", s.nav_convert, &MacIcon::REFRESH, ArchiveHubTab::Convert, None),
        ("archive-hub-nav-vault", s.nav_vault, &MacIcon::KEY_VAULT, ArchiveHubTab::Vault, (!state.vault_items.is_empty()).then(|| state.vault_items.len().to_string())),
        ("archive-hub-nav-assoc", s.nav_assoc, &MacIcon::SHIELD_CHECK, ArchiveHubTab::Associations, Some(state.registered_assoc_count().to_string())),
    ];

    let mut sb = MacSidebar::new()
        .key("archive-hub-sidebar").width(ARCHIVE_SIDEBAR_WIDTH_DIP).mode(mode)
        .floating_surface(shell_ui::win_controls::settings_floating_sidebar_surface)
        .edge_surface(shell_ui::win_controls::settings_tiled_sidebar_surface)
        .density(SidebarRowDensity::Medium).window_active(state.window_active)
        .top_inset(14.0).header_window_drag(true);

    for (key, label, glyph, tab, badge) in specs {
        let mut item = MacSidebarItem::new(key, label).icon(glyph).selected(state.hub_tab == tab)
            .window_active(state.window_active)
            .on_select(move |st: &mut NanoArchiveState| {
                st.hub_tab = tab;
                st.emit(ArchiveAction::SelectHubTab(tab));
            });
        if let Some(b) = badge { item = item.badge(b); }
        sb = sb.item(item);
    }
    sb.build(theme).h_full().min_h(0.0)
}

fn build_workspace_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let mut hdr = row().w_full().center_y()
        .child(text(s.recent_opened).font(TextStyle::new(13.5, 620.0)).color(theme.palette().label_primary))
        .child(spacer());
    if !state.recents.is_empty() {
        hdr = hdr.child(MacButton::new(s.clear_history).key("archive-hub-clear-recents").role(ButtonRole::Borderless)
            .on_press(|st: &mut NanoArchiveState| { st.recents.clear(); st.emit(ArchiveAction::ClearRecents); }).build(theme));
    }

    col().key("archive-hub-workspace").w_full().px(20.0).pt(12.0).pb(20.0).gap(18.0)
        .child(build_dropzone_hero(state, s, theme, colors, mon))
        .child(col().w_full().gap(10.0).child(hdr).child(build_recent_grid(&state.recents, 4, s, theme, colors, mon)))
}

fn build_dropzone_hero(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let drag = state.drag_over_active;
    col()
        .key("archive-hub-dropzone").w_full().px(22.0).py(26.0).gap(9.0).radius(14.0).continuous_corners()
        .fill(if drag { colors.shelf_drag_bg } else { mon.card_fill })
        .border(if drag { 1.5 } else { 1.0 }, if drag { theme.accent_color() } else { mon.card_border })
        .center()
        .on_drop_hover(|st: &mut NanoArchiveState, h, _| st.drag_over_active = h)
        .on_drop_files(|st: &mut NanoArchiveState, paths, _| {
            st.drag_over_active = false;
            let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            if !list.is_empty() { st.emit(ArchiveAction::DropPaths(list)); }
        })
        .child(
            el().size(40.0, 40.0).radius(11.0).continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.22 } else { 0.12 })).center()
                .child(icon(&MacIcon::ARCHIVE_BOX, 20.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(text(s.drop_prompt_title).font(TextStyle::new(14.5, 620.0)).color(p.label_primary))
        .child(text(s.drop_prompt_subtitle).font(TextStyle::new(11.5, 440.0)).color(p.label_secondary))
        .child(
            row().pt(6.0).gap(10.0).center_y()
                .child(MacButton::new(s.open_archive).key("archive-hero-open").icon(&MacIcon::FOLDER).role(ButtonRole::Prominent)
                    .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::OpenArchiveDialog)).build(theme))
                .child(MacButton::new(s.new_archive).key("archive-hero-new").icon(&MacIcon::ARCHIVE_COMPRESS)
                    .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::OpenCompressWizard)).build(theme)),
        )
}

fn build_recents_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let hdr = row().w_full().center_y()
        .child(text(s.recent_opened).font(TextStyle::new(18.0, 650.0)).color(theme.palette().label_primary))
        .child(spacer())
        .child(MacButton::new(s.clear_history).key("archive-recents-clear").disabled(state.recents.is_empty())
            .on_press(|st: &mut NanoArchiveState| { st.recents.clear(); st.emit(ArchiveAction::ClearRecents); }).build(theme));
    col().key("archive-hub-recents").w_full().px(20.0).py(20.0).gap(14.0)
        .child(hdr).child(build_recent_grid(&state.recents, state.recents.len().max(1), s, theme, colors, mon))
}

fn build_recent_grid(
    recents: &[RecentArchiveCard], limit: usize, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette,
) -> El {
    if recents.is_empty() {
        return row().w_full().py(20.0).center()
            .child(text(s.empty_recents).font(TextStyle::new(13.0, 480.0)).color(theme.palette().label_tertiary));
    }
    let mut grid = col().w_full().gap(10.0);
    let visible: Vec<&RecentArchiveCard> = recents.iter().take(limit).collect();
    for pair in visible.chunks(2) {
        let mut r = row().w_full().gap(10.0);
        for (i, c) in pair.iter().enumerate() { r = r.child(build_recent_card(c, i, theme, colors, mon)); }
        if pair.len() == 1 { r = r.child(el().grow(1.0).shrink().min_w(0.0)); }
        grid = grid.child(r);
    }
    grid
}

fn build_recent_card(card: &RecentArchiveCard, idx: usize, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let path = card.path.clone();
    let tint = if card.encrypted { MacAccent::Purple.color(theme.dark, theme.high_contrast) } else { theme.accent_color() };
    row()
        .key(format!("archive-recent-card-{idx}-{}", card.name)).role("button").label(&card.name)
        .grow(1.0).shrink().min_w(0.0).px(12.0).py(12.0).gap(10.0).radius(12.0).continuous_corners().center_y()
        .fill(mon.card_fill).border(theme.hairline_dip(), mon.card_border).hover(colors.row_hover_bg).hit()
        .on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::OpenArchivePath(path.clone())))
        .child(
            el().size(34.0, 34.0).radius(9.0).fill(tint.alpha(if theme.dark { 0.22 } else { 0.12 })).center()
                .child(icon(&MacIcon::ARCHIVE_BOX, 17.0).color(tint).a11y_hidden()),
        )
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(3.0)
                .child(
                    row().w_full().gap(6.0).center_y()
                        .child(text(&card.name).font(TextStyle::new(13.0, 600.0)).color(p.label_primary).truncate().shrink())
                        .child(row().h(16.0).px(5.0).radius(8.0).fill(tint.alpha(if theme.dark { 0.22 } else { 0.13 })).center()
                            .child(text(&card.format_badge).font(TextStyle::new(10.0, 620.0)).color(tint))),
                )
                .child(
                    text(format!("{} · {} · {}", card.size_label, card.ratio_label, card.meta_label))
                        .font(TextStyle::new(11.5, 440.0).tabular_nums()).color(p.label_secondary).truncate(),
                ),
        )
}

fn build_queue_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let switch = row().key("archive-queue-mode-switch").gap(4.0).px(3.0).py(3.0).radius(10.0).fill(p.fill_tertiary)
        .child(mode_pill("archive-q-serial", s.queue_serial, !state.queue_parallel, false, theme))
        .child(mode_pill("archive-q-parallel", s.queue_parallel, state.queue_parallel, true, theme));
    let mut page = col().key("archive-hub-queue").w_full().px(20.0).py(20.0).gap(14.0)
        .child(row().w_full().center_y().child(text(s.nav_queue).font(TextStyle::new(18.0, 650.0)).color(p.label_primary)).child(spacer()).child(switch));
    if state.queue.is_empty() {
        page = page.child(col().w_full().py(40.0).center().gap(8.0)
            .child(icon(&MacIcon::BOLT_ECO, 28.0).color(p.label_quaternary).a11y_hidden())
            .child(text(s.empty_queue).font(TextStyle::new(13.0, 480.0)).color(p.label_tertiary)));
    } else {
        for card in &state.queue { page = page.child(build_queue_card(card, s, theme, mon)); }
    }
    page
}

fn mode_pill(key: &'static str, label: &'static str, selected: bool, parallel: bool, theme: &MacTheme) -> El {
    row().key(key).role("button").label(label).h(24.0).px(10.0).radius(7.0).center()
        .fill(if selected { theme.accent_color() } else { Color::TRANSPARENT }).hit()
        .on_press(move |st: &mut NanoArchiveState| { st.queue_parallel = parallel; st.emit(ArchiveAction::SetQueueParallel(parallel)); })
        .child(text(label).font(TextStyle::new(11.5, 560.0)).color(if selected { Color::WHITE } else { theme.palette().label_secondary }))
}

fn build_queue_card(card: &ArchiveQueueCard, s: &ArchiveStrings, theme: &MacTheme, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let (tid, out_dir) = (card.task_id, card.output_dir.clone());
    let mut acts = row().gap(6.0).center_y();
    match card.status {
        ArchiveTaskStatus::Running => {
            acts = acts
                .child(MacButton::new(s.pause).key(format!("archive-q-pause-{tid}")).on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueuePause(tid))).build(theme))
                .child(MacButton::new(s.cancel).key(format!("archive-q-cancel-{tid}")).on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueueCancel(tid))).build(theme));
        }
        ArchiveTaskStatus::Paused => {
            acts = acts
                .child(MacButton::new(s.resume).key(format!("archive-q-resume-{tid}")).role(ButtonRole::Prominent).on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueueResume(tid))).build(theme))
                .child(MacButton::new(s.cancel).key(format!("archive-q-cancel-{tid}")).on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueueCancel(tid))).build(theme));
        }
        ArchiveTaskStatus::Completed => {
            acts = acts.child(MacButton::new(s.open_folder).key(format!("archive-q-reveal-{tid}")).role(ButtonRole::Prominent)
                .on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueueRevealFolder(out_dir.clone()))).build(theme));
        }
        ArchiveTaskStatus::Queued | ArchiveTaskStatus::Failed => {
            acts = acts.child(MacButton::new(s.cancel).key(format!("archive-q-cancel-{tid}")).on_press(move |st: &mut NanoArchiveState| st.emit(ArchiveAction::QueueCancel(tid))).build(theme));
        }
    }

    col().key(format!("archive-queue-card-{tid}")).w_full().px(14.0).py(12.0).gap(8.0).radius(12.0).continuous_corners()
        .fill(mon.card_fill).border(theme.hairline_dip(), mon.card_border)
        .child(row().w_full().gap(8.0).center_y().child(text(&card.title).font(TextStyle::new(13.5, 600.0)).color(p.label_primary).truncate().grow(1.0).shrink()).child(acts))
        .child(MacProgressBar::new(Some(card.progress)).key(format!("archive-q-bar-{tid}")).bar_size(ProgressBarSize::Small).width(None).build(theme))
        .child(
            row().w_full().gap(8.0).center_y()
                .child(text(&card.detail).font(TextStyle::new(11.5, 440.0)).color(p.label_secondary).truncate().grow(1.0).shrink())
                .child(text(format!("{} · {}", card.speed_label, card.eta_label)).font(TextStyle::new(11.5, 480.0).tabular_nums()).color(p.label_tertiary)),
        )
}

fn build_convert_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let mut fmt_row = row().w_full().gap(8.0);
    for fmt in ArchiveFormatPreset::ALL {
        let sel = state.convert_target == fmt;
        fmt_row = fmt_row.child(
            row().key(format!("archive-conv-fmt-{}", fmt.badge())).role("button").label(fmt.badge())
                .grow(1.0).h(38.0).px(12.0).radius(10.0).center()
                .fill(if sel { colors.status_pill_bg } else { mon.card_fill })
                .border(if sel { 1.5 } else { theme.hairline_dip() }, if sel { theme.accent_color() } else { mon.card_border })
                .hit().on_press(move |st: &mut NanoArchiveState| st.convert_target = fmt)
                .child(text(fmt.badge()).font(TextStyle::new(13.0, 620.0)).color(if sel { theme.accent_color() } else { p.label_primary })),
        );
    }
    col().key("archive-hub-convert").w_full().px(20.0).py(20.0).gap(14.0)
        .child(text(s.convert_title).font(TextStyle::new(18.0, 650.0)).color(p.label_primary))
        .child(text(s.convert_subtitle).font(TextStyle::new(12.5, 440.0)).color(p.label_secondary))
        .child(text(s.convert_target_format).font(TextStyle::new(12.5, 600.0)).color(p.label_primary))
        .child(fmt_row)
        .child(row().w_full().pt(6.0).child(
            MacButton::new(s.convert_start).key("archive-conv-start").icon(&MacIcon::REFRESH).role(ButtonRole::Prominent)
                .on_press(|st: &mut NanoArchiveState| {
                    let (sources, target) = (st.convert_sources.clone(), st.convert_target);
                    st.emit(ArchiveAction::StartConvert { sources, target });
                }).build(theme),
        ))
}

fn build_vault_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let add_bar = row().w_full().gap(8.0).center_y()
        .child(vault_input("archive-vault-label-input", s.col_name, 180.0, &state.vault_new_label, |st| &mut st.vault_new_label, theme, colors))
        .child(vault_input("archive-vault-secret-input", s.wizard_password_placeholder, 0.0, &state.vault_new_secret, |st| &mut st.vault_new_secret, theme, colors))
        .child(MacButton::new(s.vault_add).key("archive-vault-add-btn").role(ButtonRole::Prominent)
            .on_press(|st: &mut NanoArchiveState| {
                let (label, secret) = (st.vault_new_label.text.trim().to_owned(), st.vault_new_secret.text.clone());
                if !secret.is_empty() {
                    st.vault_new_label = rune::TextEdit::default();
                    st.vault_new_secret = rune::TextEdit::default();
                    st.emit(ArchiveAction::VaultAdd { label, secret });
                }
            }).build(theme));

    let mut list = col().w_full().gap(6.0);
    for item in &state.vault_items {
        let (rev_id, del_id) = (item.id.clone(), item.id.clone());
        let shown = if item.revealed { item.secret_preview.as_str() } else { item.masked_preview.as_str() };
        list = list.child(
            row().key(format!("archive-vault-item-{}", item.id)).w_full().px(12.0).py(9.0).gap(10.0).radius(10.0).center_y()
                .fill(mon.card_fill).border(theme.hairline_dip(), mon.card_border)
                .child(icon(&MacIcon::KEY_VAULT, 14.0).color(theme.accent_color()).a11y_hidden())
                .child(text(&item.label).w(140.0).font(TextStyle::new(12.5, 580.0)).color(p.label_primary).truncate())
                .child(text(shown).font(TextStyle::new(12.0, 440.0)).color(p.label_secondary).grow(1.0).truncate())
                .child(
                    el().key(format!("archive-vault-rev-{}", item.id)).role("button").label(s.preview)
                        .size(24.0, 24.0).radius(6.0).center().hover(colors.row_hover_bg).hit()
                        .on_press(move |st: &mut NanoArchiveState| {
                            if let Some(it) = st.vault_items.iter_mut().find(|v| v.id == rev_id) { it.revealed = !it.revealed; }
                            st.emit(ArchiveAction::VaultToggleReveal(rev_id.clone()));
                        })
                        .child(icon(if item.revealed { &MacIcon::EYE_SLASH } else { &MacIcon::EYE }, 13.0).color(p.label_secondary).a11y_hidden()),
                )
                .child(
                    el().key(format!("archive-vault-del-{}", item.id)).role("button").label(s.delete_item)
                        .size(24.0, 24.0).radius(6.0).center().hover(colors.row_hover_bg).hit()
                        .on_press(move |st: &mut NanoArchiveState| {
                            st.vault_items.retain(|v| v.id != del_id);
                            st.emit(ArchiveAction::VaultRemove(del_id.clone()));
                        })
                        .child(icon(&MacIcon::TRASH, 13.0).color(colors.destructive_fg).a11y_hidden()),
                ),
        );
    }

    col().key("archive-hub-vault").w_full().px(20.0).py(20.0).gap(12.0)
        .child(row().w_full().center_y().child(text(s.vault_title).font(TextStyle::new(18.0, 650.0)).color(p.label_primary)).child(spacer())
            .child(MacButton::new(s.vault_clear).key("archive-vault-clear-all").role(ButtonRole::Destructive).disabled(state.vault_items.is_empty())
                .on_press(|st: &mut NanoArchiveState| { st.vault_items.clear(); st.emit(ArchiveAction::VaultClearAll); }).build(theme)))
        .child(text(s.vault_subtitle).font(TextStyle::new(12.0, 440.0)).color(p.label_secondary))
        .child(add_bar).child(list)
}

fn vault_input(
    key: &'static str, placeholder: &'static str, fixed_w: f32, edit: &rune::TextEdit,
    lens: fn(&mut NanoArchiveState) -> &mut rune::TextEdit, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let wrap = row().h(28.0).px(8.0).radius(7.0).center_y()
        .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border);
    let wrap = if fixed_w > 0.0 { wrap.w(fixed_w) } else { wrap.grow(1.0) };
    wrap.child(
        text_input(edit, TextStyle::new(12.0, 440.0)).key(key).label(placeholder).single_line().grow(1.0)
            .color(p.label_primary).placeholder(placeholder, p.label_tertiary).on_edit(lens),
    )
}

fn build_assoc_page(state: &NanoArchiveState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let p = theme.palette();
    let mut matrix = col().w_full().gap(8.0);
    for chunk in state.assoc_chips.chunks(5) {
        let mut r = row().w_full().gap(8.0);
        for chip in chunk {
            let (ext, active) = (chip.ext.clone(), chip.registered);
            r = r.child(
                row().key(format!("archive-assoc-chip-{}", chip.ext)).role("button").label(&chip.ext)
                    .grow(1.0).h(38.0).px(10.0).gap(6.0).radius(10.0).continuous_corners().center_y()
                    .fill(if active { colors.status_pill_bg } else { mon.card_fill })
                    .border(if active { 1.5 } else { theme.hairline_dip() }, if active { theme.accent_color() } else { mon.card_border })
                    .hit().on_press(move |st: &mut NanoArchiveState| {
                        if let Some(c) = st.assoc_chips.iter_mut().find(|c| c.ext == ext) { c.registered = !c.registered; }
                        st.emit(ArchiveAction::ToggleAssocExt(ext.clone()));
                    })
                    .child(icon(if active { &MacIcon::CHECKMARK_CIRCLE } else { &MacIcon::ARCHIVE_BOX }, 13.0)
                        .color(if active { theme.accent_color() } else { p.label_tertiary }).a11y_hidden())
                    .child(text(&chip.ext).font(TextStyle::new(12.5, 620.0)).color(if active { theme.accent_color() } else { p.label_primary })),
            );
        }
        matrix = matrix.child(r);
    }

    col().key("archive-hub-assoc").w_full().px(20.0).py(20.0).gap(14.0)
        .child(text(s.assoc_title).font(TextStyle::new(18.0, 650.0)).color(p.label_primary))
        .child(text(s.assoc_subtitle).font(TextStyle::new(12.5, 440.0)).color(p.label_secondary))
        .child(matrix)
        .child(
            row().pt(6.0).gap(10.0)
                .child(MacButton::new(s.assoc_open_default_apps).key("archive-assoc-default-apps").role(ButtonRole::Prominent)
                    .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::OpenWindowsDefaultApps)).build(theme))
                .child(MacButton::new(s.assoc_restore_all).key("archive-assoc-restore")
                    .on_press(|st: &mut NanoArchiveState| {
                        for c in &mut st.assoc_chips { c.registered = false; c.is_default = false; }
                        st.emit(ArchiveAction::RestoreAssociations);
                    }).build(theme)),
        )
}
