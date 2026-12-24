//! Liquid Glass modal sheet overlay router and 4-step Uninstall & Leftover Cleanup Wizard.

use macos_kit::controls::{
    ButtonRole, CheckState, MacButton, MacCheckbox, MacProgressBar, ProgressBarSize,
};
use macos_kit::icons::MacIcon;
use macos_kit::overlays::MacSheet;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{
    AppEntry, AppMgrAction, AppMgrNav, AppMgrSheet, LeftoverConfidence, LeftoverItem,
    UninstallMode, UninstallStep, UninstallWizardState, format_mb,
};
use super::sheet_migrate::{build_migrate_sheet, dismiss_sheet_btn};
use super::state::NanoAppManagerState;
use super::widgets::{PillTone, group_card, group_row, status_pill};

/// Builds the active Liquid Glass modal overlay sheet if one is open.
pub fn build_sheet_overlay(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> Option<El> {
    let s = app_mgr_strings(state.locale);
    let sheet = match &state.sheet {
        AppMgrSheet::None => return None,
        AppMgrSheet::Uninstall(wiz) => {
            let app = state.apps.iter().find(|a| a.id == wiz.app_id).or_else(|| state.apps.first())?;
            build_uninstall_sheet(app, wiz, s, theme, colors, mon)
        }
        AppMgrSheet::Migrate(mig) => {
            let app = state.apps.iter().find(|a| a.id == mig.app_id).or_else(|| state.apps.first())?;
            build_migrate_sheet(app, mig, s, theme, colors, mon)
        }
    };
    Some(col().key("appmgr-modal-scrim").w_full().h_full().fill(colors.modal_scrim).center().child(sheet))
}

fn build_uninstall_sheet(
    app: &AppEntry,
    wiz: &UninstallWizardState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let mode_word = match wiz.mode {
        UninstallMode::Standard => s.wizard_title_standard,
        UninstallMode::ForceClean => s.wizard_title_force,
    };
    let (step_body, footer) = match wiz.step {
        UninstallStep::LockCheck => build_step_locks(app, s, theme, colors, mon),
        UninstallStep::Uninstalling => build_step_uninstalling(app, wiz, s, theme, mon),
        UninstallStep::LeftoverReview => build_step_leftovers(wiz, s, theme, colors, mon),
        UninstallStep::Complete => build_step_complete(wiz, s, theme, colors, mon),
    };
    let body = col()
        .w_full()
        .gap(12.0)
        .child(build_wizard_stepper(wiz.step, s, theme, colors, mon))
        .child(col().w_full().max_h(340.0).px(18.0).pb(4.0).scroll(ScrollSpec::default()).child(step_body));

    MacSheet::new()
        .key("appmgr-uninstall-sheet")
        .title(format!("{mode_word} · {}", app.name))
        .subtitle(format!("{} · v{}", app.publisher, app.version))
        .width(540.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme)
}

fn build_wizard_stepper(
    current: UninstallStep,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let steps = [
        (1u8, s.step_close_locks),
        (2u8, s.step_uninstall),
        (3u8, s.step_leftovers),
        (4u8, s.step_done),
    ];
    let cur_num = current.number();
    let p = theme.palette();
    let mut bar = row().key("appmgr-wiz-stepper").w_full().px(18.0).py(9.0).gap(6.0).center_y().fill(mon.card_elevated_fill);

    for (idx, (num, label)) in steps.into_iter().enumerate() {
        if idx > 0 {
            bar = bar.child(el().grow(1.0).min_w(8.0).h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden());
        }
        let (done, active) = (cur_num > num, cur_num == num);
        let bg = if done { mon.eco_qos_green } else if active { theme.accent_color() } else { p.fill_tertiary };
        let fg = if done || active { Color::WHITE } else { p.label_secondary };
        let lbl_fg = if done { mon.eco_qos_green } else if active { p.label_primary } else { p.label_tertiary };
        let badge = el().size(18.0, 18.0).radius(9.0).fill(bg).center().child(if done {
            icon(&MacIcon::CHECKMARK, 10.0).color(fg).a11y_hidden()
        } else {
            text(num.to_string()).font(TextStyle::new(10.5, 700.0).tabular_nums()).color(fg)
        });
        bar = bar.child(row().gap(5.0).center_y().child(badge).child(text(label).font(TextStyle::new(11.0, 580.0)).color(lbl_fg)));
    }

    col()
        .w_full()
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(bar)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

fn build_step_locks(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> (El, El) {
    let p = theme.palette();
    let warn_row = row()
        .key("appmgr-wiz-lock-warn")
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(10.0)
        .center_y()
        .fill(mon.suspended_bg)
        .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 16.0).color(mon.suspended_amber).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(format!("{} {}", app.name, s.lock_running_suffix)).font(TextStyle::new(12.5, 620.0)).color(mon.suspended_amber))
                .child(
                    text(format!("{} {} {}", s.lock_desc_prefix, app.processes.len(), s.lock_desc_suffix))
                        .font(TextStyle::new(11.0, 460.0))
                        .color(p.label_secondary)
                        .wrap(),
                ),
        );

    let mut rows = vec![warn_row];
    for pr in &app.processes {
        rows.push(group_row(
            format!("appmgr-wiz-proc-{}", pr.pid),
            text(&pr.name).font(TextStyle::new(12.0, 560.0)).color(p.label_primary).truncate().grow(1.0).shrink(),
            status_pill(&format_mb(pr.mem_mb), None, PillTone::Warn, theme, mon),
        ));
    }

    let app_id = app.id.clone();
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(dismiss_sheet_btn("appmgr-wiz-cancel-1", s.cancel_btn, theme))
        .child(
            MacButton::new(s.close_locks_and_continue)
                .key("appmgr-wiz-close-locks")
                .role(ButtonRole::ProminentDestructive)
                .default_button(true)
                .on_press(move |st: &mut NanoAppManagerState| {
                    st.kill_all_processes(&app_id);
                    if let AppMgrSheet::Uninstall(ref mut w) = st.sheet {
                        w.step = UninstallStep::Uninstalling;
                        w.progress_pct = 35;
                    }
                    st.emit(AppMgrAction::WizardCloseLocksAndContinue(app_id.clone()));
                })
                .build(theme),
        );
    (group_card("appmgr-wiz-locks-card", rows, theme, colors, mon), footer)
}

