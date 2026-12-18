//! Luminous blue English cursive-script ("Hello Nano's World") welcome splash shown after
//! clicking "开始使用 NanoDock". Uses Windows built-in calligraphic script typography with
//! progressive write-on reveal, layered sapphire-to-cyan hues, sweeping light sheen, flowing
//! calligraphic underline flourish, and feathered ambient glow.

use rune::{Color, El, Icon, Shadow, TextStyle, Tx, col, el, icon, row, spacer, text};

use super::model::{ONBOARDING_SIZE_DIP, OnboardingState, WELCOME_DURATION_SECS};

static BLUE_RIBBON_FLOURISH: Icon = Icon {
    name: "onboarding-welcome-ribbon",
    view: 420.0,
    body: r##"<path d="M18 214 C104 190, 214 188, 316 206 C362 214, 390 212, 406 200" fill="none" stroke="#38BDF8" stroke-width="5.5" stroke-linecap="round" stroke-opacity="0.34"/><path d="M22 212 C108 191, 216 189, 318 205 C362 212, 388 210, 404 199" fill="none" stroke="#0A84FF" stroke-width="2.8" stroke-linecap="round"/><path d="M126 196 C192 191, 260 195, 322 205" fill="none" stroke="#BAE6FD" stroke-width="1.3" stroke-linecap="round" stroke-opacity="0.88"/>"##,
};

static SPARKLE_STAR: Icon = Icon {
    name: "onboarding-welcome-sparkle",
    view: 24.0,
    body: r##"<path d="M12 1.8 C12.6 8.2, 15.8 11.4, 22.2 12 C15.8 12.6, 12.6 15.8, 12 22.2 C11.4 15.8, 8.2 12.6, 1.8 12 C8.2 11.4, 11.4 8.2, 12 1.8 Z" fill="#38BDF8"/>"##,
};

