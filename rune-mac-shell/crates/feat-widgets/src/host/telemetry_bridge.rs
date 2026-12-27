//! Bridges [`WidgetsHostBridge`] OS telemetry & allowlisted actions with `shell-widgets` sandbox.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use nano_i18n::{UiLocale, loc3};
use shell_widgets::{
    BatteryDeviceTelemetry, HostAction, HostTelemetrySnapshot, format_date_label,
    format_weekday_label, is_allowed_deep_link, localize_city_name, sanitize_clipboard_summary,
};
use shell_win32::{
    FastTelemetrySample, SystemStatus, clipboard_sequence_number, copy_text_to_clipboard,
    local_timezone_city_label, open_path_safely, sample_fast_cpu_memory_battery,
    try_read_clipboard_text_preview,
};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::bridge::{WidgetBtDeviceSample, WidgetMediaSample, WidgetsHostBridge};

const MAX_CPU_HISTORY_LEN: usize = 16;

/// Classifies a Bluetooth peripheral display name into a widget icon category (`airpods`,
/// `watch`, `trackpad`, `iphone`).
pub fn classify_bt_peripheral_kind(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("watch")
        || lower.contains("band")
        || name.contains("手表")
        || name.contains("手环")
    {
        "watch"
    } else if lower.contains("iphone")
        || lower.contains("phone")
        || lower.contains("pixel")
        || lower.contains("galaxy")
        || name.contains("手机")
    {
        "iphone"
    } else if lower.contains("mouse")
        || lower.contains("trackpad")
        || lower.contains("mx ")
        || lower.contains("keyboard")
        || lower.contains("keychron")
        || lower.contains("nuphy")
        || lower.contains("hhkb")
        || lower.contains("lofree")
        || lower.contains("akko")
        || lower.contains("royal kludge")
        || lower.contains("k380")
        || lower.contains("k580")
        || lower.contains("k860")
        || lower.contains("g915")
        || lower.contains("deathadder")
        || lower.contains("viper")
        || lower.contains("kbd")
        || name.contains("鼠标")
        || name.contains("键盘")
        || name.contains("鍵盤")
        || name.contains("触控板")
    {
        "trackpad"
    } else {
        "airpods"
    }
}

fn classify_bt_entry_kind(entry: &WidgetBtDeviceSample) -> &'static str {
    let major = (entry.class_of_device >> 8) & 0x1F;
    if major == 0x05 {
        return "trackpad";
    }
    classify_bt_peripheral_kind(&entry.name)
}

/// Lock-free pre-sampled OS telemetry & clipboard payload gathered outside widget controller Mutexes.
pub struct OsTelemetrySample {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday_sun0: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub fast: FastTelemetrySample,
    pub net_down_kbps: u32,
    pub net_up_kbps: u32,
    pub bt_connected: Vec<WidgetBtDeviceSample>,
    pub sys: SystemStatus,
    pub media: WidgetMediaSample,
    pub locale: UiLocale,
    pub desktop_focused: bool,
    pub unix_secs: i64,
    pub hw_clip_seq: u32,
    pub sanitized_clip: String,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
}

/// Samples Win32 clock, CPU/RAM/battery, media, appearance flags, and clipboard OUTSIDE any
/// `DesktopWidgetsController` lock (`OpenClipboard` is skipped completely when sequence is unchanged).
pub fn sample_os_telemetry_background(
    bridge: &dyn WidgetsHostBridge,
    cached_hw_clip: Option<(u32, &str)>,
) -> OsTelemetrySample {
    // SAFETY: `GetLocalTime` writes into stack-allocated `SYSTEMTIME`.
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    let hardware = bridge.hardware_telemetry_enabled();
    let (fast, (net_down_kbps, net_up_kbps)) = if hardware {
        (sample_fast_cpu_memory_battery(), bridge.sample_network_kbps())
    } else {
        (FastTelemetrySample::default(), (0, 0))
    };
    let bt_connected = bridge.connected_bluetooth_devices();
    let mut sys = bridge.cached_system_status();
    if !hardware {
        sys.memory_load_percent = 0;
        sys.memory_used_mb = 0;
        sys.memory_total_mb = 0;
        sys.cpu_usage_percent = Some(0.0);
    }
    let media = bridge.cached_media_sample();
    let hw_clip_seq = clipboard_sequence_number();
    let sanitized_clip = match cached_hw_clip {
        Some((prev_seq, prev_text)) if hw_clip_seq != 0 && prev_seq == hw_clip_seq => {
            prev_text.to_string()
        }
        _ => sanitize_clipboard_summary(&try_read_clipboard_text_preview(300).unwrap_or_default()),
    };
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    OsTelemetrySample {
        year: st.wYear,
        month: st.wMonth.clamp(1, 12) as u8,
        day: st.wDay.clamp(1, 31) as u8,
        weekday_sun0: (st.wDayOfWeek % 7) as u8,
        hour: (st.wHour % 24) as u8,
        minute: (st.wMinute % 60) as u8,
        second: (st.wSecond % 60) as u8,
        fast,
        net_down_kbps,
        net_up_kbps,
        bt_connected,
        sys,
        media,
        locale: bridge.locale(),
        desktop_focused: bridge.active_foreground_hwnd() == 0,
        unix_secs,
        hw_clip_seq,
        sanitized_clip,
        dark: bridge.effective_dark_theme(),
        reduce_transparency: bridge.effective_reduce_transparency(),
        reduce_motion: bridge.effective_reduce_motion(),
    }
}

