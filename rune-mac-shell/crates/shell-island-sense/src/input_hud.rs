//! High-frequency input HUD state monitor (CapsLock toggle & foreground IME / keyboard layout).
//!
//! Polls `GetKeyState(VK_CAPITAL)` and the foreground window's keyboard layout (`HKL` via
//! `GetKeyboardLayout`) to keep `SenseDevicesSnapshot::{caps_lock_on, ime_label}` up to date
//! and emit lightweight [`IslandAlertKind::InputHud`] micro-banners on state transitions.

use shell_island_core::{IslandAlertBanner, IslandAlertKind};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, VK_CAPITAL};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Tracks CapsLock & foreground keyboard layout / IME label transitions.
#[derive(Debug, Clone)]
pub struct InputHudMonitor {
    enabled: bool,
    initialized: bool,
    caps_lock_on: bool,
    ime_label: String,
    alert_seq: u64,
}

impl Default for InputHudMonitor {
    fn default() -> Self {
        Self::new(true)
    }
}

impl InputHudMonitor {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            initialized: false,
            caps_lock_on: false,
            ime_label: String::new(),
            alert_seq: 0,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.initialized = false;
            self.caps_lock_on = false;
            self.ime_label.clear();
        }
    }

    pub fn caps_lock_on(&self) -> bool {
        self.caps_lock_on
    }

    pub fn ime_label(&self) -> &str {
        &self.ime_label
    }

    /// Probes live CapsLock and foreground IME layout. Zero Win32 calls when disabled.
    pub fn poll(&mut self) -> Vec<IslandAlertBanner> {
        if !self.enabled {
            return Vec::new();
        }
        let caps = poll_caps_lock_state();
        let (_, ime_label) = poll_foreground_ime_label();
        self.reconcile(caps, ime_label)
    }

    /// Reconciles an observed `(caps_lock_on, ime_label)` pair.
    ///
    /// The very first sample establishes the baseline without emitting spurious startup banners;
    /// subsequent transitions emit lightweight [`IslandAlertKind::InputHud`] banners.
    pub fn reconcile(
        &mut self,
        caps_lock_on: bool,
        ime_label: impl Into<String>,
    ) -> Vec<IslandAlertBanner> {
        if !self.enabled {
            return Vec::new();
        }
        let next_ime = ime_label.into();
        if !self.initialized {
            self.initialized = true;
            self.caps_lock_on = caps_lock_on;
            self.ime_label = next_ime;
            return Vec::new();
        }

        let mut alerts = Vec::new();
        if caps_lock_on != self.caps_lock_on {
            self.caps_lock_on = caps_lock_on;
            self.alert_seq = self.alert_seq.saturating_add(1);
            let (title, body) = if caps_lock_on {
                ("大写锁定已开启", "CapsLock ON")
            } else {
                ("大写锁定已关闭", "CapsLock OFF")
            };
            alerts.push(IslandAlertBanner {
                id: format!("input:caps:{}", self.alert_seq),
                kind: IslandAlertKind::InputHud,
                title: title.to_owned(),
                body: body.to_owned(),
                action_label: None,
                action_payload: None,
                ttl_secs: 2,
            });
        }

        if !next_ime.is_empty() && next_ime != self.ime_label {
            self.ime_label = next_ime;
            self.alert_seq = self.alert_seq.saturating_add(1);
            alerts.push(IslandAlertBanner {
                id: format!("input:ime:{}", self.alert_seq),
                kind: IslandAlertKind::InputHud,
                title: "输入法切换".to_owned(),
                body: format!("当前输入法：{}", self.ime_label),
                action_label: None,
                action_payload: None,
                ttl_secs: 2,
            });
        }

        alerts
    }
}

/// Reads the current CapsLock toggle bit (`0x0001`) via `GetKeyState(VK_CAPITAL)`.
pub fn poll_caps_lock_state() -> bool {
    unsafe { (GetKeyState(i32::from(VK_CAPITAL.0)) & 0x0001) != 0 }
}

/// Queries the foreground window's active keyboard layout (`LANGID`) and maps it to a static
/// compact NanoIsland HUD label without allocating on unchanged fast polls.
pub fn poll_foreground_ime_static() -> (u16, &'static str) {
    let fg = unsafe { GetForegroundWindow() };
    let tid = if !fg.0.is_null() {
        unsafe { GetWindowThreadProcessId(fg, None) }
    } else {
        0
    };
    let hkl = unsafe { GetKeyboardLayout(tid) };
    let langid = (hkl.0 as usize & 0xFFFF) as u16;
    (langid, langid_to_ime_label(langid))
}

/// Queries the foreground window's active keyboard layout (`LANGID`) and maps it to a compact
/// NanoIsland HUD label (e.g. `"中"`, `"EN"`, `"あ"`, `"한"`).
pub fn poll_foreground_ime_label() -> (u16, String) {
    let (langid, label) = poll_foreground_ime_static();
    (langid, label.to_owned())
}

/// Maps a Win32 keyboard layout `LANGID` (low 16 bits of `HKL`) to a concise capsule badge.
pub const fn langid_to_ime_label(langid: u16) -> &'static str {
    match langid {
        0x0804 | 0x1004 => "中",
        0x0404 | 0x0C04 | 0x1404 => "繁",
        0x0409 | 0x0809 | 0x0C09 | 0x1009 | 0x1409 => "EN",
        0x0411 => "あ",
        0x0412 => "한",
        0x0407 | 0x0807 | 0x0C07 => "DE",
        0x040C | 0x080C | 0x0C0C => "FR",
        0x040A | 0x080A | 0x0C0A => "ES",
        0x0419 => "RU",
        0x0410 => "IT",
        0x0416 | 0x0816 => "PT",
        _ => match langid & 0x03FF {
            0x04 => "中",
            0x09 => "EN",
            0x11 => "あ",
            0x12 => "한",
            0x07 => "DE",
            0x0C => "FR",
            0x0A => "ES",
            0x19 => "RU",
            0 => "",
            _ => "IME",
        },
    }
}