fn build_step_uninstalling(
    app: &AppEntry,
    wiz: &UninstallWizardState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> (El, El) {
    let p = theme.palette();
    let body = col()
        .key("appmgr-wiz-progress-card")
        .w_full()
        .px(14.0)
        .py(13.0)
        .gap(10.0)
        .radius(12.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(format!("{} {}…", s.uninstalling_prefix, app.name)).font(TextStyle::new(12.5, 620.0)).color(p.label_primary))
                        .child(text(s.uninstalling_desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary).wrap()),
                )
                .child(status_pill(&format!("{}%", wiz.progress_pct), None, PillTone::Accent, theme, mon)),
        )
        .child(
            MacProgressBar::new(Some(f32::from(wiz.progress_pct) / 100.0))
                .key("appmgr-wiz-progress-bar")
                .bar_size(ProgressBarSize::Small)
                .width(None)
                .build(theme),
        );

    let app_id = app.id.clone();
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(dismiss_sheet_btn("appmgr-wiz-cancel-2", s.cancel_btn, theme))
        .child(
            MacButton::new(s.skip_wait_btn)
                .key("appmgr-wiz-skip-wait")
                .role(ButtonRole::Prominent)
                .on_press(move |st: &mut NanoAppManagerState| {
                    if let AppMgrSheet::Uninstall(ref mut w) = st.sheet {
                        w.progress_pct = 100;
                        w.step = UninstallStep::LeftoverReview;
                    }
                    st.emit(AppMgrAction::WizardSkipWait(app_id.clone()));
                })
                .build(theme),
        );
    (body, footer)
}