fn format_hhmm(hour: u8, minute: u8) -> String {
    let mut out = String::with_capacity(5);
    let h = hour.min(99);
    let m = minute.min(99);
    out.push((b'0' + h / 10) as char);
    out.push((b'0' + h % 10) as char);
    out.push(':');
    out.push((b'0' + m / 10) as char);
    out.push((b'0' + m % 10) as char);
    out
}

fn collect_battery_telemetry(
    locale: UiLocale,
    fast: &FastTelemetrySample,
    sys: &SystemStatus,
    bt_connected: Vec<WidgetBtDeviceSample>,
) -> Vec<BatteryDeviceTelemetry> {
    let has_battery = fast.has_battery || sys.has_battery;
    let bat_pct = fast.battery_percent.or(sys.battery_percent).unwrap_or(85);
    let bat_charging = if fast.has_battery {
        fast.is_charging
    } else {
        sys.is_charging
    };
    let mut batteries = Vec::with_capacity(1 + bt_connected.len());
    if has_battery {
        batteries.push(BatteryDeviceTelemetry {
            name: loc3(locale, "本机电池", "本機電池", "Battery").to_string(),
            kind: "laptop".to_string(),
            percent: bat_pct,
            charging: bat_charging,
        });
    } else {
        batteries.push(BatteryDeviceTelemetry {
            name: loc3(locale, "工作站电源", "工作站電源", "AC Power").to_string(),
            kind: "laptop".to_string(),
            percent: 100,
            charging: true,
        });
    }
    for bt in bt_connected {
        let Some(pct) = bt.battery_percent else {
            continue;
        };
        let kind = classify_bt_entry_kind(&bt).to_string();
        batteries.push(BatteryDeviceTelemetry {
            name: bt.name,
            kind,
            percent: pct.min(100),
            charging: false,
        });
    }
    batteries
}

