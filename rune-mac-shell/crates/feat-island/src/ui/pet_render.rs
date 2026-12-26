//! Pure-vector Rune rendering for the 14-mood compact Nano Pet expression ("灵动表情") and its
//! semantic micro-props (headphones, heart, sparkles, water droplet, IM chat bubble, music note,
//! sleeping `z`, busy indicator, and worried `!`).
//!
//! Zero raster images (`Gate 24` compliant), zero `unsafe`, and zero inline color literals.

use std::time::Duration;

use rune::{Color, El, Spring, el};
use shell_ui::colors::IslandPalette;

use super::host_handlers::{island_main_drag, island_press};
use super::motion_effects::apply_island_pill_press;
use super::pet_face::{PetMood, PetMusicPose};
use super::state::NanoIslandState;

/// Upward crescent smile-eye built from five tightly overlapping round dots (`◠`) so it stays
/// crisp over translucent Liquid Glass surfaces without needing an opaque cutout.
fn render_smile_eye(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    let r = 2.15;
    el().key(key)
        .absolute(cx - 4.1, cy - 3.0)
        .size(8.2, 6.0)
        .motion(Spring::NONE)
        .child(el().absolute(0.0, 2.7).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(1.5, 1.1).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(3.05, 0.35).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(4.6, 1.1).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(6.05, 2.7).size(r, r).radius(r * 0.5).fill(color))
}

/// Downward relaxed sleeping crescent eye (`⌣`) built from five overlapping round dots.
fn render_sleep_eye(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    let r = 2.0;
    el().key(key)
        .absolute(cx - 3.9, cy - 2.4)
        .size(7.8, 4.8)
        .motion(Spring::NONE)
        .child(el().absolute(0.0, 0.3).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(1.4, 1.55).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(2.9, 2.15).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(4.4, 1.55).size(r, r).radius(r * 0.5).fill(color))
        .child(el().absolute(5.8, 0.3).size(r, r).radius(r * 0.5).fill(color))
}

/// Crisp pure-vector 4-point cross sparkle (`+`) used for [`PetMood::Celebrate`],
/// [`PetMood::Wink`], and [`PetMood::Music`] (`Sparkle`).
fn render_sparkle_star(key: &'static str, cx: f32, cy: f32, span: f32, color: Color) -> El {
    let t = 1.3;
    el().key(key)
        .absolute(cx - span * 0.5, cy - span * 0.5)
        .size(span, span)
        .motion(Spring::NONE)
        .child(
            el().absolute(0.0, (span - t) * 0.5)
                .size(span, t)
                .radius(t * 0.5)
                .fill(color),
        )
        .child(
            el().absolute((span - t) * 0.5, 0.0)
                .size(t, span)
                .radius(t * 0.5)
                .fill(color),
        )
}

/// Pure-vector mini pink heart badge for AI Agent completion celebrations.
fn render_heart_badge(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    el().key(key)
        .absolute(cx - 3.6, cy - 3.2)
        .size(7.2, 6.4)
        .motion(Spring::NONE)
        .child(el().absolute(0.2, 0.2).size(3.8, 3.8).radius(1.9).fill(color))
        .child(el().absolute(3.2, 0.2).size(3.8, 3.8).radius(1.9).fill(color))
        .child(el().absolute(1.2, 1.8).size(4.8, 3.2).radius(1.4).fill(color))
        .child(el().absolute(2.2, 3.6).size(2.8, 2.4).radius(1.2).fill(color))
}

/// Pure-vector sky-blue water droplet badge for [`PetMood::Satisfied`] hydration feedback.
fn render_water_drop(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    el().key(key)
        .absolute(cx - 2.6, cy - 3.6)
        .size(5.2, 7.2)
        .motion(Spring::NONE)
        .child(el().absolute(1.6, 0.0).size(2.0, 2.4).radius(1.0).fill(color))
        .child(el().absolute(0.9, 1.3).size(3.4, 3.0).radius(1.5).fill(color))
        .child(el().absolute(0.1, 2.3).size(5.0, 4.8).radius(2.4).fill(color))
}

