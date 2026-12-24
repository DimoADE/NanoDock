//! Shared pure-Rust human-readable byte size and relative time formatting helpers.

const KIB: f64 = 1024.0;
const MIB: f64 = KIB * 1024.0;
const GIB: f64 = MIB * 1024.0;
const TIB: f64 = GIB * 1024.0;
const PIB: f64 = TIB * 1024.0;

/// Supported display locales for relative time formatting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RelativeTimeLocale {
    /// Simplified Chinese (`zh-CN`).
    ZhCn,
    /// Traditional Chinese — Taiwan (`zh-TW`).
    ZhTw,
    /// Traditional Chinese — Hong Kong (`zh-HK`).
    ZhHk,
    /// English (`en-US`).
    #[default]
    EnUs,
}

impl RelativeTimeLocale {
    /// Parses a BCP 47 locale tag or legacy short code (`"zh-CN"`, `"zh-TW"`, `"zh-HK"`, `"en"`).
    /// Unrecognized tags fall back to [`Self::EnUs`].
    #[must_use]
    pub fn from_bcp47(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.starts_with("zh") {
            if lower.contains("hk") || lower.contains("mo") {
                Self::ZhHk
            } else if lower.contains("tw") || lower.contains("hant") || lower.contains("cht") {
                Self::ZhTw
            } else {
                Self::ZhCn
            }
        } else {
            Self::EnUs
        }
    }
}

/// Formats a byte count into clean human-readable binary units (`B`, `KB`, `MB`, `GB`, `TB`, `PB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    let v = bytes as f64;
    if v >= PIB {
        format!("{:.2} PB", v / PIB)
    } else if v >= TIB {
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
        if v >= 100.0 * KIB {
            format!("{:.0} KB", v / KIB)
        } else {
            format!("{:.1} KB", v / KIB)
        }
    } else {
        format!("{bytes} B")
    }
}

/// Formats a byte throughput rate in bytes/sec into `B/s`, `KB/s`, `MB/s`, or `GB/s`.
#[must_use]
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

/// Formats an elapsed duration in seconds into a concise localized relative-time label
/// (e.g. `"Just now"`, `"5m ago"`, `"3 小时前"`, `"2 天前"`).
#[must_use]
pub fn format_relative_seconds(elapsed_secs: u64, locale: RelativeTimeLocale) -> String {
    const MIN: u64 = 60;
    const HOUR: u64 = 3_600;
    const DAY: u64 = 86_400;
    const MONTH: u64 = DAY * 30;
    const YEAR: u64 = DAY * 365;

    match locale {
        RelativeTimeLocale::ZhCn => {
            if elapsed_secs < MIN {
                "刚刚".to_owned()
            } else if elapsed_secs < HOUR {
                format!("{} 分钟前", elapsed_secs / MIN)
            } else if elapsed_secs < DAY {
                format!("{} 小时前", elapsed_secs / HOUR)
            } else if elapsed_secs < MONTH {
                format!("{} 天前", elapsed_secs / DAY)
            } else if elapsed_secs < YEAR {
                format!("{} 个月前", (elapsed_secs / MONTH).max(1))
            } else {
                format!("{} 年前", (elapsed_secs / YEAR).max(1))
            }
        }
        RelativeTimeLocale::ZhTw | RelativeTimeLocale::ZhHk => {
            if elapsed_secs < MIN {
                "剛剛".to_owned()
            } else if elapsed_secs < HOUR {
                format!("{} 分鐘前", elapsed_secs / MIN)
            } else if elapsed_secs < DAY {
                format!("{} 小時前", elapsed_secs / HOUR)
            } else if elapsed_secs < MONTH {
                format!("{} 天前", elapsed_secs / DAY)
            } else if elapsed_secs < YEAR {
                format!("{} 個月前", (elapsed_secs / MONTH).max(1))
            } else {
                format!("{} 年前", (elapsed_secs / YEAR).max(1))
            }
        }
        RelativeTimeLocale::EnUs => {
            if elapsed_secs < MIN {
                "Just now".to_owned()
            } else if elapsed_secs < HOUR {
                format!("{}m ago", elapsed_secs / MIN)
            } else if elapsed_secs < DAY {
                format!("{}h ago", elapsed_secs / HOUR)
            } else if elapsed_secs < MONTH {
                format!("{}d ago", elapsed_secs / DAY)
            } else if elapsed_secs < YEAR {
                format!("{}mo ago", (elapsed_secs / MONTH).max(1))
            } else {
                format!("{}y ago", (elapsed_secs / YEAR).max(1))
            }
        }
    }
}

