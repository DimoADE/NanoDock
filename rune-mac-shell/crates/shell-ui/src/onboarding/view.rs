//! Simplified declarative Liquid Glass view for the first-launch NanoDock component onboarding
//! window: real `src/images` screenshots/recordings on the right, concise one-line caption below,
//! usage hint in the bottom-left, Windows 11 top-right caption buttons, and a blue artistic-text
//! "欢迎使用" welcome splash after confirming.

use macos_kit::MacTheme;
use macos_kit::controls::MacSwitch;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
use rune::{
    Align, Anim, Color, Cx, El, Key, KeyEvent, Shadow, SurfaceFit, TextStyle, Tx, col, el, icon,
    row, spacer, text,
};

use crate::colors::{
    accent_blue_for, fg_muted, fg_primary, fg_secondary, files_colors, popover_card_border,
    popover_card_fill, popover_hover_fill, popover_separator,
};
use crate::settings_window::window_frame;
use crate::win_controls::{
    WIN_CTRL_GROUP_W_DIP, WinControlsStyle, build_caption_controls, pin_top_right_controls,
};

use super::model::{
    OnboardingComponent, OnboardingPhase, OnboardingState, component_copy, window_copy,
};
use super::welcome::build_welcome_view;

const TITLEBAR_HEIGHT_DIP: f32 = 38.0;
const PREVIEW_W: f32 = 516.0;
const PREVIEW_H: f32 = 324.0;

struct OnboardingPalette {
    primary: Color,
    secondary: Color,
    muted: Color,
    well: Color,
    border: Color,
    hover: Color,
    sep: Color,
    accent: Color,
}

impl OnboardingPalette {
    fn for_theme(dark: bool) -> Self {
        Self {
            primary: fg_primary(dark),
            secondary: fg_secondary(dark),
            muted: fg_muted(dark),
            well: popover_card_fill(dark),
            border: popover_card_border(dark),
            hover: popover_hover_fill(dark),
            sep: popover_separator(dark),
            accent: accent_blue_for(dark),
        }
    }
}

fn build_titlebar(s: &OnboardingState, p: &OnboardingPalette, theme: &MacTheme) -> El {
    let wc = window_copy(s.locale);
    let enabled_n = s.selection.enabled_count();
    let all_on = enabled_n == OnboardingComponent::ALL.len();
    let toggle_label = if all_on { wc.disable_all } else { wc.enable_all };

    let toggle_btn = el()
        .key("onboarding-toggle-all")
        .role("button")
        .label(toggle_label)
        .h(24.0)
        .px(10.0)
        .center()
        .radius(7.0)
        .continuous_corners()
        .fill(p.well)
        .border(1.0, p.border)
        .hover(p.hover)
        .no_window_drag()
        .hit()
        .on_press(move |st: &mut OnboardingState| {
            st.selection.set_all(!all_on);
        })
        .child(
            text(toggle_label)
                .font(TextStyle::new(11.0, 560.0))
                .color(p.primary),
        );

    let count_pill = el()
        .h(22.0)
        .px(8.0)
        .center()
        .radius(11.0)
        .fill(p.accent.alpha(0.15))
        .border(1.0, p.accent.alpha(0.30))
        .child(
            text(format!("{enabled_n} / {}", OnboardingComponent::ALL.len()))
                .font(TextStyle::new(10.5, 640.0))
                .color(p.accent),
        );

    col()
        .key("onboarding-titlebar-wrap")
        .w_full()
        .child(
            row()
                .key("onboarding-titlebar")
                .w_full()
                .h(TITLEBAR_HEIGHT_DIP)
                .pl(14.0)
                .pr(WIN_CTRL_GROUP_W_DIP + 8.0)
                .gap(8.0)
                .center_y()
                .window_drag()
                .child(toggle_btn)
                .child(count_pill)
                .child(el().w(1.0).h(13.0).mx(2.0).fill(p.sep).a11y_hidden())
                .child(
                    text(wc.window_title)
                        .font(TextStyle::new(12.5, 600.0))
                        .color(p.secondary),
                )
                .child(el().grow(1.0).h_full().window_drag().a11y_hidden()),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(p.sep).a11y_hidden())
}

