//! Floating Nano Liquid Glass region screen-recording control bar and transparent click-through
//! live Key/Mouse HUD overlay.

use macos_kit::controls::{ButtonRole, MacButton, MacIconButton};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTextStyleExt};
use rune::{Color, El, Spring, Tx, col, el, icon, row, spacer, text};

use shell_ui::colors::shot_palette;

use super::copy::shot_copy;
use super::state::{
    SHOT_RECORD_COUNTDOWN_PRESETS, SHOT_RECORD_FPS_PRESETS, ShotRecordAudio, ShotRecordFormat,
    ShotRecordHudState, ShotRecordState, build_shot_theme,
};

fn format_elapsed_clock(secs: f32) -> String {
    let total = secs.max(0.0).floor() as u32;
    let mins = total / 60;
    let rem = total % 60;
    format!("{mins:02}:{rem:02}")
}

fn next_audio_source(cur: ShotRecordAudio) -> ShotRecordAudio {
    match cur {
        ShotRecordAudio::None => ShotRecordAudio::System,
        ShotRecordAudio::System => ShotRecordAudio::Mic,
        ShotRecordAudio::Mic => ShotRecordAudio::Both,
        ShotRecordAudio::Both => ShotRecordAudio::None,
    }
}

fn build_record_pill(
    key: &str,
    label: String,
    active: bool,
    disabled: bool,
    pal: shell_ui::colors::ShotPalette,
    on_press: impl Fn(&mut ShotRecordState) + 'static,
) -> El {
    let bg = if active {
        pal.toolbar_active_bg
    } else {
        pal.toolbar_hover_bg
    };
    let fg = if active {
        pal.toolbar_active_fg
    } else {
        pal.text_primary
    };
    let el_btn = row()
        .key(key.to_owned())
        .role("button")
        .label(label.clone())
        .h(24.0)
        .px(8.0)
        .center()
        .radius(12.0)
        .fill(bg)
        .hover(pal.toolbar_hover_bg)
        .hit()
        .token_motion(Spring::NONE)
        .on_press(move |st: &mut ShotRecordState| {
            if !disabled {
                on_press(st);
            }
        })
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption2, true).tabular_nums())
                .color(fg)
                .a11y_hidden(),
        );
    if disabled {
        el_btn.layer_opacity(0.45)
    } else {
        el_btn
    }
}

fn build_record_save_dir_button(
    state: &ShotRecordState,
    pal: shell_ui::colors::ShotPalette,
) -> El {
    let copy = shot_copy(state.locale);
    let save_dir_label = if state.save_dir_display.trim().is_empty() {
        copy.record_save_dir.to_owned()
    } else {
        format!("{}: {}", copy.record_save_dir, state.save_dir_display.trim())
    };
    el().key("shot-rec-save-dir")
        .role("button")
        .label(save_dir_label)
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .fill(pal.toolbar_hover_bg)
        .hover(pal.toolbar_active_bg.alpha(0.24))
        .hit()
        .token_motion(Spring::NONE)
        .on_hover_change(|st: &mut ShotRecordState, inside: bool, _tx: &mut Tx| {
            st.save_dir_hovered = inside;
        })
        .on_press(|st: &mut ShotRecordState| {
            if let Some(cb) = &st.callbacks.on_choose_save_dir {
                cb();
            }
        })
        .child(
            icon(&MacIcon::FOLDER, 13.0)
                .color(pal.text_primary)
                .a11y_hidden(),
        )
}

