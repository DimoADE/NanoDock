//! Real-time hardware privacy utilization monitor (Camera / Microphone / Screen Capture).
//!
//! Reads Windows `CapabilityAccessManager\ConsentStore\{webcam,microphone}` via safe
//! `windows-registry` (including `NonPackaged` Win32 subkeys) to identify active hardware
//! consumers where `LastUsedTimeStart > 0 && LastUsedTimeStop == 0`, detects active screen
//! sharing / screen recording indicators, emits edge-triggered [`IslandAlertKind::PrivacyWarning`]
//! alerts, and supports quick CoreAudio microphone mute.

use std::ptr;
use std::sync::{Mutex, OnceLock};

use shell_island_core::{IslandAlertBanner, IslandAlertKind, PrivacyIndicatorState};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, S_FALSE, S_OK, TRUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_THREAD_AGNOSTIC,
    RegNotifyChangeKeyValue,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;
use windows_registry::{CURRENT_USER, Key};

/// `HKCU` ConsentStore path for webcam usage telemetry.
pub const CONSENT_STORE_WEBCAM: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";

/// `HKCU` ConsentStore path for microphone usage telemetry.
pub const CONSENT_STORE_MICROPHONE: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

/// Tracks privacy hardware utilization and generates edge-triggered warnings.
#[derive(Debug, Clone, Default)]
pub struct PrivacyMonitor {
    enabled: bool,
    last_state: PrivacyIndicatorState,
    alert_seq: u64,
}

impl PrivacyMonitor {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            last_state: PrivacyIndicatorState::default(),
            alert_seq: 0,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.last_state = PrivacyIndicatorState::default();
        }
    }

    pub fn state(&self) -> &PrivacyIndicatorState {
        &self.last_state
    }

    /// Probes live Windows ConsentStore registry keys and active screen-capture indicators.
    /// Zero OS calls occur when `enabled == false`.
    pub fn poll(&mut self) -> Vec<IslandAlertBanner> {
        if !self.enabled {
            return Vec::new();
        }
        let next = probe_live_privacy_state();
        self.reconcile(next)
    }

    /// Compares `next` against previous state and emits [`IslandAlertKind::PrivacyWarning`]
    /// banners only on `false -> true` activation edges.
    pub fn reconcile(&mut self, next: PrivacyIndicatorState) -> Vec<IslandAlertBanner> {
        if !self.enabled {
            return Vec::new();
        }
        let mut alerts = Vec::new();

        if next.camera_active && !self.last_state.camera_active {
            let proc_name = next
                .camera_process
                .as_deref()
                .unwrap_or("未知应用");
            alerts.push(self.make_warning(
                "camera",
                "摄像头已开启",
                format!("{proc_name} 正在使用摄像头"),
                None,
                None,
            ));
        }

        if next.mic_active && !self.last_state.mic_active {
            let proc_name = next
                .mic_process
                .as_deref()
                .unwrap_or("未知应用");
            alerts.push(self.make_warning(
                "mic",
                "麦克风已开启",
                format!("{proc_name} 正在使用麦克风"),
                Some("静音麦克风".to_owned()),
                Some("mute_mic".to_owned()),
            ));
        }

        if next.screen_share_active && !self.last_state.screen_share_active {
            let proc_name = next
                .screen_share_process
                .as_deref()
                .unwrap_or("未知应用");
            alerts.push(self.make_warning(
                "screen",
                "正在共享/录制屏幕",
                format!("{proc_name} 正在捕获屏幕画面"),
                None,
                None,
            ));
        }

        self.last_state = next;
        alerts
    }

    fn make_warning(
        &mut self,
        tag: &str,
        title: &str,
        body: String,
        action_label: Option<String>,
        action_payload: Option<String>,
    ) -> IslandAlertBanner {
        self.alert_seq = self.alert_seq.saturating_add(1);
        IslandAlertBanner {
            id: format!("privacy:{tag}:{}", self.alert_seq),
            kind: IslandAlertKind::PrivacyWarning,
            title: title.to_owned(),
            body,
            action_label,
            action_payload,
            ttl_secs: 6,
        }
    }
}

/// Returns `true` when a Windows ConsentStore entry is currently actively holding the device.
#[inline]
pub const fn is_consent_entry_active(last_used_start: u64, last_used_stop: u64) -> bool {
    last_used_start > 0 && last_used_stop == 0
}

