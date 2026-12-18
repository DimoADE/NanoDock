//! Band 3 Tabs 1 & 2 — Embedded Active Ports table and Resource Governor (Dry-Run) view.

use macos_kit::containers::{MacTable, MacTableCell, MacTableColumn, MacTableRow};
use macos_kit::controls::MacSwitch;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Align, El, col, el, icon, row, text};
use shell_ui::UiLocale;
use shell_ui::colors::MonitorPalette;
use shell_ui::monitor::{MonitorGovernorViewData, MonitorLabel, NanoMonitorState};

use crate::state::StudioState;

use super::build::ui_locale;

pub(super) fn build_ports_preview_tab(
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = ui_locale(theme.language);
    let columns = vec![
        MacTableColumn::new("proto", MonitorLabel::ColProtocol.text(locale)).width(64.0),
        MacTableColumn::new("local", MonitorLabel::ColLocalPort.text(locale)).width(142.0),
        MacTableColumn::new("remote", MonitorLabel::ColRemoteAddr.text(locale)).flex(1.1),
        MacTableColumn::new("state", MonitorLabel::ColState.text(locale)).width(106.0),
        MacTableColumn::new("pid", MonitorLabel::ColPid.text(locale))
            .width(68.0)
            .align(Align::End),
        MacTableColumn::new("owner", MonitorLabel::ColOwnerProcess.text(locale)).flex(1.2),
    ];

    let mut table = MacTable::new()
        .key("nm-specimen-ports-table")
        .columns(columns)
        .row_height(28.0)
        .first_column_inset(12.0)
        .window_active(true);

    for (idx, port) in demo.ports.iter().enumerate() {
        let local = format!("{}:{}", port.local_addr, port.local_port);
        let remote = if port.remote_port == 0 {
            port.remote_addr.clone()
        } else {
            format!("{}:{}", port.remote_addr, port.remote_port)
        };
        let is_listen = port.state == "LISTEN";
        let state_badge = row()
            .h(18.0)
            .px(7.0)
            .radius(9.0)
            .center_y()
            .fill(if is_listen { pal.eco_qos_bg } else { pal.card_elevated_fill })
            .child(
                text(port.state.clone())
                    .font(MacTypography::single_line(MacTextRole::Caption2, true))
                    .color(if is_listen { pal.eco_qos_green } else { pal.text_secondary }),
            );

        table = table.row(MacTableRow::new(
            format!("nm-port-row-{idx}-{}", port.local_port),
            vec![
                MacTableCell::text(port.protocol.clone()),
                MacTableCell::tabular(local),
                MacTableCell::tabular(remote),
                MacTableCell::slot(state_badge),
                MacTableCell::tabular(port.pid.to_string()),
                MacTableCell::text(port.process_name.clone()),
            ],
        ));
    }

    col()
        .key("nm-preview-ports-pane")
        .w_full()
        .child(
            row()
                .w_full()
                .padding(12.0)
                .justify_between()
                .center_y()
                .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], pal.card_border)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(icon(&MacIcon::PORT_PLUG, 14.0).color(pal.net_upload))
                        .child(
                            text(theme.tr(
                                "TCP / UDP Listening & Established Dev Ports",
                                "TCP / UDP 监听与活跃开发端口列表",
                            ))
                            .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                            .color(pal.text_primary),
                        ),
                )
                .child(
                    text(format!("{} {}", demo.ports.len(), theme.tr("sockets", "条连接")))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                        .color(pal.text_tertiary),
                ),
        )
        .child(table.build(theme))
}