fn build_component_list(
    s: &OnboardingState,
    p: &OnboardingPalette,
    theme: &MacTheme,
) -> El {
    let mut list = col()
        .key("onboarding-component-list")
        .grow(1.0)
        .min_w(268.0)
        .h_full()
        .gap(6.0)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);

    for comp in OnboardingComponent::ALL {
        let selected = s.selected == comp;
        let enabled = s.selection.is_enabled(comp);
        let cc = component_copy(comp, s.locale);

        let switch_el = MacSwitch::new(enabled)
            .key(format!("onboarding-switch-{}", comp.key_slug()))
            .label(format!("{} - {}", comp.brand_name(), cc.subtitle))
            .hide_label()
            .on_toggle(move |st: &mut OnboardingState| {
                st.selection.toggle(comp);
                st.select_component(comp);
            })
            .build(theme);

        let accent_bar = el()
            .w(3.0)
            .h(22.0)
            .radius(1.5)
            .fill(if selected {
                p.accent
            } else {
                Color::TRANSPARENT
            })
            .a11y_hidden();

        let card = row()
            .key(format!("onboarding-row-{}", comp.key_slug()))
            .role("button")
            .label(format!("{} - {}", comp.brand_name(), cc.subtitle))
            .w_full()
            .h(48.0)
            .pl(8.0)
            .pr(12.0)
            .gap(9.0)
            .center_y()
            .radius(11.0)
            .continuous_corners()
            .fill(if selected {
                p.accent.alpha(if s.dark { 0.20 } else { 0.14 })
            } else {
                p.well
            })
            .border(
                1.0,
                if selected {
                    p.accent.alpha(0.68)
                } else {
                    p.border
                },
            )
            .hover(if selected {
                p.accent.alpha(if s.dark { 0.24 } else { 0.18 })
            } else {
                p.hover
            })
            .hit()
            .on_press(move |st: &mut OnboardingState| {
                st.select_component(comp);
            })
            .child(accent_bar)
            .child(
                col()
                    .grow(1.0)
                    .gap(1.0)
                    .child(
                        text(comp.brand_name())
                            .font(TextStyle::new(13.0, 640.0))
                            .color(if enabled { p.primary } else { p.muted }),
                    )
                    .child(
                        text(cc.subtitle)
                            .truncate()
                            .max_w(196.0)
                            .font(TextStyle::new(11.0, 480.0))
                            .color(if enabled { p.secondary } else { p.muted }),
                    ),
            )
            .child(switch_el);

        list = list.child(card);
    }

    list
}

fn build_preview_panel(s: &OnboardingState, p: &OnboardingPalette) -> El {
    let wc = window_copy(s.locale);
    let comp = s.selected;
    let cc = component_copy(comp, s.locale);

    let frame_bg = if s.dark {
        Color::p3(0.08, 0.09, 0.11)
    } else {
        Color::p3(0.93, 0.94, 0.96)
    };

    let preview_inner = if let Some(px) = s.current_preview_pixels() {
        el().key(format!("onboarding-preview-img-{}", comp.key_slug()))
            .w_full()
            .h_full()
            .pixels_fit(px, SurfaceFit::Fit)
            .surface_anchor(Align::Center, Align::Center)
    } else {
        el().w_full()
            .h_full()
            .center()
            .child(
                text(wc.loading_preview)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(p.muted),
            )
    };

    let preview_card = el()
        .key(format!("onboarding-preview-frame-{}", comp.key_slug()))
        .size(PREVIEW_W, PREVIEW_H)
        .radius(12.0)
        .continuous_corners()
        .box_shadow(Shadow::core_animation(
            0.0,
            4.0,
            14.0,
            Color::BLACK.alpha(if s.dark { 0.34 } else { 0.12 }),
        ))
        .child(
            el().w_full()
                .h_full()
                .radius(12.0)
                .continuous_corners()
                .clip_rounded(12.0)
                .fill(frame_bg)
                .border(1.0, p.border)
                .child(preview_inner),
        );

    col()
        .key("onboarding-preview-panel")
        .w(PREVIEW_W)
        .h_full()
        .gap(12.0)
        .child(preview_card)
        .child(
            text(cc.summary)
                .w_full()
                .max_w(PREVIEW_W)
                .truncate()
                .font(TextStyle::new(12.0, 500.0))
                .color(p.secondary),
        )
        .child(spacer())
}

