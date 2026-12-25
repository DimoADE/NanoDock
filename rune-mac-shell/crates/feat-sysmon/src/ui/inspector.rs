//! Deep 6-tab Process Inspector floating panel built on `MacUtilityPanel` &
//! `MacUtilityPanelTabBar` (Overview / Threads / Handles / Modules / Wait Chains / Rules).

use macos_kit::chrome::{
    MacTrafficLights, MacUtilityPanel, MacUtilityPanelTab, MacUtilityPanelTabBar, TrafficLightSize,
};
use macos_kit::containers::MacScrollArea;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Drag, El, Icon, Phase, Tx, col, el, icon, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::{format_bytes, format_governor_action};
use super::model::{InspectorAccess, MonitorAction, MonitorGovernorRule, MonitorInspectorTab};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) const INSPECTOR_PANEL_WIDTH_DIP: f32 = 380.0;
pub(super) const INSPECTOR_PANEL_HEIGHT_DIP: f32 = 490.0;
const MONITOR_TITLEBAR_HEIGHT_DIP: f32 = 52.0;

pub(super) fn default_inspector_pos(window_size: (f32, f32)) -> [f32; 2] {
    let x = (window_size.0 - INSPECTOR_PANEL_WIDTH_DIP - 18.0).max(16.0);
    let y = ((window_size.1 - INSPECTOR_PANEL_HEIGHT_DIP) * 0.5 - MONITOR_TITLEBAR_HEIGHT_DIP)
        .max(10.0);
    [x, y]
}

pub(super) fn clamp_inspector_pos(pos: [f32; 2], window_size: (f32, f32)) -> [f32; 2] {
    let max_x = (window_size.0 - INSPECTOR_PANEL_WIDTH_DIP - 8.0).max(8.0);
    let plane_h =
        (window_size.1 - MONITOR_TITLEBAR_HEIGHT_DIP).max(INSPECTOR_PANEL_HEIGHT_DIP + 16.0);
    let max_y = (plane_h - INSPECTOR_PANEL_HEIGHT_DIP - 8.0).max(8.0);
    [pos[0].clamp(8.0, max_x), pos[1].clamp(8.0, max_y)]
}

pub(super) fn build_inspector_panel(
    s: &NanoMonitorState,
    theme: &MacTheme,
    window_size: (f32, f32),
) -> El {
    let locale = s.locale;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let insp = &s.inspector;
    let title = if insp.process_name.is_empty() {
        MonitorLabel::InspectorTitle.text(locale).to_owned()
    } else {
        format!("{} ({})", insp.process_name, insp.pid)
    };

    let tab_bar = build_tab_bar(insp.tab, locale, s.window_active);
    let body = build_inspector_body(s, &pal, theme);
    let footer = build_inspector_footer(s, theme);

    let panel_content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(
            MacScrollArea::new("monitor-inspector-scroll", body)
                .edge_style(ScrollEdgeStyle::Soft)
                .grow(1.0)
                .build(theme),
        )
        .child(footer);

    let lights = MacTrafficLights::new()
        .key("monitor-inspector-lights")
        .size(TrafficLightSize::Utility)
        .window_active(s.window_active)
        .on_close(|state: &mut NanoMonitorState, _tx: &mut Tx| {
            state.inspector.open = false;
            state.emit(MonitorAction::CloseInspector);
        });

    let panel = MacUtilityPanel::new(title)
        .key("monitor-inspector-panel")
        .title_icon(&MacIcon::INFO_CIRCLE)
        .window_active(s.window_active)
        .drag_window(false)
        .traffic_lights(lights)
        .tab_bar(tab_bar, theme)
        .size(INSPECTOR_PANEL_WIDTH_DIP, INSPECTOR_PANEL_HEIGHT_DIP)
        .content(panel_content)
        .build(theme);

    let drag_handle = el()
        .key("monitor-inspector-drag-handle")
        .pin(Some(58.0), Some(0.0), Some(0.0), None)
        .h(30.0)
        .no_window_drag()
        .hit()
        .on_drag(move |state: &mut NanoMonitorState, d: &mut Drag, _| {
            if d.cancelled() {
                if let Some(origin) = state.inspector.drag_origin.take() {
                    state.inspector.panel_pos = Some(clamp_inspector_pos(origin, window_size));
                }
                return;
            }
            match d.phase {
                Phase::Down => {
                    let cur = state
                        .inspector
                        .panel_pos
                        .unwrap_or_else(|| default_inspector_pos(window_size));
                    state.inspector.drag_origin = Some(clamp_inspector_pos(cur, window_size));
                }
                Phase::Move => {
                    let origin = *state.inspector.drag_origin.get_or_insert_with(|| {
                        let cur = state
                            .inspector
                            .panel_pos
                            .unwrap_or_else(|| default_inspector_pos(window_size));
                        clamp_inspector_pos(cur, window_size)
                    });
                    let next = [origin[0] + d.dx, origin[1] + d.dy];
                    state.inspector.panel_pos = Some(clamp_inspector_pos(next, window_size));
                }
                Phase::Up => {
                    if let Some(origin) = state.inspector.drag_origin.take() {
                        let next = [origin[0] + d.dx, origin[1] + d.dy];
                        state.inspector.panel_pos = Some(clamp_inspector_pos(next, window_size));
                    }
                }
            }
        });

    el().size(INSPECTOR_PANEL_WIDTH_DIP, INSPECTOR_PANEL_HEIGHT_DIP)
        .child(panel)
        .child(drag_handle)
}

