//! Full-width Quarantine Recovery and Preferences summary pages (`nav == Quarantine` / `Settings`).

use macos_kit::controls::{ButtonRole, MacButton, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, TextStyle, col, row, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{AppMgrAction, AppMgrPreferences, QuarantineBatch, format_mb};
use super::pages::{page_header, page_shell};
use super::state::NanoAppManagerState;
use super::widgets::{PillTone, group_card, group_row, status_pill};

/// Builds the full-width Quarantine Recovery page (`nav == AppMgrNav::Quarantine`).
pub fn build_quarantine_page(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let empty_btn = MacButton::new(format!(
        "{} ({})",
        s.empty_quarantine_prefix,
        format_mb(state.total_quarantine_mb())
    ))
    .key("appmgr-quarantine-empty-btn")
    .role(ButtonRole::Destructive)
    .size(ControlSize::Small)
    .disabled(state.quarantine.is_empty())
    .on_press(|st: &mut NanoAppManagerState| {
        st.quarantine.clear();
        st.emit(AppMgrAction::EmptyQuarantine);
    })
    .build(theme);

    let header = page_header(
        "appmgr-quarantine-head",
        s.quarantine_page_title,
        s.quarantine_page_sub,
        Some(empty_btn),
        theme,
        colors,
    );

    let mut body = col()
        .key("appmgr-quarantine-body")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(12.0);

    if state.quarantine.is_empty() {
        body = body.child(group_card(
            "appmgr-quarantine-empty-card",
            vec![
                row().w_full().py(32.0).center().child(
                    text(s.quarantine_empty)
                        .font(TextStyle::new(12.5, 500.0))
                        .color(theme.palette().label_secondary),
                ),
            ],
            theme,
            colors,
            mon,
        ));
    } else {
        for batch in &state.quarantine {
            body = body.child(build_quarantine_batch_card(batch, s, theme, colors, mon));
        }
    }

    page_shell("appmgr-quarantine-page", header, body, colors)
}

fn build_quarantine_batch_card(
    batch: &QuarantineBatch,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let id_toggle = batch.id.clone();
    let id_restore = batch.id.clone();

    let summary = format!(
        "{} {} · {} {} · {} {} · {} {} {}",
        batch.time_label,
        s.quarantine_cleaned_suffix,
        batch.file_count,
        s.quarantine_files_unit,
        batch.registry_count,
        s.quarantine_reg_unit,
        s.quarantine_days_prefix,
        batch.days_left,
        s.quarantine_days_suffix
    );

    let head_row = group_row(
        format!("appmgr-q-head-{}", batch.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(3.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(&batch.app_name)
                            .font(TextStyle::new(13.0, 620.0))
                            .color(p.label_primary),
                    )
                    .child(status_pill(
                        &format_mb(batch.size_mb),
                        None,
                        PillTone::Neutral,
                        theme,
                        mon,
                    )),
            )
            .child(
                text(summary)
                    .font(TextStyle::new(11.0, 460.0).tabular_nums())
                    .color(p.label_secondary)
                    .truncate(),
            ),
        row()
            .gap(6.0)
            .center_y()
            .child(
                MacButton::new(if batch.expanded { s.collapse_btn } else { s.details_btn })
                    .key(format!("appmgr-q-toggle-{}", batch.id))
                    .size(ControlSize::Small)
                    .on_press(move |st: &mut NanoAppManagerState| {
                        if let Some(b) = st.quarantine.iter_mut().find(|q| q.id == id_toggle) {
                            b.expanded = !b.expanded;
                        }
                    })
                    .build(theme),
            )
            .child(
                MacButton::new(s.restore_batch_btn)
                    .key(format!("appmgr-q-restore-{}", batch.id))
                    .icon(&MacIcon::ARROW_COUNTERCLOCKWISE)
                    .role(ButtonRole::Prominent)
                    .size(ControlSize::Small)
                    .on_press(move |st: &mut NanoAppManagerState| {
                        st.quarantine.retain(|q| q.id != id_restore);
                        st.emit(AppMgrAction::RestoreQuarantineBatch(id_restore.clone()));
                    })
                    .build(theme),
            ),
    );

    let mut rows = vec![head_row];
    if batch.expanded {
        for (idx, it) in batch.items.iter().enumerate() {
            let size_lbl = if it.is_registry || it.size_mb == 0 {
                s.registry_tag.to_owned()
            } else {
                format_mb(it.size_mb)
            };
            rows.push(
                row()
                    .key(format!("appmgr-q-item-{}-{idx}", batch.id))
                    .w_full()
                    .px(14.0)
                    .py(8.0)
                    .gap(10.0)
                    .center_y()
                    .fill(mon.card_elevated_fill)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(&it.path)
                                    .font(TextStyle::new(11.0, 500.0))
                                    .color(p.label_primary)
                                    .truncate(),
                            )
                            .child(
                                text(&it.reason)
                                    .font(TextStyle::new(10.5, 450.0))
                                    .color(p.label_secondary)
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(size_lbl)
                            .font(TextStyle::new(11.0, 520.0).tabular_nums())
                            .color(p.label_secondary),
                    ),
            );
        }
    }

    group_card(format!("appmgr-q-card-{}", batch.id), rows, theme, colors, mon)
}

