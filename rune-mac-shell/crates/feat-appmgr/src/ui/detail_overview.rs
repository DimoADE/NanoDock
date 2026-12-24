//! Right-pane Application Detail container (header, 3-tab segmented switcher, sticky footer)
//! and the default `Overview` tab where 80% of daily actions fit on one clean screen.

use macos_kit::controls::{
    ButtonRole, MacButton, MacSegmentedControl, MacSwitch, SegmentedStyle,
};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, ScrollSpec, TextStyle, col, el, row, spacer, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::detail_advanced::build_advanced_tab;
use super::detail_storage::build_storage_tab;
use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{AppDetailTab, AppEntry, AppMgrAction, UninstallMode, format_mb};
use super::state::NanoAppManagerState;
use super::widgets::{
    PillTone, app_brand_badge, group_card, group_row, section_header, status_pill, storage_bar_card,
};

/// Builds the complete right-hand detail workspace for the currently selected application.
pub fn build_app_detail_pane(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let Some(app) = state.selected_app() else {
        return col()
            .key("appmgr-detail-empty")
            .grow(1.0)
            .h_full()
            .fill(colors.content_bg)
            .center()
            .child(
                text(s.select_app_prompt)
                    .font(TextStyle::new(13.0, 500.0))
                    .color(theme.palette().label_secondary),
            );
    };

    let tab_body = match state.detail_tab {
        AppDetailTab::Overview => build_overview_tab(app, s, theme, colors, mon),
        AppDetailTab::Storage => build_storage_tab(app, s, theme, colors, mon),
        AppDetailTab::Permissions => build_advanced_tab(app, s, theme, colors, mon),
    };

    col()
        .key("appmgr-detail-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(colors.content_bg)
        .child(build_detail_header(state, app, s, theme, colors, mon))
        .child(
            col()
                .key("appmgr-detail-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(tab_body),
        )
        .child(build_detail_footer(app, s, theme, colors))
}

fn build_detail_header(
    state: &NanoAppManagerState,
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let dir_path = app.install_dir.clone();

    let mut title_row = row().gap(7.0).center_y().child(
        text(&app.name)
            .font(TextStyle::new(15.5, 680.0))
            .color(p.label_primary)
            .truncate()
            .shrink(),
    );
    if app.is_running() {
        title_row = title_row.child(status_pill(s.pill_running, None, PillTone::Ok, theme, mon));
    }
    if app.has_live_privacy() {
        title_row = title_row.child(status_pill(
            s.pill_live_camera,
            Some(&MacIcon::CAMERA_VIDEO),
            PillTone::Danger,
            theme,
            mon,
        ));
    }
    if app.firewall_blocked {
        title_row = title_row.child(status_pill(
            s.pill_blocked,
            Some(&MacIcon::WIFI_SLASH),
            PillTone::Danger,
            theme,
            mon,
        ));
    }
    if app.migrated_to.is_some() {
        title_row = title_row.child(status_pill(s.pill_migrated, None, PillTone::Accent, theme, mon));
    }
    if app.broken {
        title_row = title_row.child(status_pill(s.pill_broken, None, PillTone::Warn, theme, mon));
    }

    let sub_line = format!("{} · v{} · {}", app.publisher, app.version, app.kind_label);
    let identity = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(12.0)
        .center_y()
        .child(app_brand_badge(app, true, theme))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(title_row)
                .child(
                    text(sub_line)
                        .font(TextStyle::new(11.5, 480.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        );

    let open_btn = MacButton::new(s.open_location)
        .key(format!("appmgr-open-dir-{}", app.id))
        .icon(&MacIcon::FOLDER)
        .size(ControlSize::Small)
        .on_press(move |st: &mut NanoAppManagerState| {
            st.emit(AppMgrAction::OpenDirectory(dir_path.clone()));
        })
        .build(theme);

    let tab_labels = [s.tab_overview, s.tab_storage, s.tab_permissions];
    let tabs = MacSegmentedControl::new(&tab_labels, Some(state.detail_tab.index()))
        .key("appmgr-detail-tabs")
        .style(SegmentedStyle::Elevated)
        .size(ControlSize::Small)
        .as_tabs(true)
        .window_active(state.window_active)
        .on_select(|st: &mut NanoAppManagerState, idx: usize| {
            let tab = AppDetailTab::from_index(idx);
            st.detail_tab = tab;
            st.emit(AppMgrAction::SelectDetailTab(tab));
        })
        .build(theme);

    col()
        .key("appmgr-detail-header")
        .w_full()
        .fill(colors.command_bar_bg)
        .child(
            col()
                .w_full()
                .px(18.0)
                .pt(12.0)
                .pb(11.0)
                .gap(11.0)
                .child(row().w_full().gap(10.0).center_y().child(identity).child(open_btn))
                .child(row().w_full().child(tabs)),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

fn build_detail_footer(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let id_backup = app.id.clone();
    let mut right_actions = row().gap(8.0).center_y();
    if app.broken {
        let id_broken = app.id.clone();
        right_actions = right_actions.child(
            MacButton::new(s.clean_broken_entry)
                .key(format!("appmgr-clean-broken-{}", app.id))
                .role(ButtonRole::ProminentDestructive)
                .size(ControlSize::Small)
                .on_press(move |st: &mut NanoAppManagerState| {
                    st.apps.retain(|a| a.id != id_broken);
                    if let Some(first) = st.apps.first() {
                        st.selected_app_id = first.id.clone();
                    }
                    st.emit(AppMgrAction::CleanBrokenEntry(id_broken.clone()));
                })
                .build(theme),
        );
    } else {
        let id_force = app.id.clone();
        let id_uninst = app.id.clone();
        right_actions = right_actions
            .child(
                MacButton::new(s.force_clean)
                    .key(format!("appmgr-force-clean-{}", app.id))
                    .size(ControlSize::Small)
                    .on_press(move |st: &mut NanoAppManagerState| {
                        st.open_uninstall_wizard(&id_force, UninstallMode::ForceClean);
                    })
                    .build(theme),
            )
            .child(
                MacButton::new(s.uninstall_and_clean)
                    .key(format!("appmgr-uninstall-btn-{}", app.id))
                    .icon(&MacIcon::TRASH)
                    .role(ButtonRole::ProminentDestructive)
                    .size(ControlSize::Small)
                    .on_press(move |st: &mut NanoAppManagerState| {
                        st.open_uninstall_wizard(&id_uninst, UninstallMode::Standard);
                    })
                    .build(theme),
            );
    }

    col()
        .key("appmgr-detail-footer-wrap")
        .w_full()
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            row()
                .key("appmgr-detail-footer")
                .w_full()
                .px(18.0)
                .py(10.0)
                .gap(8.0)
                .center_y()
                .fill(colors.bottom_bar_bg)
                .child(
                    MacButton::new(s.backup_config)
                        .key(format!("appmgr-backup-{}", app.id))
                        .icon(&MacIcon::ARCHIVE_BOX)
                        .size(ControlSize::Small)
                        .on_press(move |st: &mut NanoAppManagerState| {
                            st.emit(AppMgrAction::BackupAppConfig(id_backup.clone()));
                        })
                        .build(theme),
                )
                .child(spacer())
                .child(right_actions),
        )
}

fn build_overview_tab(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    col()
        .key(format!("appmgr-tab-overview-{}", app.id))
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(16.0)
        .child(storage_bar_card(app, true, s, theme, mon))
        .child(build_system_permissions_section(app, "ov", s, theme, colors, mon))
}

/// Shared Group 1 (`系统权限` / System Permissions) card: Launch at Login, Run as Administrator,
/// Allow Network Access, and Running Status.
pub(super) fn build_system_permissions_section(
    app: &AppEntry,
    key_prefix: &str,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let controls_card = group_card(
        format!("appmgr-{key_prefix}-sysperms-{}", app.id),
        vec![
            build_startup_control_row(app, key_prefix, s, theme, mon),
            build_run_as_admin_row(app, key_prefix, s, theme),
            build_firewall_control_row(app, key_prefix, s, theme, mon),
            build_running_control_row(app, key_prefix, s, theme, mon),
        ],
        theme,
        colors,
        mon,
    );
    col()
        .w_full()
        .child(section_header(s.section_system_perms, None, theme))
        .child(controls_card)
}

fn build_run_as_admin_row(
    app: &AppEntry,
    key_prefix: &str,
    s: &AppMgrStrings,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    let supported = !app.executable.trim().is_empty() && !app.is_packaged && !app.broken;
    let desc = if supported {
        s.run_as_admin_desc
    } else {
        s.run_as_admin_unavailable
    };
    let app_id = app.id.clone();
    let switch = MacSwitch::new(app.run_as_admin && supported)
        .key(format!("appmgr-{key_prefix}-admin-switch-{}", app.id))
        .label(s.run_as_admin_title)
        .hide_label()
        .size(ControlSize::Small)
        .disabled(!supported)
        .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_run_as_admin(&app_id))
        .build(theme);

    group_row(
        format!("appmgr-{key_prefix}-admin-row-{}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(s.run_as_admin_title)
                    .font(TextStyle::new(12.5, 580.0))
                    .color(p.label_primary),
            )
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary)),
        switch,
    )
}

fn build_startup_control_row(
    app: &AppEntry,
    key_prefix: &str,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let any_on = app.has_enabled_startup();
    let enabled_cnt = app.startup_items.iter().filter(|st| st.enabled).count();
    let has_stealth = app.startup_items.iter().any(|st| st.stealth && st.enabled);

    let mut title = row().gap(6.0).center_y().child(
        text(s.startup_toggle_title)
            .font(TextStyle::new(12.5, 580.0))
            .color(p.label_primary),
    );
    if has_stealth {
        title = title.child(status_pill(s.stealth_task_pill, None, PillTone::Warn, theme, mon));
    }

    let desc = if app.startup_items.is_empty() {
        s.startup_none_desc.to_owned()
    } else if any_on {
        format!(
            "{} {enabled_cnt} {}",
            s.startup_enabled_desc_prefix, s.startup_enabled_desc_suffix
        )
    } else {
        s.startup_disabled_desc.to_owned()
    };

    let app_id = app.id.clone();
    let switch = MacSwitch::new(any_on)
        .key(format!("appmgr-{key_prefix}-startup-switch-{}", app.id))
        .label(s.startup_toggle_title)
        .hide_label()
        .size(ControlSize::Small)
        .disabled(app.startup_items.is_empty())
        .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_all_app_startup(&app_id))
        .build(theme);

    group_row(
        format!("appmgr-{key_prefix}-startup-row-{}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(title)
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary)),
        switch,
    )
}