fn build_tab_bar(
    active: MonitorInspectorTab,
    locale: nano_i18n::UiLocale,
    window_active: bool,
) -> MacUtilityPanelTabBar {
    let defs: [(MonitorInspectorTab, &'static Icon, MonitorLabel); 6] = [
        (MonitorInspectorTab::Overview, &MacIcon::INFO_CIRCLE, MonitorLabel::InspectorTabOverview),
        (MonitorInspectorTab::Threads, &MacIcon::CPU_CHIP, MonitorLabel::InspectorTabThreads),
        (MonitorInspectorTab::Handles, &MacIcon::FOLDER, MonitorLabel::InspectorTabHandles),
        (MonitorInspectorTab::Modules, &MacIcon::DOC, MonitorLabel::InspectorTabModules),
        (MonitorInspectorTab::WaitChains, &MacIcon::EXCLAMATION_TRIANGLE, MonitorLabel::InspectorTabWaitChains),
        (MonitorInspectorTab::Rules, &MacIcon::GAUGE_SPEED, MonitorLabel::InspectorTabRules),
    ];

    let mut bar = MacUtilityPanelTabBar::new()
        .key("monitor-inspector-tabs")
        .width(260.0)
        .window_active(window_active);

    for (idx, (tab, glyph, lbl)) in defs.into_iter().enumerate() {
        bar = bar.tab(
            MacUtilityPanelTab::new(format!("monitor-insp-tab-{idx}"), glyph, lbl.text(locale))
                .selected(active == tab)
                .on_press(move |state: &mut NanoMonitorState| {
                    state.inspector.tab = tab;
                }),
        );
    }
    bar
}

fn build_inspector_body(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let insp = &s.inspector;
    let mut box_col = col().w_full().gap(8.0);

    if let Some(notice) = access_notice(s, pal, theme) {
        box_col = box_col.child(notice);
    }
    if let Some(err) = &insp.section_error {
        box_col = box_col.child(build_notice_pill(&MacIcon::EXCLAMATION_TRIANGLE, err, pal.high_load_red, pal.high_load_bg));
    }
    if insp.loading {
        return box_col.child(
            text(MonitorLabel::InspectorLoading.text(locale))
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_secondary),
        );
    }

    let section = match insp.tab {
        MonitorInspectorTab::Overview => build_overview_tab(s, pal),
        MonitorInspectorTab::Threads => build_threads_tab(s, pal),
        MonitorInspectorTab::Handles => build_handles_tab(s, pal),
        MonitorInspectorTab::Modules => build_modules_tab(s, pal),
        MonitorInspectorTab::WaitChains => build_wait_chains_tab(s, pal),
        MonitorInspectorTab::Rules => build_rules_tab(s, pal, theme),
    };
    box_col.child(section)
}

