//! Non-intrusive IM unread micro-alerts (WeChat multi-instance by `HWND`, QQ, Feishu,
//! DingTalk, and WeCom).
//!
//! Privacy guarantee: this module NEVER reads chat message content from IM windows or UI
//! Automation trees. It inspects only top-level window class/title metadata, foreground/iconic
//! state, and optional WPN notification summaries (with body hidden by default and automatic
//! verification-code masking when preview is explicitly enabled).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use shell_island_core::{ImAppKind, ImUnreadEntry, IslandAlertBanner, IslandAlertKind};

use crate::im_win32::{enumerate_live_im_windows, is_window_alive};
pub use crate::im_win32::focus_window;

const MAX_PREVIEW_CHARS: usize = 48;

/// Runtime configuration for [`ImMonitor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImMonitorConfig {
    pub enabled: bool,
    /// When `false` (default), WPN notification bodies are never stored or exposed.
    pub show_preview: bool,
    /// Automatically clears unread count when the user focuses that IM window.
    pub auto_clear_on_focus: bool,
}

impl Default for ImMonitorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_preview: false,
            auto_clear_on_focus: true,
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
    last_title: String,
    last_window_unread: u32,
    is_foreground: bool,
    pinned_by_flash: bool,
}

/// Tracks multi-instance IM windows and optional WPN notification summaries.
#[derive(Debug, Clone)]
pub struct ImMonitor {
    config: ImMonitorConfig,
    /// Keyed by stable entry id (`<app>:<hwnd>` for window-backed entries, or `<app>:notif`).
    entries: HashMap<String, TrackedImWindow>,
    /// Stable per-HWND slot index for multi-instance WeChat labeling (`微信 #1`, `微信 #2`).
    wechat_slots: HashMap<isize, usize>,
    next_wechat_slot: usize,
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
            next_wechat_slot: 1,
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
    /// polling and unit tests). Multi-instance WeChat windows are deduplicated by `hwnd`.
    pub fn reconcile_windows(&mut self, samples: &[ImWindowSample]) -> Vec<IslandAlertBanner> {
        if !self.config.enabled {
            return Vec::new();
        }

        let mut seen_ids = HashSet::with_capacity(samples.len());
        let mut alerts = Vec::new();
        let wechat_count = samples
            .iter()
            .filter(|s| s.app == ImAppKind::WeChat && s.hwnd != 0)
            .map(|s| s.hwnd)
            .collect::<HashSet<_>>()
            .len();

        for sample in samples {
            if sample.hwnd == 0 {
                continue;
            }
            let id = entry_id_for_window(sample.app, sample.hwnd);
            if !seen_ids.insert(id.clone()) {
                continue;
            }

            let title_unread = extract_unread_count_from_title(&sample.title);
            let label = self.build_account_label(sample, wechat_count);
            if let Some(alert) =
                self.upsert_window_entry(id, sample, label, title_unread)
            {
                alerts.push(alert);
            }
        }

        // Prune closed window-backed entries while keeping standalone notification entries
        // and unread flash-originated entries (which may belong to tray-hidden IM windows).
        self.entries.retain(|id, tracked| {
            tracked.entry.target_hwnd == 0
                || seen_ids.contains(id)
                || (tracked.pinned_by_flash && tracked.entry.unread_count > 0)
        });

        let live_wechat_hwnds: HashSet<isize> = self
            .entries
            .values()
            .filter(|t| t.entry.app == ImAppKind::WeChat && t.entry.target_hwnd != 0)
            .map(|t| t.entry.target_hwnd)
            .collect();
        self.wechat_slots
            .retain(|hwnd, _| live_wechat_hwnds.contains(hwnd));

        alerts
    }