/// Decodes a ConsentStore subkey name into a clean executable / app name.
///
/// - For `NonPackaged` subkeys, Windows replaces `\` with `#` (e.g.
///   `C:#Program Files#Zoom#bin#Zoom.exe` -> `"Zoom.exe"`).
/// - For packaged MSIX/UWP subkeys (e.g. `Microsoft.WindowsCamera_8wekyb3d8bbwe`),
///   strips the `_<publisherId>` suffix and leading publisher prefix -> `"WindowsCamera"`.
pub fn parse_consent_subkey_process_name(subkey: &str, is_non_packaged: bool) -> Option<String> {
    let trimmed = subkey.trim();
    if trimmed.is_empty() {
        return None;
    }

    if is_non_packaged {
        let decoded = trimmed.replace('#', "\\");
        let file_name = decoded
            .rsplit(['\\', '/'])
            .find(|seg| !seg.is_empty())?
            .trim();
        return (!file_name.is_empty()).then(|| file_name.to_owned());
    }

    // Packaged UWP/MSIX Family Name: `Publisher.AppName_publisherHash`.
    let without_hash = match trimmed.rsplit_once('_') {
        Some((prefix, suffix)) if !prefix.is_empty() && suffix.len() >= 8 => prefix,
        _ => trimmed,
    };
    let short_name = without_hash
        .rsplit('.')
        .next()
        .filter(|seg| !seg.trim().is_empty())
        .unwrap_or(without_hash);
    Some(short_name.trim().to_owned())
}

/// Inspects a batch of visible top-level `(class_name, title)` pairs for active screen-sharing
/// or screen-recording overlays / status bars.
pub fn detect_screen_share_from_windows(windows: &[(String, String)]) -> Option<String> {
    for (class_name, title) in windows {
        let class_low = class_name.trim().to_ascii_lowercase();
        let title_trim = title.trim();
        let title_low = title_trim.to_ascii_lowercase();

        if class_low.contains("zpfloatvideownd")
            || class_low.contains("zoom_share")
            || title_low.contains("you are screen sharing")
            || title_low.contains("zoom screen share")
        {
            return Some("Zoom".to_owned());
        }

        if title_trim.contains("正在共享屏幕")
            || title_trim.contains("屏幕共享中")
            || title_low.contains("sharing control bar")
            || title_low.contains("screen sharing")
        {
            return Some(infer_meeting_app_name(&class_low, title_trim));
        }

        if (title_low.starts_with("obs ") || title_low.contains("obs studio"))
            && (title_low.contains("rec")
                || title_low.contains("live")
                || title_trim.contains("录制")
                || title_trim.contains("推流"))
        {
            return Some("OBS Studio".to_owned());
        }

        if (title_low.contains("snipping tool") || title_trim.contains("截图工具"))
            && (title_low.contains("recording") || title_trim.contains("正在录制"))
        {
            return Some("截图工具".to_owned());
        }

        if (title_low.contains("bandicam") || title_low.contains("sharex") || title_low.contains("loom"))
            && (title_low.contains("recording") || title_low.contains("rec") || title_trim.contains("录制"))
        {
            return Some(
                if title_low.contains("bandicam") {
                    "Bandicam"
                } else if title_low.contains("sharex") {
                    "ShareX"
                } else {
                    "Loom"
                }
                .to_owned(),
            );
        }
    }
    None
}

/// Event-driven Win32 `RegNotifyChangeKeyValue` watcher for a single `ConsentStore` capability
/// subtree (`webcam` or `microphone`). When no registry write has occurred since the previous
/// probe (`WaitForSingleObject(event, 0) == WAIT_TIMEOUT`), returns the cached active process in
/// `< 1 µs` with **0** registry tree scans.
struct ConsentKeyWatch {
    key: Key,
    event: HANDLE,
    armed: bool,
    cached: Option<String>,
}

// SAFETY: Access to `ConsentKeyWatch` is serialized behind a `Mutex` and `REG_NOTIFY_THREAD_AGNOSTIC`
// decouples registry notification lifetime from any single OS thread.
unsafe impl Send for ConsentKeyWatch {}

impl Drop for ConsentKeyWatch {
    fn drop(&mut self) {
        if !self.event.is_invalid() {
            let _ = unsafe { CloseHandle(self.event) };
        }
    }
}

