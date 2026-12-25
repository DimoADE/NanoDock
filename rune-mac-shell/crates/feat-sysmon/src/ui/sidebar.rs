//! Left Liquid Glass navigation sidebar for NanoMonitor v2 (`MacSidebar` + three sections +
//! live telemetry badges + bottom Argus takeover pill, privilege/interval indicator, and settings).

use macos_kit::MacTheme;
use macos_kit::chrome::{
    MacSidebar, MacSidebarItem, MacSidebarSection, SidebarPresentationMode, SidebarRowDensity,
};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::ControlSize;
use rune::{El, Icon, col, el, icon, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::format_compact_rate_bps;
use super::model::{MonitorAction, MonitorTab, TakeoverBadgeStatus};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) const MONITOR_SIDEBAR_WIDTH_DIP: f32 = 216.0;

pub(super) fn build_sidebar(
    s: &NanoMonitorState,
    theme: &MacTheme,
    popup_layer: &mut Vec<El>,
) -> El {
    let locale = s.locale;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let mode = if s.tiled_sidebar {
        SidebarPresentationMode::EdgeToEdge
    } else {
        SidebarPresentationMode::FloatingGlass
    };

    let overview_section = build_overview_section(s, locale);
    let devices_section = build_devices_section(s, locale);
    let mgmt_section = build_management_section(s, locale);
    let footer = build_sidebar_footer(s, &pal, theme, popup_layer);

    MacSidebar::new()
        .key("monitor-sidebar")
        .width(MONITOR_SIDEBAR_WIDTH_DIP)
        .mode(mode)
        .floating_surface(shell_ui::win_controls::settings_floating_sidebar_surface)
        .edge_surface(shell_ui::win_controls::settings_tiled_sidebar_surface)
        .density(SidebarRowDensity::Medium)
        .scroll_edge(ScrollEdgeStyle::Soft)
        .top_inset(14.0)
        .window_active(s.window_active)
        .section(overview_section)
        .section(devices_section)
        .section(mgmt_section)
        .footer(footer)
        .build(theme)
}

fn build_overview_section(s: &NanoMonitorState, locale: nano_i18n::UiLocale) -> MacSidebarSection {
    let proc_count = if s.metrics.process_count > 0 {
        s.metrics.process_count as usize
    } else {
        s.processes.len()
    };

    MacSidebarSection::new(MonitorLabel::SectionOverviewProcesses.text(locale))
        .key("monitor-sec-overview")
        .first_section(true)
        .density(SidebarRowDensity::Medium)
        .window_active(s.window_active)
        .item(nav_item(
            s,
            MonitorTab::Overview,
            &MacIcon::VIEW_GRID,
            MonitorLabel::TabOverview.text(locale),
            Some(MonitorLabel::BadgeDashboard.text(locale).to_owned()),
        ))
        .item(nav_item(
            s,
            MonitorTab::Processes,
            &MacIcon::VIEW_LIST,
            MonitorLabel::TabProcesses.text(locale),
            Some(proc_count.to_string()),
        ))
}

