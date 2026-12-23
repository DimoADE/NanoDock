//! Decoupled ecosystem bridges for NanoIsland v2:
//! - [`NanoDockShelfBridge`]: OS open, NanoFiles reveal & Drop Shelf sync, NanoArchive streaming
//!   compression piped into [`LiveActivityBus`], NanoShot WinRT offline OCR & desktop pin.
//! - Direct `shell-sysmon` projection into [`SysPerfSnapshot`] + protected-process guard for
//!   [`shell_island_core::SenseAction::ReleaseDevPort`].
//! - RFC 5545 `.ics` serializer bridging `MailService::take_extracted_invites()` into
//!   `DailyService::ingest_mail_ics_invite(...)`, plus local clock & lunar label helpers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use shell_archive::ops::{CancelToken, PauseFlag, ProgressReporter, run_compress};
use shell_archive::{CompressFormat, CompressLevel, CompressSpec, SplitPreset, TaskKind};
use shell_capture::{RgbaBuffer, copy_image_to_clipboard, recognize_rgba};
use shell_island_core::{
    AiAction, AiAgentStatus, CalendarEvent, DailyAction, IslandAction, IslandHubSnapshot,
    IslandServiceProvider, ListeningPortEntry, LiveActivityEntry, LiveActivityKind, MailAction,
    MailDetail, NetworkProxySummary, SenseAction, ShelfAction, SysPerfSnapshot, TopProcessEntry,
};
use shell_island_daily::lunar_short_label;
use shell_island_shelf::ShelfEcosystemBridge;
use shell_sysmon::{SampleOptions, SysmonSampler, SystemSnapshot};
use shell_win32::{
    copy_text_to_clipboard, is_protected_system_process, local_utc_offset_secs,
    nt_query_process_image_path_by_pid, open_path_safely, reveal_in_explorer,
    write_clipboard_file_paths,
};

use crate::state::{ShellRuntime, ShotTriggerAction};

use super::live_activity::LiveActivityBus;
use super::module_hub_media::{NetworkProbeSnapshot, read_windows_system_proxy_server};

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
    runtime: Arc<RwLock<Option<Weak<ShellRuntime>>>>,
    live_activities: Arc<LiveActivityBus>,
}

impl NanoDockShelfBridge {
    pub(crate) fn new(
        runtime: Arc<RwLock<Option<Weak<ShellRuntime>>>>,
        live_activities: Arc<LiveActivityBus>,
    ) -> Self {
        Self {
            runtime,
            live_activities,
        }
    }

    fn upgrade_runtime(&self) -> Option<Arc<ShellRuntime>> {
        self.runtime
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(Weak::upgrade)
    }
}