fn build_footer(s: &OnboardingState, p: &OnboardingPalette) -> El {
    let wc = window_copy(s.locale);
    let cc = component_copy(s.selected, s.locale);

    let confirm_btn = row()
        .key("onboarding-confirm")
        .role("button")
        .label(wc.start_using)
        .h(32.0)
        .px(18.0)
        .center()
        .radius(9.0)
        .continuous_corners()
        .fill(p.accent)
        .border(1.0, Color::WHITE.alpha(0.24))
        .hover(p.accent.alpha(0.90))
        .hit()
        .on_press(|st: &mut OnboardingState, tx: &mut Tx| {
            st.start_welcome();
            tx.wake_after(std::time::Duration::ZERO);
        })
        .child(
            text(wc.start_using)
                .font(TextStyle::new(12.5, 620.0))
                .color(Color::WHITE),
        );

    row()
        .key("onboarding-footer")
        .w_full()
        .h(36.0)
        .gap(10.0)
        .center_y()
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(icon(&MacIcon::INFO_CIRCLE, 12.0).color(p.muted))
                .child(
                    text(cc.trigger_hint)
                        .truncate()
                        .max_w(600.0)
                        .font(TextStyle::new(11.0, 480.0))
                        .color(p.muted),
                ),
        )
        .child(spacer())
        .child(confirm_btn)
}

/// Declarative Rune view for the first-launch NanoDock component onboarding window.
pub fn onboarding_view(s: &OnboardingState, cx: &mut Cx<OnboardingState>) -> El {
    let theme = MacTheme {
        dark: s.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: s.reduced,
        ..Default::default()
    };
    let p = OnboardingPalette::for_theme(s.dark);
    let colors = files_colors(s.dark, s.reduced);

    let shell = match s.phase {
        OnboardingPhase::Welcome { elapsed } => el()
            .key("onboarding-window")
            .w_full()
            .h_full()
            .radius(WINDOW_CORNER_RADIUS_DIP)
            .continuous_corners()
            .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
            .fill(colors.content_bg)
            .child(build_welcome_view(s, elapsed)),
        OnboardingPhase::Setup => {
            let win_ctrls = build_caption_controls(
                "onboarding",
                WinControlsStyle {
                    locale: s.locale,
                    dark: s.dark,
                    reduce_transparency: s.reduced,
                    window_active: true,
                },
                |_st: &mut OnboardingState, tx: &mut Tx| {
                    tx.minimize();
                },
                |_st: &mut OnboardingState, tx: &mut Tx| {
                    tx.toggle_maximized();
                },
                |st: &mut OnboardingState, tx: &mut Tx| {
                    let sel = st.selection;
                    st.commit_once(sel);
                    tx.close_window();
                },
            );

            let main_columns = row()
                .key("onboarding-main-split")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(16.0)
                .child(build_component_list(s, &p, &theme))
                .child(build_preview_panel(s, &p));

            let body = col()
                .key("onboarding-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(18.0)
                .pt(14.0)
                .pb(12.0)
                .gap(10.0)
                .child(main_columns)
                .child(el().w_full().h(1.0).fill(p.sep))
                .child(build_footer(s, &p));

            el().key("onboarding-window")
                .w_full()
                .h_full()
                .radius(WINDOW_CORNER_RADIUS_DIP)
                .continuous_corners()
                .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
                .fill(colors.content_bg)
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .child(build_titlebar(s, &p, &theme))
                        .child(body),
                )
                .child(pin_top_right_controls("onboarding-caption-pin", win_ctrls))
        }
    };

    window_frame(shell, Vec::new(), &theme)
        .focusable(true)
        .no_focus_ring()
        .on_key_preview(|st: &mut OnboardingState, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Escape => {
                let sel = st.selection;
                st.commit_once(sel);
                tx.close_window();
                true
            }
            Key::Enter if matches!(st.phase, OnboardingPhase::Welcome { .. }) => {
                tx.close_window();
                true
            }
            Key::Up if matches!(st.phase, OnboardingPhase::Setup) => {
                let idx = OnboardingComponent::ALL
                    .iter()
                    .position(|c| *c == st.selected)
                    .unwrap_or(0);
                let next = if idx == 0 {
                    OnboardingComponent::ALL.len() - 1
                } else {
                    idx - 1
                };
                st.select_component(OnboardingComponent::ALL[next]);
                true
            }
            Key::Down if matches!(st.phase, OnboardingPhase::Setup) => {
                let idx = OnboardingComponent::ALL
                    .iter()
                    .position(|c| *c == st.selected)
                    .unwrap_or(0);
                let next = (idx + 1) % OnboardingComponent::ALL.len();
                st.select_component(OnboardingComponent::ALL[next]);
                true
            }
            _ => false,
        })
}
