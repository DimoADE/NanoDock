//! Action side-effects, fine-grained preference sync, alert lifecycle, performance sampling,
//! and TCP RTT probe helpers for [`IslandModuleHub`].

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use nano_config::NanoIslandPreferences;
use shell_island_core::{
    HealthKind, HealthReminderConfig, ImAppKind, IslandAction, IslandAlertBanner, IslandAlertKind,
    IslandServiceProvider, SenseAction,
};
use shell_island_mail::OtpAutoHidePolicy;
use shell_island_sense::{
    SenseServiceConfig, classify_hwnd_im_app, focus_im_app, focus_im_window,
};
use shell_sysmon::{SysmonSampler, terminate_process_safe};
use shell_win32::{copy_text_to_clipboard, open_path_safely};

use super::data_bridge::extract_cached_weather_text;
use super::ecosystem_bridge::{calendar_event_to_ics, is_protected_dev_port_pid};
use super::module_hub::{ActiveFlags, HubMutableState, IslandModuleHub};
use super::page_summary::format_mail_reader_text;
use super::perf_bridge::sample_sys_perf_snapshot;

const PERF_MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(1_500);
const PERF_COMPACT_SAMPLE_INTERVAL: Duration = Duration::from_secs(4);
const MAX_DISMISSED_ALERT_IDS: usize = 32;

impl IslandModuleHub {
    /// Feeds `MailService::take_extracted_invites()` into `DailyService::ingest_mail_ics_invite`
    /// and executes pending OTP copy, HTTPS link open, and full-reader file launch requests.
    pub(crate) fn drain_mail_side_effects(&self) {
        let invites = self.mail.take_extracted_invites();
        let mut ingested_any = false;
        for ev in invites {
            if ev.ignored {
                continue;
            }
            let raw_ics = calendar_event_to_ics(&ev);
            if self
                .daily
                .ingest_mail_ics_invite(&raw_ics, &ev.source_label)
                > 0
            {
                ingested_any = true;
            }
        }
        if ingested_any {
            let _ = self.builtin_plugins.daily.notify_changed();
        }
        if let Some(code) = self.mail.take_pending_copy_otp() {
            let _ = copy_text_to_clipboard(&code);
            let mut st = self.lock_state();
            if st
                .active_alert
                .as_ref()
                .is_some_and(|a| a.kind == IslandAlertKind::OtpVerification)
            {
                st.active_alert = None;
                st.active_alert_expires_at = None;
            }
        }
        if let Some(url) = self.mail.take_pending_open_url()
            && url
                .get(..8)
                .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
            && !self.is_headless
        {
            let _ = open_path_safely(Path::new(&url));
        }
        if let Some(mail_id) = self.mail.take_pending_full_reader()
            && let Some(detail) = self
                .mail
                .snapshot()
                .selected_detail
                .filter(|d| d.mail_id == mail_id)
        {
            let text = format_mail_reader_text(&detail);
            let path = std::env::temp_dir().join("NanoDock_MailReader.txt");
            if std::fs::write(&path, text).is_ok() {
                if !self.is_headless {
                    let _ = open_path_safely(&path);
                }
                let body = if detail.subject.trim().is_empty() {
                    "(无主题)".to_owned()
                } else {
                    detail.subject.clone()
                };
                self.set_info_alert(
                    format!("mail:reader:{mail_id}"),
                    "已打开完整邮件阅读",
                    body,
                );
            }
        }
    }