#[inline]
fn ease_out_cubic(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[inline]
fn ease_in_out(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Renders one cursive word in `Segoe Script` with preserved intra-word ligatures/kerning,
/// subtle sapphire depth glow, staggered bloom, and traveling ice-cyan sheen.
fn build_cursive_word(
    word: &'static str,
    idx: usize,
    base_color: Color,
    elapsed: f32,
    reduce_motion: bool,
    dark: bool,
) -> El {
    let enter = if reduce_motion {
        1.0
    } else {
        let start = 0.08 + idx as f32 * 0.22;
        ease_out_cubic((elapsed - start) / 0.52)
    };
    let y_lift = (1.0 - enter) * 14.0;

    let sheen = if reduce_motion {
        0.16
    } else {
        let center = 0.96 + idx as f32 * 0.24;
        let dist = ((elapsed - center) / 0.28).abs();
        (1.0 - dist.clamp(0.0, 1.0)).powi(2)
    };

    let style = TextStyle::new(56.0, 700.0).family(rune::Family::Named("Segoe Script"));
    let glow_color = Color::p3(0.10, 0.56, 1.0).alpha(if dark { 0.34 } else { 0.20 } * enter);
    let highlight_color = Color::p3(0.70, 0.94, 1.0).alpha((0.14 + 0.68 * sheen) * enter);
    let main_color = base_color.alpha(enter);

    el().h(94.0)
        .pt(y_lift)
        .child(
            // Core cursive word with layered subtle depth & top ice-cyan specular highlight.
            el().child(
                el().absolute(0.0, 2.6)
                    .child(text(word).font(style).color(glow_color)),
            )
            .child(text(word).font(style).color(main_color))
            .child(
                el().absolute(-0.4, -1.0)
                    .child(text(word).font(style).color(highlight_color)),
            ),
        )
}

/// Builds the full-window blue English cursive ("Hello Nano's World") welcome animation view.
pub(super) fn build_welcome_view(s: &OnboardingState, elapsed: f32) -> El {
    let w = ONBOARDING_SIZE_DIP.0;
    let h = ONBOARDING_SIZE_DIP.1;

    let fade_out = if s.reduce_motion {
        1.0
    } else {
        1.0 - ease_in_out((elapsed - (WELCOME_DURATION_SECS - 0.36)) / 0.36)
    };
    let bg_bloom = if s.reduce_motion {
        1.0
    } else {
        ease_out_cubic(elapsed / 0.65)
    };

    let words = [
        ("Hello", Color::p3(0.20, 0.74, 1.00)),
        ("Nano's", Color::p3(0.06, 0.54, 1.00)),
        ("World", Color::p3(0.24, 0.40, 0.98)),
    ];

    let mut word_row = row().center_y().gap(18.0);
    for (i, (word, col_c)) in words.into_iter().enumerate() {
        word_row = word_row.child(build_cursive_word(
            word,
            i,
            col_c,
            elapsed,
            s.reduce_motion,
            s.dark,
        ));
    }

    // Progressive write-on calligraphic clip sweeping smoothly left-to-right.
    let write_reveal = if s.reduce_motion {
        1.0
    } else {
        ease_in_out((elapsed - 0.04) / 1.12)
    };
    let phrase_w = 720.0;
    let revealed_phrase = el()
        .size(phrase_w, 98.0)
        .center()
        .child(
            el().size((phrase_w * write_reveal).max(1.0), 98.0)
                .clip_x()
                .child(el().size(phrase_w, 98.0).center().child(word_row)),
        );

    // Calligraphic sapphire ribbon sweeps cleanly from left to right underneath the script.
    let ribbon_progress = if s.reduce_motion {
        1.0
    } else {
        ease_in_out((elapsed - 0.48) / 0.76)
    };
    let ribbon_w = 420.0;
    let ribbon = el()
        .size(ribbon_w, 28.0)
        .child(
            el().size((ribbon_w * ribbon_progress).max(1.0), 28.0)
                .clip_x()
                .child(
                    el().absolute(0.0, -190.0)
                        .size(ribbon_w, 420.0)
                        .child(icon(&BLUE_RIBBON_FLOURISH, ribbon_w)),
                ),
        );

    let brand_in = if s.reduce_motion {
        1.0
    } else {
        ease_out_cubic((elapsed - 0.80) / 0.48)
    };
    let brand_sub = text("N A N O D O C K")
        .font(TextStyle::new(12.5, 650.0))
        .color(Color::p3(0.22, 0.66, 1.0).alpha(0.84 * brand_in));

    let sparkle_a = if s.reduce_motion {
        0.85
    } else {
        ease_out_cubic((elapsed - 0.56) / 0.45) * (0.72 + 0.28 * (elapsed * 5.0).sin())
    };
    let sparkle_b = if s.reduce_motion {
        0.75
    } else {
        ease_out_cubic((elapsed - 0.74) / 0.45) * (0.72 + 0.28 * (elapsed * 5.0 + 1.8).sin())
    };

    let mut stage = el()
        .key("onboarding-welcome-stage")
        .w_full()
        .h_full()
        .opacity(fade_out)
        .hit()
        .on_press(|_st: &mut OnboardingState, tx: &mut Tx| {
            tx.close_window();
        });

    if !s.reduced {
        let glow_alpha = if s.dark { 0.26 } else { 0.16 } * bg_bloom;
        stage = stage.child(
            el().absolute(w * 0.5 - 240.0, h * 0.5 - 48.0)
                .size(480.0, 96.0)
                .radius(48.0)
                .fill(Color::p3(0.10, 0.56, 1.0).alpha(glow_alpha * 0.16))
                .box_shadow(Shadow::core_animation(
                    0.0,
                    0.0,
                    104.0,
                    Color::p3(0.08, 0.54, 1.0).alpha(glow_alpha),
                )),
        );
    }

    let center_block = col()
        .w_full()
        .h_full()
        .center()
        .child(spacer())
        .child(
            el().size(740.0, 140.0)
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .center()
                        .gap(0.0)
                        .child(revealed_phrase)
                        .child(ribbon),
                )
                .child(
                    el().absolute(38.0, 8.0)
                        .opacity(sparkle_a)
                        .child(icon(&SPARKLE_STAR, 18.0)),
                )
                .child(
                    el().absolute(688.0, 14.0)
                        .opacity(sparkle_b)
                        .child(icon(&SPARKLE_STAR, 13.0)),
                )
                .child(
                    el().absolute(664.0, 96.0)
                        .opacity(sparkle_a * 0.8)
                        .child(icon(&SPARKLE_STAR, 10.0)),
                ),
        )
        .child(el().h(10.0))
        .child(brand_sub)
        .child(spacer());

    stage.child(center_block)
}