/// Pure-vector IM chat bubble + tail dot for [`PetMood::NewMessage`] incoming IM alerts.
fn render_message_bubble(
    key: &'static str,
    cx: f32,
    cy: f32,
    color: Color,
    dot_ink: Color,
) -> El {
    el().key(key)
        .absolute(cx - 3.6, cy - 3.2)
        .size(7.4, 6.6)
        .motion(Spring::NONE)
        .child(
            el().absolute(0.0, 0.0)
                .size(7.2, 5.2)
                .radius(2.4)
                .fill(color),
        )
        .child(
            el().absolute(1.2, 4.4)
                .size(2.1, 2.0)
                .radius(1.0)
                .fill(color),
        )
        .child(
            el().absolute(1.7, 2.0)
                .size(1.3, 1.3)
                .radius(0.65)
                .fill(dot_ink),
        )
        .child(
            el().absolute(4.1, 2.0)
                .size(1.3, 1.3)
                .radius(0.65)
                .fill(dot_ink),
        )
}

/// Pure-vector mini eighth-note (`♪`) for [`PetMood::Music`] humming sub-pose.
fn render_music_note(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    el().key(key)
        .absolute(cx - 2.8, cy - 3.8)
        .size(5.6, 7.6)
        .motion(Spring::NONE)
        .child(el().absolute(2.4, 0.4).size(1.3, 5.4).radius(0.65).fill(color))
        .child(el().absolute(2.4, 0.4).size(3.0, 1.5).radius(0.75).fill(color))
        .child(el().absolute(0.2, 4.6).size(3.4, 2.7).radius(1.35).fill(color))
}

/// Pure-vector mini `z` glyph for [`PetMood::Sleeping`].
fn render_sleep_z(key: &'static str, cx: f32, cy: f32, color: Color) -> El {
    let t = 1.25;
    el().key(key)
        .absolute(cx - 2.6, cy - 2.8)
        .size(5.2, 5.6)
        .motion(Spring::NONE)
        .child(el().absolute(0.2, 0.0).size(4.6, t).radius(0.6).fill(color))
        .child(el().absolute(2.7, 1.3).size(1.5, 1.4).radius(0.7).fill(color))
        .child(el().absolute(1.7, 2.3).size(1.5, 1.4).radius(0.7).fill(color))
        .child(el().absolute(0.8, 3.2).size(1.5, 1.3).radius(0.65).fill(color))
        .child(el().absolute(0.2, 4.3).size(4.8, t).radius(0.6).fill(color))
}