fn build_step_leftovers(
    wiz: &UninstallWizardState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> (El, El) {
    let badges = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(status_pill(&format!("{} {} ms", s.scan_done_prefix, wiz.scan_elapsed_ms), None, PillTone::Ok, theme, mon))
        .child(spacer())
        .child(status_pill(s.quarantine_hint, Some(&MacIcon::SHIELD_PRIVACY), PillTone::Neutral, theme, mon));

    let normal_rows: Vec<El> = wiz
        .items
        .iter()
        .filter(|i| i.confidence != LeftoverConfidence::ProtectedShared)
        .map(|it| build_leftover_row(it, false, s, theme, mon))
        .collect();
    let protected: Vec<&LeftoverItem> = wiz
        .items
        .iter()
        .filter(|i| i.confidence == LeftoverConfidence::ProtectedShared)
        .collect();

    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(badges)
        .child(group_card("appmgr-wiz-leftovers-card", normal_rows, theme, colors, mon));

    if !protected.is_empty() {
        let toggle_lbl = format!(
            "{} {} {}",
            if wiz.show_protected_skipped { s.hide_protected_prefix } else { s.show_protected_prefix },
            protected.len(),
            s.protected_suffix
        );
        body = body.child(
            row().w_full().child(
                MacButton::new(toggle_lbl)
                    .key("appmgr-wiz-toggle-protected")
                    .role(ButtonRole::Borderless)
                    .size(ControlSize::Small)
                    .on_press(|st: &mut NanoAppManagerState| {
                        if let AppMgrSheet::Uninstall(ref mut w) = st.sheet {
                            w.show_protected_skipped = !w.show_protected_skipped;
                        }
                    })
                    .build(theme),
            ),
        );
        if wiz.show_protected_skipped {
            let prot_rows: Vec<El> = protected
                .into_iter()
                .map(|it| build_leftover_row(it, true, s, theme, mon))
                .collect();
            body = body.child(group_card("appmgr-wiz-protected-card", prot_rows, theme, colors, mon));
        }
    }

    let picked_cnt = wiz.selected_count();
    let summary = format!(
        "{} {picked_cnt} {} · {} {}",
        s.batch_selected_prefix, s.batch_selected_suffix, s.release_prefix, format_mb(wiz.selected_size_mb())
    );
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(summary).font(TextStyle::new(11.5, 520.0).tabular_nums()).color(theme.palette().label_secondary))
        .child(spacer())
        .child(dismiss_sheet_btn("appmgr-wiz-skip-clean", s.skip_clean_btn, theme))
        .child(
            MacButton::new(s.move_to_quarantine_btn)
                .key("appmgr-wiz-commit")
                .role(ButtonRole::ProminentDestructive)
                .disabled(picked_cnt == 0 || wiz.committing)
                .default_button(true)
                .on_press(|st: &mut NanoAppManagerState| st.commit_wizard_quarantine())
                .build(theme),
        );
    (body, footer)
}

fn build_leftover_row(
    item: &LeftoverItem,
    protected: bool,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let id = item.id.clone();
    let size_lbl = if item.is_registry {
        s.registry_tag.to_owned()
    } else if item.size_mb == 0 {
        "< 1 MB".to_owned()
    } else {
        format_mb(item.size_mb)
    };
    let title_fg = if protected { mon.suspended_amber } else { p.label_primary };

    row()
        .key(format!("appmgr-lo-row-{}", item.id))
        .w_full()
        .px(12.0)
        .py(9.0)
        .gap(9.0)
        .center_y()
        .child(
            MacCheckbox::new(if item.checked { CheckState::Checked } else { CheckState::Unchecked })
                .key(format!("appmgr-lo-chk-{}", item.id))
                .size(ControlSize::Small)
                .on_toggle(move |st: &mut NanoAppManagerState| {
                    if let AppMgrSheet::Uninstall(ref mut w) = st.sheet
                        && let Some(target) = w.items.iter_mut().find(|x| x.id == id)
                    {
                        target.checked = !target.checked;
                    }
                })
                .build(theme),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(&item.reason).font(TextStyle::new(12.0, 580.0)).color(title_fg).truncate())
                .child(text(&item.path).font(TextStyle::new(11.0, 440.0)).color(p.label_secondary).truncate()),
        )
        .child(text(size_lbl).font(TextStyle::new(11.0, 520.0).tabular_nums()).color(p.label_secondary))
}

fn build_step_complete(
    wiz: &UninstallWizardState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> (El, El) {
    let freed = format_mb(wiz.freed_mb.max(wiz.selected_size_mb()));
    let body = group_card(
        "appmgr-wiz-done-card",
        vec![
            col()
                .w_full()
                .px(16.0)
                .py(18.0)
                .gap(8.0)
                .child(
                    row()
                        .gap(7.0)
                        .center_y()
                        .child(icon(&MacIcon::CHECKMARK_CIRCLE, 16.0).color(mon.eco_qos_green).a11y_hidden())
                        .child(text(s.wizard_done_title).font(TextStyle::new(14.0, 660.0)).color(mon.eco_qos_green)),
                )
                .child(
                    text(format!("{}{freed}{}", s.wizard_done_desc_prefix, s.wizard_done_desc_suffix))
                        .font(TextStyle::new(12.0, 460.0))
                        .color(theme.palette().label_secondary)
                        .wrap(),
                ),
        ],
        theme,
        colors,
        mon,
    );

    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            MacButton::new(s.view_quarantine_btn)
                .key("appmgr-wiz-goto-q")
                .icon(&MacIcon::ARROW_COUNTERCLOCKWISE)
                .on_press(|st: &mut NanoAppManagerState| {
                    st.sheet = AppMgrSheet::None;
                    st.select_nav(AppMgrNav::Quarantine);
                })
                .build(theme),
        )
        .child(spacer())
        .child(
            MacButton::new(s.done_btn)
                .key("appmgr-wiz-done-btn")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press(|st: &mut NanoAppManagerState| {
                    st.sheet = AppMgrSheet::None;
                    st.emit(AppMgrAction::DismissSheet);
                })
                .build(theme),
        );
    (body, footer)
}