    pub(super) fn apply_fine_grained_prefs(&self, prefs: &NanoIslandPreferences) {
        self.mail.set_otp_enabled(prefs.mail_otp_enabled);
        self.mail
            .set_otp_auto_hide_policy(OtpAutoHidePolicy::from_secs(prefs.mail_otp_auto_hide_secs));
        self.mail.set_otp_only_notify(prefs.mail_otp_only_notify);
        self.mail
            .set_sync_actions_to_server(prefs.mail_sync_to_server);
        self.daily
            .set_remind_before_mins(prefs.daily_remind_before_mins);
        self.daily.set_health_config(HealthReminderConfig {
            water_enabled: prefs.enable_health,
            water_daily_goal_ml: prefs.health_water_goal_ml.clamp(500, 6000),
            water_cup_ml: prefs.health_water_cup_ml.clamp(50, 1000),
            active_start_hour: 0,
            active_end_hour: 0,
            sedentary_enabled: prefs.enable_health,
            sedentary_interval_mins: prefs.health_sedentary_mins.clamp(15, 180),
            eye_care_enabled: prefs.enable_health,
            eye_care_interval_mins: prefs.health_eye_care_mins.clamp(10, 120),
            ..HealthReminderConfig::default()
        });
        if !prefs.enable_health {
            self.dismiss_active_health_alert(None);
        }

        let want = ActiveFlags::from_prefs(prefs);
        self.sense.update_config(SenseServiceConfig {
            enable_im_monitor: want.messages,
            im_show_preview: prefs.im_show_preview,
            im_enable_wechat: prefs.im_enable_wechat,
            im_enable_qq: prefs.im_enable_qq,
            im_enable_wecom: prefs.im_enable_wecom,
            im_enable_feishu: prefs.im_enable_feishu,
            im_enable_dingtalk: prefs.im_enable_dingtalk,
            enable_privacy_monitor: want.privacy,
            enable_wireless_monitor: want.devices,
            wireless_low_battery_threshold: prefs.wireless_low_battery_threshold.clamp(5, 50) as u8,
            enable_input_hud: want.privacy,
            enable_online_lyrics: want.media && prefs.media_online_lyrics,
            ..SenseServiceConfig::default()
        });

        let mut media = self
            .media_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        media.source_mode = prefs.media_source_mode.min(6);
        media.online_lyrics_enabled = prefs.media_online_lyrics;
        media.lyric_offset_ms = prefs.media_lyric_offset_ms.clamp(-5000, 5000);
        drop(media);
        self.show_resident_perf
            .store(prefs.show_resident_performance, Ordering::Release);
    }

    pub(super) fn handle_sense_or_perf_action(
        &self,
        sense_act: &SenseAction,
        full: &IslandAction,
    ) -> bool {
        match sense_act {
            SenseAction::SetPerfSubTab(tab) => {
                {
                    let mut st = self.lock_state();
                    st.perf_subtab = (*tab).min(1);
                    st.cached_perf.active_subtab = st.perf_subtab;
                }
                self.bump_host_revision();
                self.sample_perf_if_due(true);
                true
            }
            SenseAction::OpenNanoMonitor => {
                if let Some(host) = self.host_bridge() {
                    host.open_monitor_window();
                }
                true
            }
            SenseAction::ReleaseDevPort { pid, port } => {
                self.release_dev_port(*pid, *port);
                true
            }
            SenseAction::RefreshWireless => {
                let handled = self.sense.handle_action(full);
                if let Some(host) = self.host_bridge() {
                    host.refresh_bluetooth_devices_async();
                }
                handled
            }
            SenseAction::RefreshNetworkProxy => {
                self.sample_perf_if_due(true);
                self.trigger_network_rtt_probe(true);
                true
            }
            SenseAction::ToggleCaptureExclude => {
                if let Some(host) = self.host_bridge() {
                    let _ = host.commit_island_preferences(Box::new(|island| {
                        island.exclude_from_capture = !island.exclude_from_capture;
                    }));
                    host.sync_island_preferences_now();
                }
                true
            }
            SenseAction::CancelLiveActivity(task_id) => {
                self.bridge_server.on_live_activity_cancelled(task_id);
                self.live_activities.cancel_activity(task_id)
            }
            SenseAction::FocusImWindow(hwnd) => self.focus_or_wake_im_app(None, *hwnd),
            SenseAction::FocusImApp { app, hwnd } => self.focus_or_wake_im_app(Some(*app), *hwnd),
            _ => self.sense.handle_action(full),
        }
    }