impl ConsentKeyWatch {
    fn open(subkey_path: &str) -> Option<Self> {
        let key = CURRENT_USER.open(subkey_path).ok()?;
        let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
            return None;
        };
        let mut watch = Self {
            key,
            event,
            armed: false,
            cached: None,
        };
        watch.arm();
        watch.cached = find_active_consent_process(CURRENT_USER, subkey_path);
        Some(watch)
    }

    fn arm(&mut self) -> bool {
        let flags =
            REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC;
        let ok = unsafe {
            RegNotifyChangeKeyValue(
                HKEY(self.key.as_raw()),
                true,
                flags,
                Some(self.event),
                true,
            )
        }
        .is_ok();
        self.armed = ok;
        ok
    }

    fn query(&mut self, subkey_path: &str) -> Option<String> {
        if self.armed {
            let wait = unsafe { WaitForSingleObject(self.event, 0) };
            if wait == WAIT_TIMEOUT {
                return self.cached.clone();
            }
            if wait == WAIT_OBJECT_0 {
                // Re-arm BEFORE scanning so concurrent writes during the scan cannot be missed.
                self.arm();
                self.cached = find_active_consent_process(CURRENT_USER, subkey_path);
                return self.cached.clone();
            }
        }
        self.arm();
        self.cached = find_active_consent_process(CURRENT_USER, subkey_path);
        self.cached.clone()
    }
}

struct ConsentWatchPair {
    webcam: Option<ConsentKeyWatch>,
    mic: Option<ConsentKeyWatch>,
}

fn probe_live_consent_cached() -> (Option<String>, Option<String>) {
    static WATCHERS: OnceLock<Mutex<ConsentWatchPair>> = OnceLock::new();
    let lock = WATCHERS.get_or_init(|| {
        Mutex::new(ConsentWatchPair {
            webcam: ConsentKeyWatch::open(CONSENT_STORE_WEBCAM),
            mic: ConsentKeyWatch::open(CONSENT_STORE_MICROPHONE),
        })
    });
    if let Ok(mut pair) = lock.lock() {
        let cam = match pair.webcam.as_mut() {
            Some(w) => w.query(CONSENT_STORE_WEBCAM),
            None => {
                pair.webcam = ConsentKeyWatch::open(CONSENT_STORE_WEBCAM);
                match pair.webcam.as_ref() {
                    Some(w) => w.cached.clone(),
                    None => find_active_consent_process(CURRENT_USER, CONSENT_STORE_WEBCAM),
                }
            }
        };
        let mic = match pair.mic.as_mut() {
            Some(w) => w.query(CONSENT_STORE_MICROPHONE),
            None => {
                pair.mic = ConsentKeyWatch::open(CONSENT_STORE_MICROPHONE);
                match pair.mic.as_ref() {
                    Some(w) => w.cached.clone(),
                    None => find_active_consent_process(CURRENT_USER, CONSENT_STORE_MICROPHONE),
                }
            }
        };
        (cam, mic)
    } else {
        (
            find_active_consent_process(CURRENT_USER, CONSENT_STORE_WEBCAM),
            find_active_consent_process(CURRENT_USER, CONSENT_STORE_MICROPHONE),
        )
    }
}

/// Probes live webcam and microphone states via event-driven `RegNotifyChangeKeyValue` cache,
/// combined with an already-collected screen-share indicator from a shared `EnumWindows` pass.
pub(crate) fn probe_live_privacy_state_with_screen_share(
    screen_share_process: Option<String>,
) -> PrivacyIndicatorState {
    let (camera_process, mic_process) = probe_live_consent_cached();
    PrivacyIndicatorState {
        camera_active: camera_process.is_some(),
        camera_process,
        mic_active: mic_process.is_some(),
        mic_process,
        screen_share_active: screen_share_process.is_some(),
        screen_share_process,
    }
}

/// Probes live webcam, microphone, and screen-share states from the OS.
pub fn probe_live_privacy_state() -> PrivacyIndicatorState {
    probe_live_privacy_state_with_screen_share(detect_live_screen_share())
}

/// Queries a `CapabilityAccessManager\ConsentStore\<capability>` root for the most recently
/// started active consumer (`LastUsedTimeStart > 0 && LastUsedTimeStop == 0`).
pub fn find_active_consent_process(root: &Key, path: &str) -> Option<String> {
    let cap_key = root.open(path).ok()?;
    let subkeys = cap_key.keys().ok()?;

    let mut newest: Option<(u64, String)> = None;
    for subkey in subkeys {
        if subkey.eq_ignore_ascii_case("NonPackaged") {
            if let Ok(non_pkg) = cap_key.open(&subkey) {
                scan_non_packaged_active(&non_pkg, &mut newest);
            }
            continue;
        }
        let Ok(app_key) = cap_key.open(&subkey) else {
            continue;
        };
        let start = app_key.get_u64("LastUsedTimeStart").unwrap_or(0);
        let stop = app_key.get_u64("LastUsedTimeStop").unwrap_or(0);
        if is_consent_entry_active(start, stop)
            && let Some(name) = parse_consent_subkey_process_name(&subkey, false)
        {
            record_newest(&mut newest, start, name);
        }
    }

    newest.map(|(_, name)| name)
}

