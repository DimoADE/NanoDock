//! Human-readable unit formatting helpers for NanoMonitor telemetry values.

use nano_i18n::UiLocale;

use super::strings::MonitorLabel;

const KIB: f64 = 1024.0;
const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const TIB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;

/// Formats a byte count into clean human units (`B`, `KB`, `MB`, `GB`, `TB`).
pub fn format_bytes(bytes: u64) -> String {
    let v = bytes as f64;
    if v >= TIB {
        format!("{:.2} TB", v / TIB)
    } else if v >= GIB {
        format!("{:.2} GB", v / GIB)
    } else if v >= MIB {
        if v >= 100.0 * MIB {
            format!("{:.0} MB", v / MIB)
        } else {
            format!("{:.1} MB", v / MIB)
        }
    } else if v >= KIB {
        format!("{:.0} KB", v / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats a throughput value in bytes/sec into `B/s`, `KB/s`, `MB/s`, `GB/s`.
pub fn format_rate_bps(bps: u64) -> String {
    if bps == 0 {
        return "0 B/s".to_owned();
    }
    let v = bps as f64;
    if v >= GIB {
        format!("{:.2} GB/s", v / GIB)
    } else if v >= MIB {
        format!("{:.1} MB/s", v / MIB)
    } else if v >= KIB {
        format!("{:.1} KB/s", v / KIB)
    } else {
        format!("{bps} B/s")
    }
}

/// Formats a compact throughput string for narrow sidebar badges (`119 MB/s`, `2.9 MB/s`).
pub(super) fn format_compact_rate_bps(bps: u64) -> String {
    let v = bps as f64;
    if v >= GIB {
        format!("{:.1} GB/s", v / GIB)
    } else if v >= 100.0 * MIB {
        format!("{:.0} MB/s", v / MIB)
    } else if v >= MIB {
        format!("{:.1} MB/s", v / MIB)
    } else if v >= KIB {
        format!("{:.0} KB/s", v / KIB)
    } else {
        format!("{bps} B/s")
    }
}

/// Formats a percentage value safely (guards NaN/Inf and negative values).
pub fn format_percent(pct: f32) -> String {
    let clamped = if pct.is_finite() {
        pct.clamp(0.0, 999.9)
    } else {
        0.0
    };
    if clamped >= 99.95 {
        format!("{:.0}%", clamped)
    } else {
        format!("{:.1}%", clamped)
    }
}

/// Formats an optional temperature in Celsius (`61°C` or `"—"`).
pub(super) fn format_temp_opt(temp: Option<f32>) -> String {
    match temp {
        Some(t) if t.is_finite() && t > 0.0 => format!("{t:.0}°C"),
        _ => "—".to_owned(),
    }
}

/// Formats an optional power reading in Watts (`42 W` or `"—"`).
pub(super) fn format_watts_opt(power: Option<f32>) -> String {
    match power {
        Some(w) if w.is_finite() && w >= 0.0 => format!("{w:.0} W"),
        _ => "—".to_owned(),
    }
}

/// Formats an optional clock frequency in GHz (`4.92 GHz` or `"—"`).
pub(super) fn format_ghz_opt(ghz: Option<f32>) -> String {
    match ghz {
        Some(f) if f.is_finite() && f > 0.0 => format!("{f:.2} GHz"),
        _ => "—".to_owned(),
    }
}

/// Formats a large count with comma grouping (`48,200` / `112K`).
pub(super) fn format_grouped_u64(v: u64) -> String {
    let digits = v.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats an uptime duration in seconds as localized `Xd Xh Xm` or `Xh Xm`.
pub fn format_uptime(secs: u64, locale: UiLocale) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let (d_u, h_u, m_u) = match locale {
        UiLocale::ZhCn => ("天", "小时", "分"),
        UiLocale::ZhTw | UiLocale::ZhHk => ("天", "小時", "分"),
        UiLocale::EnUs => ("d", "h", "m"),
    };
    if days > 0 {
        format!("{days}{d_u} {hours}{h_u} {mins}{m_u}")
    } else if hours > 0 {
        format!("{hours}{h_u} {mins}{m_u}")
    } else {
        format!("{mins}{m_u}")
    }
}

/// Formats the active sampling interval (`0` or `paused` => localized paused label).
pub fn format_sample_interval(interval_ms: u32, paused: bool, locale: UiLocale) -> String {
    if paused || interval_ms == 0 {
        return MonitorLabel::IntervalPaused.text(locale).to_owned();
    }
    match interval_ms {
        500 => "0.5s".to_owned(),
        1000 => "1s".to_owned(),
        2000 => "2s".to_owned(),
        5000 => "5s".to_owned(),
        other if other >= 1000 && other % 1000 == 0 => format!("{}s", other / 1000),
        other => format!("{other} ms"),
    }
}

/// Returns the index (`0..=4`) matching the toolbar interval popup options.
pub const fn interval_option_index(interval_ms: u32, paused: bool) -> usize {
    if paused || interval_ms == 0 {
        return 4;
    }
    match interval_ms {
        0..=750 => 0,
        751..=1500 => 1,
        1501..=3500 => 2,
        _ => 3,
    }
}

/// Maps a popup option index (`0..=4`) to sample interval milliseconds (`0` = paused).
pub const fn interval_ms_for_option(index: usize) -> u32 {
    match index {
        0 => 500,
        1 => 1000,
        2 => 2000,
        3 => 5000,
        _ => 0,
    }
}

/// Human-readable label for a governor rule action slug.
pub fn format_governor_action(action: &str, locale: UiLocale) -> &'static str {
    let lbl = match action {
        "eco_qos" => MonitorLabel::ActionEcoQos,
        "below_normal" => MonitorLabel::ActionBelowNormal,
        "idle" => MonitorLabel::ActionIdle,
        "normal" => MonitorLabel::ActionNormal,
        "high" => MonitorLabel::ActionHigh,
        "affinity_only" => MonitorLabel::ActionAffinityOnly,
        "exempt" => MonitorLabel::ActionExempt,
        _ => MonitorLabel::ActionEcoQos,
    };
    lbl.text(locale)
}