impl ShelfEcosystemBridge for NanoDockShelfBridge {
    fn open_file(&self, path: &str) -> Result<String, String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("文件路径为空".to_owned());
        }
        open_path_safely(Path::new(trimmed))
            .map(|()| "已打开文件".to_owned())
            .map_err(|err| format!("打开文件失败：{err}"))
    }

    fn reveal_in_nano_files(&self, path: &str) -> Result<String, String> {
        let p = Path::new(path.trim());
        if p.as_os_str().is_empty() {
            return Err("文件路径为空".to_owned());
        }
        let (dir, select) = if p.is_dir() {
            (p.to_path_buf(), None)
        } else {
            (
                p.parent().unwrap_or(p).to_path_buf(),
                Some(p.to_path_buf()),
            )
        };
        if let Some(rt) = self.upgrade_runtime()
            && rt.reveal_in_files(dir, select)
        {
            return Ok("已在 NanoFiles 中定位".to_owned());
        }
        reveal_in_explorer(p)
            .map(|()| "已在文件资源管理器中定位".to_owned())
            .map_err(|err| format!("定位文件失败：{err}"))
    }

    fn pack_files_archive(&self, paths: &[String], format: &str) -> Result<String, String> {
        let sources: Vec<PathBuf> = paths
            .iter()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty() && p.exists())
            .collect();
        if sources.is_empty() {
            return Err("暂存文件不存在，无法打包".to_owned());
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
            detail: format!("准备打包 {} 项 ({badge})", sources.len()),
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
                            format!("{}/{} 项", snap.completed_items, snap.total_items.max(1))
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
            return Err(format!("启动打包线程失败：{err}"));
        }
        Ok(format!("正在后台打包为 {title}"))
    }

    fn sync_to_nano_files_shelf(&self, paths: &[String]) -> Result<String, String> {
        let buf_paths: Vec<PathBuf> = paths
            .iter()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if buf_paths.is_empty() {
            return Err("暂存架为空，无需同步".to_owned());
        }
        let copied = write_clipboard_file_paths(0, &buf_paths, false);
        if let Some(rt) = self.upgrade_runtime() {
            let parent = buf_paths[0].parent().map(Path::to_path_buf);
            rt.open_files(parent);
            if copied {
                return Ok(format!(
                    "已同步 {} 项到 NanoFiles（并写入剪贴板暂存）",
                    buf_paths.len()
                ));
            }
            return Ok(format!("已打开 NanoFiles（共 {} 项暂存文件）", buf_paths.len()));
        }
        if copied {
            Ok(format!("已复制 {} 项文件到剪贴板以同步至 NanoFiles", buf_paths.len()))
        } else {
            Err("同步 NanoFiles 暂存架失败".to_owned())
        }
    }

    fn ocr_extract_text(&self, image_path: &str) -> Result<String, String> {
        let rgba = decode_image_rgba(image_path)?;
        match recognize_rgba(&rgba, None) {
            Ok(res) => {
                let text = res.full_text.trim();
                if text.is_empty() {
                    return Ok("离线 OCR 完成：未识别到文字".to_owned());
                }
                let _ = copy_text_to_clipboard(text);
                Ok(format!("OCR 已提取并复制 {} 字", text.chars().count()))
            }
            Err(err) => Err(format!("离线 OCR 不可用：{err}")),
        }
    }

    fn pin_image_to_desktop(&self, image_path: &str) -> Result<String, String> {
        let rgba = decode_image_rgba(image_path)?;
        copy_image_to_clipboard(&rgba).map_err(|err| format!("准备贴图失败：{err}"))?;
        if let Some(rt) = self.upgrade_runtime() {
            rt.trigger_shot_action(ShotTriggerAction::PinClipboard);
            return Ok("已通过 NanoShot 贴图到桌面".to_owned());
        }
        Ok("图片已复制到剪贴板，可按 NanoShot 贴图快捷键置顶".to_owned())
    }
}