pub(super) fn build_governor_preview_tab(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = ui_locale(theme.language);
    let enabled = state.monitor_specimen.governor_enabled;
    let dry_run = state.monitor_specimen.governor_dry_run;
    let gov = &demo.governor;

    let (status_lbl, status_fg, status_bg) = if !enabled {
        (MonitorLabel::BadgeOff.text(locale), pal.restricted_lock_fg, pal.restricted_lock_bg)
    } else if dry_run {
        (MonitorLabel::BadgeDryRun.text(locale), pal.suspended_amber, pal.suspended_bg)
    } else {
        (MonitorLabel::BadgeActive.text(locale), pal.eco_qos_green, pal.eco_qos_bg)
    };

    let header = row()
        .w_full()
        .padding(12.0)
        .gaps(12.0, 8.0)
        .flex_wrap()
        .justify_between()
        .center_y()
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], pal.card_border)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(icon(&MacIcon::GAUGE_SPEED, 15.0).color(pal.cpu_e_core))
                .child(
                    text(MonitorLabel::GovHeaderTitle.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Headline, false))
                        .color(pal.text_primary),
                )
                .child(
                    row()
                        .key("nm-gov-status-pill")
                        .h(20.0)
                        .px(8.0)
                        .radius(10.0)
                        .center_y()
                        .fill(status_bg)
                        .child(
                            text(status_lbl)
                                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                                .color(status_fg),
                        ),
                ),
        )
        .child(
            row()
                .gap(14.0)
                .center_y()
                .child(
                    MacSwitch::new(enabled)
                        .key("nm-gov-enabled-switch")
                        .size(ControlSize::Small)
                        .label(MonitorLabel::GovEnabled.text(locale))
                        .on_toggle(|s: &mut StudioState| {
                            s.monitor_specimen.governor_enabled =
                                !s.monitor_specimen.governor_enabled;
                        })
                        .build(theme),
                )
                .child(
                    MacSwitch::new(dry_run)
                        .key("nm-gov-dryrun-switch")
                        .size(ControlSize::Small)
                        .label(MonitorLabel::GovDryRunMode.text(locale))
                        .on_toggle(|s: &mut StudioState| {
                            s.monitor_specimen.governor_dry_run =
                                !s.monitor_specimen.governor_dry_run;
                        })
                        .build(theme),
                ),
        );

    let rules_pane = build_governor_rules_col(gov, locale, pal, theme);
    let audit_pane = build_governor_audit_col(gov, dry_run, locale, pal, theme);

    col()
        .key("nm-preview-governor-pane")
        .w_full()
        .child(header)
        .child(
            row()
                .w_full()
                .padding(12.0)
                .gaps(12.0, 12.0)
                .flex_wrap()
                .items_start()
                .child(el().grow(1.0).shrink().min_w(280.0).child(rules_pane))
                .child(el().grow(1.2).shrink().min_w(320.0).child(audit_pane)),
        )
}

fn build_governor_rules_col(
    gov: &MonitorGovernorViewData,
    locale: UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let mut list = col().w_full().gap(8.0).child(
        text(MonitorLabel::GovRulesTitle.text(locale))
            .font(MacTypography::single_line(MacTextRole::Subheadline, true))
            .color(pal.text_secondary),
    );
    for (idx, rule) in gov.rules.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("nm-gov-rule-{idx}"))
                .w_full()
                .padding(10.0)
                .justify_between()
                .center_y()
                .radius(8.0)
                .continuous_corners()
                .fill(pal.card_elevated_fill)
                .border(theme.hairline_dip(), pal.card_border)
                .child(
                    text(rule.process_name.clone())
                        .font(MacTypography::single_line(MacTextRole::Callout, true))
                        .color(pal.text_primary),
                )
                .child(
                    text(rule.action.clone())
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(if rule.action == "exempt" {
                            pal.cpu_total
                        } else {
                            pal.eco_qos_green
                        }),
                ),
        );
    }
    list
}

fn build_governor_audit_col(
    gov: &MonitorGovernorViewData,
    dry_run: bool,
    locale: UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let mut list = col().w_full().gap(8.0).child(
        text(MonitorLabel::GovAuditTitle.text(locale))
            .font(MacTypography::single_line(MacTextRole::Subheadline, true))
            .color(pal.text_secondary),
    );
    for (idx, item) in gov.audit_log.iter().enumerate() {
        list = list.child(
            col()
                .key(format!("nm-gov-audit-{idx}"))
                .w_full()
                .padding(10.0)
                .gap(3.0)
                .radius(8.0)
                .continuous_corners()
                .fill(pal.card_elevated_fill)
                .border(theme.hairline_dip(), pal.card_border)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text(format!("{} (PID {})", item.process_name, item.pid))
                                .font(MacTypography::single_line(MacTextRole::Callout, true).features("'tnum' 1"))
                                .color(pal.text_primary),
                        )
                        .child(
                            text(format!(
                                "{} · {}",
                                if dry_run {
                                    MonitorLabel::BadgeDryRun.text(locale)
                                } else {
                                    MonitorLabel::BadgeActive.text(locale)
                                },
                                item.timestamp_label
                            ))
                            .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                            .color(if dry_run { pal.suspended_amber } else { pal.eco_qos_green }),
                        ),
                )
                .child(
                    text(format!("{} — {}", item.action_label, item.reason))
                        .font(MacTypography::style(MacTextRole::Caption1, false))
                        .color(pal.text_secondary)
                        .wrap(),
                ),
        );
    }
    list
}