fn build_firewall_control_row(
    app: &AppEntry,
    key_prefix: &str,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let mut title = row().gap(6.0).center_y().child(
        text(s.firewall_toggle_title)
            .font(TextStyle::new(12.5, 580.0))
            .color(p.label_primary),
    );
    if app.firewall_blocked {
        title = title.child(status_pill(
            s.firewall_blocked_pill,
            Some(&MacIcon::WIFI_SLASH),
            PillTone::Danger,
            theme,
            mon,
        ));
    }

    let app_id = app.id.clone();
    let network_allowed = !app.firewall_blocked;
    let switch = MacSwitch::new(network_allowed)
        .key(format!("appmgr-{key_prefix}-fw-switch-{}", app.id))
        .label(s.firewall_toggle_title)
        .hide_label()
        .size(ControlSize::Small)
        .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_firewall(&app_id))
        .build(theme);

    group_row(
        format!("appmgr-{key_prefix}-fw-row-{}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(title)
            .child(text(s.firewall_desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary)),
        switch,
    )
}

fn build_running_control_row(
    app: &AppEntry,
    key_prefix: &str,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let running = app.is_running();
    let total_mem: u64 = app.processes.iter().map(|pr| pr.mem_mb).sum();
    let total_cpu: f32 = app.processes.iter().map(|pr| pr.cpu_pct).sum();

    let desc = if running {
        format!(
            "{} {} · CPU {:.1}% · {} {}",
            app.processes.len(),
            s.running_procs_unit,
            total_cpu,
            s.mem_label,
            format_mb(total_mem)
        )
    } else {
        s.running_status_idle.to_owned()
    };

    let trailing = if running {
        let app_id = app.id.clone();
        MacButton::new(s.safe_end_all)
            .key(format!("appmgr-{key_prefix}-kill-all-{}", app.id))
            .role(ButtonRole::Destructive)
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| st.kill_all_processes(&app_id))
            .build(theme)
    } else {
        status_pill(s.not_running_pill, None, PillTone::Neutral, theme, mon)
    };

    group_row(
        format!("appmgr-{key_prefix}-running-row-{}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(s.running_status_title)
                    .font(TextStyle::new(12.5, 580.0))
                    .color(p.label_primary),
            )
            .child(
                text(desc)
                    .font(TextStyle::new(11.0, 460.0).tabular_nums())
                    .color(p.label_secondary),
            ),
        trailing,
    )
}
