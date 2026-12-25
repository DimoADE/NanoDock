//! Dual-plane overlay staging for NanoMonitor (`DualPlaneOverlayHost::new(52.0)`):
//! - Non-intrusive status feedback banner
//! - Floating 6-tab `MacUtilityPanel` process inspector
//! - `MacAlert` destructive force-quit / process-tree confirmation modal (`DialogModalLayer`)
//! - Right-click `MacMenu` process context menu + toolbar `MacPopUpButton` dropdown (`TopmostFloatingLayer`)

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level};
use macos_kit::overlay_host::{DualPlaneOverlayHost, OverlayPlane};
use macos_kit::overlays::{AlertAction, AlertLayout, MacAlert, MacMenu, MacMenuItem};
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use rune::{El, Spring, Transition, el, icon, row, text};

use shell_ui::colors::monitor_palette;

use super::inspector::{
    build_inspector_panel, clamp_inspector_pos, default_inspector_pos,
};
use super::model::{
    AffinityPreset, MonitorAction, MonitorConfirmDialog, MonitorContextMenuState,
    MonitorGovernorRule,
};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;
use super::takeover_modal::build_takeover_modal_host;

const MONITOR_TITLEBAR_HEIGHT_DIP: f32 = 52.0;

pub(super) fn build_overlay_layers(
    s: &NanoMonitorState,
    theme: &MacTheme,
    window_size: (f32, f32),
    popup_layer: Vec<El>,
) -> Vec<El> {
    let mut host = DualPlaneOverlayHost::new(MONITOR_TITLEBAR_HEIGHT_DIP);

    if let Some((msg, is_error)) = &s.status_banner {
        host.push_notification(build_status_banner(msg, *is_error, s, theme));
    }

    if s.inspector.open {
        let pos = clamp_inspector_pos(
            s.inspector
                .panel_pos
                .unwrap_or_else(|| default_inspector_pos(window_size)),
            window_size,
        );
        let panel = build_inspector_panel(s, theme, window_size);
        host.push(
            OverlayPlane::ContentModalLayer,
            el().key("monitor-inspector-anchor")
                .absolute(pos[0], pos[1])
                .transition(Transition::none())
                .motion(Spring::NONE)
                .child(panel),
        );
    }

    if s.takeover_modal_open {
        host.push(
            OverlayPlane::DialogModalLayer,
            build_takeover_modal_host(s, theme),
        );
    }

    if let Some(dialog) = &s.confirm_dialog {
        host.push(
            OverlayPlane::DialogModalLayer,
            build_confirm_alert_host(dialog, s.locale, theme),
        );
    }

    host.extend_topmost(popup_layer);

    if let Some(menu) = &s.context_menu {
        host.push(
            OverlayPlane::TopmostFloatingLayer,
            build_context_menu_host(s, menu, window_size, theme),
        );
    }

    host.build_layers()
}

fn build_status_banner(
    msg: &str,
    is_error: bool,
    s: &NanoMonitorState,
    theme: &MacTheme,
) -> El {
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let (fg, bg, glyph) = if is_error {
        (pal.high_load_red, pal.high_load_bg, &MacIcon::EXCLAMATION_TRIANGLE)
    } else {
        (pal.eco_qos_green, pal.eco_qos_bg, &MacIcon::CHECKMARK_CIRCLE)
    };

    let banner = row()
        .key("monitor-status-banner")
        .pin(None, Some(MONITOR_TITLEBAR_HEIGHT_DIP + 10.0), Some(16.0), None)
        .min_w(160.0)
        .max_w(420.0)
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(pal.modal_surface)
        .border(theme.hairline_dip(), fg.alpha(0.35))
        .child(
            el().size(20.0, 20.0)
                .radius(10.0)
                .center()
                .fill(bg)
                .child(icon(glyph, 12.0).color(fg).a11y_hidden()),
        )
        .child(
            text(msg.to_owned())
                .key("monitor-status-banner-text")
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_primary)
                .max_w(330.0)
                .wrap(),
        )
        .child(
            el().key("monitor-status-banner-dismiss")
                .role("button")
                .label(MonitorLabel::BannerDismiss.text(s.locale))
                .size(18.0, 18.0)
                .radius(9.0)
                .center()
                .hit()
                .on_press(|state: &mut NanoMonitorState| {
                    state.status_banner = None;
                })
                .child(icon(&MacIcon::XMARK, 9.0).color(pal.text_tertiary).a11y_hidden()),
        );
    apply_elevation_shadow_level(banner, theme, ShadowElevation::Popover)
}