fn build_devices_section(s: &NanoMonitorState, locale: nano_i18n::UiLocale) -> MacSidebarSection {
    let m = &s.metrics;
    let cpu_pct = clamp_pct(m.cpu_total_percent);
    let cpu_badge = match m.cpu_temp_c {
        Some(t) if t.is_finite() && t > 0.0 => format!("{cpu_pct:.0}% · {t:.0}°"),
        _ => format!("{cpu_pct:.0}%"),
    };
    let mem_pct = if m.mem_total_bytes > 0 {
        (m.mem_used_bytes as f64 / m.mem_total_bytes as f64 * 100.0) as f32
    } else {
        0.0
    };
    let mem_badge = format!("{:.0}%", clamp_pct(mem_pct));
    let gpu_pct = clamp_pct(m.gpu_percent);
    let gpu_badge = match m.gpu_temp_c {
        Some(t) if t.is_finite() && t > 0.0 => format!("{gpu_pct:.0}% · {t:.0}°"),
        _ => format!("{gpu_pct:.0}%"),
    };
    let disk_total = m.disk_read_bps.saturating_add(m.disk_write_bps);
    let disk_badge = (disk_total > 0).then(|| format_compact_rate_bps(disk_total));
    let net_total = m.net_recv_bps.saturating_add(m.net_sent_bps);
    let net_badge = (net_total > 0).then(|| format_compact_rate_bps(net_total));

    MacSidebarSection::new(MonitorLabel::SectionHardwareDevices.text(locale))
        .key("monitor-sec-devices")
        .first_section(false)
        .density(SidebarRowDensity::Medium)
        .window_active(s.window_active)
        .item(nav_item(
            s,
            MonitorTab::Cpu,
            &MacIcon::CPU_CHIP,
            MonitorLabel::TabCpu.text(locale),
            Some(cpu_badge),
        ))
        .item(nav_item(
            s,
            MonitorTab::Memory,
            &MacIcon::MEMORY_CHIP,
            MonitorLabel::TabMemory.text(locale),
            Some(mem_badge),
        ))
        .item(nav_item(
            s,
            MonitorTab::Gpu,
            &MacIcon::GPU_CARD,
            MonitorLabel::TabGpu.text(locale),
            Some(gpu_badge),
        ))
        .item(nav_item(
            s,
            MonitorTab::Disk,
            &MacIcon::INTERNAL_DRIVE,
            MonitorLabel::TabDisk.text(locale),
            disk_badge,
        ))
        .item(nav_item(
            s,
            MonitorTab::Network,
            &MacIcon::NETWORK_WAVE,
            MonitorLabel::TabNetwork.text(locale),
            net_badge,
        ))
}

fn build_management_section(s: &NanoMonitorState, locale: nano_i18n::UiLocale) -> MacSidebarSection {
    let startup_badge = (!s.startup_apps.is_empty()).then(|| {
        let enabled = s.startup_apps.iter().filter(|a| a.enabled).count();
        format!("{enabled}/{}", s.startup_apps.len())
    });
    let svc_badge = (!s.services.is_empty()).then(|| {
        let running = s
            .services
            .iter()
            .filter(|svc| svc.status.eq_ignore_ascii_case("running"))
            .count();
        running.to_string()
    });
    let port_badge = (!s.ports.is_empty()).then(|| s.ports.len().to_string());
    let gov_badge = s.governor.enabled.then(|| {
        if s.governor.dry_run {
            MonitorLabel::BadgeDryRun
        } else {
            MonitorLabel::BadgeActive
        }
        .text(locale)
        .to_owned()
    });

    MacSidebarSection::new(MonitorLabel::SectionManagementDiagnostics.text(locale))
        .key("monitor-sec-diagnostics")
        .first_section(false)
        .density(SidebarRowDensity::Medium)
        .window_active(s.window_active)
        .item(nav_item(
            s,
            MonitorTab::Startup,
            &MacIcon::PLAY,
            MonitorLabel::TabStartup.text(locale),
            startup_badge,
        ))
        .item(nav_item(
            s,
            MonitorTab::Services,
            &MacIcon::SLIDERS_HORIZONTAL,
            MonitorLabel::TabServices.text(locale),
            svc_badge,
        ))
        .item(nav_item(
            s,
            MonitorTab::Ports,
            &MacIcon::PORT_PLUG,
            MonitorLabel::TabPorts.text(locale),
            port_badge,
        ))
        .item(nav_item(
            s,
            MonitorTab::Governor,
            &MacIcon::GAUGE_SPEED,
            MonitorLabel::TabGovernor.text(locale),
            gov_badge,
        ))
}

fn nav_item(
    s: &NanoMonitorState,
    tab: MonitorTab,
    glyph: &'static Icon,
    label: &str,
    badge: Option<String>,
) -> MacSidebarItem {
    let mut item = MacSidebarItem::new(format!("monitor-tab-{}", tab.index()), label)
        .icon(glyph)
        .selected(s.active_tab == tab)
        .window_active(s.window_active)
        .on_select(move |state: &mut NanoMonitorState| {
            state.select_tab(tab);
        });
    if let Some(b) = badge {
        item = item.badge(b);
    }
    item
}

