//! Borderless, containerless luminous blue cursive-script ("Hello Nano's World") welcome
//! splash floating directly at screen center over a soft light-blue misty atmospheric cloud.

use std::sync::OnceLock;

use rune::{Color, El, Icon, Pixels, SurfaceFit, TextStyle, Tx, col, el, icon, row, spacer, text};

use super::model::{ONBOARDING_SIZE_DIP, OnboardingState, WELCOME_DURATION_SECS};

static BLUE_RIBBON_FLOURISH: Icon = Icon {
    name: "onboarding-welcome-ribbon",
    view: 420.0,
    body: r##"<path d="M18 214 C104 190, 214 188, 316 206 C362 214, 390 212, 406 200" fill="none" stroke="#38BDF8" stroke-width="5.5" stroke-linecap="round" stroke-opacity="0.42"/><path d="M22 212 C108 191, 216 189, 318 205 C362 212, 388 210, 404 199" fill="none" stroke="#0A84FF" stroke-width="2.8" stroke-linecap="round"/><path d="M126 196 C192 191, 260 195, 322 205" fill="none" stroke="#E0F2FE" stroke-width="1.3" stroke-linecap="round" stroke-opacity="0.92"/>"##,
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

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Generates a seamless, edge-free multi-lobe Gaussian light-blue mist texture once.
/// All lobes feather smoothly to exact alpha `0` well before the canvas boundary so there
/// are never any hard shapes, borders, or container outlines.
fn light_blue_mist_pixels() -> &'static Pixels {
    static MIST: OnceLock<Pixels> = OnceLock::new();
    MIST.get_or_init(|| {
        const W: usize = 320;
        const H: usize = 140;
        let mut rgba = vec![0u8; W * H * 4];

        // Overlapping organic mist lobes: (cx, cy, rx, ry, weight, [r, g, b])
        const LOBES: [(f32, f32, f32, f32, f32, [f32; 3]); 5] = [
            // Broad outer sky-blue atmospheric mist
            (0.50, 0.50, 0.34, 0.30, 0.52, [0.58, 0.85, 1.00]),
            // Left pale baby-blue cloud wisp
            (0.32, 0.46, 0.24, 0.25, 0.42, [0.70, 0.90, 1.00]),
            // Right airy azure cloud wisp
            (0.68, 0.53, 0.25, 0.24, 0.40, [0.52, 0.82, 1.00]),
            // Upper-center soft ice mist
            (0.47, 0.41, 0.22, 0.19, 0.32, [0.80, 0.94, 1.00]),
            // Luminous inner frost-blue core behind "Hello Nano's World"
            (0.50, 0.50, 0.24, 0.17, 0.46, [0.86, 0.96, 1.00]),
        ];

        for y in 0..H {
            let ny = (y as f32 + 0.5) / H as f32;
            let ey = smoothstep(0.0, 0.16, ny) * smoothstep(0.0, 0.16, 1.0 - ny);
            for x in 0..W {
                let nx = (x as f32 + 0.5) / W as f32;
                let ex = smoothstep(0.0, 0.10, nx) * smoothstep(0.0, 0.10, 1.0 - nx);
                let edge_env = ex * ey;

                let mut weight_sum = 0.0f32;
                let mut r_acc = 0.0f32;
                let mut g_acc = 0.0f32;
                let mut b_acc = 0.0f32;
                let mut remain = 1.0f32;

                for &(cx, cy, rx, ry, w, col) in &LOBES {
                    let dx = (nx - cx) / rx;
                    let dy = (ny - cy) / ry;
                    let d2 = dx * dx + dy * dy;
                    let g = (-d2 * 1.45).exp() * w;
                    weight_sum += g;
                    r_acc += col[0] * g;
                    g_acc += col[1] * g;
                    b_acc += col[2] * g;
                    remain *= 1.0 - g.min(0.95);
                }

                let alpha = ((1.0 - remain) * 0.82 * edge_env).clamp(0.0, 1.0);
                let idx = (y * W + x) * 4;
                if weight_sum > 1e-5 && alpha > 1e-4 {
                    let inv = 1.0 / weight_sum;
                    rgba[idx] = ((r_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
                    rgba[idx + 1] = ((g_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
                    rgba[idx + 2] = ((b_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8;
                    rgba[idx + 3] = (alpha * 255.0).round() as u8;
                }
            }
        }
        Pixels::from_rgba(W as u32, H as u32, rgba)
    })
}

/// Renders one cursive word in `Segoe Script` with preserved ligatures/kerning,
/// subtle depth shadow for legibility on any wallpaper, and traveling ice-cyan sheen.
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

    let style = TextStyle::new(58.0, 700.0).family(rune::Family::Named("Segoe Script"));
    let depth_color = Color::p3(0.03, 0.24, 0.68).alpha(if dark { 0.44 } else { 0.28 } * enter);
    let highlight_color = Color::p3(0.86, 0.97, 1.0).alpha((0.18 + 0.62 * sheen) * enter);
    let main_color = base_color.alpha(enter);

    el().h(98.0)
        .pt(y_lift)
        .child(
            el().child(
                el().absolute(0.0, 2.6)
                    .child(text(word).font(style).color(depth_color)),
            )
            .child(text(word).font(style).color(main_color))
            .child(
                el().absolute(-0.4, -1.0)
                    .child(text(word).font(style).color(highlight_color)),
            ),
        )
}

/// Builds the borderless, containerless `Hello Nano's World` welcome splash view.
pub(super) fn build_welcome_view(s: &OnboardingState) -> El {
    let elapsed = s.elapsed;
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
        ease_out_cubic(elapsed / 0.58)
    };

    let words = if s.dark {
        [
            ("Hello", Color::p3(0.10, 0.62, 1.00)),
            ("Nano's", Color::p3(0.04, 0.48, 0.98)),
            ("World", Color::p3(0.16, 0.38, 0.94)),
        ]
    } else {
        [
            ("Hello", Color::p3(0.04, 0.48, 0.95)),
            ("Nano's", Color::p3(0.02, 0.36, 0.90)),
            ("World", Color::p3(0.12, 0.28, 0.86)),
        ]
    };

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
    let phrase_w = 740.0;
    let revealed_phrase = el()
        .size(phrase_w, 102.0)
        .center()
        .child(
            el().size((phrase_w * write_reveal).max(1.0), 102.0)
                .clip_x()
                .child(el().size(phrase_w, 102.0).center().child(word_row)),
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

    let mist_opacity = if s.reduced { 0.80 } else { 0.94 } * bg_bloom;
    let mist_backdrop = el()
        .key("onboarding-welcome-mist")
        .absolute(0.0, 0.0)
        .size(w, h)
        .opacity(mist_opacity)
        .pixels_fit(light_blue_mist_pixels(), SurfaceFit::Fill)
        .a11y_hidden();

    let center_block = col()
        .w_full()
        .h_full()
        .center()
        .child(spacer())
        .child(
            el().size(760.0, 144.0)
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
                    el().absolute(42.0, 8.0)
                        .opacity(sparkle_a)
                        .child(icon(&SPARKLE_STAR, 18.0)),
                )
                .child(
                    el().absolute(704.0, 14.0)
                        .opacity(sparkle_b)
                        .child(icon(&SPARKLE_STAR, 13.0)),
                )
                .child(
                    el().absolute(676.0, 98.0)
                        .opacity(sparkle_a * 0.8)
                        .child(icon(&SPARKLE_STAR, 10.0)),
                ),
        )
        .child(spacer());

    el().key("onboarding-welcome-stage")
        .w_full()
        .h_full()
        .opacity(fade_out)
        .hit()
        .on_press(|st: &mut OnboardingState, tx: &mut Tx| {
            st.finish_once();
            tx.close_window();
        })
        .child(mist_backdrop)
        .child(center_block)
}