fn build_confirm_alert_host(
    dialog: &MonitorConfirmDialog,
    locale: nano_i18n::UiLocale,
    theme: &MacTheme,
) -> El {
    let title = if dialog.kill_tree {
        MonitorLabel::ConfirmKillTreeTitle.text(locale)
    } else {
        MonitorLabel::ConfirmKillTitle.text(locale)
    };
    let base_body = if dialog.kill_tree {
        MonitorLabel::ConfirmKillTreeBody.text(locale)
    } else {
        MonitorLabel::ConfirmKillBody.text(locale)
    };
    let detail = if dialog.kill_tree && dialog.child_count > 0 {
        format!(
            "{} (PID {}, +{}) — {base_body}",
            dialog.process_name, dialog.pid, dialog.child_count
        )
    } else {
        format!("{} (PID {}) — {base_body}", dialog.process_name, dialog.pid)
    };
    let confirm_label = if dialog.kill_tree {
        MonitorLabel::ConfirmForceQuitTree.text(locale)
    } else {
        MonitorLabel::ConfirmForceQuit.text(locale)
    };
    let pid = dialog.pid;
    let creation = dialog.creation_time_100ns;
    let kill_tree = dialog.kill_tree;

    let alert = MacAlert::new(title, detail)
        .key("monitor-confirm-alert")
        .key_prefix("monitor-confirm-alert")
        .icon(&MacIcon::XMARK_OCTAGON)
        .layout(AlertLayout::SideBySide)
        .overlay(false)
        .action(
            AlertAction::cancel(MonitorLabel::ConfirmCancel.text(locale)).on_press(
                |state: &mut NanoMonitorState| {
                    state.confirm_dialog = None;
                    state.sync_frozen_order();
                },
            ),
        )
        .action(AlertAction::destructive(confirm_label).on_press(
            move |state: &mut NanoMonitorState| {
                state.confirm_dialog = None;
                state.sync_frozen_order();
                if kill_tree {
                    state.emit(MonitorAction::ForceQuitProcessTree {
                        root_pid: pid,
                        creation_time_100ns: creation,
                    });
                } else {
                    state.emit(MonitorAction::ForceQuitProcess {
                        pid,
                        creation_time_100ns: creation,
                    });
                }
            },
        ))
        .no_shadow_margin()
        .build(theme)
        .modal(true, |state: &mut NanoMonitorState| {
            state.confirm_dialog = None;
            state.sync_frozen_order();
        });

    el().key("monitor-confirm-alert-host")
        .w_full()
        .h_full()
        .center()
        .transition(Transition::none())
        .motion(Spring::NONE)
        .child(alert)
}

fn build_context_menu_host(
    s: &NanoMonitorState,
    ctx: &MonitorContextMenuState,
    window_size: (f32, f32),
    theme: &MacTheme,
) -> El {
    let menu_w = 224.0;
    let menu_h_est = 330.0;
    let x = ctx.x_dip.clamp(10.0, (window_size.0 - menu_w - 14.0).max(10.0));
    let y = ctx.y_dip.clamp(
        MONITOR_TITLEBAR_HEIGHT_DIP + 4.0,
        (window_size.1 - menu_h_est - 12.0).max(MONITOR_TITLEBAR_HEIGHT_DIP + 4.0),
    );

    let menu = build_process_context_menu(s, ctx, menu_w, theme)
        .modal(true, |state: &mut NanoMonitorState| {
            state.context_menu = None;
            state.sync_frozen_order();
        });

    el().key("monitor-context-menu-host")
        .absolute(x, y)
        .transition(Transition::none())
        .motion(Spring::NONE)
        .child(menu)
}

