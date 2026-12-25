//! Resource Governor control center view: top status/policy header bar, left per-process
//! throttling rules list, and right in-memory Dry-Run / execution audit stream.

use macos_kit::containers::MacScrollArea;
use macos_kit::controls::{MacButton, MacSwitch};
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{El, col, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::format_governor_action;
use super::model::{MonitorAction, MonitorGovernorAuditItem, MonitorGovernorRule};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) fn build_governor_view(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let header = build_governor_header(s, &pal, theme);
    let rules_pane = build_rules_pane(s, &pal, theme);
    let audit_pane = build_audit_pane(s, &pal, theme);

    col()
        .key("monitor-governor-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(14.0)
        .gap(12.0)
        .child(header)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(12.0)
                .child(rules_pane)
                .child(audit_pane),
        )
}

fn build_governor_header(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let gov = &s.governor;
    let next_enabled = !gov.enabled;
    let next_dry_run = !gov.dry_run;

    let status_pill = row()
        .h(20.0)
        .px(8.0)
        .radius(10.0)
        .center_y()
        .fill(if !gov.enabled {
            pal.restricted_lock_bg
        } else if gov.dry_run {
            pal.suspended_bg
        } else {
            pal.eco_qos_bg
        })
        .child(
            text(if !gov.enabled {
                MonitorLabel::BadgeOff.text(locale)
            } else if gov.dry_run {
                MonitorLabel::BadgeDryRun.text(locale)
            } else {
                MonitorLabel::BadgeActive.text(locale)
            })
            .font(MacTypography::single_line(MacTextRole::Caption2, true))
            .color(if !gov.enabled {
                pal.restricted_lock_fg
            } else if gov.dry_run {
                pal.suspended_amber
            } else {
                pal.eco_qos_green
            }),
        );

    let top_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(10.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(MonitorLabel::GovHeaderTitle.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Headline, false))
                        .color(pal.text_primary),
                )
                .child(status_pill),
        )
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(switch_chip(
                    "gov-enable-sw",
                    MonitorLabel::GovEnabled.text(locale),
                    gov.enabled,
                    move |state: &mut NanoMonitorState| {
                        state.governor.enabled = next_enabled;
                        state.emit(MonitorAction::ToggleGovernorEnabled(next_enabled));
                    },
                    pal,
                    theme,
                ))
                .child(switch_chip(
                    "gov-dryrun-sw",
                    MonitorLabel::GovDryRunMode.text(locale),
                    gov.dry_run,
                    move |state: &mut NanoMonitorState| {
                        state.governor.dry_run = next_dry_run;
                        state.emit(MonitorAction::ToggleGovernorDryRun(next_dry_run));
                    },
                    pal,
                    theme,
                ))
                .child(
                    MacButton::new(MonitorLabel::GovExportAudit.text(locale))
                        .key("gov-export-audit")
                        .size(ControlSize::Small)
                        .on_press(|state: &mut NanoMonitorState| {
                            state.emit(MonitorAction::ExportGovernorAudit);
                        })
                        .build(theme),
                ),
        );

    let meta_row = row()
        .w_full()
        .gap(18.0)
        .center_y()
        .child(meta_pill(
            MonitorLabel::GovCpuThreshold.text(locale),
            format!("{}%", gov.cpu_threshold),
            pal,
        ))
        .child(meta_pill(
            MonitorLabel::GovProtectForeground.text(locale),
            if gov.protect_foreground { "ON" } else { "OFF" }.to_owned(),
            pal,
        ))
        .child(meta_pill(
            MonitorLabel::GovEcoQosPolicy.text(locale),
            if gov.use_eco_qos { "ON" } else { "OFF" }.to_owned(),
            pal,
        ))
        .child(meta_pill(
            MonitorLabel::GovManagedCount.text(locale),
            gov.managed_count.to_string(),
            pal,
        ));

    col()
        .key("monitor-gov-header-card")
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(top_row)
        .child(meta_row)
}

fn switch_chip(
    key: &str,
    label: &str,
    checked: bool,
    on_toggle: impl Fn(&mut NanoMonitorState) + 'static,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    row()
        .gap(6.0)
        .center_y()
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption1, false))
                .color(pal.text_secondary),
        )
        .child(
            MacSwitch::new(checked)
                .key(key)
                .size(ControlSize::Small)
                .label(label)
                .hide_label()
                .on_toggle(on_toggle)
                .build(theme),
        )
}

fn meta_pill(label: &str, value: String, pal: &MonitorPalette) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                .color(pal.text_primary),
        )
}