fn access_notice(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> Option<El> {
    let access = s.inspector.access;
    let label = match access {
        InspectorAccess::Normal => return None,
        InspectorAccess::Restricted => MonitorLabel::InspectorAccessRestricted,
        InspectorAccess::Authorizing => MonitorLabel::InspectorAuthorizing,
        InspectorAccess::Cancelled => MonitorLabel::InspectorCancelled,
        InspectorAccess::Failed => MonitorLabel::InspectorFailed,
        InspectorAccess::Elevated => MonitorLabel::InspectorElevated,
        InspectorAccess::Authorized => MonitorLabel::AdminInspectionActive,
        InspectorAccess::AuthorizationUnavailable => MonitorLabel::AdminInspectionUnavailable,
        InspectorAccess::Protected => MonitorLabel::InspectorProtected,
        InspectorAccess::TargetChanged => MonitorLabel::InspectorTargetChanged,
    };
    let (glyph, fg, bg) = match access {
        InspectorAccess::Elevated | InspectorAccess::Authorized => {
            (&MacIcon::CHECKMARK_CIRCLE, pal.eco_qos_green, pal.eco_qos_bg)
        }
        InspectorAccess::Failed | InspectorAccess::TargetChanged => {
            (&MacIcon::EXCLAMATION_TRIANGLE, pal.high_load_red, pal.high_load_bg)
        }
        _ => (&MacIcon::LOCK, pal.restricted_lock_fg, pal.restricted_lock_bg),
    };
    let mut notice = build_notice_pill(glyph, label.text(s.locale), fg, bg);
    if access.can_authorize() {
        notice = notice.child(
            MacButton::new(MonitorLabel::InspectorAuthorize.text(s.locale))
                .key("monitor-insp-authorize")
                .role(ButtonRole::Prominent)
                .size(ControlSize::Small)
                .on_press(|state: &mut NanoMonitorState| state.request_inspection(true))
                .build(theme),
        );
    }
    Some(notice)
}

fn build_overview_tab(s: &NanoMonitorState, pal: &MonitorPalette) -> El {
    let locale = s.locale;
    let insp = &s.inspector;
    let exe = insp.exe_path.as_deref().unwrap_or("—");
    let cmd = insp.command_line.as_deref().unwrap_or("—");

    let mut content = col()
        .key("monitor-insp-overview")
        .w_full()
        .gap(8.0)
        .child(info_block(MonitorLabel::InspectorExecutable.text(locale), exe, pal))
        .child(info_block(MonitorLabel::InspectorCommandLine.text(locale), cmd, pal))
        .child(info_block(
            MonitorLabel::InspectorMemorySummary.text(locale),
            if insp.memory_regions_summary.is_empty() {
                "—"
            } else {
                &insp.memory_regions_summary
            },
            pal,
        ));

    if !insp.services.is_empty() {
        let mut svc_col = col().w_full().gap(4.0);
        for (name, st) in &insp.services {
            svc_col = svc_col.child(kv_entry(name, st, pal));
        }
        content = content.child(
            col()
                .w_full()
                .padding(8.0)
                .gap(4.0)
                .radius(8.0)
                .fill(pal.card_elevated_fill)
                .child(
                    text(MonitorLabel::InspectorServices.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.text_tertiary),
                )
                .child(svc_col),
        );
    }
    content
}

fn build_threads_tab(s: &NanoMonitorState, pal: &MonitorPalette) -> El {
    let locale = s.locale;
    let mut out = col().key("monitor-insp-threads").w_full().gap(5.0);
    if s.inspector.threads.is_empty() {
        return out.child(empty_caption(locale, pal));
    }
    out = out.child(row_header_3(
        MonitorLabel::InspectorTid.text(locale),
        MonitorLabel::InspectorPriority.text(locale),
        MonitorLabel::InspectorThreadState.text(locale),
        pal,
    ));
    for (tid, prio, st) in s.inspector.threads.iter().take(64) {
        out = out.child(
            row()
                .w_full()
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .fill(pal.card_elevated_fill)
                .justify_between()
                .child(
                    text(tid.to_string())
                        .font(MacTypography::single_line(MacTextRole::Caption1, true).features("'tnum' 1"))
                        .color(pal.text_primary),
                )
                .child(
                    text(prio.to_string())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                        .color(pal.text_secondary),
                )
                .child(
                    text(st.clone())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_secondary)
                        .truncate(),
                ),
        );
    }
    out
}