    fn upsert_window_entry(
        &mut self,
        id: String,
        sample: &ImWindowSample,
        account_label: String,
        title_unread: u32,
    ) -> Option<IslandAlertBanner> {
        let auto_clear = self.config.auto_clear_on_focus;
        let mut emit_delta = 0u32;

        if let Some(tracked) = self.entries.get_mut(&id) {
            tracked.entry.account_label = account_label;
            tracked.is_foreground = sample.is_foreground;

            if sample.is_foreground && auto_clear {
                tracked.entry.unread_count = 0;
                tracked.entry.preview_text = None;
                tracked.pinned_by_flash = false;
            } else if title_unread > tracked.last_window_unread {
                emit_delta = title_unread.saturating_sub(tracked.last_window_unread);
                tracked.entry.unread_count = tracked.entry.unread_count.max(title_unread);
            } else if title_unread == 0
                && tracked.last_window_unread > 0
                && !sample.is_iconic
            {
                tracked.entry.unread_count = 0;
                tracked.pinned_by_flash = false;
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
                    last_title: sample.title.clone(),
                    last_window_unread: title_unread,
                    is_foreground: sample.is_foreground,
                    pinned_by_flash: false,
                },
            );
        }

        if emit_delta == 0 {
            return None;
        }
        let entry = self.entries.get(&id)?.entry.clone();
        Some(self.build_im_alert(&entry))
    }

    fn build_account_label(&mut self, sample: &ImWindowSample, wechat_count: usize) -> String {
        self.build_account_label_parts(sample.app, sample.hwnd, &sample.title, wechat_count)
    }

    fn build_account_label_parts(
        &mut self,
        app: ImAppKind,
        hwnd: isize,
        title: &str,
        wechat_count: usize,
    ) -> String {
        if app == ImAppKind::WeChat {
            let slot = *self.wechat_slots.entry(hwnd).or_insert_with(|| {
                let assigned = self.next_wechat_slot;
                self.next_wechat_slot = self.next_wechat_slot.saturating_add(1);
                assigned
            });
            if let Some(custom) = extract_account_suffix(title, app) {
                return format!("微信 · {custom}");
            }
            if wechat_count > 1 || slot > 1 {
                return format!("微信 #{slot}");
            }
            return "微信".to_owned();
        }

        if let Some(custom) = extract_account_suffix(title, app) {
            format!("{} · {custom}", app.display_name())
        } else {
            app.display_name().to_owned()
        }
    }

    /// Ingests an external Windows Push Notification (WPN) summary from `shell-app`.
    ///
    /// - Returns `None` if `app_id` does not belong to a supported IM client or monitor is disabled.
    /// - When `config.show_preview == false` (default), `body` is discarded and `preview_text`
    ///   remains `None`.
    /// - When `config.show_preview == true`, verification-code digit runs in `body` are masked.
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
        let preview = if self.config.show_preview {
            sanitize_notification_preview(body)
        } else {
            None
        };

        let target_id = self.select_target_entry_id(app, title);
        let entry_clone = if let Some(id) = target_id
            && let Some(tracked) = self.entries.get_mut(&id)
        {
            tracked.entry.unread_count = tracked.entry.unread_count.saturating_add(1);
            tracked.entry.preview_text = preview;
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
                    last_title: String::new(),
                    last_window_unread: 0,
                    is_foreground: false,
                    pinned_by_flash: false,
                });
            tracked.entry.unread_count = tracked.entry.unread_count.saturating_add(1);
            tracked.entry.preview_text = preview;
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
        if !self.config.enabled {
            return None;
        }

        let title_unread = extract_unread_count_from_title(title);
        if hwnd != 0
            && let Some(existing_id) = self
                .entries
                .values()
                .find(|t| t.entry.target_hwnd == hwnd)
                .map(|t| t.entry.id.clone())
        {
            let tracked = self.entries.get_mut(&existing_id)?;
            if tracked.is_foreground {
                return None;
            }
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
            return Some(self.build_im_alert(&entry_clone));
        }

        let app = classify_im_app_id(app_id_or_exe, title)
            .or_else(|| classify_im_window("", title))?;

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
                last_title: title.to_owned(),
                last_window_unread: title_unread,
                is_foreground: false,
                pinned_by_flash: true,
            };
            let entry_clone = tracked.entry.clone();
            self.entries.insert(id, tracked);
            return Some(self.build_im_alert(&entry_clone));
        }

        if let Some(target_id) = self.select_target_entry_id(app, title)
            && let Some(tracked) = self.entries.get_mut(&target_id)
        {
            if tracked.is_foreground {
                return None;
            }
            tracked.entry.unread_count = tracked
                .entry
                .unread_count
                .saturating_add(1)
                .max(title_unread)
                .max(1);
            let entry_clone = tracked.entry.clone();
            return Some(self.build_im_alert(&entry_clone));
        }

        let fallback_id = format!("{}:notif", app_key(app));
        let tracked = self
            .entries
            .entry(fallback_id.clone())
            .or_insert_with(|| TrackedImWindow {
                entry: ImUnreadEntry {
                    id: fallback_id,
                    app,
                    account_label: app.display_name().to_owned(),
                    unread_count: 0,
                    preview_text: None,
                    target_hwnd: 0,
                },
                last_title: title.to_owned(),
                last_window_unread: title_unread,
                is_foreground: false,
                pinned_by_flash: false,
            });
        tracked.entry.unread_count = tracked
            .entry
            .unread_count
            .saturating_add(1)
            .max(title_unread)
            .max(1);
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
        if tracked.entry.target_hwnd == 0 {
            self.entries.remove(id);
        }
        true
    }

    /// Returns all currently active IM unread entries (sorted by unread count desc, then id).
    pub fn unread_entries(&self) -> Vec<ImUnreadEntry> {
        let mut out: Vec<ImUnreadEntry> = self
            .entries
            .values()
            .filter(|t| t.entry.unread_count > 0)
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
            .map(|t| t.entry.clone())
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }
}

