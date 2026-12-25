//! Argus-style Task Manager Takeover configuration modal sheet mounted inside
//! `DualPlaneOverlayHost` (`OverlayPlane::DialogModalLayer`).

use macos_kit::controls::{ButtonRole, MacButton, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Color, El, Spring, Transition, col, el, icon, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::model::{MonitorAction, TakeoverBadgeStatus};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) fn build_takeover_modal_host(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let modal_card = build_takeover_modal_card(s, &pal, theme).modal(
        true,
        |state: &mut NanoMonitorState| {
            state.takeover_modal_open = false;
        },
    );

    el().key("monitor-takeover-modal-host")
        .w_full()
        .h_full()
        .center()
        .fill(pal.modal_backdrop)
        .transition(Transition::none())
        .motion(Spring::NONE)
        .child(modal_card)
}

fn build_takeover_modal_card(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let next_ifeo = !s.ifeo_enabled;
    let next_hook = !s.ctrl_shift_esc_hook_enabled;

    let header = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            el().size(24.0, 24.0)
                .radius(6.0)
                .center()
                .fill(pal.chip_active_bg)
                .child(icon(&MacIcon::LOCK, 13.0).color(pal.chip_active_fg).a11y_hidden()),
        )
        .child(
            text(MonitorLabel::TakeoverModalTitle.text(locale))
                .font(MacTypography::single_line(MacTextRole::Headline, true))
                .color(pal.text_primary),
        );

    let desc = text(MonitorLabel::TakeoverModalDesc.text(locale))
        .font(MacTypography::style(MacTextRole::Caption1, false))
        .color(pal.text_secondary)
        .wrap();

    let ifeo_row = modal_toggle_row(
        "takeover-sw-ifeo",
        MonitorLabel::TakeoverIfeoTitle.text(locale),
        MonitorLabel::TakeoverIfeoDesc.text(locale),
        s.ifeo_enabled,
        false,
        move |state: &mut NanoMonitorState| {
            state.ifeo_enabled = next_ifeo;
            state.sync_local_takeover_status();
            state.emit(MonitorAction::SetIfeoTakeover(next_ifeo));
        },
        pal,
        theme,
    );

    let hook_row = modal_toggle_row(
        "takeover-sw-hook",
        MonitorLabel::TakeoverHookTitle.text(locale),
        MonitorLabel::TakeoverHookDesc.text(locale),
        s.ctrl_shift_esc_hook_enabled,
        false,
        move |state: &mut NanoMonitorState| {
            state.ctrl_shift_esc_hook_enabled = next_hook;
            state.sync_local_takeover_status();
            state.emit(MonitorAction::SetCtrlShiftEscHook(next_hook));
        },
        pal,
        theme,
    );

    let admin_desc = if s.admin_pending {
        MonitorLabel::AdminAuthorizationPending.text(locale)
    } else {
        s.admin_error.as_deref().unwrap_or(MonitorLabel::AdminAuthorizationDesc.text(locale))
    };
    let admin_row = modal_toggle_row(
        "takeover-sw-admin",
        shell_ui::settings_window::Label::MonitorAdminAuthorization.text(locale),
        admin_desc,
        s.admin_authorized,
        s.admin_pending,
        |state: &mut NanoMonitorState| {
            if !state.admin_pending {
                state.emit(MonitorAction::SetAdminAuthorization(!state.admin_authorized));
            }
        },
        pal,
        theme,
    );
    let diag_row = build_diagnostics_row(s, pal, theme);
    let footer = build_modal_footer(locale, theme);

    col()
        .key("monitor-takeover-modal")
        .w(470.0)
        .padding(18.0)
        .gap(12.0)
        .radius(16.0)
        .continuous_corners()
        .fill(pal.modal_surface)
        .border(theme.hairline_dip(), pal.modal_border)
        .child(header)
        .child(desc)
        .child(ifeo_row)
        .child(hook_row)
        .child(admin_row)
        .child(diag_row)
        .child(footer)
}

