#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Decoupled IM Micro-Alerts, Privacy Indicator, Wireless Peripherals Battery,
//! Input HUD, WPN Fallback Wakeup, and Online Lyrics service crate for NanoIsland.

mod im_classify;
pub mod im_monitor;
pub mod im_win32;
pub mod input_hud;
mod lyrics_providers;
pub mod online_lyrics;
pub mod privacy;
pub mod service;
mod tray_icon_cache;
pub mod wireless;
pub mod wpn_fallback;

#[cfg(test)]
mod tests;

pub use im_monitor::{
    ImMonitor, ImMonitorConfig, ImWindowSample, classify_hwnd_im_app, classify_im_app_id,
    classify_im_window, classify_im_window_with_exe, extract_unread_count_from_title,
    focus_im_app, focus_im_window, focus_window, mask_verification_codes,
};
pub use input_hud::{
    InputHudMonitor, langid_to_ime_label, poll_caps_lock_state, poll_foreground_ime_label,
};
pub use online_lyrics::{
    LyricCandidate, LyricDisplayWindow, LyricLine, LyricsCache, MusicSourceHint,
    OnlineLyricsEngine, ParsedLyrics, TrackQuery, TrackVariantFlags, extract_variant_flags,
    has_local_lrc_file, normalize_track_text, parse_lrc, score_candidate,
};
pub use privacy::{
    CONSENT_STORE_MICROPHONE, CONSENT_STORE_WEBCAM, PrivacyMonitor,
    detect_screen_share_from_windows, find_active_consent_process, is_consent_entry_active,
    parse_consent_subkey_process_name, probe_live_privacy_state, set_default_microphone_mute,
    toggle_default_microphone_mute,
};
pub use service::{SenseService, SenseServiceConfig};
pub use wireless::{
    DEFAULT_LOW_BATTERY_THRESHOLD, DeviceCompatRule, MAX_PINNED_WIRELESS_DEVICES,
    RawWirelessDevice, WirelessMonitor, WirelessMonitorConfig, classify_wireless_device,
    default_compat_rules, discover_win32_bluetooth_devices,
};
pub use wpn_fallback::{
    ToastHandlerLookupFn, WPN_OPERATIONAL_CHANNEL, WPN_TOAST_EVENT_QUERY, WpnToastEventWake,
    lookup_toast_handler_primary_id, register_toast_handler_lookup,
};
