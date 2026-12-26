//! Non-intrusive IM unread micro-alerts (WeChat multi-instance by `HWND`, QQ, Feishu,
//! DingTalk, and WeCom).
//!
//! Privacy guarantee: this module NEVER reads chat message content from IM windows or UI
//! Automation trees. It inspects only top-level window class/title metadata, foreground/iconic
//! state, and optional WPN notification summaries (with body hidden by default and automatic
//! verification-code masking when preview is explicitly enabled).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use shell_island_core::{ImAppKind, ImUnreadEntry, IslandAlertBanner, IslandAlertKind};

use crate::im_classify::{
    app_key, entry_id_for_window, extract_account_suffix, sanitize_notification_preview,
    truncate_chars,
};
pub use crate::im_classify::{
    classify_im_app_id, classify_im_window, classify_im_window_with_exe,
    extract_unread_count_from_title, mask_verification_codes,
};
use crate::im_win32::{
    enumerate_live_im_windows, is_live_flash_eligible_window, is_window_alive, window_pid,
};
pub use crate::im_win32::{classify_hwnd_im_app, focus_im_app, focus_im_window, focus_window};

/// Quiet gap required after the last `HSHELL_FLASH` pulse on the same IM instance before a
/// subsequent flash is counted as a separate new message.
///
/// Windows `FlashWindowEx` (especially Qt 5.15 `QApplication::alert(w, 0)` used by WeChat 4.x,
/// which sets `FLASHW_ALL | FLASHW_TIMERNOFG`) emits `HSHELL_FLASH` (`0x8006`) continuously on
/// every blink cycle (~500 ms–1.5 s). Using a sliding quiet-gap window coalesces an entire blink
/// burst — including infinite `FLASHW_TIMERNOFG` pulsing — into a single alert.
pub const FLASH_BURST_QUIET_GAP: Duration = Duration::from_secs(8);

const fn default_true() -> bool {
    true
}

/// Runtime configuration for [`ImMonitor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImMonitorConfig {
    pub enabled: bool,
    /// When `false` (default), WPN notification bodies are never stored or exposed.
    pub show_preview: bool,
    /// Automatically clears unread count when the user focuses that IM window.
    pub auto_clear_on_focus: bool,
    #[serde(default = "default_true")]
    pub enable_wechat: bool,
    #[serde(default = "default_true")]
    pub enable_qq: bool,
    #[serde(default = "default_true")]
    pub enable_wecom: bool,
    #[serde(default = "default_true")]
    pub enable_feishu: bool,
    #[serde(default = "default_true")]
    pub enable_dingtalk: bool,
}

impl Default for ImMonitorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_preview: false,
            auto_clear_on_focus: true,
            enable_wechat: true,
            enable_qq: true,
            enable_wecom: true,
            enable_feishu: true,
            enable_dingtalk: true,
        }
    }
}

impl ImMonitorConfig {
    /// Returns `true` if IM monitoring is globally enabled and `app`'s individual switch is on.
    pub const fn is_app_enabled(&self, app: ImAppKind) -> bool {
        if !self.enabled {
            return false;
        }
        match app {
            ImAppKind::WeChat => self.enable_wechat,
            ImAppKind::Qq => self.enable_qq,
            ImAppKind::WeCom => self.enable_wecom,
            ImAppKind::Feishu => self.enable_feishu,
            ImAppKind::DingTalk => self.enable_dingtalk,
        }
    }
}

/// Snapshot of a single discovered top-level IM window (metadata only, zero chat content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImWindowSample {
    pub hwnd: isize,
    pub app: ImAppKind,
    pub class_name: String,
    pub title: String,
    pub is_foreground: bool,
    pub is_iconic: bool,
}

#[derive(Debug, Clone)]
struct TrackedImWindow {
    entry: ImUnreadEntry,
    pid: u32,
    last_title: String,
    last_window_unread: u32,
    is_foreground: bool,
    pinned_by_flash: bool,
    last_flash_pulse_at: Option<Instant>,
}