fn build_rules_pane(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut list = col().w_full().gap(6.0);
    if s.governor.rules.is_empty() {
        list = list.child(
            text(MonitorLabel::GovRulesEmpty.text(locale))
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_tertiary)
                .wrap(),
        );
    } else {
        for (idx, rule) in s.governor.rules.iter().enumerate() {
            list = list.child(build_rule_row(idx, rule, locale, pal, theme));
        }
    }

    col()
        .key("monitor-gov-rules-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            text(MonitorLabel::GovRulesTitle.text(locale))
                .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                .color(pal.text_primary),
        )
        .child(
            MacScrollArea::new("monitor-gov-rules-scroll", list)
                .edge_style(ScrollEdgeStyle::Soft)
                .grow(1.0)
                .build(theme),
        )
}

fn build_rule_row(
    idx: usize,
    rule: &MonitorGovernorRule,
    locale: nano_i18n::UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let toggled_rule = MonitorGovernorRule {
        enabled: !rule.enabled,
        ..rule.clone()
    };
    let remove_name = rule.process_name.clone();
    let action_txt = format_governor_action(&rule.action, locale);

    row()
        .key(format!("gov-rule-{idx}-{}", rule.process_name))
        .w_full()
        .px(10.0)
        .py(7.0)
        .radius(8.0)
        .fill(pal.card_elevated_fill)
        .justify_between()
        .center_y()
        .gap(8.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(rule.process_name.clone())
                        .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                        .color(pal.text_primary)
                        .truncate(),
                )
                .child(
                    text(action_txt)
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_secondary),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    MacSwitch::new(rule.enabled)
                        .key(format!("gov-rule-sw-{idx}"))
                        .size(ControlSize::Small)
                        .label(rule.process_name.clone())
                        .hide_label()
                        .on_toggle(move |state: &mut NanoMonitorState| {
                            if let Some(entry) = state
                                .governor
                                .rules
                                .iter_mut()
                                .find(|r| r.process_name == toggled_rule.process_name)
                            {
                                entry.enabled = toggled_rule.enabled;
                            }
                            state.emit(MonitorAction::AddOrUpdateRule(toggled_rule.clone()));
                        })
                        .build(theme),
                )
                .child(
                    MacButton::new(MonitorLabel::GovRuleRemove.text(locale))
                        .key(format!("gov-rule-rm-{idx}"))
                        .size(ControlSize::Mini)
                        .on_press(move |state: &mut NanoMonitorState| {
                            state
                                .governor
                                .rules
                                .retain(|r| r.process_name != remove_name);
                            state.emit(MonitorAction::RemoveRule(remove_name.clone()));
                        })
                        .build(theme),
                ),
        )
}

fn build_audit_pane(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut list = col().w_full().gap(6.0);
    if s.governor.audit_log.is_empty() {
        list = list.child(
            text(MonitorLabel::GovAuditEmpty.text(locale))
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_tertiary)
                .wrap(),
        );
    } else {
        for (idx, item) in s.governor.audit_log.iter().enumerate() {
            list = list.child(build_audit_row(idx, item, locale, pal));
        }
    }

    col()
        .key("monitor-gov-audit-pane")
        .grow(1.25)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            text(MonitorLabel::GovAuditTitle.text(locale))
                .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                .color(pal.text_primary),
        )
        .child(
            MacScrollArea::new("monitor-gov-audit-scroll", list)
                .edge_style(ScrollEdgeStyle::Soft)
                .grow(1.0)
                .build(theme),
        )
}

fn build_audit_row(
    idx: usize,
    item: &MonitorGovernorAuditItem,
    locale: nano_i18n::UiLocale,
    pal: &MonitorPalette,
) -> El {
    let mut top = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    text(item.timestamp_label.clone())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                        .color(pal.text_tertiary),
                )
                .child(
                    text(format!("{} ({})", item.process_name, item.pid))
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(pal.text_primary)
                        .truncate(),
                ),
        )
        .child(
            text(item.action_label.clone())
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(if item.dry_run {
                    pal.suspended_amber
                } else {
                    pal.eco_qos_green
                }),
        );

    if item.dry_run {
        top = top.child(
            row()
                .h(16.0)
                .px(5.0)
                .radius(4.0)
                .center_y()
                .fill(pal.suspended_bg)
                .child(
                    text(MonitorLabel::BadgeDryRun.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.suspended_amber),
                ),
        );
    }

    col()
        .key(format!("gov-audit-{idx}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(3.0)
        .radius(8.0)
        .fill(pal.card_elevated_fill)
        .child(top)
        .child(
            text(item.reason.clone())
                .font(MacTypography::style(MacTextRole::Caption2, false))
                .color(pal.text_secondary)
                .wrap(),
        )
}