#[allow(clippy::too_many_arguments)]
fn modal_toggle_row(
    key: &str,
    title: &str,
    subtitle: &str,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut NanoMonitorState) + 'static,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    row()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .justify_between()
        .center_y()
        .radius(10.0)
        .fill(pal.card_elevated_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title.to_owned())
                        .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                        .color(pal.text_primary),
                )
                .child(
                    text(subtitle.to_owned())
                        .font(MacTypography::style(MacTextRole::Caption2, false))
                        .color(pal.text_tertiary)
                        .wrap(),
                ),
        )
        .child(
            MacSwitch::new(checked)
                .disabled(disabled)
                .key(key)
                .size(ControlSize::Small)
                .label(title)
                .hide_label()
                .on_toggle(on_toggle)
                .build(theme),
        )
}

fn build_diagnostics_row(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let (diag_desc, badge_lbl, badge_fg, badge_bg): (String, &str, Color, Color) =
        match &s.takeover_status {
            TakeoverBadgeStatus::FullIfeo => (
                MonitorLabel::TakeoverDiagFull.text(locale).to_owned(),
                MonitorLabel::TakeoverBadgeFull.text(locale),
                pal.eco_qos_green,
                pal.eco_qos_bg,
            ),
            TakeoverBadgeStatus::HotkeyOnly => (
                MonitorLabel::TakeoverDiagHotkey.text(locale).to_owned(),
                MonitorLabel::TakeoverBadgeHotkey.text(locale),
                pal.suspended_amber,
                pal.suspended_bg,
            ),
            TakeoverBadgeStatus::TakenByOther(other) => (
                other.clone(),
                MonitorLabel::TakeoverBadgeOther.text(locale),
                pal.suspended_amber,
                pal.suspended_bg,
            ),
            TakeoverBadgeStatus::Inactive => (
                MonitorLabel::TakeoverDiagInactive.text(locale).to_owned(),
                MonitorLabel::TakeoverBadgeInactive.text(locale),
                pal.restricted_lock_fg,
                pal.restricted_lock_bg,
            ),
        };

    row()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .justify_between()
        .center_y()
        .radius(10.0)
        .fill(pal.card_elevated_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(MonitorLabel::TakeoverDiagTitle.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(pal.text_primary),
                )
                .child(
                    text(diag_desc)
                        .font(MacTypography::style(MacTextRole::Caption2, false))
                        .color(pal.text_tertiary)
                        .wrap(),
                ),
        )
        .child(
            row()
                .h(20.0)
                .px(8.0)
                .radius(10.0)
                .center_y()
                .fill(badge_bg)
                .child(
                    text(badge_lbl)
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(badge_fg),
                ),
        )
}

fn build_modal_footer(locale: nano_i18n::UiLocale, theme: &MacTheme) -> El {
    row()
        .w_full()
        .pt(4.0)
        .justify_between()
        .center_y()
        .gap(8.0)
        .child(
            MacButton::new(MonitorLabel::TakeoverLaunchNative.text(locale))
                .key("takeover-launch-native")
                .size(ControlSize::Small)
                .on_press(|state: &mut NanoMonitorState| {
                    state.emit(MonitorAction::LaunchNativeTaskMgrBypass);
                })
                .build(theme),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    MacButton::new(MonitorLabel::TakeoverRestoreNative.text(locale))
                        .key("takeover-restore-native")
                        .size(ControlSize::Small)
                        .on_press(|state: &mut NanoMonitorState| {
                            state.ifeo_enabled = false;
                            state.ctrl_shift_esc_hook_enabled = false;
                            state.sync_local_takeover_status();
                            state.emit(MonitorAction::RestoreNativeTaskMgr);
                        })
                        .build(theme),
                )
                .child(
                    MacButton::new(MonitorLabel::TakeoverDone.text(locale))
                        .key("takeover-done")
                        .size(ControlSize::Small)
                        .role(ButtonRole::Prominent)
                        .on_press(|state: &mut NanoMonitorState| {
                            state.takeover_modal_open = false;
                        })
                        .build(theme),
                ),
        )
}