/// Assembles an immutable [`HostTelemetrySnapshot`] purely in-memory from `sample`.
pub fn assemble_telemetry_snapshot(
    sample: OsTelemetrySample,
    clipboard_seq: &mut u64,
    last_clip: &mut String,
    cpu_history: &mut Vec<u8>,
) -> HostTelemetrySnapshot {
    let locale = sample.locale;
    let weekday_label = format_weekday_label(locale, sample.weekday_sun0);
    let date_label = format_date_label(locale, sample.month, sample.day);

    if sample.sanitized_clip != *last_clip {
        last_clip.clone_from(&sample.sanitized_clip);
        *clipboard_seq = clipboard_seq.wrapping_add(1);
    }

    let fast = sample.fast;
    let sys = sample.sys;
    let media = sample.media;
    let batteries = collect_battery_telemetry(locale, &fast, &sys, sample.bt_connected);

    let cpu_percent = fast
        .cpu_usage_percent
        .or(sys.cpu_usage_percent)
        .unwrap_or(8.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    let ram_load = if fast.memory_total_mb > 0 {
        fast.memory_load_percent
    } else {
        sys.memory_load_percent
    };
    let ram_used_mb = if fast.memory_total_mb > 0 {
        fast.memory_used_mb
    } else {
        sys.memory_used_mb
    };
    let ram_total_mb = if fast.memory_total_mb > 0 {
        fast.memory_total_mb
    } else {
        sys.memory_total_mb
    };

    if cpu_history.is_empty() {
        let base = cpu_percent.clamp(2, 95);
        for delta in [-3i16, 2, -1, 4, 1, -2, 0] {
            cpu_history.push((i16::from(base) + delta).clamp(1, 100) as u8);
        }
    }
    cpu_history.push(cpu_percent);
    if cpu_history.len() > MAX_CPU_HISTORY_LEN {
        let overflow = cpu_history.len() - MAX_CPU_HISTORY_LEN;
        cpu_history.drain(0..overflow);
    }

    HostTelemetrySnapshot {
        year: sample.year,
        month: sample.month,
        day: sample.day,
        weekday_sun0: sample.weekday_sun0,
        hour: sample.hour,
        minute: sample.minute,
        second: sample.second,
        date_label,
        weekday_label: weekday_label.to_string(),
        time_label: format_hhmm(sample.hour, sample.minute),
        locale: sample.locale.code().to_string(),
        unix_secs: sample.unix_secs,
        cpu_percent,
        ram_percent: ram_load.min(100) as u8,
        ram_used_gb: (ram_used_mb as f32) / 1024.0,
        ram_total_gb: (ram_total_mb as f32) / 1024.0,
        disk_c_percent: fast.disk_c_percent,
        disk_c_used_gb: fast.disk_c_used_gb,
        disk_c_total_gb: fast.disk_c_total_gb,
        cpu_history: cpu_history.clone(),
        net_down_kbps: sample.net_down_kbps,
        net_up_kbps: sample.net_up_kbps,
        batteries,
        audio_volume_percent: sys.volume_percent.unwrap_or(50),
        audio_muted: sys.is_muted,
        media_title: if !media.title.is_empty() {
            media.title
        } else {
            media.fallback_title
        },
        media_artist: if !media.artist.is_empty() {
            media.artist
        } else {
            media.fallback_artist
        },
        media_album: media.album,
        media_playing: if media.active {
            media.is_playing
        } else {
            media.fallback_playing
        },
        media_progress_01: if (media.active && media.is_playing) || (!media.active && media.fallback_playing) {
            ((sample.unix_secs % 180) as f64 / 180.0).clamp(0.05, 0.98)
        } else {
            0.0
        },
        clipboard_char_count: sample.sanitized_clip.chars().count(),
        clipboard_preview: sample.sanitized_clip,
        clipboard_mime: if last_clip.is_empty() {
            "empty".to_string()
        } else {
            "text/plain".to_string()
        },
        clipboard_seq: *clipboard_seq,
        desktop_focused: sample.desktop_focused,
        location_name: localize_city_name(local_timezone_city_label(), locale),
        dark_mode: sample.dark,
        reduce_transparency: sample.reduce_transparency,
    }
}

/// Builds a fresh immutable [`HostTelemetrySnapshot`] from `bridge`, local system clock,
/// real kernel32 CPU/RAM/battery samples, and sanitized read-only clipboard preview (`<= 256` chars).
pub fn build_telemetry_snapshot(
    bridge: &dyn WidgetsHostBridge,
    clipboard_seq: &mut u64,
    last_clip: &mut String,
    cpu_history: &mut Vec<u8>,
) -> HostTelemetrySnapshot {
    let sample = sample_os_telemetry_background(bridge, None);
    assemble_telemetry_snapshot(sample, clipboard_seq, last_clip, cpu_history)
}

/// Dispatches an allowlisted non-admin [`HostAction`] produced by a sandboxed widget callback.
pub fn dispatch_host_action(action: HostAction, bridge: &dyn WidgetsHostBridge) {
    match action {
        HostAction::SetVolumePercent(pct) => {
            let scalar = f32::from(pct.min(100)) / 100.0;
            bridge.apply_user_volume_input(scalar, true);
        }
        HostAction::ToggleMute => {
            bridge.apply_user_mute_toggle();
        }
        HostAction::MediaPlayPause => bridge.media_toggle_play_pause(),
        HostAction::MediaNext => bridge.media_skip_next(),
        HostAction::MediaPrev => bridge.media_skip_previous(),
        HostAction::OpenAllowedUri(uri) => {
            if is_allowed_deep_link(&uri) {
                let path = Path::new(&uri);
                if path.is_dir() && bridge.files_enabled() {
                    let _ = bridge.open_files(path.to_path_buf());
                } else {
                    std::thread::spawn(move || {
                        if let Err(err) = open_path_safely(Path::new(&uri)) {
                            eprintln!("[feat-widgets] OpenAllowedUri('{uri}') failed: {err}");
                        }
                    });
                }
            }
        }
        HostAction::CopyClipboardText(text) => {
            std::thread::spawn(move || {
                if let Err(err) = copy_text_to_clipboard(&text) {
                    eprintln!("[feat-widgets] CopyClipboardText failed: {err}");
                }
            });
        }
        HostAction::SetWidgetSetting { .. } | HostAction::OpenInlineEditor { .. } => {}
    }
}