fn decode_image_rgba(image_path: &str) -> Result<RgbaBuffer, String> {
    let trimmed = image_path.trim();
    if trimmed.is_empty() {
        return Err("图片路径为空".to_owned());
    }
    let dyn_img = image::open(trimmed).map_err(|err| format!("读取图片失败：{err}"))?;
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

/// Samples a fresh [`SysPerfSnapshot`] directly from `shell-sysmon` (`SysmonSampler`) plus
/// lightweight network/TUN summary and cached RTT/GeoIP telemetry from `ShellRuntime`.
pub(crate) fn sample_sys_perf_snapshot(
    sampler: &mut SysmonSampler,
    active_subtab: u8,
    include_details: bool,
    runtime: Option<&ShellRuntime>,
    network_probe: &NetworkProbeSnapshot,
) -> SysPerfSnapshot {
    let snap: SystemSnapshot = if include_details {
        sampler.sample_l1(SampleOptions {
            include_processes: true,
            include_static_meta: false,
            include_ports: true,
            include_gpu_disk: true,
            include_nvme_health: false,
            include_cmdline: false,
            include_startup: false,
            include_services: false,
            include_cpu_temp: false,
        })
    } else {
        sampler.sample_l0()
    };

    let mut top_procs = snap.processes.clone();
    top_procs.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| b.working_set_bytes.cmp(&a.working_set_bytes))
    });
    let top_processes: Vec<TopProcessEntry> = top_procs
        .into_iter()
        .take(6)
        .map(|p| TopProcessEntry {
            pid: p.pid,
            name: p.name,
            cpu_percent: p.cpu_percent,
            memory_mb: (p.working_set_bytes / (1024 * 1024)) as u32,
        })
        .collect();

    let mut ports: Vec<ListeningPortEntry> = snap
        .network
        .ports
        .iter()
        .filter(|p| {
            p.local_port > 0
                && p.pid > 4
                && (p.state.eq_ignore_ascii_case("LISTEN") || p.state.is_empty())
        })
        .map(|p| ListeningPortEntry {
            protocol: p.protocol.as_str().to_owned(),
            port: p.local_port,
            pid: p.pid,
            process_name: p.process_name.clone(),
        })
        .collect();
    ports.sort_by_key(|p| (p.port, p.pid));
    ports.dedup_by(|a, b| a.port == b.port && a.pid == b.pid && a.protocol == b.protocol);
    ports.truncate(12);

    let proxy = build_network_proxy_summary(&snap, runtime, network_probe);
    let mem_used_gb = snap.memory.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mem_total_gb = snap.memory.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let vram_text = if snap.gpu.dedicated_total_bytes > 0 {
        let used = snap.gpu.dedicated_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let total = snap.gpu.dedicated_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("{used:.1}/{total:.1} GB")
    } else {
        "--".to_owned()
    };
    let disk_r = snap.disk.read_bytes_per_sec as f64 / (1024.0 * 1024.0);
    let disk_w = snap.disk.write_bytes_per_sec as f64 / (1024.0 * 1024.0);

    SysPerfSnapshot {
        active_subtab,
        cpu_percent: snap.cpu.total_percent,
        gpu_percent: snap.gpu.usage_percent,
        gpu_vram_text: vram_text,
        memory_percent: snap.memory.usage_percent,
        memory_text: format!("{mem_used_gb:.1}/{mem_total_gb:.1} GB"),
        disk_percent: snap.disk.active_percent,
        disk_io_text: format!("R {disk_r:.1} / W {disk_w:.1} MB/s"),
        down_kbps: (snap.network.rx_bytes_per_sec as f64 / 1024.0) as f32,
        up_kbps: (snap.network.tx_bytes_per_sec as f64 / 1024.0) as f32,
        top_processes,
        dev_ports: ports,
        proxy,
    }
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
    runtime: Option<&ShellRuntime>,
) -> String {
    if let Some(rt) = runtime
        && let Ok(net) = rt.last_network_status.read()
    {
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
            return "以太网".to_owned();
        }
        if net.connected {
            return find_active_physical_adapter_name(snap).unwrap_or_else(|| "已连接".to_owned());
        }
        return "离线".to_owned();
    }
    find_active_physical_adapter_name(snap).unwrap_or_default()
}