/// Appends mood-specific micro-props (headphones, sparkles, heart, water droplet, IM bubble,
/// sleeping `z`, busy dot, or worried `!`) onto `canvas`.
fn attach_mood_props(
    mut canvas: El,
    s: &NanoIslandState,
    palette: &IslandPalette,
    cx: f32,
    cy: f32,
) -> El {
    let pet = &s.fx.pet;
    match pet.mood {
        PetMood::Music => {
            let hp = palette.accent_media;
            canvas = canvas
                .child(
                    el().key("island-pet-hp-l")
                        .absolute(cx - 12.6, cy - 3.6)
                        .size(2.4, 8.0)
                        .radius(1.2)
                        .fill(hp.alpha(0.94))
                        .motion(Spring::NONE),
                )
                .child(
                    el().key("island-pet-hp-r")
                        .absolute(cx + 10.2, cy - 3.6)
                        .size(2.4, 8.0)
                        .radius(1.2)
                        .fill(hp.alpha(0.94))
                        .motion(Spring::NONE),
                )
                .child(
                    el().key("island-pet-hp-band")
                        .absolute(cx - 8.2, cy - 8.4)
                        .size(16.4, 1.8)
                        .radius(0.9)
                        .fill(hp.alpha(0.72))
                        .motion(Spring::NONE),
                );
            match pet.music_pose() {
                PetMusicPose::Hum => {
                    canvas = canvas.child(render_music_note(
                        "island-pet-music-note",
                        cx + 11.0,
                        cy - 7.6,
                        palette.text_primary.alpha(0.92),
                    ));
                }
                PetMusicPose::Sparkle => {
                    canvas = canvas.child(render_sparkle_star(
                        "island-pet-music-sparkle",
                        cx + 10.8,
                        cy - 7.8,
                        4.8,
                        palette.accent_otp,
                    ));
                }
                PetMusicPose::Groove => {}
            }
        }
        PetMood::Celebrate => {
            canvas = canvas
                .child(render_heart_badge(
                    "island-pet-heart",
                    cx + 10.6,
                    cy - 6.6,
                    palette.accent_media,
                ))
                .child(render_sparkle_star(
                    "island-pet-celebrate-star-l",
                    cx - 11.0,
                    cy - 7.0,
                    4.6,
                    palette.accent_ai,
                ));
        }
        PetMood::Wink => {
            canvas = canvas.child(render_sparkle_star(
                "island-pet-wink-star",
                cx + 10.8,
                cy - 7.2,
                5.0,
                palette.accent_otp,
            ));
        }
        PetMood::Satisfied => {
            canvas = canvas.child(render_water_drop(
                "island-pet-water-drop",
                cx + 11.2,
                cy - 5.6,
                palette.accent_health,
            ));
        }
        PetMood::NewMessage => {
            canvas = canvas.child(render_message_bubble(
                "island-pet-im-bubble",
                cx + 10.4,
                cy - 7.0,
                palette.accent_im,
                palette.on_accent,
            ));
        }
        PetMood::Busy => {
            canvas = canvas.child(
                el().key("island-pet-busy-dot")
                    .absolute(cx + 9.8, cy - 7.0)
                    .size(2.8, 2.8)
                    .radius(1.4)
                    .fill(palette.accent_hud)
                    .motion(Spring::NONE),
            );
        }
        PetMood::Sleeping => {
            canvas = canvas.child(render_sleep_z(
                "island-pet-sleep-z",
                cx + 10.4,
                cy - 6.8,
                palette.accent_ai.alpha(0.92),
            ));
        }
        PetMood::Worried => {
            let badge_color = if s.hub.devices.privacy.camera_active {
                palette.accent_danger
            } else {
                palette.accent_warning
            };
            canvas = canvas
                .child(
                    el().key("island-pet-worried-stem")
                        .absolute(cx + 10.4, cy - 7.8)
                        .size(1.8, 4.4)
                        .radius(0.9)
                        .fill(badge_color)
                        .motion(Spring::NONE),
                )
                .child(
                    el().key("island-pet-worried-dot")
                        .absolute(cx + 10.4, cy - 2.3)
                        .size(1.8, 1.8)
                        .radius(0.9)
                        .fill(badge_color)
                        .motion(Spring::NONE),
                );
        }
        _ => {}
    }
    canvas
}