/// Classifies a top-level Win32 window into an [`ImAppKind`] strictly from its class name
/// and window title metadata (excluding browsers and login dialogs).
pub fn classify_im_window(class_name: &str, title: &str) -> Option<ImAppKind> {
    let class_trim = class_name.trim();
    let title_trim = title.trim();
    let class_low = class_trim.to_ascii_lowercase();
    let title_low = title_trim.to_ascii_lowercase();

    if is_browser_title(&title_low) || class_low.contains("login") {
        return None;
    }

    // Check WeCom before WeChat so "企业微信" is never misclassified as WeChat.
    if class_low.contains("wework")
        || class_low.contains("wecom")
        || title_trim.contains("企业微信")
        || title_low.contains("wecom")
        || title_low.contains("wxwork")
    {
        return Some(ImAppKind::WeCom);
    }

    if class_trim == "WeChatMainWndForPC"
        || class_trim == "ChatWnd"
        || class_low.starts_with("mmui::main")
        || (class_low.starts_with("wechat") && !class_low.contains("tray"))
        || ((class_low.starts_with("qt") || class_low.starts_with("mmui"))
            && (title_trim.starts_with("微信") || title_low.starts_with("wechat")))
    {
        return Some(ImAppKind::WeChat);
    }

    if class_trim == "StandardFrame_DingTalk"
        || class_low.contains("dingtalk")
        || (is_electron_like_class(&class_low)
            && (title_trim.contains("钉钉") || title_low.contains("dingtalk")))
    {
        return Some(ImAppKind::DingTalk);
    }

    if class_low.contains("feishu")
        || class_low.contains("lark")
        || (is_electron_like_class(&class_low)
            && (title_trim.contains("飞书")
                || title_low.contains("feishu")
                || title_low.contains("lark")))
    {
        return Some(ImAppKind::Feishu);
    }

    if class_trim == "TXGuiFoundation"
        || (is_electron_like_class(&class_low)
            && (title_low == "qq"
                || title_low.starts_with("qq ")
                || title_low.starts_with("qq(")
                || title_low.starts_with("qq（")
                || title_low.contains(" - qq")))
    {
        return Some(ImAppKind::Qq);
    }

    None
}

/// Classifies a top-level Win32 window into an [`ImAppKind`] using window class, title,
/// and process executable basename (e.g. `Weixin.exe`, `QQ.exe`, `TIM.exe`, `Feishu.exe`),
/// while filtering out helper, login, tray, tooltip, toast, splash, and empty-title windows.
pub fn classify_im_window_with_exe(
    class_name: &str,
    title: &str,
    exe_name: &str,
) -> Option<ImAppKind> {
    let class_low = class_name.trim().to_ascii_lowercase();
    if is_non_main_im_window_class(&class_low) {
        return None;
    }
    if let Some(app) = classify_im_window(class_name, title) {
        return Some(app);
    }

    let title_trim = title.trim();
    if title_trim.is_empty() {
        return None;
    }
    let title_low = title_trim.to_ascii_lowercase();
    if is_browser_title(&title_low) {
        return None;
    }

    classify_im_exe_name(exe_name)
}

