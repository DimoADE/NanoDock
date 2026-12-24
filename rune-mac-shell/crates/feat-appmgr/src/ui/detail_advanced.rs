//! Detail Tab 3 (`Permissions & Processes`): camera/mic/location audit records, per-app
//! startup item breakdown, and live process management with NanoMonitor deep-link.

use macos_kit::controls::{ButtonRole, MacButton, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, Icon, TextStyle, col, icon, row, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::detail_overview::build_system_permissions_section;
use super::i18n::AppMgrStrings;
use super::model::{
    AppEntry, AppMgrAction, AppPermissionRecord, AppProcessEntry, PermissionKind, StartupEntry,
    format_mb,
};
use super::state::NanoAppManagerState;
use super::widgets::{PillTone, group_card, group_row, section_header, status_pill};

/// Builds the `Permissions & Processes` tab body for the selected application:
/// Group 1 (`系统权限`), Group 2 (`应用权限`), Startup Details, and Active Processes.
pub fn build_advanced_tab(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let mut body = col()
        .key(format!("appmgr-tab-advanced-{}", app.id))
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(16.0)
        .child(build_system_permissions_section(app, "adv", s, theme, colors, mon))
        .child(build_privacy_section(app, s, theme, colors, mon));

    if !app.startup_items.is_empty() {
        body = body.child(build_startup_details_section(app, s, theme, colors, mon));
    }

    body.child(build_processes_section(app, s, theme, colors, mon))
}

fn build_privacy_section(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let rows: Vec<El> = PermissionKind::ALL_APP_PERMISSIONS
        .iter()
        .enumerate()
        .map(|(idx, &kind)| {
            let rec = app.permissions.iter().find(|r| r.kind == kind);
            build_permission_row(app, kind, rec, idx, s, theme, mon)
        })
        .collect();

    col()
        .w_full()
        .child(section_header(s.section_app_perms, None, theme))
        .child(group_card(format!("appmgr-perm-card-{}", app.id), rows, theme, colors, mon))
}

fn permission_icon(kind: PermissionKind) -> &'static Icon {
    match kind {
        PermissionKind::Location => &MacIcon::ARROW_UP_RIGHT,
        PermissionKind::Camera => &MacIcon::CAMERA_VIDEO,
        PermissionKind::Microphone | PermissionKind::VoiceActivation => &MacIcon::MIC_PRIVACY,
        PermissionKind::Notifications => &MacIcon::BELL,
        PermissionKind::AccountInfo => &MacIcon::INFO_CIRCLE,
        PermissionKind::Contacts => &MacIcon::APP_BADGE,
        PermissionKind::Calendar | PermissionKind::CallHistory => &MacIcon::HISTORY_CLOCK,
        PermissionKind::PhoneCalls => &MacIcon::SPEAKER_WAVE,
        PermissionKind::Email | PermissionKind::Messaging => &MacIcon::SHARE,
        PermissionKind::Tasks => &MacIcon::CHECKMARK_CIRCLE,
        PermissionKind::Radios => &MacIcon::WIFI,
        PermissionKind::OtherDevices => &MacIcon::BLUETOOTH,
        PermissionKind::AppDiagnostics => &MacIcon::GAUGE_SPEED,
        PermissionKind::AutomaticFileDownloads => &MacIcon::CLOUD,
        PermissionKind::Documents => &MacIcon::DOC,
        PermissionKind::DownloadsFolder => &MacIcon::DOWNLOAD_CIRCLE,
        PermissionKind::MusicLibrary => &MacIcon::MUSIC_NOTE,
        PermissionKind::Pictures => &MacIcon::PHOTO,
        PermissionKind::Videos => &MacIcon::FILM,
        PermissionKind::FileSystem => &MacIcon::FOLDER,
        PermissionKind::ScreenshotBorders => &MacIcon::DESKTOP,
        PermissionKind::ScreenCapture => &MacIcon::RECORD_CIRCLE,
        PermissionKind::TextImageGeneration => &MacIcon::SPARKLES,
        PermissionKind::Passkeys => &MacIcon::KEY_VAULT,
        PermissionKind::Background => &MacIcon::SHIELD_PRIVACY,
    }
}