fn build_record_option_pills(
    state: &ShotRecordState,
    locked: bool,
    pal: shell_ui::colors::ShotPalette,
) -> El {
    let copy = shot_copy(state.locale);
    let fps_val = SHOT_RECORD_FPS_PRESETS[state.fps_idx.min(SHOT_RECORD_FPS_PRESETS.len() - 1)];
    let cd_val = SHOT_RECORD_COUNTDOWN_PRESETS
        [state.countdown_idx.min(SHOT_RECORD_COUNTDOWN_PRESETS.len() - 1)];
    let audio_label = match state.audio {
        ShotRecordAudio::None => copy.record_audio_none,
        ShotRecordAudio::System => copy.record_audio_system,
        ShotRecordAudio::Mic => copy.record_audio_mic,
        ShotRecordAudio::Both => copy.record_audio_both,
    };

    let format_btn = build_record_pill(
        "shot-rec-format",
        match state.format {
            ShotRecordFormat::Mp4 => "MP4".to_owned(),
            ShotRecordFormat::Gif => "GIF".to_owned(),
        },
        false,
        locked,
        pal,
        |st| {
            st.format = match st.format {
                ShotRecordFormat::Mp4 => ShotRecordFormat::Gif,
                ShotRecordFormat::Gif => ShotRecordFormat::Mp4,
            };
            if let Some(cb) = &st.callbacks.on_set_format {
                cb(st.format);
            }
        },
    );

    let fps_btn = build_record_pill(
        "shot-rec-fps",
        format!("{fps_val} FPS"),
        false,
        locked,
        pal,
        |st| {
            st.fps_idx = (st.fps_idx + 1) % SHOT_RECORD_FPS_PRESETS.len();
            if let Some(cb) = &st.callbacks.on_set_fps {
                cb(st.fps_idx);
            }
        },
    );

    let cd_btn = build_record_pill(
        "shot-rec-countdown",
        format!("{cd_val}s"),
        cd_val > 0,
        locked,
        pal,
        |st| {
            st.countdown_idx = (st.countdown_idx + 1) % SHOT_RECORD_COUNTDOWN_PRESETS.len();
            if let Some(cb) = &st.callbacks.on_set_countdown {
                cb(st.countdown_idx);
            }
        },
    );

    let audio_btn = build_record_pill(
        "shot-rec-audio",
        audio_label.to_owned(),
        state.audio != ShotRecordAudio::None,
        locked || state.format == ShotRecordFormat::Gif,
        pal,
        |st| {
            st.audio = next_audio_source(st.audio);
            if let Some(cb) = &st.callbacks.on_set_audio {
                cb(st.audio);
            }
        },
    );

    let cursor_btn = build_record_pill(
        "shot-rec-cursor",
        copy.record_cursor.to_owned(),
        state.include_cursor,
        locked,
        pal,
        |st| {
            st.include_cursor = !st.include_cursor;
            if let Some(cb) = &st.callbacks.on_toggle_cursor {
                cb(st.include_cursor);
            }
        },
    );

    let hud_btn = build_record_pill(
        "shot-rec-hud",
        copy.record_hud.to_owned(),
        state.show_hud,
        locked,
        pal,
        |st| {
            st.show_hud = !st.show_hud;
            if let Some(cb) = &st.callbacks.on_toggle_hud {
                cb(st.show_hud);
            }
        },
    );

    let mut pills = row()
        .gap(5.0)
        .center_y()
        .child(format_btn)
        .child(fps_btn)
        .child(cd_btn)
        .child(audio_btn)
        .child(cursor_btn)
        .child(hud_btn);

    if !locked {
        pills = pills.child(build_record_save_dir_button(state, pal));
    }

    pills
}

fn build_record_hint_pill(
    banner_text: &str,
    is_save_dir_hint: bool,
    pal: shell_ui::colors::ShotPalette,
) -> El {
    row()
        .key("shot-rec-status-pill")
        .h(20.0)
        .px(10.0)
        .gap(4.0)
        .center()
        .radius(10.0)
        .fill(pal.pill_bg)
        .border(1.0, pal.pill_border)
        .child(
            icon(
                if is_save_dir_hint {
                    &MacIcon::FOLDER
                } else {
                    &MacIcon::INFO_CIRCLE
                },
                11.0,
            )
            .color(pal.accent)
            .a11y_hidden(),
        )
        .child(
            text(banner_text.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.pill_fg)
                .truncate(),
        )
}