fn scan_non_packaged_active(non_pkg: &Key, newest: &mut Option<(u64, String)>) {
    let Ok(subkeys) = non_pkg.keys() else {
        return;
    };
    for raw_key in subkeys {
        let Ok(app_key) = non_pkg.open(&raw_key) else {
            continue;
        };
        let start = app_key.get_u64("LastUsedTimeStart").unwrap_or(0);
        let stop = app_key.get_u64("LastUsedTimeStop").unwrap_or(0);
        if is_consent_entry_active(start, stop)
            && let Some(name) = parse_consent_subkey_process_name(&raw_key, true)
        {
            record_newest(newest, start, name);
        }
    }
}

fn record_newest(slot: &mut Option<(u64, String)>, start: u64, name: String) {
    let replace = match slot {
        None => true,
        Some((prev_start, _)) => start >= *prev_start,
    };
    if replace {
        *slot = Some((start, name));
    }
}

fn infer_meeting_app_name(class_low: &str, title: &str) -> String {
    let title_low = title.to_ascii_lowercase();
    if title.contains("腾讯会议") || class_low.contains("wemeet") || title_low.contains("voov") {
        "腾讯会议".to_owned()
    } else if title.contains("飞书") || title_low.contains("feishu") || title_low.contains("lark") {
        "飞书会议".to_owned()
    } else if title.contains("钉钉") || title_low.contains("dingtalk") {
        "钉钉会议".to_owned()
    } else if title.contains("企业微信") || title_low.contains("wecom") || title_low.contains("wework") {
        "企业微信".to_owned()
    } else if title_low.contains("teams") {
        "Microsoft Teams".to_owned()
    } else if title_low.contains("zoom") {
        "Zoom".to_owned()
    } else {
        "屏幕共享".to_owned()
    }
}

fn detect_live_screen_share() -> Option<String> {
    let mut collected: Vec<(String, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_screen_share_proc),
            LPARAM(&raw mut collected as isize),
        );
    }
    detect_screen_share_from_windows(&collected)
}

unsafe extern "system" fn enum_screen_share_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return TRUE;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    // Skip own-process windows so background `GetWindowTextW` never sends synchronous `WM_GETTEXT`
    // to our own UI thread.
    if pid == std::process::id() {
        return TRUE;
    }
    let mut title_buf = [0u16; 192];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    if title_len <= 0 {
        return TRUE;
    }
    let mut class_buf = [0u16; 96];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let class_name = if class_len > 0 {
        String::from_utf16_lossy(&class_buf[..class_len as usize])
    } else {
        String::new()
    };
    let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
    let list = unsafe { &mut *(lparam.0 as *mut Vec<(String, String)>) };
    list.push((class_name, title));
    TRUE
}

struct ComScope(bool);

impl ComScope {
    fn enter_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr == S_OK || hr == S_FALSE)
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Toggles mute on the default system capture (microphone) endpoint via CoreAudio.
/// Returns `Ok(new_muted_state)` on success.
pub fn toggle_default_microphone_mute() -> Result<bool, String> {
    set_or_toggle_microphone_mute(None)
}

/// Explicitly mutes or unmutes the default system capture (microphone) endpoint.
pub fn set_default_microphone_mute(muted: bool) -> Result<bool, String> {
    set_or_toggle_microphone_mute(Some(muted))
}

fn set_or_toggle_microphone_mute(explicit: Option<bool>) -> Result<bool, String> {
    let _com = ComScope::enter_mta();
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("CoCreateInstance(MMDeviceEnumerator) failed: {e}"))?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|e| format!("GetDefaultAudioEndpoint(eCapture) failed: {e}"))?;
    let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Activate(IAudioEndpointVolume) failed: {e}"))?;

    let target = match explicit {
        Some(v) => v,
        None => {
            let current = unsafe { volume.GetMute() }
                .map_err(|e| format!("GetMute failed: {e}"))?
                .as_bool();
            !current
        }
    };
    unsafe { volume.SetMute(target, ptr::null()) }
        .map_err(|e| format!("SetMute failed: {e}"))?;
    Ok(target)
}