fn classify_im_exe_name(exe_name: &str) -> Option<ImAppKind> {
    let base = exe_name
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match base.as_str() {
        "wxwork.exe" | "wework.exe" | "wecom.exe" => Some(ImAppKind::WeCom),
        "weixin.exe" | "wechat.exe" => Some(ImAppKind::WeChat),
        "qq.exe" | "tim.exe" => Some(ImAppKind::Qq),
        "feishu.exe" | "lark.exe" => Some(ImAppKind::Feishu),
        "dingtalk.exe" => Some(ImAppKind::DingTalk),
        _ => None,
    }
}

fn is_non_main_im_window_class(class_low: &str) -> bool {
    class_low.contains("login")
        || class_low.contains("tray")
        || class_low.contains("tooltip")
        || class_low.contains("toast")
        || class_low.contains("splash")
}

/// Maps a WPN `app_id` (AUMID / executable / display name) and optional `title`/`app_name`
/// to an [`ImAppKind`].
pub fn classify_im_app_id(app_id: &str, title: &str) -> Option<ImAppKind> {
    let id_low = app_id.trim().to_ascii_lowercase();
    let title_low = title.trim().to_ascii_lowercase();

    if is_browser_app_id(&id_low) {
        return None;
    }

    // Check WeCom before WeChat so "企业微信" is never misclassified as WeChat.
    if id_low.contains("wework")
        || id_low.contains("wxwork")
        || id_low.contains("wecom")
        || app_id.contains("企业微信")
        || (!is_browser_title(&title_low)
            && (title_low.contains("wework")
                || title_low.contains("wxwork")
                || title_low.contains("wecom")
                || title.contains("企业微信")))
    {
        return Some(ImAppKind::WeCom);
    }

    if id_low.contains("wechat")
        || id_low.contains("weixin")
        || app_id.contains("微信")
        || (!is_browser_title(&title_low)
            && (title_low.contains("wechat")
                || title_low.contains("weixin")
                || title.contains("微信")))
    {
        return Some(ImAppKind::WeChat);
    }

    if id_low.contains("feishu")
        || id_low.contains("lark")
        || id_low.contains("bytedance.feishu")
        || app_id.contains("飞书")
        || (!is_browser_title(&title_low)
            && (title_low.contains("feishu")
                || contains_ascii_word(&title_low, "lark")
                || title.contains("飞书")))
    {
        return Some(ImAppKind::Feishu);
    }

    if id_low.contains("dingtalk")
        || id_low.contains("alibaba.dingtalk")
        || app_id.contains("钉钉")
        || (!is_browser_title(&title_low)
            && (title_low.contains("dingtalk") || title.contains("钉钉")))
    {
        return Some(ImAppKind::DingTalk);
    }

    if !is_non_im_qq_text(&id_low) && !is_non_im_qq_text(&title_low) {
        let id_is_qq = id_low.contains("tencent.qq")
            || id_low.contains("tencent.tim")
            || id_low.contains("qq.exe")
            || id_low.contains("tim.exe")
            || id_low.contains("qqnt")
            || contains_ascii_word(&id_low, "qq");
        let title_is_qq = !is_browser_title(&title_low)
            && (title_low.contains("qqnt")
                || title_low.contains("qq.exe")
                || title_low.contains("tim.exe")
                || contains_ascii_word(&title_low, "qq"));
        if id_is_qq || title_is_qq {
            return Some(ImAppKind::Qq);
        }
    }

    None
}

fn contains_ascii_word(haystack_low: &str, word_low: &str) -> bool {
    haystack_low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == word_low)
}

fn is_browser_app_id(id_low: &str) -> bool {
    id_low.contains("chrome.exe")
        || id_low.contains("msedge.exe")
        || id_low.contains("firefox.exe")
        || id_low.contains("brave.exe")
        || id_low.contains("vivaldi.exe")
        || id_low.contains("google.chrome")
        || id_low.contains("microsoft.microsoftedge")
}