    /// Safely focuses a live IM window or wakes a tray-resident IM client (such as WeChat 4.x
    /// closed to tray) via `IslandHostBridge::wake_tray_resident_im` — never spawning a duplicate
    /// `Weixin.exe` / `WeChat.exe` process.
    fn focus_or_wake_im_app(&self, app: Option<ImAppKind>, hwnd: isize) -> bool {
        if self.is_headless {
            return true;
        }
        if hwnd != 0 && focus_im_window(hwnd) {
            return true;
        }
        let resolved_app = app.or_else(|| classify_hwnd_im_app(hwnd).map(|(k, _)| k));
        if let Some(kind) = resolved_app {
            if focus_im_app(kind, hwnd) {
                return true;
            }
            if let Some(host) = self.host_bridge() {
                return host.wake_tray_resident_im(kind);
            }
        }
        false
    }

    fn release_dev_port(&self, pid: u32, port: u16) {
        if is_protected_dev_port_pid(pid) {
            self.set_info_alert(
                format!("perf:protected:{pid}:{port}"),
                "已拦截端口释放",
                format!("PID {pid}（端口 {port}）属于受保护的系统或核心进程，禁止终止"),
            );
            return;
        }
        match terminate_process_safe(pid, None) {
            Ok(()) => {
                self.set_info_alert(
                    format!("perf:released:{pid}:{port}"),
                    "开发端口已释放",
                    format!("已安全结束占用端口 {port} 的进程 (PID {pid})"),
                );
                self.sample_perf_if_due(true);
            }
            Err(err) => {
                self.set_info_alert(
                    format!("perf:release-err:{pid}:{port}"),
                    "释放端口失败",
                    format!("无法结束 PID {pid}（端口 {port}）：{err}"),
                );
            }
        }
    }

    pub(super) fn set_info_alert(&self, id: String, title: &str, body: String) {
        let banner = IslandAlertBanner {
            id,
            kind: IslandAlertKind::Info,
            title: title.to_owned(),
            body,
            action_label: None,
            action_payload: None,
            ttl_secs: 4,
        };
        let ttl = Duration::from_secs(u64::from(banner.ttl_secs.max(1)));
        {
            let mut st = self.lock_state();
            st.active_alert = Some(banner);
            st.active_alert_expires_at = Some(Instant::now() + ttl);
        }
        self.bump_host_revision();
    }

    pub(super) fn expire_active_alert_if_due(&self) {
        let expired = {
            let mut st = self.lock_state();
            Self::expire_active_alert_locked(&mut st)
        };
        if expired {
            self.bump_host_revision();
        }
    }

    pub(super) fn expire_active_alert_locked(st: &mut HubMutableState) -> bool {
        if st
            .active_alert_expires_at
            .is_some_and(|expires_at| Instant::now() >= expires_at)
        {
            st.active_alert = None;
            st.active_alert_expires_at = None;
            true
        } else {
            false
        }
    }

    pub(super) fn resolve_weather_text(&self) -> String {
        let Some(host) = self.host_bridge() else {
            return String::new();
        };
        match extract_cached_weather_text(host.as_ref()) {
            Some(Some(text)) => {
                let mut st = self.lock_state();
                st.cached_weather_text = text.clone();
                text
            }
            Some(None) => {
                let mut st = self.lock_state();
                st.cached_weather_text.clear();
                String::new()
            }
            None => self.lock_state().cached_weather_text.clone(),
        }
    }

    pub(super) fn dispatch_alert_payload(&self, payload: &str, full: &IslandAction) -> bool {
        if let Some(code) = payload.strip_prefix("copy_otp:") {
            let _ = copy_text_to_clipboard(code.trim());
            return true;
        }
        if let Some(page_id) = payload.strip_prefix("open_page:") {
            let page = page_id.trim().to_owned();
            if let Some(handle) = self
                .island_handle
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
            {
                handle.update(move |st, tx| {
                    st.open_page_and_expand(&page);
                    tx.wake_after(Duration::ZERO);
                });
            }
            return true;
        }
        if payload.starts_with("open_mail:") {
            let handled = self.mail.handle_action(full);
            if handled {
                let _ = self.builtin_plugins.mail.notify_changed();
            }
            self.drain_mail_side_effects();
            if let Some(handle) = self
                .island_handle
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
            {
                handle.update(|st, tx| {
                    st.open_page_and_expand("__mail__");
                    tx.wake_after(Duration::ZERO);
                });
            }
            return handled;
        }
        if let Some(raw_hwnd) = payload.strip_prefix("focus_im:")
            && let Ok(hwnd) = raw_hwnd.parse::<isize>()
        {
            return self.focus_or_wake_im_app(None, hwnd);
        }
        let trimmed = payload.trim();
        if trimmed
            .get(..8)
            .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
        {
            if !self.is_headless {
                let _ = open_path_safely(Path::new(trimmed));
            }
            return true;
        }
        if self.daily.handle_action(full) {
            let _ = self.builtin_plugins.daily.notify_changed();
            return true;
        }
        if self.ai.handle_action(full) {
            let _ = self.builtin_plugins.ai.notify_changed();
            return true;
        }
        if self.sense.handle_action(full) {
            let _ = self.builtin_plugins.sense.notify_changed();
            return true;
        }
        false
    }