fn build_process_context_menu(
    s: &NanoMonitorState,
    ctx: &MonitorContextMenuState,
    width: f32,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let pid = ctx.pid;
    let creation = ctx.creation_time_100ns;
    let proc_name = ctx.process_name.clone();
    let can_control = !ctx.is_protected && !ctx.is_self;
    let next_eco = !ctx.eco_qos;
    let next_suspend = !ctx.suspended;
    let exe_path = s
        .processes
        .iter()
        .find(|p| p.pid == pid)
        .and_then(|p| p.exe_path.clone());

    let mut menu = MacMenu::new()
        .key("monitor-proc-context-menu")
        .item_key_prefix("monitor-ctx")
        .width(width)
        .shadow_margin(0.0)
        .header(format!("{} ({pid})", ctx.process_name))
        .item(
            MacMenuItem::new("inspect", MonitorLabel::MenuInspect.text(locale))
                .icon(&MacIcon::INFO_CIRCLE)
                .on_select(move |state: &mut NanoMonitorState| {
                    state.context_menu = None;
                    state.sync_frozen_order();
                    state.open_inspector(pid, creation);
                    state.inspector.process_name = proc_name.clone();
                }),
        )
        .separator();

    menu = append_control_items(menu, locale, pid, creation, can_control, ctx.eco_qos, next_eco, next_suspend);
    menu = append_affinity_and_util_items(
        menu,
        locale,
        pid,
        ctx.process_name.clone(),
        can_control,
        ctx.has_exe_path,
        exe_path,
    );
    menu.build(theme)
}

#[allow(clippy::too_many_arguments)]
fn append_control_items(
    menu: MacMenu,
    locale: nano_i18n::UiLocale,
    pid: u32,
    creation: u64,
    can_control: bool,
    eco_qos: bool,
    next_eco: bool,
    next_suspend: bool,
) -> MacMenu {
    let suspend_lbl = if next_suspend {
        MonitorLabel::MenuSuspend.text(locale)
    } else {
        MonitorLabel::MenuResume.text(locale)
    };
    menu.item(
        MacMenuItem::new("graceful", MonitorLabel::MenuGracefulClose.text(locale))
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::GracefulClose { pid });
            }),
    )
    .item(
        MacMenuItem::new("force-quit", MonitorLabel::MenuForceQuit.text(locale))
            .icon(&MacIcon::XMARK_OCTAGON)
            .destructive(true)
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.request_terminate(pid, creation, false);
            }),
    )
    .item(
        MacMenuItem::new("kill-tree", MonitorLabel::MenuKillTree.text(locale))
            .icon(&MacIcon::TREE_HIERARCHY)
            .destructive(true)
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.request_terminate(pid, creation, true);
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("eco", MonitorLabel::MenuToggleEcoQos.text(locale))
            .icon(&MacIcon::BOLT_ECO)
            .checked(eco_qos)
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::ToggleEcoQos {
                    pid,
                    enabled: next_eco,
                });
            }),
    )
    .item(
        MacMenuItem::new("suspend", suspend_lbl)
            .icon(&MacIcon::PAUSE_CIRCLE)
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::ToggleSuspend {
                    pid,
                    suspend: next_suspend,
                });
            }),
    )
}

fn append_affinity_and_util_items(
    menu: MacMenu,
    locale: nano_i18n::UiLocale,
    pid: u32,
    proc_name: String,
    can_control: bool,
    has_exe_path: bool,
    exe_path: Option<String>,
) -> MacMenu {
    let rule_name = proc_name;
    menu.item(
        MacMenuItem::new("bind-p", MonitorLabel::MenuBindPCores.text(locale))
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::SetAffinityPreset {
                    pid,
                    preset: AffinityPreset::PerformanceCores,
                });
            }),
    )
    .item(
        MacMenuItem::new("bind-e", MonitorLabel::MenuBindECores.text(locale))
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::SetAffinityPreset {
                    pid,
                    preset: AffinityPreset::EfficiencyCores,
                });
            }),
    )
    .item(
        MacMenuItem::new("trim-ws", MonitorLabel::MenuEmptyWorkingSet.text(locale))
            .enabled(can_control)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::EmptyWorkingSet { pid });
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("reveal", MonitorLabel::MenuRevealExecutable.text(locale))
            .icon(&MacIcon::FOLDER)
            .enabled(has_exe_path && exe_path.is_some())
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                if let Some(path) = &exe_path {
                    state.emit(MonitorAction::RevealExecutable {
                        exe_path: path.clone(),
                    });
                }
            }),
    )
    .item(
        MacMenuItem::new("add-rule", MonitorLabel::MenuAddGovernorRule.text(locale))
            .icon(&MacIcon::GAUGE_SPEED)
            .on_select(move |state: &mut NanoMonitorState| {
                state.context_menu = None;
                state.sync_frozen_order();
                state.emit(MonitorAction::AddOrUpdateRule(MonitorGovernorRule {
                    process_name: rule_name.clone(),
                    action: "eco_qos".to_owned(),
                    affinity_mask: None,
                    enabled: true,
                }));
            }),
    )
}