fn is_non_im_qq_text(text_low: &str) -> bool {
    text_low.contains("qqmusic")
        || text_low.contains("qq音乐")
        || text_low.contains("qqbrowser")
        || text_low.contains("qq浏览器")
        || text_low.contains("qqmail")
        || text_low.contains("qq邮箱")
        || text_low.contains("qqplayer")
        || text_low.contains("qq影音")
        || text_low.contains("qqpinyin")
        || text_low.contains("qq输入法")
        || text_low.contains("qqgame")
        || text_low.contains("qq游戏")
}

/// Extracts an unread badge number embedded in a window title such as `"微信 (3)"`,
/// `"[12] 飞书"`, or `"钉钉（99+）"`.
pub fn extract_unread_count_from_title(title: &str) -> u32 {
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')] {
        let mut rest = title;
        while let Some((_, after_open)) = rest.split_once(open) {
            let Some((inside, after_close)) = after_open.split_once(close) else {
                break;
            };
            let cleaned = inside.trim().trim_end_matches('+');
            if !cleaned.is_empty()
                && cleaned.bytes().all(|b| b.is_ascii_digit())
                && let Ok(count) = cleaned.parse::<u32>()
                && count > 0
            {
                return count;
            }
            rest = after_close;
        }
    }
    0
}

/// Masks 4–8 digit verification-code sequences inside notification preview text so OTP codes
/// are never leaked in plain text inside IM micro-alerts.
pub fn mask_verification_codes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            let prev_alnum = start > 0 && chars[start - 1].is_ascii_alphanumeric();
            let next_alnum = i < chars.len() && chars[i].is_ascii_alphanumeric();
            if (4..=8).contains(&len) && !prev_alnum && !next_alnum {
                for _ in 0..len {
                    out.push('*');
                }
            } else {
                for &c in &chars[start..i] {
                    out.push(c);
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn sanitize_notification_preview(body: &str) -> Option<String> {
    let compact: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return None;
    }
    let masked = mask_verification_codes(&compact);
    Some(truncate_chars(&masked, MAX_PREVIEW_CHARS))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

fn is_browser_title(title_low: &str) -> bool {
    title_low.contains("google chrome")
        || title_low.contains("microsoft edge")
        || title_low.contains("mozilla firefox")
        || title_low.contains("brave")
        || title_low.contains("vivaldi")
}

fn is_electron_like_class(class_low: &str) -> bool {
    class_low.starts_with("chrome_widgetwin") || class_low.starts_with("qt")
}

fn entry_id_for_window(app: ImAppKind, hwnd: isize) -> String {
    format!("{}:{hwnd}", app_key(app))
}

const fn app_key(app: ImAppKind) -> &'static str {
    match app {
        ImAppKind::WeChat => "wechat",
        ImAppKind::Qq => "qq",
        ImAppKind::Feishu => "feishu",
        ImAppKind::DingTalk => "dingtalk",
        ImAppKind::WeCom => "wecom",
    }
}

fn extract_account_suffix(title: &str, app: ImAppKind) -> Option<String> {
    let cleaned = strip_unread_brackets(title);
    for sep in [" - ", " — ", " | "] {
        if let Some((left, right)) = cleaned.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            let app_name = app.display_name();
            if l.eq_ignore_ascii_case(app_name) && !r.is_empty() {
                return Some(truncate_chars(r, 16));
            }
            if r.eq_ignore_ascii_case(app_name) && !l.is_empty() {
                return Some(truncate_chars(l, 16));
            }
        }
    }
    None
}

fn strip_unread_brackets(title: &str) -> String {
    let mut out = title.trim().to_owned();
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')] {
        while let Some(start) = out.find(open) {
            let Some(rel_end) = out[start..].find(close) else {
                break;
            };
            let end = start + rel_end + close.len_utf8();
            let inside = out[start + open.len_utf8()..start + rel_end]
                .trim()
                .trim_end_matches('+');
            if !inside.is_empty() && inside.bytes().all(|b| b.is_ascii_digit()) {
                out.replace_range(start..end, "");
            } else {
                break;
            }
        }
    }
    out.trim().to_owned()
}