/// Formats a Unix epoch timestamp (`timestamp_unix_secs`) relative to `now_unix_secs`.
///
/// Returns an empty string when `timestamp_unix_secs == 0`. Future timestamps clamp to `0`
/// elapsed seconds (`"Just now"` / `"刚刚"` / `"剛剛"`).
#[must_use]
pub fn format_relative_time(
    timestamp_unix_secs: u64,
    now_unix_secs: u64,
    locale: RelativeTimeLocale,
) -> String {
    if timestamp_unix_secs == 0 {
        return String::new();
    }
    let delta = now_unix_secs.saturating_sub(timestamp_unix_secs);
    format_relative_seconds(delta, locale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_covers_all_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(120 * 1024), "120 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
        assert_eq!(format_bytes(256 * 1024 * 1024), "256 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(format_bytes(2_500 * 1024 * 1024), "2.44 GB");
        assert_eq!(format_bytes(1024u64.pow(4)), "1.00 TB");
        assert_eq!(format_bytes(1024u64.pow(5)), "1.00 PB");
    }

    #[test]
    fn format_rate_bps_covers_zero_and_scales() {
        assert_eq!(format_rate_bps(0), "0 B/s");
        assert_eq!(format_rate_bps(900), "900 B/s");
        assert_eq!(format_rate_bps(2048), "2.0 KB/s");
        assert_eq!(format_rate_bps(5 * 1024 * 1024), "5.0 MB/s");
        assert_eq!(format_rate_bps(2 * 1024 * 1024 * 1024), "2.00 GB/s");
    }

    #[test]
    fn format_relative_time_handles_locales_and_boundaries() {
        let now = 1_800_000_000u64;
        assert_eq!(format_relative_time(0, now, RelativeTimeLocale::EnUs), "");
        assert_eq!(
            format_relative_time(now + 100, now, RelativeTimeLocale::EnUs),
            "Just now"
        );
        assert_eq!(
            format_relative_time(now - 59, now, RelativeTimeLocale::ZhCn),
            "刚刚"
        );
        assert_eq!(
            format_relative_time(now - 59, now, RelativeTimeLocale::ZhTw),
            "剛剛"
        );
        assert_eq!(
            format_relative_time(now - 600, now, RelativeTimeLocale::ZhCn),
            "10 分钟前"
        );
        assert_eq!(
            format_relative_time(now - 600, now, RelativeTimeLocale::ZhHk),
            "10 分鐘前"
        );
        assert_eq!(
            format_relative_time(now - 7_200, now, RelativeTimeLocale::EnUs),
            "2h ago"
        );
        assert_eq!(
            format_relative_time(now - 86_400 * 5, now, RelativeTimeLocale::ZhCn),
            "5 天前"
        );
        assert_eq!(
            format_relative_time(now - 86_400 * 90, now, RelativeTimeLocale::ZhTw),
            "3 個月前"
        );
        assert_eq!(
            format_relative_time(now - 86_400 * 400, now, RelativeTimeLocale::EnUs),
            "1y ago"
        );
        assert_eq!(
            format_relative_time(now - 86_400 * 730, now, RelativeTimeLocale::ZhCn),
            "2 年前"
        );
    }

    #[test]
    fn locale_bcp47_parsing_maps_chinese_and_english_variants() {
        assert_eq!(
            RelativeTimeLocale::from_bcp47("zh-CN"),
            RelativeTimeLocale::ZhCn
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("zh"),
            RelativeTimeLocale::ZhCn
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("zh-TW"),
            RelativeTimeLocale::ZhTw
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("zh-Hant"),
            RelativeTimeLocale::ZhTw
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("zh-HK"),
            RelativeTimeLocale::ZhHk
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("en-US"),
            RelativeTimeLocale::EnUs
        );
        assert_eq!(
            RelativeTimeLocale::from_bcp47("ja-JP"),
            RelativeTimeLocale::EnUs
        );
    }
}