/// Builds the full-width Preferences summary page (`nav == AppMgrNav::Settings`).
pub fn build_settings_page(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let open_sys_btn = MacButton::new(s.open_unified_settings)
        .key("appmgr-open-unified-settings")
        .icon(&MacIcon::GEAR)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .on_press(|st: &mut NanoAppManagerState| st.emit(AppMgrAction::OpenSettings))
        .build(theme);

    let header = page_header(
        "appmgr-settings-head",
        s.settings_page_title,
        s.settings_page_sub,
        Some(open_sys_btn),
        theme,
        colors,
    );

    let pr = &state.prefs;
    let mut rows = vec![
        pref_switch_row("include_store_apps", s.pref_store_title, s.pref_store_desc, pr.include_store_apps, theme),
        pref_switch_row("include_game_platforms", s.pref_games_title, s.pref_games_desc, pr.include_game_platforms, theme),
        pref_switch_row("auto_scan_leftovers", s.pref_auto_scan_title, s.pref_auto_scan_desc, pr.auto_scan_leftovers, theme),
        pref_switch_row("use_quarantine", s.pref_quarantine_title, s.pref_quarantine_desc, pr.use_quarantine, theme),
        pref_switch_row("fast_index_scan", s.pref_fast_scan_title, s.pref_fast_scan_desc, pr.fast_index_scan, theme),
    ];

    let p = theme.palette();
    rows.push(group_row(
        "appmgr-pref-migrate-root",
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(s.pref_migrate_root_title)
                    .font(TextStyle::new(12.5, 580.0))
                    .color(p.label_primary),
            )
            .child(
                text(&pr.migration_root)
                    .font(TextStyle::new(11.0, 460.0))
                    .color(p.label_secondary)
                    .truncate(),
            ),
        status_pill(
            s.volume_ready_pill,
            None,
            if pr.target_volume_ready { PillTone::Ok } else { PillTone::Warn },
            theme,
            mon,
        ),
    ));

    let body = col()
        .key("appmgr-settings-body")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(group_card("appmgr-settings-card", rows, theme, colors, mon));

    page_shell("appmgr-settings-page", header, body, colors)
}

fn pref_switch_row(
    pref_key: &'static str,
    title: &'static str,
    desc: &'static str,
    value: bool,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    group_row(
        format!("appmgr-pref-{pref_key}"),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(text(title).font(TextStyle::new(12.5, 580.0)).color(p.label_primary))
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary)),
        MacSwitch::new(value)
            .key(format!("appmgr-pref-sw-{pref_key}"))
            .label(title)
            .hide_label()
            .size(ControlSize::Small)
            .on_toggle(move |st: &mut NanoAppManagerState| {
                let next = toggle_pref_field(&mut st.prefs, pref_key);
                st.emit(AppMgrAction::UpdatePreference {
                    key: pref_key.to_owned(),
                    value: next,
                });
            })
            .build(theme),
    )
}

fn toggle_pref_field(prefs: &mut AppMgrPreferences, key: &str) -> bool {
    match key {
        "include_store_apps" => {
            prefs.include_store_apps = !prefs.include_store_apps;
            prefs.include_store_apps
        }
        "include_game_platforms" => {
            prefs.include_game_platforms = !prefs.include_game_platforms;
            prefs.include_game_platforms
        }
        "auto_scan_leftovers" => {
            prefs.auto_scan_leftovers = !prefs.auto_scan_leftovers;
            prefs.auto_scan_leftovers
        }
        "use_quarantine" => {
            prefs.use_quarantine = !prefs.use_quarantine;
            prefs.use_quarantine
        }
        "fast_index_scan" => {
            prefs.fast_index_scan = !prefs.fast_index_scan;
            prefs.fast_index_scan
        }
        _ => false,
    }
}
