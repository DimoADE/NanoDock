//! Bridges `ShellRuntime` OS telemetry & allowlisted actions with `shell-widgets` sandbox.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use shell_widgets::{
    BatteryDeviceTelemetry, HostAction, HostTelemetrySnapshot, WidgetLocale, format_date_label,
    format_weekday_label, is_allowed_deep_link, localize_city_name, sanitize_clipboard_summary,
};
use shell_win32::{
    FastTelemetrySample, MediaStatus, SystemStatus, clipboard_sequence_number,
    local_timezone_city_label, open_path_safely, sample_fast_cpu_memory_battery,
    try_read_clipboard_text_preview,
};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub use crate::os_services::throughput::sample_physical_network_kbps;
use crate::os_services::{BluetoothDeviceEntry, MediaPlaybackSnapshot};
use crate::state::ShellRuntime;

const MAX_CPU_HISTORY_LEN: usize = 16;

/// Classifies a Bluetooth peripheral display name into a widget icon category (`airpods`,
/// `watch`, `trackpad`, `iphone`).
pub fn classify_bt_peripheral_kind(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("watch") || lower.contains("band") || name.contains("手表") || name.contains("手环")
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
        || lower.contains("deathadder")
        || lower.contains("viper")
        || name.contains("鼠标")
        || name.contains("键盘")
        || name.contains("触控板")
    {
        "trackpad"
    } else {
        "airpods"
    }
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
    pub bt_connected: Vec<BluetoothDeviceEntry>,
    pub sys: SystemStatus,
    pub media_rt: MediaPlaybackSnapshot,
    pub media_fallback: MediaStatus,
    pub locale: shell_ui::UiLocale,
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
    runtime: &ShellRuntime,
    cached_hw_clip: Option<(u32, &str)>,
) -> OsTelemetrySample {
    // SAFETY: `GetLocalTime` writes into stack-allocated `SYSTEMTIME`.
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    let hardware = runtime.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner())
        .settings().preferences.hardware;
    let (fast, (net_down_kbps, net_up_kbps)) = if hardware {
        (sample_fast_cpu_memory_battery(), sample_physical_network_kbps())
    } else {
        (FastTelemetrySample::default(), (0, 0))
    };
    let bt_connected: Vec<BluetoothDeviceEntry> = {
        let guard = runtime
            .telemetry.last_bluetooth_devices
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(guard.paired.len().min(3));
        for d in guard
            .paired
            .iter()
            .filter(|d| d.connected && !d.name.trim().is_empty())
            .take(3)
        {
            out.push(BluetoothDeviceEntry {
                id: String::new(),
                name: d.name.clone(),
                connected: true,
                container_id: None,
                battery_percent: d.battery_percent,
            });
        }
        out
    };
    let sys = {
        let guard = runtime
            .telemetry.last_system_status
            .read()
            .unwrap_or_else(|e| e.into_inner());
        SystemStatus {
            battery_percent: guard.battery_percent,
            is_charging: guard.is_charging,
            has_battery: guard.has_battery,
            volume_percent: guard.volume_percent,
            is_muted: guard.is_muted,
            memory_load_percent: if hardware { guard.memory_load_percent } else { 0 },
            memory_used_mb: if hardware { guard.memory_used_mb } else { 0 },
            memory_total_mb: if hardware { guard.memory_total_mb } else { 0 },
            cpu_usage_percent: if hardware { guard.cpu_usage_percent } else { Some(0.0) },
            formatted_datetime: String::new(),
        }
    };
    let media_rt = {
        let guard = runtime
            .telemetry.last_media_playback
            .read()
            .unwrap_or_else(|e| e.into_inner());
        MediaPlaybackSnapshot {
            active: guard.active,
            is_playing: guard.is_playing,
            title: guard.title.clone(),
            artist: guard.artist.clone(),
            album: guard.album.clone(),
            app_id: String::new(),
            can_prev: guard.can_prev,
            can_next: guard.can_next,
            can_toggle: guard.can_toggle,
            position_ms: guard.position_ms,
            duration_ms: guard.duration_ms,
            timeline_updated_unix_ms: guard.timeline_updated_unix_ms,
            thumbnail_rgba: None,
        }
    };
    let media_fallback =
        if media_rt.active && !media_rt.title.is_empty() && !media_rt.artist.is_empty() {
            MediaStatus::default()
        } else {
            runtime
                .telemetry.last_media_status
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        };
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
        media_rt,
        media_fallback,
        locale: runtime.locale(),
        desktop_focused: runtime.active_foreground_hwnd.load(Ordering::Acquire) == 0,
        unix_secs,
        hw_clip_seq,
        sanitized_clip,
        dark: runtime.effective_dark_theme(),
        reduce_transparency: runtime.effective_reduce_transparency(),
        reduce_motion: runtime.effective_reduce_motion(),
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
    wloc: WidgetLocale,
    fast: &FastTelemetrySample,
    sys: &SystemStatus,
    bt_connected: Vec<BluetoothDeviceEntry>,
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
            name: match wloc {
                WidgetLocale::ZhCn => "本机电池",
                WidgetLocale::ZhTw | WidgetLocale::ZhHk => "本機電池",
                WidgetLocale::EnUs => "Battery",
            }
            .to_string(),
            kind: "laptop".to_string(),
            percent: bat_pct,
            charging: bat_charging,
        });
    } else {
        batteries.push(BatteryDeviceTelemetry {
            name: match wloc {
                WidgetLocale::ZhCn => "工作站电源",
                WidgetLocale::ZhTw | WidgetLocale::ZhHk => "工作站電源",
                WidgetLocale::EnUs => "AC Power",
            }
            .to_string(),
            kind: "laptop".to_string(),
            percent: 100,
            charging: true,
        });
    }
    for bt in bt_connected {
        let kind = classify_bt_peripheral_kind(&bt.name).to_string();
        batteries.push(BatteryDeviceTelemetry {
            name: bt.name,
            kind,
            percent: bt.battery_percent.unwrap_or(100).min(100),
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
    let wloc = WidgetLocale::from_tag(sample.locale.code());
    let weekday_label = format_weekday_label(wloc, sample.weekday_sun0);
    let date_label = format_date_label(wloc, sample.month, sample.day);

    if sample.sanitized_clip != *last_clip {
        last_clip.clone_from(&sample.sanitized_clip);
        *clipboard_seq = clipboard_seq.wrapping_add(1);
    }

    let fast = sample.fast;
    let sys = sample.sys;
    let media_rt = sample.media_rt;
    let media_fallback = sample.media_fallback;
    let batteries = collect_battery_telemetry(wloc, &fast, &sys, sample.bt_connected);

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
        media_title: if !media_rt.title.is_empty() {
            media_rt.title
        } else {
            media_fallback.title
        },
        media_artist: if !media_rt.artist.is_empty() {
            media_rt.artist
        } else {
            media_fallback.artist
        },
        media_album: media_rt.album,
        media_playing: if media_rt.active {
            media_rt.is_playing
        } else {
            media_fallback.is_playing
        },
        media_progress_01: 0.35,
        clipboard_char_count: sample.sanitized_clip.chars().count(),
        clipboard_preview: sample.sanitized_clip,
        clipboard_mime: if last_clip.is_empty() {
            "empty".to_string()
        } else {
            "text/plain".to_string()
        },
        clipboard_seq: *clipboard_seq,
        desktop_focused: sample.desktop_focused,
        location_name: localize_city_name(local_timezone_city_label(), wloc),
        dark_mode: sample.dark,
        reduce_transparency: sample.reduce_transparency,
    }
}

/// Builds a fresh immutable [`HostTelemetrySnapshot`] from `runtime`, local system clock,
/// real kernel32 CPU/RAM/battery samples, and sanitized read-only clipboard preview (`<= 256` chars).
pub fn build_telemetry_snapshot(
    runtime: &ShellRuntime,
    clipboard_seq: &mut u64,
    last_clip: &mut String,
    cpu_history: &mut Vec<u8>,
) -> HostTelemetrySnapshot {
    let sample = sample_os_telemetry_background(runtime, None);
    assemble_telemetry_snapshot(sample, clipboard_seq, last_clip, cpu_history)
}

/// Dispatches an allowlisted non-admin [`HostAction`] produced by a sandboxed widget callback.
pub fn dispatch_host_action(action: HostAction, runtime: &Arc<ShellRuntime>) {
    match action {
        HostAction::SetVolumePercent(pct) => {
            let scalar = f32::from(pct.min(100)) / 100.0;
            runtime.apply_user_volume_input(scalar, true);
        }
        HostAction::ToggleMute => {
            let _ = runtime.apply_user_mute_toggle();
        }
        HostAction::MediaPlayPause => runtime.media_toggle_play_pause(),
        HostAction::MediaNext => runtime.media_skip_next(),
        HostAction::MediaPrev => runtime.media_skip_previous(),
        HostAction::OpenAllowedUri(uri) => {
            if is_allowed_deep_link(&uri) {
                let path = Path::new(&uri);
                if path.is_dir() && runtime.files_preferences().enabled {
                    runtime.open_files(Some(path.to_path_buf()));
                } else {
                    std::thread::spawn(move || {
                        if let Err(err) = open_path_safely(Path::new(&uri)) {
                            eprintln!("[shell-app] widget OpenAllowedUri('{uri}') failed: {err}");
                        }
                    });
                }
            }
        }
    }
}