    pub(super) fn dismiss_active_health_alert(&self, kind: Option<HealthKind>) {
        let matched_id = {
            let st = self.lock_state();
            st.active_alert
                .as_ref()
                .filter(|alert| matches_health_alert_kind(alert, kind))
                .map(|alert| alert.id.clone())
        };
        if let Some(alert_id) = matched_id {
            self.dismiss_alert(&alert_id);
        }
    }

    pub(super) fn dismiss_alert(&self, alert_id: &str) {
        let mut changed = false;
        {
            let mut st = self.lock_state();
            if st.active_alert.as_ref().is_some_and(|a| a.id == alert_id) {
                st.active_alert = None;
                st.active_alert_expires_at = None;
                changed = true;
            }
            if !alert_id.is_empty() && !st.dismissed_alert_ids.iter().any(|id| id == alert_id) {
                if st.dismissed_alert_ids.len() >= MAX_DISMISSED_ALERT_IDS {
                    st.dismissed_alert_ids.remove(0);
                }
                st.dismissed_alert_ids.push(alert_id.to_owned());
            }
        }
        if changed {
            self.bump_host_revision();
        }
    }

    pub(super) fn collect_service_alerts(&self) {
        let mut incoming = Vec::new();
        incoming.extend(self.mail.take_alerts());
        incoming.extend(self.daily.take_alerts());
        incoming.extend(self.ai.take_alerts());
        incoming.extend(self.sense.take_alerts());
        if incoming.is_empty() {
            return;
        }
        let mut changed = false;
        {
            let mut st = self.lock_state();
            if Self::expire_active_alert_locked(&mut st) {
                changed = true;
            }
            for banner in incoming {
                if st.dismissed_alert_ids.iter().any(|id| id == &banner.id) {
                    continue;
                }
                let replace = st
                    .active_alert
                    .as_ref()
                    .is_none_or(|cur| banner.kind.priority() >= cur.kind.priority());
                if replace {
                    let ttl = Duration::from_secs(u64::from(banner.ttl_secs.max(1)));
                    st.active_alert = Some(banner);
                    st.active_alert_expires_at = Some(Instant::now() + ttl);
                    changed = true;
                }
            }
        }
        if changed {
            self.bump_host_revision();
        }
    }

