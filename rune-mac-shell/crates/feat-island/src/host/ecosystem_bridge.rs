//! Decoupled ecosystem bridges for NanoIsland:
//! - [`NanoDockShelfBridge`]: OS open, NanoFiles reveal & Drop Shelf sync, NanoArchive streaming
//!   compression piped into [`LiveActivityBus`], NanoShot WinRT offline OCR & desktop pin.
//! - Direct `shell-sysmon` projection into [`NetworkProxySummary`] + protected-process guard for
//!   [`shell_island_core::SenseAction::ReleaseDevPort`].
//! - RFC 5545 `.ics` serializer bridging `MailService::take_extracted_invites()` into
//!   `DailyService::ingest_mail_ics_invite(...)`, plus local clock & lunar label helpers.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use nano_i18n::{AppUserError, UiLocale};
use nano_shell_api::{SharedShelfOrigin, global_shared_shelf_hub};
use shell_archive::ops::{CancelToken, PauseFlag, ProgressReporter, run_compress};
use shell_archive::{CompressFormat, CompressLevel, CompressSpec, SplitPreset, TaskKind};
use shell_capture::{RgbaBuffer, copy_image_to_clipboard, recognize_rgba};
use shell_island_core::{
    CalendarEvent, IslandServiceProvider, LiveActivityEntry, LiveActivityKind, NetworkProxySummary,
};
use shell_island_daily::lunar_short_label;
use shell_island_shelf::ShelfEcosystemBridge;
use shell_sysmon::SystemSnapshot;
use shell_win32::{
    copy_text_to_clipboard, is_protected_system_process, local_utc_offset_secs,
    nt_query_process_image_path_by_pid, open_path_safely, reveal_in_explorer,
    write_clipboard_file_paths,
};

use super::bridge_api::IslandHostBridge;
use super::live_activity::LiveActivityBus;
use super::network_probe::{NetworkProbeSnapshot, read_windows_system_proxy_server};
use super::shared_shelf_sync::paths_to_shared_shelf_items;

const PROTECTED_EXTRA_EXE_NAMES: &[&str] = &[
    "system",
    "registry",
    "services.exe",
    "svchost.exe",
    "wininit.exe",
    "explorer.exe",
    "dwm.exe",
    "csrss.exe",
    "winlogon.exe",
    "lsass.exe",
    "smss.exe",
    "shell-app.exe",
    "nanodock.exe",
];

/// Concrete NanoDock ecosystem bridge injected into `shell-island-shelf::ShelfService`.
pub(crate) struct NanoDockShelfBridge {
    host: Arc<RwLock<Option<Arc<dyn IslandHostBridge>>>>,
    live_activities: Arc<LiveActivityBus>,
}

impl NanoDockShelfBridge {
    pub(crate) fn new(
        host: Arc<RwLock<Option<Arc<dyn IslandHostBridge>>>>,
        live_activities: Arc<LiveActivityBus>,
    ) -> Self {
        Self {
            host,
            live_activities,
        }
    }

    fn host_bridge(&self) -> Option<Arc<dyn IslandHostBridge>> {
        self.host
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn locale(&self) -> UiLocale {
        self.host_bridge()
            .map(|b| b.locale())
            .unwrap_or_default()
    }
}

impl ShelfEcosystemBridge for NanoDockShelfBridge {
    fn open_file(&self, path: &str) -> Result<String, String> {
        let locale = self.locale();
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(AppUserError::IslandFilePathEmpty.localize(locale));
        }
        open_path_safely(Path::new(trimmed))
            .map(|()| AppUserError::IslandFileOpened.localize(locale))
            .map_err(|err| AppUserError::IslandFileOpenFailed(err.to_string()).localize(locale))
    }