/// Renders the floating Nano Liquid Glass region screen-recording control capsule.
pub fn shot_record_view(state: &ShotRecordState) -> El {
    let theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let copy = shot_copy(state.locale);
    let locked = state.recording || state.countdown_remaining > 0;

    let dot = el()
        .key("shot-rec-indicator-dot")
        .size(9.0, 9.0)
        .radius(4.5)
        .fill(if state.recording && !state.paused {
            pal.rec_red
        } else {
            pal.text_muted
        })
        .a11y_hidden();

    let status_label = if state.countdown_remaining > 0 {
        format!("{}s", state.countdown_remaining)
    } else if state.recording {
        format_elapsed_clock(state.elapsed_secs)
    } else if state.region_w > 0 && state.region_h > 0 {
        format!("{} × {}", state.region_w, state.region_h)
    } else {
        copy.record_title.to_owned()
    };

    let primary_btn = MacButton::new(if state.recording {
        copy.record_stop
    } else if state.countdown_remaining > 0 {
        copy.action_cancel
    } else {
        copy.record_start
    })
    .key("shot-rec-start-stop")
    .role(if locked {
        ButtonRole::Destructive
    } else {
        ButtonRole::Prominent
    })
    .icon(&MacIcon::RECORD_CIRCLE)
    .size(ControlSize::Small)
    .on_press(|st: &mut ShotRecordState| {
        if let Some(cb) = &st.callbacks.on_start_or_stop {
            cb();
        }
    })
    .build(&theme);

    let close_btn = MacIconButton::new(&MacIcon::XMARK)
        .key("shot-rec-cancel")
        .role(ButtonRole::Borderless)
        .size(ControlSize::Small)
        .circular(true)
        .label(copy.action_cancel)
        .on_press(|st: &mut ShotRecordState| {
            if let Some(cb) = &st.callbacks.on_cancel {
                cb();
            }
        })
        .build(&theme);

    let mut bar = row()
        .key("shot-record-bar")
        .h(44.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(22.0)
        .continuous_corners()
        .motion(Spring::NONE)
        .child(dot)
        .child(
            text(status_label)
                .font(MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums())
                .color(pal.text_primary),
        )
        .child(el().w(1.0).h(16.0).fill(pal.toolbar_divider).a11y_hidden())
        .child(build_record_option_pills(state, locked, pal))
        .child(spacer());

    if state.recording {
        let pause_btn = MacIconButton::new(if state.paused {
            &MacIcon::PLAY
        } else {
            &MacIcon::PAUSE
        })
        .key("shot-rec-pause")
        .role(ButtonRole::Default)
        .size(ControlSize::Small)
        .label(if state.paused {
            copy.record_resume
        } else {
            copy.record_pause
        })
        .on_press(|st: &mut ShotRecordState| {
            st.paused = !st.paused;
            if let Some(cb) = &st.callbacks.on_toggle_pause {
                cb();
            }
        })
        .build(&theme);
        bar = bar.child(pause_btn);
    }

    bar = bar.child(primary_btn).child(close_btn);

    let glass = apply_elevation_shadow_level(
        apply_liquid_glass(bar, GlassTier::Popover, &theme),
        &theme,
        ShadowElevation::MenuPopover,
    );

    let hint_text = if !state.status_text.is_empty() {
        Some(state.status_text.as_str())
    } else if !locked && state.save_dir_hovered && !state.save_dir_display.trim().is_empty() {
        Some(state.save_dir_display.trim())
    } else {
        None
    };

    let hint_slot = if let Some(banner_text) = hint_text {
        build_record_hint_pill(banner_text, state.status_text.is_empty(), pal)
    } else {
        el().h(20.0).a11y_hidden()
    };

    col()
        .key("shot-record-root")
        .gap(4.0)
        .center()
        .child(glass)
        .child(hint_slot)
}

/// Renders the transparent click-through live Key/Mouse HUD overlay during region recording.
pub fn shot_record_hud_view(state: &ShotRecordHudState) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let w = state.width_dip.max(120.0);
    let h = state.height_dip.max(80.0);

    let mut root = el()
        .key("shot-record-hud-root")
        .size(w, h)
        .fill(Color::TRANSPARENT)
        .motion(Spring::NONE)
        .a11y_hidden();

    for (idx, ripple) in state.ripples.iter().enumerate() {
        let p = ripple.progress.clamp(0.0, 1.0);
        let radius = 10.0 + p * 26.0;
        let alpha = (1.0 - p).clamp(0.0, 1.0);
        let ring_color = if ripple.is_right {
            pal.hud_ripple_right.alpha(alpha)
        } else {
            pal.hud_ripple_left.alpha(alpha)
        };
        root = root.child(
            el().key(format!("shot-hud-ripple-{idx}"))
                .absolute(ripple.x_dip - radius, ripple.y_dip - radius)
                .size(radius * 2.0, radius * 2.0)
                .radius(radius)
                .border(2.0, ring_color),
        );
    }

    if !state.key_badges.is_empty() {
        let mut tray = row()
            .key("shot-hud-keycaps")
            .gap(6.0)
            .center_y();
        for (idx, cap) in state.key_badges.iter().take(6).enumerate() {
            tray = tray.child(
                row()
                    .key(format!("shot-hud-key-{idx}"))
                    .h(28.0)
                    .px(10.0)
                    .center()
                    .radius(8.0)
                    .continuous_corners()
                    .fill(pal.hud_keycap_bg)
                    .border(1.0, pal.hud_keycap_border)
                    .child(
                        text(cap.clone())
                            .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                            .color(pal.hud_keycap_fg),
                    ),
            );
        }
        root = root.child(
            row()
                .pin(None, Some(0.0), Some(14.0), Some(0.0))
                .justify_center()
                .child(tray),
        );
    }

    root
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rune::{Env, Runtime};

    use super::*;
    use crate::ui::ShotRecordCallbacks;

    #[test]
    fn record_bar_idle_save_dir_button_hovers_and_dispatches_picker_callback() {
        let picks = Arc::new(AtomicUsize::new(0));
        let p = Arc::clone(&picks);
        let st = ShotRecordState {
            recording: false,
            region_w: 1280,
            region_h: 720,
            save_dir_display: r"D:\Videos\NanoShot".to_owned(),
            callbacks: ShotRecordCallbacks {
                on_choose_save_dir: Some(Arc::new(move || {
                    p.fetch_add(1, Ordering::SeqCst);
                })),
                ..ShotRecordCallbacks::default()
            },
            ..ShotRecordState::default()
        };
        let mut rt = Runtime::new(
            st,
            |s, _| el().w(680.0).h(74.0).center().child(shot_record_view(s)),
            (680.0, 74.0),
            Env::new(true, 1.5),
        );
        rt.frame(0.0);
        let btn = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("shot-rec-save-dir"))
            .expect("idle record bar should render folder picker button");
        let cx = btn.rect[0] + btn.rect[2] * 0.5;
        let cy = btn.rect[1] + btn.rect[3] * 0.5;
        rt.pointer_move(cx, cy);
        rt.frame(0.016);
        assert!(rt.state.save_dir_hovered);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("shot-rec-status-pill"))
        );
        rt.pointer_down(cx, cy);
        rt.frame(0.016);
        rt.pointer_up(cx, cy);
        rt.frame(0.016);
        assert_eq!(picks.load(Ordering::SeqCst), 1);
    }
}