    pub(super) fn sample_perf_if_due(&self, force: bool) {
        let need_full = force
            || self.is_headless
            || self.ui_expanded.load(Ordering::Acquire)
            || self.has_detached_perf.load(Ordering::Acquire);
        let resident_perf = self.show_resident_perf.load(Ordering::Acquire);

        let (subtab, include_processes, include_ports, include_hardware, prev_snap) = {
            let st = self.lock_state();
            if !st.flags.perf {
                return;
            }
            if !need_full {
                if !resident_perf && st.last_perf_sample.is_some() {
                    return;
                }
                if st
                    .last_perf_sample
                    .is_some_and(|prev| prev.elapsed() < PERF_COMPACT_SAMPLE_INTERVAL)
                {
                    return;
                }
            } else if !force
                && st.last_perf_was_full
                && st
                    .last_perf_sample
                    .is_some_and(|prev| prev.elapsed() < PERF_MIN_SAMPLE_INTERVAL)
            {
                return;
            }
            let subtab = st.perf_subtab;
            let include_procs = need_full;
            let include_ports = need_full && (force || subtab == 1);
            let include_hw = need_full && !self.is_headless;
            let prev = (!need_full).then(|| st.cached_perf.clone());
            (subtab, include_procs, include_ports, include_hw, prev)
        };
        let host = self.host_bridge();
        let net_probe = self.network_rtt.cached_snapshot();
        let perf = {
            let mut sampler_guard = self
                .perf_sampler
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut disk_hist_guard = self
                .perf_disk_history
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let sampler = sampler_guard.get_or_insert_with(SysmonSampler::new);
            sample_sys_perf_snapshot(
                sampler,
                &mut disk_hist_guard,
                subtab,
                include_processes,
                include_ports,
                include_hardware,
                prev_snap.as_ref(),
                host.as_deref(),
                &net_probe,
            )
        };
        let mut updated = false;
        {
            let mut st = self.lock_state();
            if st.flags.perf {
                if st.cached_perf != perf {
                    updated = true;
                }
                st.cached_perf = perf;
                st.last_perf_sample = Some(Instant::now());
                st.last_perf_was_full = need_full;
            }
        }
        if updated {
            self.bump_host_revision();
        }
    }

    pub(super) fn trigger_network_rtt_probe(&self, force: bool) {
        if self.is_headless {
            return;
        }
        let (network_on, tun_active) = {
            let st = self.lock_state();
            (st.flags.network, st.cached_perf.proxy.tun_active)
        };
        if !network_on {
            return;
        }
        let is_online = self
            .host_bridge()
            .and_then(|h| h.last_network_status().map(|n| n.connected))
            .unwrap_or(true);
        let state_arc = Arc::clone(&self.state);
        let rtt_arc = Arc::clone(&self.network_rtt);
        let host_rev_arc = Arc::clone(&self.host_revision);
        let weak_hub = self
            .self_weak
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let handle_arc = Arc::clone(&self.island_handle);
        self.network_rtt
            .maybe_trigger_async(is_online, tun_active, force, move || {
                let measured = rtt_arc.cached_snapshot();
                let updated_proxy = {
                    let mut st = state_arc.lock().unwrap_or_else(PoisonError::into_inner);
                    if !st.flags.perf {
                        None
                    } else {
                        let proxy = &mut st.cached_perf.proxy;
                        let changed = proxy.latency_ms != measured.latency_ms
                            || proxy.public_ip != measured.public_ip
                            || proxy.ip_location != measured.ip_location;
                        if changed {
                            proxy.latency_ms = measured.latency_ms;
                            proxy.public_ip = measured.public_ip;
                            proxy.ip_location = measured.ip_location;
                            Some(proxy.clone())
                        } else {
                            None
                        }
                    }
                };
                if let Some(proxy) = updated_proxy {
                    host_rev_arc.fetch_add(1, Ordering::AcqRel);
                    if let Some(hub) = weak_hub.upgrade() {
                        hub.push_snapshot_to_ui();
                    } else if let Some(h) = handle_arc
                        .read()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone()
                    {
                        h.update(move |ui_state, tx| {
                            ui_state.hub.perf.proxy = proxy;
                            tx.wake_after(Duration::ZERO);
                        });
                    }
                }
            });
    }
}

fn matches_health_alert_kind(alert: &IslandAlertBanner, kind: Option<HealthKind>) -> bool {
    if alert.kind != IslandAlertKind::HealthReminder {
        return false;
    }
    match kind {
        None => true,
        Some(HealthKind::Water) => {
            alert.id.starts_with("health-water-")
                || alert
                    .action_payload
                    .as_deref()
                    .is_some_and(|p| p.starts_with("health:water:"))
        }
        Some(HealthKind::Sedentary) => {
            alert.id.starts_with("health-sedentary-")
                || alert.action_payload.as_deref() == Some("health:ack:sedentary")
        }
        Some(HealthKind::EyeCare) => {
            alert.id.starts_with("health-eyecare-")
                || alert.action_payload.as_deref() == Some("health:ack:eye_care")
        }
    }
}