fn build_permission_row(
    app: &AppEntry,
    kind: PermissionKind,
    rec: Option<&AppPermissionRecord>,
    idx: usize,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let label = s.permission_label(kind);
    let live = rec.is_some_and(|r| r.live);
    let can_toggle = app.is_packaged || rec.is_some_and(|r| r.toggleable);
    let allowed = match rec {
        Some(r) => r.allowed,
        None => kind == PermissionKind::Notifications,
    };
    let icon_color = if live { mon.high_load_red } else { p.label_secondary };

    let mut title = row()
        .gap(7.0)
        .center_y()
        .child(icon(permission_icon(kind), 13.5).color(icon_color).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(12.5, 580.0))
                .color(p.label_primary),
        );
    if live {
        title = title.child(status_pill(s.pill_in_use, None, PillTone::Danger, theme, mon));
    }

    let desc = match rec {
        Some(r) if r.last_used != "—" && !r.last_used.is_empty() => {
            format!("{}{} · {}", s.last_used_prefix, r.last_used, r.status_label)
        }
        Some(r) => r.status_label.clone(),
        None if kind == PermissionKind::Notifications => s.perm_notifications_desc.to_owned(),
        None if app.is_packaged => s.perm_not_recorded.to_owned(),
        None => format!("{} · {}", s.perm_not_recorded, s.perm_system_managed),
    };

    let right = if can_toggle {
        let app_id = app.id.clone();
        MacSwitch::new(allowed)
            .key(format!("appmgr-perm-toggle-{}-{idx}", app.id))
            .label(label)
            .hide_label()
            .size(ControlSize::Small)
            .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_permission(&app_id, kind))
            .build(theme)
    } else {
        MacButton::new(s.system_settings_btn)
            .key(format!("appmgr-perm-sys-{}-{idx}", app.id))
            .icon(&MacIcon::ARROW_UP_RIGHT)
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| {
                st.emit(AppMgrAction::OpenSystemPrivacySettings(kind));
            })
            .build(theme)
    };

    group_row(
        format!("appmgr-perm-row-{}-{idx}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(title)
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary).truncate()),
        right,
    )
}

fn build_startup_details_section(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let rows: Vec<El> = app
        .startup_items
        .iter()
        .map(|entry| build_startup_detail_row(entry, s, theme, mon))
        .collect();

    col()
        .w_full()
        .child(section_header(s.section_startup_details, None, theme))
        .child(group_card(format!("appmgr-st-detail-card-{}", app.id), rows, theme, colors, mon))
}

fn build_startup_detail_row(
    entry: &StartupEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let tone = if entry.stealth { PillTone::Warn } else { PillTone::Neutral };
    let title = row()
        .gap(6.0)
        .center_y()
        .child(
            text(&entry.name)
                .font(TextStyle::new(12.5, 580.0))
                .color(p.label_primary)
                .truncate()
                .shrink(),
        )
        .child(status_pill(s.startup_source_label(entry.source), None, tone, theme, mon));

    let desc = format!(
        "{} · {}{}",
        entry.command_path,
        s.impact_prefix,
        s.impact_label(entry.impact)
    );
    let item_id = entry.id.clone();

    group_row(
        format!("appmgr-st-row-{}", entry.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(title)
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary).truncate()),
        MacSwitch::new(entry.enabled)
            .key(format!("appmgr-st-switch-{}", entry.id))
            .label(&entry.name)
            .hide_label()
            .size(ControlSize::Small)
            .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_startup_item(&item_id))
            .build(theme),
    )
}

fn build_processes_section(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let title = format!("{} ({})", s.section_active_procs, app.processes.len());
    let monitor_link = (!app.processes.is_empty()).then(|| {
        let app_id = app.id.clone();
        MacButton::new(s.open_in_monitor)
            .key(format!("appmgr-open-monitor-{}", app.id))
            .role(ButtonRole::Borderless)
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| {
                st.emit(AppMgrAction::OpenInNanoMonitor(app_id.clone()));
            })
            .build(theme)
    });

    let rows = if app.processes.is_empty() {
        vec![
            row()
                .key(format!("appmgr-proc-empty-{}", app.id))
                .w_full()
                .px(14.0)
                .py(12.0)
                .child(
                    text(s.no_active_procs)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(theme.palette().label_secondary),
                ),
        ]
    } else {
        app.processes
            .iter()
            .map(|proc_row| build_process_row(app, proc_row, s, theme, mon))
            .collect()
    };

    col()
        .w_full()
        .child(section_header(&title, monitor_link, theme))
        .child(group_card(format!("appmgr-proc-card-{}", app.id), rows, theme, colors, mon))
}