fn build_handles_tab(s: &NanoMonitorState, pal: &MonitorPalette) -> El {
    let locale = s.locale;
    let mut out = col().key("monitor-insp-handles").w_full().gap(5.0);
    if s.inspector.handles.is_empty() {
        return out.child(empty_caption(locale, pal));
    }
    for (kind, name) in s.inspector.handles.iter().take(64) {
        out = out.child(
            col()
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(2.0)
                .radius(6.0)
                .fill(pal.card_elevated_fill)
                .child(
                    text(kind.clone())
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.cpu_total),
                )
                .child(
                    text(name.clone())
                        .font(MacTypography::style(MacTextRole::Caption2, false))
                        .color(pal.text_secondary)
                        .wrap(),
                ),
        );
    }
    out
}

fn build_modules_tab(s: &NanoMonitorState, pal: &MonitorPalette) -> El {
    let locale = s.locale;
    let mut out = col().key("monitor-insp-modules").w_full().gap(5.0);
    if s.inspector.modules.is_empty() {
        return out.child(empty_caption(locale, pal));
    }
    for (name, path, size_bytes) in s.inspector.modules.iter().take(64) {
        out = out.child(
            col()
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(2.0)
                .radius(6.0)
                .fill(pal.card_elevated_fill)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(
                            text(name.clone())
                                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                                .color(pal.text_primary)
                                .truncate(),
                        )
                        .child(
                            text(format_bytes(*size_bytes))
                                .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                                .color(pal.text_secondary),
                        ),
                )
                .child(
                    text(path.clone())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_tertiary)
                        .truncate(),
                ),
        );
    }
    out
}

fn build_wait_chains_tab(s: &NanoMonitorState, pal: &MonitorPalette) -> El {
    let locale = s.locale;
    let mut out = col().key("monitor-insp-waitchains").w_full().gap(6.0);
    if s.inspector.wait_chains.is_empty() {
        return out.child(empty_caption(locale, pal));
    }
    if s.inspector.wait_chains.iter().any(|(_, _, dead)| *dead) {
        out = out.child(build_notice_pill(
            &MacIcon::EXCLAMATION_TRIANGLE,
            MonitorLabel::InspectorDeadlockWarning.text(locale),
            pal.high_load_red,
            pal.high_load_bg,
        ));
    }
    for (tid, desc, is_deadlock) in &s.inspector.wait_chains {
        out = out.child(
            col()
                .w_full()
                .px(8.0)
                .py(6.0)
                .gap(2.0)
                .radius(6.0)
                .fill(if *is_deadlock {
                    pal.high_load_bg
                } else {
                    pal.card_elevated_fill
                })
                .child(
                    text(format!("{} #{tid}", MonitorLabel::InspectorTid.text(locale)))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                        .color(if *is_deadlock {
                            pal.high_load_red
                        } else {
                            pal.text_primary
                        }),
                )
                .child(
                    text(desc.clone())
                        .font(MacTypography::style(MacTextRole::Caption2, false))
                        .color(pal.text_secondary)
                        .wrap(),
                ),
        );
    }
    out
}

