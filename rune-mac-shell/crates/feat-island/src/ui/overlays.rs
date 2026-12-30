//! Avoidance-piercing alert banners (OTP verification highlight card, meeting reminder,
//! privacy warning, AI agent completion pulse, health rhythm, IM message) and transient
//! CapsLock / IME input HUD micro-capsules.
//!
//! Pure declarative Rune UI with zero `unsafe`, zero platform imports, and zero inline color
//! literals (all colors come from [`IslandPalette`]).

use macos_kit::icons::MacIcon;
use rune::{Color, Drag, El, Icon, Phase, Spring, TextStyle, col, el, icon, row, text};
use shell_island_core::{IslandAction, IslandAlertBanner, IslandAlertKind};

/// Horizontal drag distance (DIP, left or right) required to swipe-dismiss a floating alert banner.
pub const ISLAND_ALERT_SWIPE_DISMISS_DIP: f32 = 56.0;

use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;

use super::capsule::island_surface_chrome_styled;
use super::host_handlers::{island_drag, island_hover, island_press};
use super::motion_effects::apply_island_press;
use super::state::{IslandPhase, IslandStyleMode, NanoIslandState};

/// Returns `true` when `s.hub.active_alert` holds a high-priority banner (such as an OTP
/// verification code or meeting reminder) that should pierce auto-avoidance.
pub fn should_render_piercing_banner(s: &NanoIslandState) -> bool {
    s.hub.active_alert.as_ref().is_some_and(|alert| alert.kind.pierces_avoidance())
}

/// Returns `true` when `alert` should render as a compact-mode floating banner.
/// Unlike [`should_render_piercing_banner`] (which is restricted to avoidance-piercing
/// `OtpVerification` and `MeetingReminder` alerts), compact mode surfaces all active alert kinds.
pub fn should_render_compact_banner(alert: &IslandAlertBanner) -> bool {
    matches!(
        alert.kind,
        IslandAlertKind::OtpVerification
            | IslandAlertKind::AiAgentApproval
            | IslandAlertKind::MeetingReminder
            | IslandAlertKind::PrivacyWarning
            | IslandAlertKind::AiAgentDone
            | IslandAlertKind::TerminalCommandDone
            | IslandAlertKind::HealthReminder
            | IslandAlertKind::ImMessage
            | IslandAlertKind::InputHud
            | IslandAlertKind::Info
    )
}

#[cfg(test)]
#[inline]
fn effective_surface_dark(s: &NanoIslandState) -> bool {
    s.effective_dark() && !s.config.style_mode.is_cream_warm()
}

#[inline]
fn strip_copy_otp_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed.strip_prefix("copy_otp:").map_or(trimmed, str::trim)
}

/// Renders the active transient alert banner or CapsLock / IME input HUD pill using the default
/// standard banner width (`276 DIP`).
pub fn render_alert_banner(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
) -> El {
    render_alert_banner_sized(s, alert, palette, 276.0)
}

/// Renders the active transient alert banner or CapsLock / IME input HUD pill for a known
/// container width (`banner_w_dip`) so floating top-right hover controls stay anchored cleanly.
pub fn render_alert_banner_sized(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
    banner_w_dip: f32,
) -> El {
    match alert.kind {
        IslandAlertKind::OtpVerification => render_otp_banner(s, alert, palette),
        IslandAlertKind::InputHud => render_input_hud_pill(s, alert, palette),
        _ => render_standard_alert(s, alert, palette, banner_w_dip),
    }
}

fn banner_shell(
    s: &NanoIslandState,
    key: &'static str,
    embedded: bool,
    border_color: Color,
    radius: f32,
    palette: &IslandPalette,
) -> El {
    let base = row().key(key).w_full().gap(10.0).center_y().motion(Spring::NONE);
    if embedded {
        return base.px(4.0).py(4.0);
    }
    let styled = island_surface_chrome_styled(
        base.px(12.0).py(9.0),
        s.config.style_mode,
        s.effective_dark(),
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        radius,
        palette,
    );
    if s.reduce_transparency
        || matches!(
            s.config.style_mode,
            IslandStyleMode::Classic | IslandStyleMode::CreamWarm
        )
    {
        styled.border(1.0, border_color)
    } else {
        styled
    }
}