/// Renders the pure-vector animated Nano Pet face (`30 × 24 DIP` horizontal, `32 × 24 DIP`
/// vertical). Clicking pokes the pet to trigger a happy smile (or follow-up playful wink).
pub(crate) fn render_pet_face_slot(
    s: &NanoIslandState,
    label: &'static str,
    palette: &IslandPalette,
    vertical: bool,
) -> El {
    let pet = &s.fx.pet;
    let w = if vertical { 32.0 } else { 30.0 };
    let h = 24.0;
    let cx = w * 0.5;
    let cy = h * 0.5 + pet.bounce_offset_y(s);
    let gx = if s.reduce_motion {
        0.0
    } else {
        pet.gaze_x.value().clamp(-2.5, 2.5)
    };
    let gy = if s.reduce_motion {
        0.0
    } else {
        pet.gaze_y.value().clamp(-1.5, 1.5)
    };
    let open = pet.blink_open_factor(s.reduce_motion);
    let ink = palette.text_primary;

    let mut canvas = el()
        .key(if vertical {
            "island-vpet-canvas"
        } else {
            "island-pet-canvas"
        })
        .size(w, h)
        .motion(Spring::NONE);

    let smile_both = matches!(
        pet.mood,
        PetMood::Happy | PetMood::Satisfied | PetMood::Celebrate
    ) || (pet.mood == PetMood::Music && pet.music_pose() == PetMusicPose::Hum);

    if smile_both {
        canvas = canvas
            .child(render_smile_eye(
                "island-pet-smile-l",
                cx - 5.4 + gx,
                cy - 0.6 + gy,
                ink,
            ))
            .child(render_smile_eye(
                "island-pet-smile-r",
                cx + 5.4 + gx,
                cy - 0.6 + gy,
                ink,
            ));
        if matches!(pet.mood, PetMood::Happy | PetMood::Celebrate) {
            let blush = palette.accent_media.alpha(0.58);
            canvas = canvas
                .child(
                    el().key("island-pet-blush-l")
                        .absolute(cx - 10.6 + gx, cy + 3.4 + gy)
                        .size(4.0, 2.2)
                        .radius(1.1)
                        .fill(blush)
                        .motion(Spring::NONE),
                )
                .child(
                    el().key("island-pet-blush-r")
                        .absolute(cx + 6.6 + gx, cy + 3.4 + gy)
                        .size(4.0, 2.2)
                        .radius(1.1)
                        .fill(blush)
                        .motion(Spring::NONE),
                );
        }
    } else if pet.mood == PetMood::Wink {
        let eye_w = 3.8;
        let lh = pet.left_h.value().clamp(1.6, 10.6);
        let ly = cy + pet.left_dy.value() + gy - lh * 0.5;
        canvas = canvas
            .child(
                el().key("island-pet-eye-l")
                    .absolute(cx - 5.6 + gx - eye_w * 0.5, ly)
                    .size(eye_w, lh)
                    .radius(eye_w * 0.5)
                    .fill(ink)
                    .motion(Spring::NONE),
            )
            .child(render_smile_eye(
                "island-pet-wink-r",
                cx + 5.4 + gx,
                cy - 0.4 + gy,
                ink,
            ));
    } else if pet.mood == PetMood::Sleeping {
        canvas = canvas
            .child(render_sleep_eye(
                "island-pet-sleep-l",
                cx - 5.4,
                cy + 1.4,
                ink.alpha(0.88),
            ))
            .child(render_sleep_eye(
                "island-pet-sleep-r",
                cx + 5.4,
                cy + 1.4,
                ink.alpha(0.88),
            ));
    } else {
        let eye_w = 3.8;
        let lh = (pet.left_h.value() * open).clamp(1.6, 10.6);
        let rh = (pet.right_h.value() * open).clamp(1.6, 10.6);
        let ly = cy + pet.left_dy.value() + gy - lh * 0.5;
        let ry = cy + pet.right_dy.value() + gy - rh * 0.5;
        canvas = canvas
            .child(
                el().key("island-pet-eye-l")
                    .absolute(cx - 5.6 + gx - eye_w * 0.5, ly)
                    .size(eye_w, lh)
                    .radius(eye_w * 0.5)
                    .fill(ink)
                    .motion(Spring::NONE),
            )
            .child(
                el().key("island-pet-eye-r")
                    .absolute(cx + 5.6 + gx - eye_w * 0.5, ry)
                    .size(eye_w, rh)
                    .radius(eye_w * 0.5)
                    .fill(ink)
                    .motion(Spring::NONE),
            );
    }

    canvas = attach_mood_props(canvas, s, palette, cx, cy);

    let chip = el()
        .key(if vertical {
            "island-vslot-pet"
        } else {
            "island-slot-pet"
        })
        .role("button")
        .label(label)
        .size(w, h)
        .radius(8.0)
        .continuous_corners()
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_drag_handler(island_main_drag())
        .on_press(island_press(|state, tx| {
            state.poke_pet_face();
            tx.wake_after(Duration::ZERO);
        }))
        .child(canvas);
    apply_island_pill_press(chip, s)
}