    fn reveal_in_nano_files(&self, path: &str) -> Result<String, String> {
        let locale = self.locale();
        let p = Path::new(path.trim());
        if p.as_os_str().is_empty() {
            return Err(AppUserError::IslandFilePathEmpty.localize(locale));
        }
        let (dir, select) = if p.is_dir() {
            (p.to_path_buf(), None)
        } else {
            (
                p.parent().unwrap_or(p).to_path_buf(),
                Some(p.to_path_buf()),
            )
        };
        if let Some(host) = self.host_bridge()
            && host.reveal_in_files(dir, select)
        {
            return Ok(AppUserError::IslandRevealedInNanoFiles.localize(locale));
        }
        reveal_in_explorer(p)
            .map(|()| AppUserError::IslandRevealedInExplorer.localize(locale))
            .map_err(|err| AppUserError::IslandFileRevealFailed(err.to_string()).localize(locale))
    }

    fn pack_files_archive(&self, paths: &[String], format: &str) -> Result<String, String> {
        let locale = self.locale();
        let sources: Vec<PathBuf> = paths
            .iter()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty() && p.exists())
            .collect();
        if sources.is_empty() {
            return Err(AppUserError::IslandShelfFilesMissingForArchive.localize(locale));
        }
        let compress_fmt = parse_compress_format(format);
        let badge = compress_fmt.to_archive_format().badge();
        let output_path = build_archive_output_path(&sources[0], compress_fmt);
        let title = output_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("NanoIsland.{badge}"));

        let now_ms = current_unix_millis();
        let task_id = format!("island-archive-{now_ms}");
        let cancel = CancelToken::new();
        let pause = PauseFlag::new();
        let cancel_for_bus = cancel.clone();
        self.live_activities
            .register_cancel_handler(task_id.clone(), move || cancel_for_bus.cancel());
        self.live_activities.upsert_activity(LiveActivityEntry {
            task_id: task_id.clone(),
            kind: LiveActivityKind::Archive,
            title: title.clone(),
            detail: AppUserError::IslandArchivePreparing {
                count: sources.len(),
                format_badge: badge.to_owned(),
            }
            .localize(locale),
            progress_01: 0.02,
            cancellable: true,
        });

        let spec = CompressSpec {
            sources,
            output_path,
            format: compress_fmt,
            level: CompressLevel::Normal,
            encryption: None,
            split: SplitPreset::None,
            exclude_os_junk: true,
            exclude_dev_build_dirs: false,
            comment: None,
            flatten_roots: false,
        };
        let bus = Arc::clone(&self.live_activities);
        let worker_task_id = task_id.clone();
        let worker_title = title.clone();
        let spawned = thread::Builder::new()
            .name("nanoisland-archive-pack".to_owned())
            .spawn(move || {
                let bus_cb = Arc::clone(&bus);
                let tid_cb = worker_task_id.clone();
                let title_cb = worker_title.clone();
                let mut reporter = ProgressReporter::new(
                    now_ms,
                    TaskKind::Compress,
                    worker_title,
                    badge,
                    move |snap| {
                        let detail = if snap.current_entry.trim().is_empty() {
                            AppUserError::IslandArchiveProgressItems {
                                completed: snap.completed_items,
                                total: snap.total_items.max(1),
                            }
                            .localize(locale)
                        } else {
                            snap.current_entry.clone()
                        };
                        bus_cb.upsert_activity(LiveActivityEntry {
                            task_id: tid_cb.clone(),
                            kind: LiveActivityKind::Archive,
                            title: title_cb.clone(),
                            detail,
                            progress_01: snap.progress_fraction(),
                            cancellable: true,
                        });
                    },
                );
                let _ = run_compress(&spec, &cancel, &pause, &mut reporter);
                bus.finish_activity(&worker_task_id);
            });
        if let Err(err) = spawned {
            self.live_activities.finish_activity(&task_id);
            return Err(
                AppUserError::IslandArchiveStartThreadFailed(err.to_string()).localize(locale),
            );
        }
        Ok(AppUserError::IslandArchivePackingBackground(title).localize(locale))
    }

    fn sync_to_nano_files_shelf(&self, paths: &[String]) -> Result<String, String> {
        let locale = self.locale();
        let buf_paths: Vec<PathBuf> = paths
            .iter()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if buf_paths.is_empty() {
            return Err(AppUserError::IslandShelfEmptyNothingToSync.localize(locale));
        }
        let shared_items = paths_to_shared_shelf_items(paths);
        if !shared_items.is_empty() {
            let _ = global_shared_shelf_hub()
                .replace_items(SharedShelfOrigin::NanoIsland, shared_items);
        }
        let copied = write_clipboard_file_paths(0, &buf_paths, false);
        if let Some(host) = self.host_bridge() {
            let parent = buf_paths[0].parent().map(Path::to_path_buf);
            host.open_files(parent);
            if copied {
                return Ok(
                    AppUserError::IslandShelfSyncedWithClipboard(buf_paths.len()).localize(locale)
                );
            }
            return Ok(AppUserError::IslandShelfOpenedNanoFiles(buf_paths.len()).localize(locale));
        }
        if copied {
            Ok(AppUserError::IslandShelfCopiedToClipboard(buf_paths.len()).localize(locale))
        } else {
            Err(AppUserError::IslandShelfSyncFailed.localize(locale))
        }
    }

    fn ocr_extract_text(&self, image_path: &str) -> Result<String, String> {
        let locale = self.locale();
        let rgba = decode_image_rgba(image_path, locale)?;
        match recognize_rgba(&rgba, None) {
            Ok(res) => {
                let text = res.full_text.trim();
                if text.is_empty() {
                    return Ok(AppUserError::IslandOcrNoTextFound.localize(locale));
                }
                let _ = copy_text_to_clipboard(text);
                Ok(AppUserError::IslandOcrExtractedChars(text.chars().count()).localize(locale))
            }
            Err(err) => Err(AppUserError::IslandOcrUnavailable(err.to_string()).localize(locale)),
        }
    }

    fn pin_image_to_desktop(&self, image_path: &str) -> Result<String, String> {
        let locale = self.locale();
        let rgba = decode_image_rgba(image_path, locale)?;
        copy_image_to_clipboard(&rgba).map_err(|err| {
            AppUserError::IslandPinImagePrepFailed(err.to_string()).localize(locale)
        })?;
        if let Some(host) = self.host_bridge()
            && host.trigger_shot_pin_clipboard()
        {
            return Ok(AppUserError::IslandPinImageSuccess.localize(locale));
        }
        Ok(AppUserError::IslandPinImageCopiedFallback.localize(locale))
    }
}