pub(crate) fn build_network_proxy_summary(
    snap: &SystemSnapshot,
    runtime: Option<&ShellRuntime>,
    probe: &NetworkProbeSnapshot,
) -> NetworkProxySummary {
    let is_offline = runtime
        .and_then(|rt| rt.last_network_status.read().ok().map(|n| !n.connected))
        .unwrap_or(false);
    let network_name = resolve_physical_network_name(snap, runtime);
    let (latency_ms, public_ip, ip_location) = if is_offline {
        (None, String::new(), String::new())
    } else {
        (probe.latency_ms, probe.public_ip.clone(), probe.ip_location.clone())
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
            exit_region: "系统代理".to_owned(),
            latency_ms,
            network_name,
            public_ip,
            ip_location,
        };
    }
    NetworkProxySummary {
        tun_active: false,
        proxy_label: if is_offline { "离线" } else { "直连" }.to_owned(),
        exit_region: if is_offline { "--" } else { "直连" }.to_owned(),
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
        let (ey, em, ed, _, _) = unix_to_ymd_hm(ev.end_unix_secs.max(ev.start_unix_secs + 86_400), 0);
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

/// Formats a sanitized plain-text view of a [`MailDetail`] for opening in the OS default reader.
pub(crate) fn format_mail_reader_text(detail: &MailDetail) -> String {
    let mut out = String::with_capacity(512);
    let subject = sanitize_plain_text(&detail.subject);
    let sender = sanitize_plain_text(&detail.sender);
    let received = sanitize_plain_text(&detail.received_text);

    out.push_str("主题: ");
    out.push_str(if subject.is_empty() { "(无主题)" } else { &subject });
    out.push('\n');
    out.push_str("发件人: ");
    out.push_str(if sender.is_empty() { "-" } else { &sender });
    out.push('\n');
    out.push_str("时间: ");
    out.push_str(if received.is_empty() { "-" } else { &received });
    out.push_str("\n----------------------------------------\n\n");

    for para in &detail.paragraphs {
        let clean = sanitize_plain_text(para);
        if !clean.is_empty() {
            out.push_str(&clean);
            out.push_str("\n\n");
        }
    }

    if !detail.links.is_empty() {
        out.push_str("----------------------------------------\n链接:\n");
        for (label, url) in &detail.links {
            let clean_label = sanitize_plain_text(label);
            let clean_url = sanitize_plain_text(url);
            if clean_url.is_empty() {
                continue;
            }
            if clean_label.is_empty() {
                out.push_str(&format!("- {clean_url}\n"));
            } else {
                out.push_str(&format!("- {clean_label}: {clean_url}\n"));
            }
        }
    }
    out
}

fn sanitize_plain_text(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&ch| ch == '\n' || ch == '\t' || !ch.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Formats a live concise summary string for detached NanoIsland v2 built-in modules.
#[allow(dead_code)]
pub(crate) fn format_builtin_page_summary(
    widget_id: &str,
    snap: &IslandHubSnapshot,
) -> Option<String> {
    match widget_id.trim().to_ascii_lowercase().as_str() {
        "__shelf__" => Some(if snap.shelf.files.is_empty() {
            "拖入文件暂存".to_owned()
        } else {
            format!("{} 个暂存文件", snap.shelf.files.len())
        }),
        "__clipboard__" => Some(if snap.shelf.clipboard_items.is_empty() {
            "剪贴板历史就绪".to_owned()
        } else {
            format!("{} 条剪贴板记录", snap.shelf.clipboard_items.len())
        }),
        "__shelf_clip__" => {
            let files = snap.shelf.files.len();
            let clips = snap.shelf.clipboard_items.len();
            Some(if files == 0 && clips == 0 {
                "文件暂存与剪贴板就绪".to_owned()
            } else {
                format!("{files} 个文件 · {clips} 条剪贴板")
            })
        }
        "__mail__" => Some(if let Some(otp) = &snap.mail.active_otp {
            let shown = if otp.masked {
                "••••••"
            } else {
                otp.code.as_str()
            };
            format!("验证码 {shown} · {} 未读", snap.mail.unread_count)
        } else if snap.mail.unread_count > 0 {
            format!("{} 封未读邮件", snap.mail.unread_count)
        } else if snap.mail.connected_accounts > 0 {
            format!("{} 个邮箱已连接 · 暂无未读", snap.mail.connected_accounts)
        } else {
            "收件箱暂无未读".to_owned()
        }),
        "__calendar__" => Some(if snap.daily.day_events.is_empty() {
            "今日暂无日程".to_owned()
        } else {
            format!("今日 {} 项日程", snap.daily.day_events.len())
        }),
        "__todos__" => {
            let open_todos = snap.daily.todos.iter().filter(|t| !t.completed).count();
            Some(format!(
                "待办 {open_todos}/{}",
                snap.daily.todos.len()
            ))
        }
        "__health__" => Some(format!(
            "饮水 {}/{}ml",
            snap.daily.health.water_drank_ml,
            snap.daily.health.water_goal_ml.max(1)
        )),
        "__daily__" => {
            let open_todos = snap.daily.todos.iter().filter(|t| !t.completed).count();
            Some(if snap.daily.health.focus_dnd_active {
                format!("专注中 · {} 日程 · {open_todos} 待办", snap.daily.day_events.len())
            } else {
                format!(
                    "{} 日程 · {open_todos} 待办 · 饮水 {}ml",
                    snap.daily.day_events.len(),
                    snap.daily.health.water_drank_ml
                )
            })
        }
        "__ai_quota__" => Some(if let Some(first) = snap.ai.quotas.first() {
            format!("{} {}", first.label, first.primary_text)
        } else {
            "AI 额度监控就绪".to_owned()
        }),
        "__ai_agents__" => {
            let active_agents = snap
                .ai
                .agents
                .iter()
                .filter(|a| {
                    matches!(
                        a.status,
                        AiAgentStatus::Thinking | AiAgentStatus::NeedsApproval
                    )
                })
                .count();
            Some(if active_agents > 0 {
                format!("{active_agents} 个智能体运行中")
            } else if !snap.ai.agents.is_empty() {
                format!("{} 个本地智能体", snap.ai.agents.len())
            } else {
                "本地 Agent 监控就绪".to_owned()
            })
        }
        "__ai__" => {
            let active_agents = snap
                .ai
                .agents
                .iter()
                .filter(|a| {
                    matches!(
                        a.status,
                        AiAgentStatus::Thinking | AiAgentStatus::NeedsApproval
                    )
                })
                .count();
            Some(if active_agents > 0 {
                format!(
                    "{active_agents} 个智能体运行中 · {} 项配额",
                    snap.ai.quotas.len()
                )
            } else if let Some(first) = snap.ai.quotas.first() {
                format!("{} {}", first.label, first.primary_text)
            } else if !snap.ai.agents.is_empty() {
                format!("{} 个本地智能体", snap.ai.agents.len())
            } else {
                "AI 配额与智能体就绪".to_owned()
            })
        }
        "__performance__" => Some(format!(
            "CPU {:.0}% · 内存 {:.0}% · 端口 {}",
            snap.perf.cpu_percent,
            snap.perf.memory_percent,
            snap.perf.dev_ports.len()
        )),
        "__devices__" => {
            let connected = snap
                .devices
                .wireless_devices
                .iter()
                .filter(|d| d.connected)
                .count();
            Some(format!("{connected} 台无线外设已连接"))
        }
        "__network__" | "network" => {
            let net_tag = if snap.perf.proxy.tun_active {
                snap.perf.proxy.exit_region.as_str()
            } else {
                "直连"
            };
            Some(match snap.perf.proxy.latency_ms {
                Some(ms) => format!("{net_tag} · {ms} ms"),
                None => format!("网络{net_tag}"),
            })
        }
        "__messages__" => {
            let unread_im: u32 = snap.devices.im_unreads.iter().map(|u| u.unread_count).sum();
            Some(if unread_im > 0 {
                format!("{unread_im} 条未读 IM 消息")
            } else {
                "暂无未读 IM 消息".to_owned()
            })
        }
        "__privacy__" => Some(if snap.devices.privacy.any_active() {
            "隐私硬件占用中".to_owned()
        } else {
            "隐私守护中".to_owned()
        }),
        _ => None,
    }
}

#[allow(dead_code)]
pub(crate) fn should_offload_ui_action(action: &IslandAction) -> bool {
    matches!(
        action,
        IslandAction::Daily(DailyAction::RefreshCalendars)
            | IslandAction::Mail(
                MailAction::RefreshAll
                    | MailAction::OpenMessage(_)
                    | MailAction::OpenFullReaderWindow(_)
                    | MailAction::ToggleRead(_)
                    | MailAction::MarkAllRead
                    | MailAction::MoveToTrash(_)
                    | MailAction::RestoreFromTrash(_)
            )
            | IslandAction::Shelf(
                ShelfAction::OcrExtractText { .. }
                    | ShelfAction::PackFilesArchive { .. }
                    | ShelfAction::PinImageToDesktop { .. }
                    | ShelfAction::OpenFile(_)
                    | ShelfAction::RevealInNanoFiles(_)
                    | ShelfAction::SyncToNanoFilesShelf
            )
            | IslandAction::Sense(
                SenseAction::SetPerfSubTab(_)
                    | SenseAction::ReleaseDevPort { .. }
                    | SenseAction::RefreshWireless
                    | SenseAction::RefreshNetworkProxy
            )
            | IslandAction::Ai(AiAction::RefreshAll | AiAction::RefreshAccount(_))
    )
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

pub(crate) fn sleep_interruptible(total: Duration, slice: Duration, running: &AtomicBool) {
    let mut remaining = total;
    while !remaining.is_zero() && running.load(Ordering::Acquire) {
        let step = remaining.min(slice);
        thread::sleep(step);
        remaining = remaining.saturating_sub(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island_window::module_hub::IslandModuleHub;
    use shell_island_core::{IslandAction, MailAction};
    use shell_win32::NanoIslandPreferences;

    #[test]
    fn format_mail_reader_text_sanitizes_control_chars_and_includes_links() {
        let detail = MailDetail {
            mail_id: "m1".into(),
            sender: "alice@example.com\0".into(),
            subject: "周会纪要\r\n".into(),
            received_text: "2026-12-22 10:00".into(),
            paragraphs: vec!["第一段\x07内容".into(), "第二段".into()],
            links: vec![("会议链接".into(), "https://example.com/meet".into())],
            otp_code: None,
            has_calendar_invite: false,
        };
        let rendered = format_mail_reader_text(&detail);
        assert!(rendered.contains("主题: 周会纪要"));
        assert!(rendered.contains("发件人: alice@example.com"));
        assert!(rendered.contains("第一段内容"));
        assert!(!rendered.contains('\0'));
        assert!(!rendered.contains('\x07'));
        assert!(rendered.contains("- 会议链接: https://example.com/meet"));
    }

    #[test]
    fn format_builtin_page_summary_covers_all_six_v2_modules() {
        let snap = IslandHubSnapshot::default();
        for id in [
            "__shelf_clip__",
            "__mail__",
            "__daily__",
            "__ai__",
            "__performance__",
            "__devices__",
        ] {
            let summary = format_builtin_page_summary(id, &snap);
            assert!(summary.is_some_and(|s| !s.is_empty()), "missing summary for {id}");
        }
        assert!(format_builtin_page_summary("unknown_widget", &snap).is_none());
    }

    #[test]
    fn module_hub_alert_routing_and_full_reader_and_piercing_flags_work() {
        let hub = Arc::new(IslandModuleHub::new(true));
        let prefs = NanoIslandPreferences {
            enabled: true,
            enable_mail: true,
            ..Default::default()
        };
        hub.sync_preferences(&prefs);

        let raw = b"From: bot@example.com\r\nSubject: Login Code\r\n\r\nYour verification code is 654321.\r\n";
        let summary = hub
            .mail_service()
            .ingest_raw_message("acc1", "QQ", 42, true, raw)
            .expect("ingested mail");
        let snap = hub.snapshot();
        assert!(snap.active_alert.is_some());
        assert!(hub.has_active_compact_alert());
        assert!(hub.has_piercing_alert());

        let ok_https = hub.dispatch_action(IslandAction::TriggerAlertAction {
            alert_id: "a-url".into(),
            payload: "HTTPS://example.com/join".into(),
        });
        assert!(ok_https);

        let ok_open_mail = hub.dispatch_action(IslandAction::TriggerAlertAction {
            alert_id: "a-mail".into(),
            payload: format!("open_mail:{}", summary.mail_id),
        });
        assert!(ok_open_mail);
        assert_eq!(
            hub.snapshot().mail.selected_detail.as_ref().map(|d| d.mail_id.as_str()),
            Some(summary.mail_id.as_str())
        );

        hub.dispatch_action_for_ui(IslandAction::Mail(MailAction::OpenFullReaderWindow(
            summary.mail_id.clone(),
        )));
        let reader_path = std::env::temp_dir().join("NanoDock_MailReader.txt");
        let reader_txt = std::fs::read_to_string(&reader_path).expect("reader file created");
        assert!(reader_txt.contains("Login Code"));
        assert!(hub.has_active_compact_alert());
        assert!(!hub.has_piercing_alert());
        assert!(hub.summary_for_builtin_page("__mail__").is_some());

        hub.shutdown();
        assert!(!hub.has_active_compact_alert());
    }
}