fn hover_corner_dismiss_button(
    alert_id: String,
    visible: bool,
    banner_w_dip: f32,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let x = (banner_w_dip - 22.0).max(4.0);
    el().key("island-alert-dismiss")
        .role("button")
        .label(copy_label(locale, 0))
        .absolute(x, 4.0)
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .border(0.75, palette.surface_border)
        .center()
        .hit()
        .group_opacity(if visible { 1.0 } else { 0.0 }, 1.0)
        .motion(Spring::NONE)
        .on_press(island_press(move |state, tx| {
            state.dispatch_hub_action(IslandAction::DismissAlert(alert_id.clone()));
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .child(icon(&MacIcon::XMARK, 9.5).color(palette.text_secondary))
}

fn attach_floating_alert_gestures(shell: El, s: &NanoIslandState, alert_id: String) -> El {
    let offset_x = if s.alert_drag_offset_x.is_finite() {
        s.alert_drag_offset_x.clamp(-180.0, 180.0)
    } else {
        0.0
    };
    let swipe_alpha = (1.0 - (offset_x.abs() / 130.0)).clamp(0.25, 1.0);
    shell
        .offset(offset_x, 0.0)
        .opacity(swipe_alpha)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if state.alert_hovered != inside {
                state.alert_hovered = inside;
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
        .on_drag_handler(island_drag(move |state, d: &mut Drag, tx| {
            match d.phase {
                Phase::Down => {
                    state.alert_drag_offset_x = 0.0;
                    state.alert_drag_spring.snap(0.0);
                }
                Phase::Move => {
                    state.alert_drag_offset_x =
                        (state.alert_drag_offset_x + d.dx).clamp(-180.0, 180.0);
                    state.alert_drag_spring.snap(state.alert_drag_offset_x);
                    tx.wake_after(std::time::Duration::ZERO);
                }
                Phase::Up => {
                    if !d.cancelled()
                        && state.alert_drag_offset_x.abs() >= ISLAND_ALERT_SWIPE_DISMISS_DIP
                    {
                        state.dispatch_hub_action(IslandAction::DismissAlert(alert_id.clone()));
                    } else if state.reduce_motion {
                        state.alert_drag_offset_x = 0.0;
                        state.alert_drag_spring.snap(0.0);
                    } else {
                        state.alert_drag_spring.snap(state.alert_drag_offset_x);
                        state.alert_drag_spring.set_target(0.0);
                    }
                    tx.wake_after(std::time::Duration::ZERO);
                }
            }
        }))
}

fn dismiss_button(
    s: &NanoIslandState,
    alert_id: String,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let btn = el()
        .key("island-alert-dismiss")
        .role("button")
        .label(copy_label(locale, 0))
        .size(22.0, 22.0)
        .radius(11.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(island_press(move |state, tx| {
            state.dispatch_hub_action(IslandAction::DismissAlert(alert_id.clone()));
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .child(icon(&MacIcon::XMARK, 11.0).color(palette.text_secondary));
    apply_island_press(btn, s)
}

fn action_cue(label: String, glyph: Option<&'static Icon>, accent: Color) -> El {
    let mut btn = row()
        .h(24.0).px(6.0).gap(4.0).radius(8.0).continuous_corners()
        .center_y().motion(Spring::NONE);
    if let Some(g) = glyph {
        btn = btn.child(icon(g, 12.0).color(accent));
    }
    btn.child(text(label).font(TextStyle::new(11.5, 650.0)).color(accent).motion(Spring::NONE))
}

fn trigger_action_button(
    key: &'static str,
    label: String,
    glyph: Option<&'static Icon>,
    accent: Color,
    alert_id: String,
    payload: String,
    palette: &IslandPalette,
) -> El {
    action_cue(label.clone(), glyph, accent)
        .key(key).role("button").label(label).hover(palette.pill_button_bg).hit()
        .on_press(island_press(move |state, tx| {
            state.dispatch_hub_action(IslandAction::TriggerAlertAction {
                alert_id: alert_id.clone(),
                payload: payload.clone(),
            });
            tx.wake_after(std::time::Duration::ZERO);
        }))
}

fn otp_info_column(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    code: &str,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let source = if alert.title.trim().is_empty() { copy_label(s.locale, 2) } else { alert.title.trim() };
    let header = row().gap(5.0).center_y()
        .child(text(copy_label(s.locale, 1)).font(TextStyle::new(10.5, 680.0)).color(accent).motion(Spring::NONE))
        .child(el().size(1.0, 9.0).fill(palette.divider))
        .child(
            text(source).font(TextStyle::new(11.5, 580.0)).color(palette.text_secondary)
                .truncate().grow(1.0).shrink().min_w(0.0).motion(Spring::NONE),
        );

    let mut info = col().key("island-otp-info").grow(1.0).shrink().min_w(0.0).gap(2.0)
        .child(header)
        .child(
            text(code.to_owned()).key("island-otp-code")
                .font(TextStyle::new(18.0, 760.0).features("'tnum' 1"))
                .color(accent).truncate().motion(Spring::NONE),
        );

    let body = alert.body.trim();
    if !body.is_empty() && body != code {
        info = info.child(
            text(body).font(TextStyle::new(10.5, 480.0)).color(palette.text_muted).truncate().motion(Spring::NONE),
        );
    }
    info
}

/// High-contrast OTP verification banner that pierces avoidance.
/// Clicking anywhere on the banner body or copy cue dispatches `TriggerAlertAction`.
fn render_otp_banner(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
) -> El {
    let accent = palette.accent_otp;
    let raw_payload = alert
        .action_payload
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let code = raw_payload
        .map(strip_copy_otp_prefix)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| strip_copy_otp_prefix(alert.body.as_str()))
        .to_owned();
    let copy_text = alert
        .action_label
        .as_deref()
        .map(strip_copy_otp_prefix)
        .filter(|v| !v.is_empty())
        .map_or_else(|| copy_label(s.locale, 3).to_owned(), str::to_owned);
    let alert_id = alert.id.clone();
    let payload = raw_payload.unwrap_or(code.as_str()).to_owned();

    let clickable_body = row()
        .key("island-otp-copy-card").role("button").label(copy_text.clone())
        .grow(1.0).shrink().min_w(0.0).gap(10.0).px(4.0).py(2.0)
        .radius(10.0).continuous_corners().hover(palette.pill_button_bg)
        .center_y().hit()
        .on_press(island_press(move |state, tx| {
            state.dispatch_hub_action(IslandAction::TriggerAlertAction {
                alert_id: alert_id.clone(),
                payload: payload.clone(),
            });
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .child(
            el().key("island-otp-badge-icon").size(22.0, 22.0).center()
                .child(icon(&MacIcon::KEY_OTP, 18.0).color(accent)),
        )
        .child(otp_info_column(s, alert, &code, accent, palette))
        .child(action_cue(copy_text, Some(&MacIcon::COPY_DOC), accent).key("island-otp-copy-btn"));

    let embedded = s.phase == IslandPhase::Expanded;
    banner_shell(s, "island-banner-otp", embedded, accent.alpha(0.65), 18.0, palette)
        .child(apply_island_press(clickable_body, s))
        .child(dismiss_button(s, alert.id.clone(), s.locale, palette))
}

/// Concise CapsLock / IME micro-capsule HUD.
fn render_input_hud_pill(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
) -> El {
    let accent = palette.accent_hud;
    let glyph = if s.hub.devices.caps_lock_on { &MacIcon::LOCK } else { &MacIcon::TEXT_CURSOR_FIELD };
    let title = if !alert.title.trim().is_empty() {
        alert.title.trim()
    } else if !s.hub.devices.ime_label.trim().is_empty() {
        s.hub.devices.ime_label.trim()
    } else {
        "Caps Lock"
    };

    let embedded = s.phase == IslandPhase::Expanded;
    let mut pill = row().key("island-banner-input-hud").gap(7.0).center_y().motion(Spring::NONE);
    pill = if embedded {
        pill.w_full().px(4.0).py(3.0)
    } else {
        island_surface_chrome_styled(
            pill.px(12.0).py(6.0),
            s.config.style_mode,
            s.effective_dark(),
            s.reduce_transparency,
            s.glass_tinted,
            Some(s.blur_percent),
            s.low_cost_igpu,
            16.0,
            palette,
        )
    };
    pill = pill
        .child(icon(glyph, 13.0).color(accent))
        .child(text(title).font(TextStyle::new(11.5, 640.0)).color(palette.text_primary).truncate().motion(Spring::NONE));

    if !alert.body.trim().is_empty() {
        pill = pill
            .child(el().size(1.0, 10.0).fill(palette.divider))
            .child(
                text(alert.body.trim()).font(TextStyle::new(10.5, 580.0)).color(palette.text_secondary)
                    .truncate().motion(Spring::NONE),
            );
    }
    pill.child(dismiss_button(s, alert.id.clone(), s.locale, palette))
}

struct AlertVisual {
    accent: Color,
    glyph: &'static Icon,
    action_glyph: Option<&'static Icon>,
    pulse_lamp: bool,
}

fn alert_visual(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
) -> AlertVisual {
    match alert.kind {
        IslandAlertKind::MeetingReminder => AlertVisual { accent: palette.accent_daily, glyph: &MacIcon::CALENDAR_DAY, action_glyph: None, pulse_lamp: false },
        IslandAlertKind::PrivacyWarning => {
            let p = &s.hub.devices.privacy;
            let glyph = if p.camera_active { &MacIcon::CAMERA_LENS } else if p.mic_active { &MacIcon::MIC_CAPSULE } else { &MacIcon::SHIELD_CHECK };
            let accent = if p.screen_share_active || (!p.camera_active && !p.mic_active) {
                palette.accent_danger
            } else if p.mic_active && !p.camera_active {
                palette.accent_privacy_mic
            } else {
                palette.accent_privacy_cam
            };
            AlertVisual { accent, glyph, action_glyph: None, pulse_lamp: true }
        }
        IslandAlertKind::AiAgentApproval => AlertVisual { accent: palette.accent_warning, glyph: &MacIcon::SHIELD_CHECK, action_glyph: Some(&MacIcon::TERMINAL), pulse_lamp: true },
        IslandAlertKind::AiAgentDone => AlertVisual { accent: palette.accent_ai, glyph: &MacIcon::SPARKLES_AI, action_glyph: Some(&MacIcon::TERMINAL), pulse_lamp: true },
        IslandAlertKind::TerminalCommandDone => AlertVisual { accent: palette.accent_hud, glyph: &MacIcon::TERMINAL, action_glyph: Some(&MacIcon::TERMINAL), pulse_lamp: false },
        IslandAlertKind::HealthReminder => {
            let id = alert.id.as_str();
            let payload = alert.action_payload.as_deref().unwrap_or_default();
            if id.starts_with("health-sedentary") || payload == "health:ack:sedentary" {
                AlertVisual { accent: palette.accent_warning, glyph: &MacIcon::TIMER_RING, action_glyph: Some(&MacIcon::CHECKMARK), pulse_lamp: true }
            } else if id.starts_with("health-eyecare") || payload == "health:ack:eye_care" {
                AlertVisual { accent: palette.accent_im, glyph: &MacIcon::EYE, action_glyph: Some(&MacIcon::CHECKMARK), pulse_lamp: true }
            } else {
                AlertVisual { accent: palette.accent_health, glyph: &MacIcon::WATER_DROP, action_glyph: Some(&MacIcon::CHECKMARK), pulse_lamp: true }
            }
        }
        IslandAlertKind::ImMessage => AlertVisual { accent: palette.accent_im, glyph: &MacIcon::MESSAGE_DOT, action_glyph: None, pulse_lamp: false },
        IslandAlertKind::OtpVerification => AlertVisual { accent: palette.accent_otp, glyph: &MacIcon::KEY_OTP, action_glyph: Some(&MacIcon::COPY_DOC), pulse_lamp: false },
        IslandAlertKind::InputHud | IslandAlertKind::Info => AlertVisual { accent: palette.accent_hud, glyph: &MacIcon::INFO_CIRCLE, action_glyph: None, pulse_lamp: false },
    }
}

fn render_standard_alert(
    s: &NanoIslandState,
    alert: &IslandAlertBanner,
    palette: &IslandPalette,
    banner_w_dip: f32,
) -> El {
    let vis = alert_visual(s, alert, palette);
    let pulse_a = if vis.pulse_lamp && !s.reduce_motion {
        0.50 + 0.50 * (s.alert_pulse_phase.sin() * 0.5 + 0.5).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut title_row = row().gap(5.0).center_y();
    if vis.pulse_lamp {
        title_row = title_row.child(
            el().key("island-alert-pulse-lamp").size(7.0, 7.0).radius(3.5).fill(vis.accent.alpha(pulse_a)).motion(Spring::NONE),
        );
    }
    title_row = title_row.child(
        text(alert.title.trim()).font(TextStyle::new(12.0, 640.0)).color(palette.text_primary)
            .truncate().grow(1.0).shrink().min_w(0.0).motion(Spring::NONE),
    );
    let mut text_col = col().key("island-alert-text").grow(1.0).shrink().min_w(0.0).gap(2.0).child(title_row);
    if !alert.body.trim().is_empty() {
        text_col = text_col.child(
            text(alert.body.trim()).font(TextStyle::new(11.0, 480.0)).color(palette.text_secondary).truncate().motion(Spring::NONE),
        );
    }
    let border = if matches!(
        alert.kind,
        IslandAlertKind::MeetingReminder
            | IslandAlertKind::PrivacyWarning
            | IslandAlertKind::AiAgentApproval
            | IslandAlertKind::AiAgentDone
            | IslandAlertKind::TerminalCommandDone
            | IslandAlertKind::HealthReminder
    ) {
        vis.accent.alpha(0.55)
    } else {
        palette.surface_border
    };
    let embedded = s.phase == IslandPhase::Expanded
        && !matches!(
            alert.kind,
            IslandAlertKind::AiAgentDone
                | IslandAlertKind::AiAgentApproval
                | IslandAlertKind::HealthReminder
        );
    let mut shell = banner_shell(s, "island-banner-alert", embedded, border, 16.0, palette)
        .child(
            el().key("island-alert-icon-badge").size(22.0, 22.0).center()
                .child(icon(vis.glyph, 16.0).color(vis.accent)),
        )
        .child(text_col);

    if alert.kind != IslandAlertKind::AiAgentDone {
        let action_label = alert
            .action_label
            .as_deref()
            .map(strip_copy_otp_prefix)
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        if let Some(label) = action_label {
            let payload = alert.action_payload.clone().unwrap_or_default();
            shell = shell.child(trigger_action_button("island-alert-action-btn", label, vis.action_glyph, vis.accent, alert.id.clone(), payload, palette));
        }
    }

    if embedded {
        shell.child(dismiss_button(s, alert.id.clone(), s.locale, palette))
    } else {
        let host = el()
            .key("island-alert-floating-host")
            .w_full()
            .hover_group()
            .motion(Spring::NONE)
            .child(shell)
            .child(hover_corner_dismiss_button(
                alert.id.clone(),
                s.alert_hovered,
                banner_w_dip,
                s.locale,
                palette,
            ));
        attach_floating_alert_gestures(host, s, alert.id.clone())
    }
}

const fn copy_label(locale: UiLocale, idx: u8) -> &'static str {
    match (locale, idx) {
        (UiLocale::EnUs, 0) => "Dismiss",
        (UiLocale::EnUs, 1) => "OTP",
        (UiLocale::EnUs, 2) => "Verification Code",
        (UiLocale::EnUs, 3) => "Copy",
        (UiLocale::EnUs, _) => "Focus",
        (UiLocale::ZhTw | UiLocale::ZhHk, 0) => "關閉",
        (UiLocale::ZhTw | UiLocale::ZhHk, 1) => "驗證碼",
        (UiLocale::ZhTw | UiLocale::ZhHk, 2) => "登入驗證碼",
        (UiLocale::ZhTw | UiLocale::ZhHk, 3) => "複製",
        (UiLocale::ZhTw | UiLocale::ZhHk, _) => "切回視窗",
        (UiLocale::ZhCn, 0) => "关闭",
        (UiLocale::ZhCn, 1) => "验证码",
        (UiLocale::ZhCn, 2) => "登录验证码",
        (UiLocale::ZhCn, 3) => "复制",
        (UiLocale::ZhCn, _) => "切回窗口",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::island_palette_for_style;
    use crate::ui::{IslandStyleMode, NanoIslandConfig};

    fn sample_alert(kind: IslandAlertKind) -> IslandAlertBanner {
        IslandAlertBanner {
            id: "a1".into(),
            kind,
            title: "GitHub".into(),
            body: "482910".into(),
            action_label: Some("copy_otp:482910".into()),
            action_payload: Some("copy_otp:482910".into()),
            ttl_secs: 30,
        }
    }

    #[test]
    fn compact_and_piercing_banner_predicates_and_otp_strip_work() {
        assert_eq!(strip_copy_otp_prefix("copy_otp:482910"), "482910");
        assert_eq!(strip_copy_otp_prefix("  482910  "), "482910");

        for kind in [
            IslandAlertKind::OtpVerification,
            IslandAlertKind::MeetingReminder,
            IslandAlertKind::PrivacyWarning,
            IslandAlertKind::AiAgentDone,
            IslandAlertKind::HealthReminder,
            IslandAlertKind::ImMessage,
            IslandAlertKind::InputHud,
            IslandAlertKind::Info,
        ] {
            let alert = sample_alert(kind);
            assert!(should_render_compact_banner(&alert));
            let mut s = NanoIslandState::new(NanoIslandConfig {
                style_mode: IslandStyleMode::CreamWarm,
                ..Default::default()
            });
            s.dark_mode = true;
            assert!(!effective_surface_dark(&s), "CreamWarm must force light surface contrast");
            s.hub.active_alert = Some(alert.clone());
            assert_eq!(
                should_render_piercing_banner(&s),
                matches!(kind, IslandAlertKind::OtpVerification | IslandAlertKind::MeetingReminder)
            );
            let palette = island_palette_for_style(true, IslandStyleMode::CreamWarm, false);
            let _ = render_alert_banner(&s, &alert, &palette);
        }
    }

    #[test]
    fn health_reminder_renders_as_floating_toast_in_compact_and_expanded_and_wakes_hidden_edge() {
        let alert = IslandAlertBanner {
            id: "health-eyecare-123".into(),
            kind: IslandAlertKind::HealthReminder,
            title: "护眼 20-20-20".into(),
            body: "用眼已满 20 分钟，远眺放松一下".into(),
            action_label: Some("已远眺".into()),
            action_payload: Some("health:ack:eye_care".into()),
            ttl_secs: 25,
        };
        let mut s = NanoIslandState::new(NanoIslandConfig {
            auto_hide: true,
            ..Default::default()
        });
        s.phase = IslandPhase::HiddenEdge;
        let mut snap = s.hub.clone();
        snap.active_alert = Some(alert.clone());
        s.set_hub_snapshot(snap);

        assert_eq!(s.phase, IslandPhase::Compact, "new health alert must wake HiddenEdge");
        let (cw, ch) = s.fixed_canvas_size_dip();
        assert!(s.alert_banner_rect_dip(cw, ch).is_some(), "compact floating toast rect");

        s.phase = IslandPhase::Expanded;
        let exp_rect = s
            .alert_banner_rect_dip(cw, ch)
            .expect("expanded phase must keep HealthReminder as external floating toast");
        let cap = s.current_capsule_rect_dip(cw, ch);
        assert!(exp_rect[1] >= cap[1] + cap[3], "floating toast must sit below expanded island");
    }

    #[test]
    fn empty_im_messages_page_omits_manual_setup_button() {
        let s = NanoIslandState::new(NanoIslandConfig::default());
        let mut rt = rune::Runtime::new(
            s,
            |st, _| {
                let palette = island_palette_for_style(true, IslandStyleMode::Classic, false);
                crate::ui::pages::messages::render_messages_page(st, &palette)
            },
            (440.0, 220.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("island-im-empty").is_some(), "empty IM state should render");
        assert!(
            rt.find("island-messages-setup-btn").is_none(),
            "IM empty page is auto-configured and must not show manual setup button"
        );
    }

    #[test]
    fn consecutive_caps_lock_input_hud_preempts_immediately_without_blanking() {
        let mut s = NanoIslandState::new(NanoIslandConfig::default());
        let mut snap1 = s.hub.clone();
        snap1.devices.caps_lock_on = true;
        snap1.active_alert = Some(IslandAlertBanner {
            id: "input:caps:1".into(),
            kind: IslandAlertKind::InputHud,
            title: "大写锁定已开启".into(),
            body: "CapsLock ON".into(),
            action_label: None,
            action_payload: None,
            ttl_secs: 2,
        });
        s.set_hub_snapshot(snap1);
        assert_eq!(s.alert_reveal.value(), 0.0, "initial entrance animates from 0");
        s.alert_reveal.snap(1.0);

        // Rapid second toggle replaces active CapsLock HUD immediately while staying visible.
        let mut snap2 = s.hub.clone();
        snap2.devices.caps_lock_on = false;
        snap2.active_alert = Some(IslandAlertBanner {
            id: "input:caps:2".into(),
            kind: IslandAlertKind::InputHud,
            title: "大写锁定已关闭".into(),
            body: "CapsLock OFF".into(),
            action_label: None,
            action_payload: None,
            ttl_secs: 2,
        });
        s.set_hub_snapshot(snap2);
        assert_eq!(
            s.hub.active_alert.as_ref().map(|a| a.id.as_str()),
            Some("input:caps:2")
        );
        assert!(
            s.alert_reveal.value() >= 0.8,
            "consecutive InputHud swap must stay immediately visible, got {}",
            s.alert_reveal.value()
        );
    }
}