fn build_process_row(
    app: &AppEntry,
    pr: &AppProcessEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let mut title = row().gap(6.0).center_y().child(
        text(&pr.name)
            .font(TextStyle::new(12.5, 580.0))
            .color(p.label_primary)
            .truncate()
            .shrink(),
    );
    if pr.frozen {
        title = title.child(status_pill(s.pill_frozen, None, PillTone::Warn, theme, mon));
    } else if pr.eco_mode {
        title = title.child(status_pill(s.pill_eco, Some(&MacIcon::BOLT_ECO), PillTone::Ok, theme, mon));
    }

    let shown_cpu = if pr.frozen { 0.0 } else { pr.cpu_pct };
    let desc = format!(
        "CPU {:.1}% · {} {} · PID {}",
        shown_cpu,
        s.mem_label,
        format_mb(pr.mem_mb),
        pr.pid
    );

    let pid = pr.pid;
    let id_eco = app.id.clone();
    let id_freeze = app.id.clone();
    let id_kill = app.id.clone();

    let acts = row()
        .gap(5.0)
        .center_y()
        .child(
            MacButton::new("")
                .key(format!("appmgr-proc-eco-{pid}"))
                .icon(&MacIcon::BOLT_ECO)
                .help(s.eco_tooltip)
                .role(if pr.eco_mode { ButtonRole::Tinted } else { ButtonRole::Default })
                .size(ControlSize::Small)
                .on_press(move |st: &mut NanoAppManagerState| {
                    let mut next = false;
                    if let Some(a) = st.apps.iter_mut().find(|a| a.id == id_eco)
                        && let Some(item) = a.processes.iter_mut().find(|x| x.pid == pid)
                    {
                        item.eco_mode = !item.eco_mode;
                        next = item.eco_mode;
                    }
                    st.emit(AppMgrAction::ToggleProcessEcoMode {
                        app_id: id_eco.clone(),
                        pid,
                        eco: next,
                    });
                })
                .build(theme)
                .label(s.eco_tooltip),
        )
        .child(
            MacButton::new(if pr.frozen { s.resume_proc } else { s.pause_proc })
                .key(format!("appmgr-proc-freeze-{pid}"))
                .icon(if pr.frozen { &MacIcon::PLAY } else { &MacIcon::PAUSE_CIRCLE })
                .size(ControlSize::Small)
                .on_press(move |st: &mut NanoAppManagerState| {
                    let mut next = false;
                    if let Some(a) = st.apps.iter_mut().find(|a| a.id == id_freeze)
                        && let Some(item) = a.processes.iter_mut().find(|x| x.pid == pid)
                    {
                        item.frozen = !item.frozen;
                        next = item.frozen;
                    }
                    st.emit(AppMgrAction::ToggleProcessFrozen {
                        app_id: id_freeze.clone(),
                        pid,
                        frozen: next,
                    });
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.end_proc)
                .key(format!("appmgr-proc-kill-{pid}"))
                .role(ButtonRole::Destructive)
                .size(ControlSize::Small)
                .on_press(move |st: &mut NanoAppManagerState| {
                    if let Some(a) = st.apps.iter_mut().find(|a| a.id == id_kill) {
                        a.processes.retain(|x| x.pid != pid);
                    }
                    st.emit(AppMgrAction::KillProcess {
                        app_id: id_kill.clone(),
                        pid,
                    });
                })
                .build(theme),
        );

    group_row(
        format!("appmgr-proc-row-{pid}"),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(title)
            .child(
                text(desc)
                    .font(TextStyle::new(11.0, 460.0).tabular_nums())
                    .color(p.label_secondary),
            ),
        acts,
    )
}
