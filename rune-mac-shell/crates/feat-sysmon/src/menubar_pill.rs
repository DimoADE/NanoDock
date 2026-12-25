//! Pure declarative Rune MenuBar CPU/RAM telemetry capsule rendered by
//! [`crate::SysmonFeature`] via [`nano_shell_api::MenuBarClusterProvider`].

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use nano_i18n::UiLocale;
use nano_shell_api::{AppCommand, MenuBarRenderCtx, TelemetrySnapshot, WindowSurfaceKind};
use rune::{Color, El, TextStyle, TxHandler, el, icon, row, text};
use shell_ui::colors::monitor_palette;
use shell_ui::tokens::{MENUBAR_HIGHLIGHT_RADIUS_DIP, MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP};

/// Stable Rune element key for the contributed MenuBar telemetry capsule.
pub const SYSMON_MENUBAR_PILL_KEY: &str = "sysmon-menubar-telemetry-pill";

/// Visibility options controlling which segments appear inside the telemetry capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TelemetryPillOptions {
    pub show_cpu: bool,
    pub show_memory: bool,
    pub click_opens_monitor: bool,
}

/// Renders the compact CPU / RAM telemetry capsule for the top MenuBar across Light, Dark,
/// and Reduce Transparency modes, or returns `None` when no segment is enabled or no sample
/// has been published yet.
#[must_use]
pub fn render_telemetry_pill(
    snapshot: &TelemetrySnapshot,
    options: TelemetryPillOptions,
    ctx: &MenuBarRenderCtx,
) -> Option<El> {
    if !snapshot.is_populated() || (!options.show_cpu && !options.show_memory) {
        return None;
    }

    let dark_text = if ctx.reduce_transparency {
        !ctx.dark
    } else {
        ctx.light_wallpaper_top || !ctx.dark
    };
    let pal = monitor_palette(!dark_text, ctx.reduce_transparency);
    let (pill_fill, pill_hover, pill_press, pill_border, fg_primary, fg_muted) =
        resolve_pill_colors(ctx, dark_text);

    let cpu_pct = clamp_percent_u8(snapshot.cpu_percent);
    let mem_pct = clamp_percent_u8(snapshot.memory_percent);
    let status_dot_color = if cpu_pct >= 85 || mem_pct >= 85 {
        pal.high_load_red
    } else if cpu_pct >= 65 || mem_pct >= 75 {
        pal.cpu_bottleneck_amber
    } else {
        pal.eco_qos_green
    };

    let height = if ctx.height_dip > 6.0 {
        (ctx.height_dip - 6.0).clamp(18.0, MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP)
    } else {
        MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP
    };

    let mut content = row()
        .key(SYSMON_MENUBAR_PILL_KEY)
        .role("button")
        .label(localized_pill_label(ctx.locale, cpu_pct, mem_pct, options))
        .h(height)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
        .continuous_corners()
        .fill(pill_fill)
        .border(1.0, pill_border)
        .hover(pill_hover)
        .press(pill_press)
        .child(
            el().size(5.0, 5.0)
                .radius(2.5)
                .fill(status_dot_color)
                .a11y_hidden(),
        )
        .child(
            icon(&MacIcon::CPU_CHIP, 11.0)
                .color(fg_muted)
                .a11y_hidden(),
        );

    if options.show_cpu {
        content = content.child(
            text(format!("CPU {cpu_pct}%"))
                .key("sysmon-menubar-pill-cpu")
                .font(TextStyle::new(11.0, 580.0).mono().tabular_nums())
                .color(fg_primary),
        );
    }

    if options.show_cpu && options.show_memory {
        content = content.child(
            text("·")
                .font(TextStyle::new(10.5, 500.0))
                .color(fg_muted)
                .a11y_hidden(),
        );
    }

    if options.show_memory {
        content = content.child(
            text(format!("RAM {mem_pct}%"))
                .key("sysmon-menubar-pill-ram")
                .font(TextStyle::new(11.0, 580.0).mono().tabular_nums())
                .color(fg_primary),
        );
    }

    if options.click_opens_monitor {
        let emit_ctx = ctx.clone();
        let target_tab = if options.show_cpu && !options.show_memory {
            "cpu"
        } else if options.show_memory && !options.show_cpu {
            "memory"
        } else {
            "overview"
        };
        content = content.hit().on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Monitor {
                tab: Some(target_tab.to_owned()),
            }));
        }));
    }

    Some(content)
}

fn clamp_percent_u8(val: f32) -> u8 {
    if val.is_finite() {
        val.round().clamp(0.0, 100.0) as u8
    } else {
        0
    }
}

fn resolve_pill_colors(
    ctx: &MenuBarRenderCtx,
    dark_text: bool,
) -> (Color, Color, Color, Color, Color, Color) {
    if ctx.reduce_transparency {
        let pal = monitor_palette(ctx.dark, true);
        if ctx.dark {
            (
                pal.card_fill,
                pal.card_elevated_fill,
                pal.drawer_fill,
                pal.card_border,
                Color::WHITE.alpha(0.96),
                Color::WHITE.alpha(0.76),
            )
        } else {
            (
                pal.card_fill,
                pal.card_elevated_fill,
                pal.modal_surface,
                pal.card_border,
                Color::BLACK.alpha(0.92),
                Color::BLACK.alpha(0.68),
            )
        }
    } else if dark_text {
        (
            Color::BLACK.alpha(0.07),
            Color::BLACK.alpha(0.13),
            Color::BLACK.alpha(0.19),
            Color::BLACK.alpha(0.10),
            Color::BLACK.alpha(0.95),
            Color::BLACK.alpha(0.66),
        )
    } else {
        (
            Color::WHITE.alpha(0.10),
            Color::WHITE.alpha(0.17),
            Color::WHITE.alpha(0.24),
            Color::WHITE.alpha(0.14),
            Color::WHITE.alpha(0.96),
            Color::WHITE.alpha(0.70),
        )
    }
}

fn localized_pill_label(
    locale: UiLocale,
    cpu_pct: u8,
    mem_pct: u8,
    options: TelemetryPillOptions,
) -> String {
    let prefix = match locale {
        UiLocale::ZhCn => "系统监视器遥测",
        UiLocale::ZhTw | UiLocale::ZhHk => "系統監視器遙測",
        UiLocale::EnUs => "NanoMonitor Telemetry",
    };
    match (options.show_cpu, options.show_memory) {
        (true, true) => format!("{prefix}: CPU {cpu_pct}%, RAM {mem_pct}%"),
        (true, false) => format!("{prefix}: CPU {cpu_pct}%"),
        (false, true) => format!("{prefix}: RAM {mem_pct}%"),
        (false, false) => prefix.to_owned(),
    }
}