/// Tracks multi-instance IM windows and optional WPN notification summaries.
#[derive(Debug, Clone)]
pub struct ImMonitor {
    config: ImMonitorConfig,
    /// Keyed by stable entry id (`<app>:<hwnd>` for window-backed entries, or `<app>:notif`).
    entries: HashMap<String, TrackedImWindow>,
    /// Stable per-HWND slot index for genuinely multi-instance WeChat labeling (`微信 #1`, `微信 #2`).
    wechat_slots: HashMap<isize, usize>,
    alert_seq: u64,
}

impl Default for ImMonitor {
    fn default() -> Self {
        Self::new(ImMonitorConfig::default())
    }
}

impl ImMonitor {
    pub fn new(config: ImMonitorConfig) -> Self {
        Self {
            config,
            entries: HashMap::new(),
            wechat_slots: HashMap::new(),
            alert_seq: 0,
        }
    }

    pub fn config(&self) -> &ImMonitorConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: ImMonitorConfig) {
        if !config.show_preview {
            for tracked in self.entries.values_mut() {
                tracked.entry.preview_text = None;
            }
        }
        if config.enabled {
            self.entries
                .retain(|_, tracked| config.is_app_enabled(tracked.entry.app));
            if !config.enable_wechat {
                self.wechat_slots.clear();
            }
        }
        self.config = config;
    }

    /// Enumerates live Win32 top-level IM windows and updates unread micro-alert state.
    pub fn poll_windows(&mut self) -> Vec<IslandAlertBanner> {
        if !self.config.enabled {
            return Vec::new();
        }
        let samples = enumerate_live_im_windows();
        let alerts = self.reconcile_windows(&samples);
        let dead_hwnds: Vec<isize> = self
            .flash_pinned_hwnds()
            .into_iter()
            .filter(|&hwnd| !is_window_alive(hwnd))
            .collect();
        self.prune_dead_flash_hwnds(&dead_hwnds);
        alerts
    }

    pub(crate) fn flash_pinned_hwnds(&self) -> Vec<isize> {
        self.entries
            .values()
            .filter(|t| t.pinned_by_flash && t.entry.target_hwnd != 0)
            .map(|t| t.entry.target_hwnd)
            .collect()
    }

    pub(crate) fn prune_dead_flash_hwnds(&mut self, dead_hwnds: &[isize]) {
        if dead_hwnds.is_empty() {
            return;
        }
        let dead_set: HashSet<isize> = dead_hwnds.iter().copied().collect();
        self.entries.retain(|_, tracked| {
            !(tracked.pinned_by_flash && dead_set.contains(&tracked.entry.target_hwnd))
        });
        self.wechat_slots.retain(|hwnd, _| !dead_set.contains(hwnd));
    }

    /// Deterministically reconciles a batch of window metadata samples (used by both live
    /// polling and unit tests). Multi-instance WeChat windows are deduplicated by `(app, pid)`
    /// for live processes and by `hwnd` for synthetic samples.
    pub fn reconcile_windows(&mut self, samples: &[ImWindowSample]) -> Vec<IslandAlertBanner> {
        let with_pids: Vec<(u32, ImWindowSample)> = samples
            .iter()
            .cloned()
            .map(|s| (window_pid(s.hwnd), s))
            .collect();
        self.reconcile_windows_with_pids(&with_pids)
    }

    /// Reconciles `(pid, ImWindowSample)` pairs, migrating tracked entries across HWND changes
    /// belonging to the same `(app, pid)` so a single WeChat account closing to tray or reopening
    /// never creates duplicate `#1/#2` accounts.
    pub(crate) fn reconcile_windows_with_pids(
        &mut self,
        samples: &[(u32, ImWindowSample)],
    ) -> Vec<IslandAlertBanner> {
        if !self.config.enabled {
            return Vec::new();
        }

        let mut deduped: Vec<(u32, &ImWindowSample)> = Vec::with_capacity(samples.len());
        let mut seen_hwnds = HashSet::with_capacity(samples.len());
        let mut seen_pids = HashSet::with_capacity(samples.len());
        for (pid, sample) in samples {
            if sample.hwnd == 0 || !self.config.is_app_enabled(sample.app) {
                continue;
            }
            if !seen_hwnds.insert(sample.hwnd) {
                continue;
            }
            if *pid != 0 && !seen_pids.insert((sample.app, *pid)) {
                continue;
            }
            deduped.push((*pid, sample));
        }

        // Migrate any existing tracked entry that belongs to the same `(app, pid)` under an old
        // HWND (e.g. WeChat main window hidden to tray -> tray host HWND -> recreated main window).
        for &(pid, sample) in &deduped {
            if pid == 0 {
                continue;
            }
            let new_id = entry_id_for_window(sample.app, sample.hwnd);
            if self.entries.contains_key(&new_id) {
                continue;
            }
            if let Some(old_id) = self
                .entries
                .values()
                .find(|t| {
                    t.entry.app == sample.app
                        && t.pid == pid
                        && t.entry.target_hwnd != 0
                        && t.entry.target_hwnd != sample.hwnd
                })
                .map(|t| t.entry.id.clone())
                && let Some(mut tracked) = self.entries.remove(&old_id)
            {
                let old_hwnd = tracked.entry.target_hwnd;
                if let Some(slot) = self.wechat_slots.remove(&old_hwnd) {
                    self.wechat_slots.insert(sample.hwnd, slot);
                }
                tracked.entry.id = new_id.clone();
                tracked.entry.target_hwnd = sample.hwnd;
                self.entries.insert(new_id, tracked);
            }
        }

        let mut seen_ids = HashSet::with_capacity(deduped.len());
        let mut alerts = Vec::new();
        let mut focused_apps: HashSet<ImAppKind> = HashSet::new();
        let wechat_count = deduped
            .iter()
            .filter(|(_, s)| s.app == ImAppKind::WeChat)
            .count();

        for (pid, sample) in deduped {
            let id = entry_id_for_window(sample.app, sample.hwnd);
            seen_ids.insert(id.clone());
            if sample.is_foreground {
                focused_apps.insert(sample.app);
            }
            let title_unread = extract_unread_count_from_title(&sample.title);
            let label = self.build_account_label_parts(sample.app, sample.hwnd, &sample.title, wechat_count);
            if let Some(alert) = self.upsert_window_entry(id, pid, sample, label, title_unread) {
                alerts.push(alert);
            }
        }

        // Focusing any window of an IM app clears its standalone WPN `<app>:notif` fallback entry
        // so unread counts never stay stuck after the user already opened the app.
        if self.config.auto_clear_on_focus && !focused_apps.is_empty() {
            for app in focused_apps {
                let notif_id = format!("{}:notif", app_key(app));
                self.entries.remove(&notif_id);
            }
        }

        // Prune closed window-backed entries and entries belonging to disabled apps, while
        // keeping standalone notification entries and unread flash-originated entries.
        self.entries.retain(|id, tracked| {
            self.config.is_app_enabled(tracked.entry.app)
                && (tracked.entry.target_hwnd == 0
                    || seen_ids.contains(id)
                    || (tracked.pinned_by_flash && tracked.entry.unread_count > 0))
        });

        let live_wechat_hwnds: HashSet<isize> = self
            .entries
            .values()
            .filter(|t| t.entry.app == ImAppKind::WeChat && t.entry.target_hwnd != 0)
            .map(|t| t.entry.target_hwnd)
            .collect();
        self.wechat_slots
            .retain(|hwnd, _| live_wechat_hwnds.contains(hwnd));
        // When only a single WeChat instance remains, strip any stale `#N` suffix immediately.
        if live_wechat_hwnds.len() <= 1 {
            self.wechat_slots.clear();
            for tracked in self.entries.values_mut() {
                if tracked.entry.app == ImAppKind::WeChat && tracked.entry.target_hwnd != 0 {
                    tracked.entry.account_label =
                        match extract_account_suffix(&tracked.last_title, ImAppKind::WeChat) {
                            Some(custom) => format!("微信 · {custom}"),
                            None => "微信".to_owned(),
                        };
                }
            }
        }

        alerts
    }

    fn upsert_window_entry(
        &mut self,
        id: String,
        pid: u32,
        sample: &ImWindowSample,
        account_label: String,
        title_unread: u32,
    ) -> Option<IslandAlertBanner> {
        let auto_clear = self.config.auto_clear_on_focus;
        let mut emit_delta = 0u32;

        if let Some(tracked) = self.entries.get_mut(&id) {
            if pid != 0 {
                tracked.pid = pid;
            }
            tracked.entry.account_label = account_label;
            tracked.is_foreground = sample.is_foreground;

            if sample.is_foreground && auto_clear {
                tracked.entry.unread_count = 0;
                tracked.entry.preview_text = None;
                tracked.pinned_by_flash = false;
                tracked.last_flash_pulse_at = None;
            } else if title_unread > tracked.last_window_unread {
                emit_delta = title_unread.saturating_sub(tracked.last_window_unread);
                tracked.entry.unread_count = tracked.entry.unread_count.max(title_unread);
            } else if title_unread == 0 && tracked.last_window_unread > 0 && !sample.is_iconic {
                tracked.entry.unread_count = 0;
                tracked.pinned_by_flash = false;
                tracked.last_flash_pulse_at = None;
            } else if !sample.is_foreground
                && sample.is_iconic
                && tracked.last_title != sample.title
                && title_unread > 0
            {
                emit_delta = title_unread;
                tracked.entry.unread_count = tracked.entry.unread_count.max(title_unread);
            }

            tracked.last_window_unread = title_unread;
            tracked.last_title = sample.title.clone();
        } else {
            let initial_unread = if sample.is_foreground && auto_clear {
                0
            } else {
                title_unread
            };
            if initial_unread > 0 {
                emit_delta = initial_unread;
            }
            self.entries.insert(
                id.clone(),
                TrackedImWindow {
                    entry: ImUnreadEntry {
                        id: id.clone(),
                        app: sample.app,
                        account_label,
                        unread_count: initial_unread,
                        preview_text: None,
                        target_hwnd: sample.hwnd,
                    },
                    pid,
                    last_title: sample.title.clone(),
                    last_window_unread: title_unread,
                    is_foreground: sample.is_foreground,
                    pinned_by_flash: false,
                    last_flash_pulse_at: None,
                },
            );
        }

        if emit_delta == 0 {
            return None;
        }
        let entry = self.entries.get(&id)?.entry.clone();
        Some(self.build_im_alert(&entry))
    }

    fn allocate_smallest_wechat_slot(&self) -> usize {
        let used: HashSet<usize> = self.wechat_slots.values().copied().collect();
        let mut slot = 1usize;
        while used.contains(&slot) {
            slot = slot.saturating_add(1);
        }
        slot
    }

    fn build_account_label_parts(
        &mut self,
        app: ImAppKind,
        hwnd: isize,
        title: &str,
        wechat_count: usize,
    ) -> String {
        if app == ImAppKind::WeChat {
            if let Some(custom) = extract_account_suffix(title, app) {
                return format!("微信 · {custom}");
            }
            if wechat_count <= 1 {
                return "微信".to_owned();
            }
            let slot = if let Some(&existing) = self.wechat_slots.get(&hwnd) {
                existing
            } else {
                let assigned = self.allocate_smallest_wechat_slot();
                self.wechat_slots.insert(hwnd, assigned);
                assigned
            };
            return format!("微信 #{slot}");
        }

        if let Some(custom) = extract_account_suffix(title, app) {
            format!("{} · {custom}", app.display_name())
        } else {
            app.display_name().to_owned()
        }
    }

    /// Ingests an external Windows Push Notification (WPN) summary from `shell-app`.
    pub fn ingest_notification(
        &mut self,
        app_id: &str,
        title: &str,
        body: &str,
    ) -> Option<IslandAlertBanner> {
        self.ingest_notification_ex(app_id, "", title, body, true)
    }

    /// Extended WPN notification ingestion supporting a separate `app_name` (when `app_id` is an
    /// opaque AUMID/GUID) and `emit_alert: false` for silent startup unread seeding.
    pub fn ingest_notification_ex(
        &mut self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) -> Option<IslandAlertBanner> {
        if !self.config.enabled {
            return None;
        }
        let app = classify_im_app_id(app_id, app_name)
            .or_else(|| classify_im_app_id(app_id, title))?;
        if !self.config.is_app_enabled(app) {
            return None;
        }
        let preview = if self.config.show_preview {
            format_notification_preview(app, app_name, title, body)
        } else {
            None
        };

        let target_id = self.select_target_entry_id(app, title);
        let entry_clone = if let Some(id) = target_id
            && let Some(tracked) = self.entries.get_mut(&id)
        {
            tracked.entry.unread_count = tracked.entry.unread_count.saturating_add(1);
            if !self.config.show_preview || preview.is_some() {
                tracked.entry.preview_text = preview;
            }
            tracked.entry.clone()
        } else {
            let fallback_id = format!("{}:notif", app_key(app));
            let account_label = {
                let trimmed = title.trim();
                let app_name_trimmed = app_name.trim();
                if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case(app.display_name())
                    || (!app_name_trimmed.is_empty()
                        && trimmed.eq_ignore_ascii_case(app_name_trimmed))
                {
                    app.display_name().to_owned()
                } else {
                    format!("{} · {}", app.display_name(), truncate_chars(trimmed, 18))
                }
            };

            let tracked = self
                .entries
                .entry(fallback_id.clone())
                .or_insert_with(|| TrackedImWindow {
                    entry: ImUnreadEntry {
                        id: fallback_id,
                        app,
                        account_label,
                        unread_count: 0,
                        preview_text: None,
                        target_hwnd: 0,
                    },
                    pid: 0,
                    last_title: String::new(),
                    last_window_unread: 0,
                    is_foreground: false,
                    pinned_by_flash: false,
                    last_flash_pulse_at: None,
                });
            tracked.entry.unread_count = tracked.entry.unread_count.saturating_add(1);
            if !self.config.show_preview || preview.is_some() {
                tracked.entry.preview_text = preview;
            }
            tracked.entry.clone()
        };

        if emit_alert {
            Some(self.build_im_alert(&entry_clone))
        } else {
            None
        }
    }

    /// Handles a taskbar/window flash (`HSHELL_FLASH` / `WindowFlashEvent`) from an IM client
    /// such as WeChat 4.x (`Weixin.exe`) or QQ NT (`QQ.exe`) that does not put `(N)` in its title.
    pub fn ingest_window_flash(
        &mut self,
        hwnd: isize,
        app_id_or_exe: &str,
        title: &str,
    ) -> Option<IslandAlertBanner> {
        self.ingest_window_flash_at(hwnd, app_id_or_exe, title, window_pid(hwnd), Instant::now())
    }

    /// Deterministic timestamped variant of [`Self::ingest_window_flash`] applying sliding
    /// burst coalescing (`FLASH_BURST_QUIET_GAP`) and per-PID single-account deduplication so
    /// continuous `FLASHW_TIMERNOFG` blink pulses never inflate unread counts or flood toasts.
    pub fn ingest_window_flash_at(
        &mut self,
        hwnd: isize,
        app_id_or_exe: &str,
        title: &str,
        pid: u32,
        now: Instant,
    ) -> Option<IslandAlertBanner> {
        if !self.config.enabled || !is_live_flash_eligible_window(hwnd) {
            return None;
        }

        let title_unread = extract_unread_count_from_title(title);
        if hwnd != 0
            && let Some((existing_id, existing_app)) = self
                .entries
                .values()
                .find(|t| t.entry.target_hwnd == hwnd)
                .map(|t| (t.entry.id.clone(), t.entry.app))
        {
            if !self.config.is_app_enabled(existing_app) {
                return None;
            }
            return self.apply_flash_to_entry(&existing_id, title, title_unread, pid, now);
        }

        let app = classify_im_app_id(app_id_or_exe, title)
            .or_else(|| classify_im_window("", title))
            .or_else(|| classify_hwnd_im_app(hwnd).map(|(kind, _)| kind))?;
        if !self.config.is_app_enabled(app) {
            return None;
        }

        // Route flashes from any secondary HWND of an already-tracked `(app, pid)` into that
        // existing account entry instead of creating a phantom `微信 #2` account.
        if pid != 0
            && let Some(existing_id) = self
                .entries
                .values()
                .find(|t| t.entry.app == app && t.pid == pid && t.entry.target_hwnd != 0)
                .map(|t| t.entry.id.clone())
        {
            return self.apply_flash_to_entry(&existing_id, title, title_unread, pid, now);
        }

        if hwnd != 0 {
            let id = entry_id_for_window(app, hwnd);
            let wechat_count = if app == ImAppKind::WeChat {
                let existing_wechat = self
                    .entries
                    .values()
                    .filter(|t| t.entry.app == ImAppKind::WeChat && t.entry.target_hwnd != 0)
                    .count();
                existing_wechat.saturating_add(1)
            } else {
                0
            };
            let account_label = self.build_account_label_parts(app, hwnd, title, wechat_count);
            let unread = title_unread.max(1);
            let tracked = TrackedImWindow {
                entry: ImUnreadEntry {
                    id: id.clone(),
                    app,
                    account_label,
                    unread_count: unread,
                    preview_text: None,
                    target_hwnd: hwnd,
                },
                pid,
                last_title: title.to_owned(),
                last_window_unread: title_unread,
                is_foreground: false,
                pinned_by_flash: true,
                last_flash_pulse_at: Some(now),
            };
            let entry_clone = tracked.entry.clone();
            self.entries.insert(id, tracked);
            return Some(self.build_im_alert(&entry_clone));
        }

        if let Some(target_id) = self.select_target_entry_id(app, title) {
            return self.apply_flash_to_entry(&target_id, title, title_unread, pid, now);
        }

        let fallback_id = format!("{}:notif", app_key(app));
        let tracked = self
            .entries
            .entry(fallback_id.clone())
            .or_insert_with(|| TrackedImWindow {
                entry: ImUnreadEntry {
                    id: fallback_id.clone(),
                    app,
                    account_label: app.display_name().to_owned(),
                    unread_count: 0,
                    preview_text: None,
                    target_hwnd: 0,
                },
                pid: 0,
                last_title: title.to_owned(),
                last_window_unread: title_unread,
                is_foreground: false,
                pinned_by_flash: false,
                last_flash_pulse_at: None,
            });
        if is_within_flash_burst(tracked.last_flash_pulse_at, now) {
            tracked.last_flash_pulse_at = Some(now);
            return None;
        }
        tracked.last_flash_pulse_at = Some(now);
        tracked.entry.unread_count = tracked
            .entry
            .unread_count
            .saturating_add(1)
            .max(title_unread)
            .max(1);
        let entry_clone = tracked.entry.clone();
        Some(self.build_im_alert(&entry_clone))
    }

    fn apply_flash_to_entry(
        &mut self,
        entry_id: &str,
        title: &str,
        title_unread: u32,
        pid: u32,
        now: Instant,
    ) -> Option<IslandAlertBanner> {
        let tracked = self.entries.get_mut(entry_id)?;
        if tracked.is_foreground {
            return None;
        }
        if pid != 0 && tracked.pid == 0 {
            tracked.pid = pid;
        }
        if is_within_flash_burst(tracked.last_flash_pulse_at, now) {
            // Sliding burst window: continuous `FLASHW_TIMERNOFG` blink ticks belong to the same
            // flash session and must not increment unread_count or spam repeat banners.
            tracked.last_flash_pulse_at = Some(now);
            return None;
        }
        tracked.last_flash_pulse_at = Some(now);
        tracked.entry.unread_count = tracked
            .entry
            .unread_count
            .saturating_add(1)
            .max(title_unread)
            .max(1);
        if !title.trim().is_empty() {
            tracked.last_title = title.to_owned();
        }
        tracked.pinned_by_flash = true;
        let entry_clone = tracked.entry.clone();
        Some(self.build_im_alert(&entry_clone))
    }

    fn select_target_entry_id(&self, app: ImAppKind, notif_title: &str) -> Option<String> {
        let trimmed_title = notif_title.trim().to_ascii_lowercase();
        let mut candidates: Vec<&TrackedImWindow> = self
            .entries
            .values()
            .filter(|t| t.entry.app == app && t.entry.target_hwnd != 0)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|t| (t.is_foreground, t.entry.target_hwnd));
        if !trimmed_title.is_empty()
            && let Some(matched) = candidates.iter().find(|t| {
                t.entry
                    .account_label
                    .to_ascii_lowercase()
                    .contains(&trimmed_title)
            })
        {
            return Some(matched.entry.id.clone());
        }
        candidates.first().map(|t| t.entry.id.clone())
    }

    fn build_im_alert(&mut self, entry: &ImUnreadEntry) -> IslandAlertBanner {
        self.alert_seq = self.alert_seq.saturating_add(1);
        let body = match &entry.preview_text {
            Some(preview) if !preview.is_empty() => preview.clone(),
            _ if entry.unread_count > 1 => format!("{} 条未读消息", entry.unread_count),
            _ => "收到新消息".to_owned(),
        };
        let (action_label, action_payload) = if entry.target_hwnd != 0 {
            (
                Some("切到窗口".to_owned()),
                Some(format!("focus_im:{}", entry.target_hwnd)),
            )
        } else {
            (None, None)
        };
        IslandAlertBanner {
            id: format!("im:{}:{}", entry.id, self.alert_seq),
            kind: IslandAlertKind::ImMessage,
            title: entry.account_label.clone(),
            body,
            action_label,
            action_payload,
            ttl_secs: 5,
        }
    }

    /// Clears the unread badge for a specific entry id (called by `SenseAction::ClearImUnread`).
    pub fn clear_unread(&mut self, id: &str) -> bool {
        let Some(tracked) = self.entries.get_mut(id) else {
            return false;
        };
        tracked.entry.unread_count = 0;
        tracked.entry.preview_text = None;
        tracked.pinned_by_flash = false;
        tracked.last_flash_pulse_at = None;
        if tracked.entry.target_hwnd == 0 {
            self.entries.remove(id);
        }
        true
    }

    /// Clears all active IM unread badges (called by `SenseAction::ClearAllImUnreads`).
    pub fn clear_all_unreads(&mut self) -> bool {
        let mut changed = false;
        self.entries.retain(|_, tracked| {
            if tracked.entry.unread_count > 0
                || tracked.entry.preview_text.is_some()
                || tracked.pinned_by_flash
            {
                changed = true;
            }
            tracked.entry.unread_count = 0;
            tracked.entry.preview_text = None;
            tracked.pinned_by_flash = false;
            tracked.last_flash_pulse_at = None;
            tracked.entry.target_hwnd != 0
        });
        changed
    }

    /// Returns all currently active IM unread entries (sorted by unread count desc, then id).
    pub fn unread_entries(&self) -> Vec<ImUnreadEntry> {
        let mut out: Vec<ImUnreadEntry> = self
            .entries
            .values()
            .filter(|t| t.entry.unread_count > 0 && self.config.is_app_enabled(t.entry.app))
            .map(|t| t.entry.clone())
            .collect();
        out.sort_by(|a, b| {
            b.unread_count
                .cmp(&a.unread_count)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Returns all tracked IM window entries, including those with zero unread count.
    pub fn tracked_windows(&self) -> Vec<ImUnreadEntry> {
        let mut out: Vec<ImUnreadEntry> = self
            .entries
            .values()
            .filter(|t| self.config.is_app_enabled(t.entry.app))
            .map(|t| t.entry.clone())
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }
}

#[inline]
fn is_within_flash_burst(last_pulse: Option<Instant>, now: Instant) -> bool {
    last_pulse.is_some_and(|prev| now.saturating_duration_since(prev) < FLASH_BURST_QUIET_GAP)
}

/// Formats a WPN notification into a single sanitized preview line, combining sender `title`
/// and message `body` (e.g. `"张三：下午三点开会"`) when `title` is not just the app name.
fn format_notification_preview(
    app: ImAppKind,
    app_name: &str,
    title: &str,
    body: &str,
) -> Option<String> {
    let t = title.trim();
    let b = body.trim();
    let app_disp = app.display_name();
    let app_n = app_name.trim();
    let title_is_generic = t.is_empty()
        || t.eq_ignore_ascii_case(app_disp)
        || (!app_n.is_empty() && t.eq_ignore_ascii_case(app_n))
        || matches!(
            t.to_ascii_lowercase().as_str(),
            "wechat" | "weixin" | "qq" | "feishu" | "lark" | "dingtalk" | "wecom" | "wxwork"
        );
    if !title_is_generic && !b.is_empty() {
        let combined = format!("{t}：{b}");
        sanitize_notification_preview(&combined)
    } else if !b.is_empty() {
        sanitize_notification_preview(b)
    } else if !title_is_generic {
        sanitize_notification_preview(t)
    } else {
        None
    }
}