fn build_rules_tab(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let proc_name = s.inspector.process_name.clone();
    let matched: Vec<&MonitorGovernorRule> = s
        .governor
        .rules
        .iter()
        .filter(|r| r.process_name.eq_ignore_ascii_case(&proc_name))
        .collect();

    let mut out = col().key("monitor-insp-rules").w_full().gap(8.0);
    if matched.is_empty() {
        out = out.child(empty_caption(locale, pal));
    } else {
        for rule in matched {
            out = out.child(kv_entry(
                &rule.process_name,
                format_governor_action(&rule.action, locale),
                pal,
            ));
        }
    }

    if !proc_name.is_empty() {
        let add_name = proc_name.clone();
        out = out.child(
            MacButton::new(MonitorLabel::GovRuleAddShort.text(locale))
                .key("monitor-insp-add-eco-rule")
                .size(ControlSize::Small)
                .on_press(move |state: &mut NanoMonitorState| {
                    let rule = MonitorGovernorRule {
                        process_name: add_name.clone(),
                        action: "eco_qos".to_owned(),
                        affinity_mask: None,
                        enabled: true,
                    };
                    state.emit(MonitorAction::AddOrUpdateRule(rule));
                })
                .build(theme),
        );
    }
    out
}

fn build_inspector_footer(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let locale = s.locale;
    let proc_name = s.inspector.process_name.clone();

    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(8.0)
        .child(
            MacButton::new(MonitorLabel::InspectorRefresh.text(locale))
                .key("monitor-insp-refresh")
                .size(ControlSize::Small)
                .disabled(s.inspector.pending_request.is_some())
                .on_press(|state: &mut NanoMonitorState| state.request_inspection(false))
                .build(theme),
        )
        .child(
            MacButton::new(MonitorLabel::InspectorAddRule.text(locale))
                .key("monitor-insp-footer-add-rule")
                .size(ControlSize::Small)
                .disabled(proc_name.is_empty())
                .on_press(move |state: &mut NanoMonitorState| {
                    let rule = MonitorGovernorRule {
                        process_name: proc_name.clone(),
                        action: "eco_qos".to_owned(),
                        affinity_mask: None,
                        enabled: true,
                    };
                    state.emit(MonitorAction::AddOrUpdateRule(rule));
                })
                .build(theme),
        )
}

fn build_notice_pill(
    glyph: &'static Icon,
    msg: &str,
    fg: rune::Color,
    bg: rune::Color,
) -> El {
    row()
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .fill(bg)
        .child(icon(glyph, 12.0).color(fg).a11y_hidden())
        .child(
            text(msg.to_owned())
                .font(MacTypography::style(MacTextRole::Caption2, false))
                .color(fg)
                .wrap()
                .grow(1.0)
                .shrink(),
        )
}

fn info_block(label: &str, value: &str, pal: &MonitorPalette) -> El {
    col()
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(3.0)
        .radius(8.0)
        .fill(pal.card_elevated_fill)
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(pal.text_tertiary),
        )
        .child(
            text(value.to_owned())
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_primary)
                .wrap(),
        )
}

fn kv_entry(left: &str, right: &str, pal: &MonitorPalette) -> El {
    row()
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(6.0)
        .fill(pal.card_elevated_fill)
        .justify_between()
        .center_y()
        .child(
            text(left.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_primary)
                .truncate(),
        )
        .child(
            text(right.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_secondary),
        )
}

fn row_header_3(c1: &str, c2: &str, c3: &str, pal: &MonitorPalette) -> El {
    row()
        .w_full()
        .px(8.0)
        .justify_between()
        .child(
            text(c1)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(pal.text_tertiary),
        )
        .child(
            text(c2)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(pal.text_tertiary),
        )
        .child(
            text(c3)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(pal.text_tertiary),
        )
}

fn empty_caption(locale: nano_i18n::UiLocale, pal: &MonitorPalette) -> El {
    text(MonitorLabel::InspectorEmptyList.text(locale))
        .font(MacTypography::style(MacTextRole::Caption1, false))
        .color(pal.text_tertiary)
        .wrap()
}