fn build_sidebar_footer(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
    popup_layer: &mut Vec<El>,
) -> El {
    let locale = s.locale;
    let palette = theme.palette();
    let priv_label = if s.metrics.is_elevated {
        MonitorLabel::PrivilegeAdmin.text(locale)
    } else if s.admin_authorized {
        MonitorLabel::PrivilegeInspection.text(locale)
    } else {
        MonitorLabel::PrivilegeStandard.text(locale)
    };
    let small_theme = theme.with_size(ControlSize::Small);
    let interval_popup = super::toolbar::build_interval_popup(s, &small_theme, popup_layer);

    let takeover_pill = build_takeover_pill(s, pal, theme);
    let settings_btn = row()
        .key("monitor-open-settings")
        .role("button")
        .label(MonitorLabel::OpenSettings.text(locale))
        .help(MonitorLabel::OpenSettings.text(locale))
        .size(22.0, 22.0)
        .radius(6.0)
        .center()
        .hover(pal.neutral_hover)
        .hit()
        .on_press(|state: &mut NanoMonitorState| {
            state.emit(MonitorAction::OpenSettings);
        })
        .child(
            icon(&MacIcon::GEAR, 12.5)
                .color(palette.label_secondary)
                .a11y_hidden(),
        );

    let top_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(takeover_pill)
        .child(settings_btn);

    let priv_row = row()
        .gap(4.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(
            icon(
                if s.metrics.is_elevated || s.admin_authorized {
                    &MacIcon::UNLOCK
                } else {
                    &MacIcon::LOCK
                },
                10.5,
            )
            .color(palette.label_tertiary)
            .a11y_hidden(),
        )
        .child(
            text(priv_label)
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(palette.label_secondary)
                .truncate(),
        );

    let bottom_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(interval_popup)
        .child(priv_row);

    col()
        .key("monitor-sidebar-footer")
        .w_full()
        .gap(6.0)
        .child(top_row)
        .child(bottom_row)
}

fn build_takeover_pill(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let (label, dot_col, bg, rim) = match &s.takeover_status {
        TakeoverBadgeStatus::FullIfeo => (
            MonitorLabel::TakeoverBadgeFull.text(locale),
            pal.eco_qos_green,
            pal.eco_qos_bg,
            pal.takeover_on_border,
        ),
        TakeoverBadgeStatus::HotkeyOnly => (
            MonitorLabel::TakeoverBadgeHotkey.text(locale),
            pal.suspended_amber,
            pal.suspended_bg,
            pal.takeover_warn_border,
        ),
        TakeoverBadgeStatus::TakenByOther(_) => (
            MonitorLabel::TakeoverBadgeOther.text(locale),
            pal.suspended_amber,
            pal.suspended_bg,
            pal.takeover_warn_border,
        ),
        TakeoverBadgeStatus::Inactive => (
            MonitorLabel::TakeoverBadgeInactive.text(locale),
            pal.text_tertiary,
            pal.card_elevated_fill,
            pal.card_border,
        ),
    };

    row()
        .key("monitor-takeover-pill")
        .role("button")
        .label(MonitorLabel::TakeoverModalTitle.text(locale))
        .help(MonitorLabel::TakeoverModalTitle.text(locale))
        .h(20.0)
        .px(7.0)
        .gap(5.0)
        .radius(10.0)
        .center_y()
        .fill(bg)
        .border(theme.hairline_dip(), rim)
        .hover(pal.neutral_hover)
        .hit()
        .on_press(|state: &mut NanoMonitorState| {
            state.takeover_modal_open = true;
            state.context_menu = None;
            state.open_interval_popup = false;
        })
        .child(el().size(6.0, 6.0).radius(3.0).fill(dot_col).a11y_hidden())
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(dot_col)
                .truncate(),
        )
}

fn clamp_pct(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 100.0)
    } else {
        0.0
    }
}