pub(crate) fn decode_image_rgba(image_path: &str, locale: UiLocale) -> Result<RgbaBuffer, String> {
    let trimmed = image_path.trim();
    if trimmed.is_empty() {
        return Err(AppUserError::IslandImagePathEmpty.localize(locale));
    }
    let dyn_img = image::open(trimmed)
        .map_err(|err| AppUserError::IslandImageReadFailed(err.to_string()).localize(locale))?;
    let rgba = dyn_img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(RgbaBuffer {
        width,
        height,
        pixels: rgba.into_raw(),
    })
}

fn parse_compress_format(raw: &str) -> CompressFormat {
    match raw.trim().to_ascii_lowercase().as_str() {
        "7z" | "sevenz" => CompressFormat::SevenZ,
        "tar.gz" | "tgz" => CompressFormat::TarGz,
        "tar.xz" | "txz" => CompressFormat::TarXz,
        "tar" => CompressFormat::Tar,
        _ => CompressFormat::Zip,
    }
}

fn build_archive_output_path(first_source: &Path, format: CompressFormat) -> PathBuf {
    let ext = format.to_archive_format().canonical_ext();
    let parent = first_source
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let stem = first_source
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("NanoIsland_Shelf");
    let ts = current_unix_secs();
    parent.join(format!("{stem}_{ts}.{ext}"))
}

/// Checks whether `pid` belongs to the current shell or a critical Windows process that MUST NOT
/// be terminated via `SenseAction::ReleaseDevPort`. Uses handle-less NTDLL image query.
pub(crate) fn is_protected_dev_port_pid(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    let exe_path = nt_query_process_image_path_by_pid(pid);
    if is_protected_system_process(exe_path.as_deref()) {
        return true;
    }
    exe_path
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            PROTECTED_EXTRA_EXE_NAMES
                .iter()
                .any(|blocked| blocked.eq_ignore_ascii_case(name))
        })
}

fn is_tunnel_proxy_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "tun", "clash", "mihomo", "sing-box", "wireguard", "tailscale", "vpn", "wintun",
        "openvpn", "nordlynx", "warp",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn is_virtual_or_tunnel_adapter_name(name: &str) -> bool {
    if is_tunnel_proxy_adapter_name(name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    [
        "vethernet", "hyper-v", "wsl", "vmware", "virtualbox", "vbox", "docker", "loopback",
        "teredo", "isatap", "bluetooth", "zerotier", "hamachi", "tap",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn find_active_physical_adapter_name(snap: &SystemSnapshot) -> Option<String> {
    let mut best: Option<(&shell_sysmon::NetworkAdapterSummary, u8)> = None;
    for adapter in &snap.network.adapters {
        if (!adapter.is_up && !adapter.is_connected)
            || adapter.name.trim().is_empty()
            || is_virtual_or_tunnel_adapter_name(&adapter.name)
        {
            continue;
        }
        let has_routable_ip = !adapter.ipv4.trim().is_empty()
            && !adapter.ipv4.starts_with("127.")
            && !adapter.ipv4.starts_with("169.254.");
        let score = u8::from(adapter.is_connected) * 4
            + u8::from(has_routable_ip) * 2
            + u8::from(adapter.rx_bytes_per_sec > 0 || adapter.tx_bytes_per_sec > 0);
        if best.is_none_or(|(_, prev)| score > prev) {
            best = Some((adapter, score));
        }
    }
    best.map(|(a, _)| a.name.trim().to_owned())
}

fn resolve_physical_network_name(
    snap: &SystemSnapshot,
    bridge: Option<&dyn IslandHostBridge>,
) -> String {
    if let Some(host) = bridge
        && let Some(net) = host.last_network_status()
    {
        let locale = host.locale();
        if net.wifi_connected {
            return net
                .ssid
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| "Wi-Fi".to_owned());
        }
        if net.is_ethernet {
            return locale.strings().cc_ethernet.to_owned();
        }
        if net.connected {
            return find_active_physical_adapter_name(snap)
                .unwrap_or_else(|| locale.strings().cc_connected.to_owned());
        }
        return AppUserError::IslandNetworkOffline.localize(locale);
    }
    find_active_physical_adapter_name(snap).unwrap_or_default()
}

pub(crate) fn build_network_proxy_summary(
    snap: &SystemSnapshot,
    bridge: Option<&dyn IslandHostBridge>,
    probe: &NetworkProbeSnapshot,
) -> NetworkProxySummary {
    let locale = bridge.map(IslandHostBridge::locale).unwrap_or_default();
    let is_offline = bridge
        .and_then(IslandHostBridge::last_network_status)
        .is_some_and(|n| !n.connected);
    let network_name = resolve_physical_network_name(snap, bridge);
    let (latency_ms, public_ip, ip_location) = if is_offline {
        (None, String::new(), String::new())
    } else {
        (
            probe.latency_ms,
            probe.public_ip.clone(),
            probe.ip_location.clone(),
        )
    };
    if let Some(tun) = snap
        .network
        .adapters
        .iter()
        .find(|a| (a.is_up || a.is_connected) && is_tunnel_proxy_adapter_name(&a.name))
    {
        return NetworkProxySummary {
            tun_active: true,
            proxy_label: tun.name.clone(),
            exit_region: "TUN".to_owned(),
            latency_ms,
            network_name,
            public_ip,
            ip_location,
        };
    }
    if !is_offline
        && let Some(proxy_srv) = read_windows_system_proxy_server()
    {
        return NetworkProxySummary {
            tun_active: true,
            proxy_label: proxy_srv,
            exit_region: AppUserError::IslandNetworkSystemProxy.localize(locale),
            latency_ms,
            network_name,
            public_ip,
            ip_location,
        };
    }
    NetworkProxySummary {
        tun_active: false,
        proxy_label: if is_offline {
            AppUserError::IslandNetworkOffline.localize(locale)
        } else {
            AppUserError::IslandNetworkDirect.localize(locale)
        },
        exit_region: if is_offline {
            "--".to_owned()
        } else {
            AppUserError::IslandNetworkDirect.localize(locale)
        },
        latency_ms,
        network_name,
        public_ip,
        ip_location,
    }
}

/// Serializes an extracted mail [`CalendarEvent`] into RFC 5545 `.ics` text so it can be fed
/// cleanly into `DailyService::ingest_mail_ics_invite(...)`.
pub(crate) fn calendar_event_to_ics(ev: &CalendarEvent) -> String {
    let uid = if ev.dedup_key.trim().is_empty() {
        ev.id.as_str()
    } else {
        ev.dedup_key.as_str()
    };
    let mut out = String::with_capacity(256);
    out.push_str("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n");
    out.push_str(&format!("UID:{}\r\n", escape_ics_field(uid)));
    out.push_str(&format!("SUMMARY:{}\r\n", escape_ics_field(&ev.title)));
    if ev.all_day {
        let (sy, sm, sd, _, _) = unix_to_ymd_hm(ev.start_unix_secs, 0);
        let (ey, em, ed, _, _) =
            unix_to_ymd_hm(ev.end_unix_secs.max(ev.start_unix_secs + 86_400), 0);
        out.push_str(&format!("DTSTART;VALUE=DATE:{sy:04}{sm:02}{sd:02}\r\n"));
        out.push_str(&format!("DTEND;VALUE=DATE:{ey:04}{em:02}{ed:02}\r\n"));
    } else {
        out.push_str(&format!("DTSTART:{}\r\n", format_ics_utc(ev.start_unix_secs)));
        out.push_str(&format!(
            "DTEND:{}\r\n",
            format_ics_utc(ev.end_unix_secs.max(ev.start_unix_secs + 1800))
        ));
    }
    if !ev.location.trim().is_empty() {
        out.push_str(&format!("LOCATION:{}\r\n", escape_ics_field(&ev.location)));
    }
    if let Some(url) = &ev.meeting_url
        && !url.trim().is_empty()
    {
        out.push_str(&format!("URL:{}\r\n", url.trim()));
    }
    out.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
    out
}

fn escape_ics_field(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

fn format_ics_utc(unix_secs: i64) -> String {
    let (y, m, d, hh, mm) = unix_to_ymd_hm(unix_secs, 0);
    let ss = unix_secs.rem_euclid(60);
    format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z")
}

/// Computes local `(clock_hh_mm, lunar_short_label)` using current wall clock and OS UTC offset.
pub(crate) fn local_clock_and_lunar() -> (String, String) {
    let now = current_unix_secs();
    let offset = local_utc_offset_secs();
    let (y, m, d, hh, mm) = unix_to_ymd_hm(now, offset);
    (format!("{hh:02}:{mm:02}"), lunar_short_label(y, m, d))
}

/// Returns current Unix timestamp in seconds.
pub(crate) fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn current_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Pure Howard Hinnant civil-from-days conversion returning `(year, month, day, hour, minute)`.
pub(crate) fn unix_to_ymd_hm(unix_secs: i64, offset_secs: i32) -> (i32, u8, u8, u8, u8) {
    let local = unix_secs.saturating_add(i64::from(offset_secs));
    let days = local.div_euclid(86_400);
    let sec_of_day = local.rem_euclid(86_400);
    let hh = (sec_of_day / 3600) as u8;
    let mm = ((sec_of_day % 3600) / 60) as u8;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m, d, hh, mm)
}

pub(crate) fn reconcile_service(service: &dyn IslandServiceProvider, want_running: bool) {
    let is_running = service.status().running;
    if want_running && !is_running {
        service.start();
    } else if !want_running && is_running {
        service.stop();
    }
}

pub(crate) fn default_daily_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join("island_daily.json")
}
