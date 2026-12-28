//! Same-session OS process snapshot, multi-process exe matching, and tray-icon owner correlation.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
use windows::core::PWSTR;

use crate::os_services::raii_handles::OwnedKernelHandle;
use shell_win32::TrayIconEntry;
use shell_win32::raii::{OwnedHandle, enumerate_wts_processes};
use shell_win32::{extract_app_install_dirs, normalize_path_key};

use super::identity::{AppExemption, AppTargetSpec, classify_app_exemption, leaf_file_name_lower};
use super::window_filter::TrayWakeTarget;

/// Snapshot row for one live process inside the OS process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRecord {
    pub pid: u32,
    pub ppid: u32,
    pub session_id: u32,
    pub exe_name: String,
    pub exe_path: Option<PathBuf>,
}

/// Captures `(current_session_id, processes_in_current_session)` via `CreateToolhelp32Snapshot`,
/// `ProcessIdToSessionId`, and RAII [`OwnedHandle::open_process`] + `QueryFullProcessImageNameW`.
pub fn snapshot_current_session_processes() -> (u32, Vec<ProcessRecord>) {
    let cur_pid = unsafe { GetCurrentProcessId() };
    let mut cur_session = 0u32;
    if unsafe { ProcessIdToSessionId(cur_pid, &mut cur_session) }.is_err() {
        if let Some(wts) = enumerate_wts_processes()
            && let Some(me) = wts.iter().find(|e| e.pid == cur_pid)
        {
            cur_session = me.session_id;
        } else {
            return (0, Vec::new());
        }
    }

    let raw_snap = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => h,
        Err(_) => return (cur_session, Vec::new()),
    };
    let Some(snap) = OwnedKernelHandle::from_valid(raw_snap) else {
        return (cur_session, Vec::new());
    };

    let mut wts_sessions: Option<HashMap<u32, u32>> = None;
    let mut resolve_session = |pid: u32| -> Option<u32> {
        let mut sid = 0u32;
        if unsafe { ProcessIdToSessionId(pid, &mut sid) }.is_ok() {
            return Some(sid);
        }
        let map = wts_sessions.get_or_insert_with(|| {
            enumerate_wts_processes()
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.pid, e.session_id))
                .collect()
        });
        map.get(&pid).copied()
    };

    let mut records = Vec::new();
    let mut pe = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap.raw(), &mut pe) }.is_ok() {
        loop {
            let pid = pe.th32ProcessID;
            if pid != 0 && pid != cur_pid && resolve_session(pid) == Some(cur_session) {
                let exe_name = utf16_array_to_string(&pe.szExeFile);
                let exe_path = query_limited_process_image_path(pid);
                records.push(ProcessRecord {
                    pid,
                    ppid: pe.th32ParentProcessID,
                    session_id: cur_session,
                    exe_name,
                    exe_path,
                });
            }
            pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if unsafe { Process32NextW(snap.raw(), &mut pe) }.is_err() {
                break;
            }
        }
    }

    (cur_session, records)
}

fn utf16_array_to_string(buf: &[u16]) -> String {
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..nul])
}

fn query_limited_process_image_path(pid: u32) -> Option<PathBuf> {
    let guard = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            guard.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// Returns `true` if `exe_file_name_lower` is an uninstaller, crashpad, updater, or helper daemon
/// that must never be mistaken for the user's primary application executable.
pub fn is_excluded_auxiliary_exe(exe_file_name_lower: &str, expected_target_leaf: Option<&str>) -> bool {
    let leaf = exe_file_name_lower.trim().to_ascii_lowercase();
    if leaf.is_empty() {
        return true;
    }
    if expected_target_leaf.is_some_and(|exp| exp == leaf) {
        return false;
    }
    leaf.starts_with("uninstall")
        || leaf.starts_with("unins")
        || leaf.starts_with("setup")
        || leaf.starts_with("installer")
        || leaf.starts_with("crashreporter")
        || leaf.starts_with("elevate")
        || matches!(
            leaf.as_str(),
            "crashpad_handler.exe"
                | "updater.exe"
                | "update.exe"
                | "squirrel.exe"
                | "elevation_service.exe"
                | "notification_helper.exe"
                | "chrmstp.exe"
        )
}

// Upgraded WeChat installations can keep a WeChat.exe shortcut while Weixin.exe owns
// the tray icon. Only the two desktop clients can wake each other, never their helpers.
fn wechat_alias(target: &str, candidate: &str) -> bool {
    matches!((target, candidate), ("wechat.exe", "weixin.exe") | ("weixin.exe", "wechat.exe"))
}

fn matches_tray_leaf(targets: &[String], candidate: &str) -> bool {
    targets.iter().any(|target| target == candidate || wechat_alias(target, candidate))
}

fn collect_target_install_dirs(target_paths: &[PathBuf], is_squirrel_wrapper: bool) -> Vec<String> {
    if is_squirrel_wrapper {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    for p in target_paths {
        for d in extract_app_install_dirs(&normalize_path_key(p)) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// Returns `true` when `candidate_norm` belongs to one of `target_dirs`:
/// - Both executables extract a shared dedicated application install root (covering nested
///   helpers/versions such as `Steam\bin\cef\...\steamwebhelper.exe`, `Discord\app-*\Discord.exe`,
///   `Huorong\Sysdiag\bin\*`, and `LGHUB\agent\lghub_agent.exe`), OR
/// - `candidate_norm` is a direct sibling executable inside a target install root (never bleeding
///   into unrelated sibling application subdirectories under a shared parent directory).
fn shares_app_install_dir(target_dirs: &[String], candidate_norm: &str) -> bool {
    if target_dirs.is_empty() || candidate_norm.is_empty() {
        return false;
    }
    let candidate_dirs = extract_app_install_dirs(candidate_norm);
    if candidate_dirs.iter().any(|cd| target_dirs.contains(cd)) {
        return true;
    }
    target_dirs.iter().any(|dir| {
        if candidate_norm.len() <= dir.len() || !candidate_norm.starts_with(dir.as_str()) {
            return false;
        }
        matches!(
            candidate_norm.as_bytes().get(dir.len()).copied(),
            Some(b'\\' | b'/')
        ) && !candidate_norm[dir.len() + 1..].contains(['\\', '/'])
    })
}

fn collect_target_exe_candidates(target: &AppTargetSpec) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut push_unique = |p: PathBuf| {
        let norm = normalize_path_key(&p);
        if !norm.is_empty() && !paths.iter().any(|existing: &PathBuf| normalize_path_key(existing) == norm) {
            paths.push(p);
        }
    };
    if let Some(ref exe) = target.exe_path {
        push_unique(exe.clone());
    }
    if let Some(ref lp) = target.launch_path
        && lp
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        push_unique(lp.clone());
    }
    paths
}

/// Pure, deterministic process matcher implementing Module 1:
/// - Session isolation (`proc.session_id == current_session_id`),
/// - Exact normalized `target_exe_path` matching (ignoring case & `\\?\`),
/// - Squirrel `Update.exe --processStart <App.exe>` and dedicated install-root penetration
///   (excluding uninstaller / crashpad / updater helpers),
/// - Root parent PID & active tray-owner PID priority sorting.
pub fn match_running_app_pids(
    target: &AppTargetSpec,
    processes: &[ProcessRecord],
    current_session_id: u32,
    tray_pids: &HashSet<u32>,
) -> Vec<u32> {
    if !matches!(classify_app_exemption(target), AppExemption::None) {
        return Vec::new();
    }
    // Chromium/Edge multi-profile shortcuts must stay isolated per profile rather than stealing an
    // unrelated profile's background browser process.
    if target.profile_directory.is_some() || target.app_id.contains("::profile=") {
        return Vec::new();
    }

    let target_paths = collect_target_exe_candidates(target);
    if target_paths.is_empty() {
        return Vec::new();
    }

    let expected_squirrel_leaf = target
        .squirrel_process_start
        .as_deref()
        .map(|s| {
            s.trim()
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(s)
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty());

    let norm_targets: Vec<(String, Option<String>)> = target_paths
        .iter()
        .map(|p| {
            let norm = normalize_path_key(p);
            let leaf = Path::new(&norm)
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string);
            (norm, leaf)
        })
        .collect();

    let is_squirrel_wrapper = norm_targets
        .iter()
        .any(|(_, leaf)| leaf.as_deref() == Some("update.exe"));

    let install_dirs = collect_target_install_dirs(&target_paths, is_squirrel_wrapper);

    let primary_leaf = expected_squirrel_leaf
        .clone()
        .or_else(|| norm_targets.iter().find_map(|(_, l)| l.clone()));

    let mut matched: Vec<&ProcessRecord> = Vec::new();
    for proc in processes {
        if proc.pid == 0 || proc.session_id != current_session_id {
            continue;
        }
        let proc_leaf = proc
            .exe_path
            .as_deref()
            .and_then(leaf_file_name_lower)
            .unwrap_or_else(|| proc.exe_name.trim().to_ascii_lowercase());
        if proc_leaf.is_empty() || is_excluded_auxiliary_exe(&proc_leaf, primary_leaf.as_deref()) {
            continue;
        }

        let is_match = if let Some(ref proc_exe) = proc.exe_path {
            let proc_norm = normalize_path_key(proc_exe);
            let exact_hit = norm_targets.iter().any(|(t_norm, _)| *t_norm == proc_norm);
            let squirrel_hit = !exact_hit
                && target_paths.iter().any(|pin_exe| {
                    shell_win32::squirrel_stub_matches(
                        pin_exe,
                        target.squirrel_process_start.as_deref(),
                        proc_exe,
                    )
                });
            let install_dir_hit = !exact_hit
                && !squirrel_hit
                && shares_app_install_dir(&install_dirs, &proc_norm);
            exact_hit || squirrel_hit || install_dir_hit
        } else {
            // Elevated target process within the same desktop session where QueryFullProcessImageNameW
            // was inaccessible: fall back strictly to exact leaf executable name match.
            primary_leaf
                .as_deref()
                .is_some_and(|exp| exp == proc_leaf && exp != "update.exe")
        };

        let alias_owns_tray = tray_pids.contains(&proc.pid)
            && primary_leaf.as_deref().is_some_and(|leaf| wechat_alias(leaf, &proc_leaf));
        if is_match || alias_owns_tray {
            matched.push(proc);
        }
    }

    if matched.is_empty() {
        return Vec::new();
    }

    let matched_pids: HashSet<u32> = matched.iter().map(|p| p.pid).collect();
    matched.sort_by_key(|p| {
        let is_root = !matched_pids.contains(&p.ppid);
        let has_tray = tray_pids.contains(&p.pid);
        (
            !(is_root && has_tray),
            !is_root,
            !has_tray,
            p.pid,
        )
    });

    let mut out = Vec::with_capacity(matched.len());
    for p in matched {
        if !out.contains(&p.pid) {
            out.push(p.pid);
        }
    }
    out
}

pub(super) fn resolve_matching_tray_and_pids(
    target: &AppTargetSpec,
    processes: &[ProcessRecord],
    tray_entries: &[TrayIconEntry],
) -> (Option<TrayWakeTarget>, HashSet<u32>) {
    let target_paths = collect_target_exe_candidates(target);
    let target_norm_paths: Vec<String> = target_paths.iter().map(|p| normalize_path_key(p)).collect();
    let target_leaves: Vec<String> = target_paths
        .iter()
        .filter_map(|p| leaf_file_name_lower(p))
        .collect();
    let squirrel_leaf = target
        .squirrel_process_start
        .as_deref()
        .and_then(|s| s.trim().rsplit(['\\', '/']).next())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let is_squirrel_wrapper = target_leaves.iter().any(|l| l == "update.exe");
    let install_dirs = collect_target_install_dirs(&target_paths, is_squirrel_wrapper);

    let proc_by_pid: HashMap<u32, &ProcessRecord> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut tray_pids = HashSet::new();
    // Priority tuple: `(is_visible, is_blinking, has_live_hwnd)` so visible/blinking entries win
    // while hidden/overflow tray items still serve as a valid wake fallback.
    let mut best_tray: Option<((bool, bool, bool), TrayWakeTarget)> = None;

    for entry in tray_entries {
        let mut owner_pid = 0u32;
        let mut has_live_hwnd = false;
        if entry.hwnd != 0 {
            let h = HWND(entry.hwnd as *mut c_void);
            if unsafe { IsWindow(Some(h)) }.as_bool() {
                has_live_hwnd = true;
                unsafe {
                    let _ = GetWindowThreadProcessId(h, Some(&mut owner_pid));
                }
            }
        }
        if !entry.is_visible && !has_live_hwnd {
            continue;
        }

        let resolved_tray_exe = shell_win32::resolve_notify_icon_exe_path(&entry.exe_name);
        let tray_norm = if !resolved_tray_exe.as_os_str().is_empty() {
            normalize_path_key(&resolved_tray_exe)
        } else {
            normalize_path_key(Path::new(&entry.exe_name))
        };
        let tray_leaf = Path::new(&tray_norm)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let dir_matches = |norm: &str| -> bool { shares_app_install_dir(&install_dirs, norm) };

        // Check owner PID's process path (when alive in our session) or tray exe_name match.
        let pid_matches_target = owner_pid != 0
            && proc_by_pid.get(&owner_pid).is_some_and(|p| {
                let p_leaf = p
                    .exe_path
                    .as_deref()
                    .and_then(leaf_file_name_lower)
                    .unwrap_or_else(|| p.exe_name.to_ascii_lowercase());
                if is_excluded_auxiliary_exe(&p_leaf, squirrel_leaf.as_deref()) {
                    return false;
                }
                let exact_or_sq_or_dir = p.exe_path.as_deref().is_some_and(|ep| {
                    let ep_norm = normalize_path_key(ep);
                    target_norm_paths.contains(&ep_norm)
                        || target_paths.iter().any(|pin_exe| {
                            shell_win32::squirrel_stub_matches(
                                pin_exe,
                                target.squirrel_process_start.as_deref(),
                                ep,
                            )
                        })
                        || dir_matches(&ep_norm)
                });
                exact_or_sq_or_dir
                    || squirrel_leaf.as_deref() == Some(p_leaf.as_str())
                    || matches_tray_leaf(&target_leaves, &p_leaf)
            });

        let exe_matches_target = !tray_norm.is_empty()
            && !is_excluded_auxiliary_exe(&tray_leaf, squirrel_leaf.as_deref())
            && (target_norm_paths.contains(&tray_norm)
                || target_paths.iter().any(|pin_exe| {
                    shell_win32::squirrel_stub_matches(
                        pin_exe,
                        target.squirrel_process_start.as_deref(),
                        Path::new(&tray_norm),
                    )
                })
                || dir_matches(&tray_norm)
                || (!tray_leaf.is_empty()
                    && (squirrel_leaf.as_deref() == Some(tray_leaf.as_str())
                        || (matches_tray_leaf(&target_leaves, &tray_leaf)
                            && tray_leaf != "update.exe"))));

        if pid_matches_target || exe_matches_target {
            if owner_pid != 0 {
                tray_pids.insert(owner_pid);
            } else if !tray_leaf.is_empty() {
                for p in processes {
                    let p_leaf = p
                        .exe_path
                        .as_deref()
                        .and_then(leaf_file_name_lower)
                        .unwrap_or_else(|| p.exe_name.to_ascii_lowercase());
                    if p_leaf == tray_leaf {
                        tray_pids.insert(p.pid);
                    }
                }
            }
            let cand = TrayWakeTarget {
                id: entry.id.clone(),
                runtime_key: entry.runtime_key(),
                exe_name: entry.exe_name.clone(),
                is_blinking: entry.is_blinking,
                raw_entry: entry.clone(),
            };
            let rank = (entry.is_visible, cand.is_blinking, has_live_hwnd);
            if best_tray.as_ref().is_none_or(|(best_rank, _)| rank > *best_rank) {
                best_tray = Some((rank, cand));
            }
        }
    }

    (best_tray.map(|(_, t)| t), tray_pids)
}

/// Returns `true` when `target` corresponds to any visible live system tray icon in `tray_entries`
/// (excluding Explorer, UWP hosts, terminals, and multi-profile Chrome entries) so Dock can keep
/// its soft background-resident indicator lit when 0 desktop windows are open.
pub fn entry_matches_live_tray_icon(
    target: &AppTargetSpec,
    tray_entries: &[TrayIconEntry],
) -> bool {
    if !matches!(classify_app_exemption(target), AppExemption::None)
        || target.profile_directory.is_some()
        || target.app_id.contains("::profile=")
        || tray_entries.is_empty()
    {
        return false;
    }

    let target_paths = collect_target_exe_candidates(target);
    let target_norm_paths: Vec<String> = target_paths.iter().map(|p| normalize_path_key(p)).collect();
    let target_leaves: Vec<String> = target_paths
        .iter()
        .filter_map(|p| leaf_file_name_lower(p))
        .collect();
    let squirrel_leaf = target
        .squirrel_process_start
        .as_deref()
        .and_then(|s| s.trim().rsplit(['\\', '/']).next())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let is_squirrel_wrapper = target_leaves.iter().any(|l| l == "update.exe");
    let install_dirs = collect_target_install_dirs(&target_paths, is_squirrel_wrapper);

    for entry in tray_entries {
        if !entry.is_visible {
            continue;
        }
        let resolved_tray_exe = shell_win32::resolve_notify_icon_exe_path(&entry.exe_name);
        let tray_path = if !resolved_tray_exe.as_os_str().is_empty() {
            resolved_tray_exe
        } else {
            PathBuf::from(&entry.exe_name)
        };
        let tray_norm = normalize_path_key(&tray_path);
        let tray_leaf = Path::new(&tray_norm)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if tray_leaf.is_empty() || is_excluded_auxiliary_exe(&tray_leaf, squirrel_leaf.as_deref()) {
            continue;
        }

        let exact_hit = target_norm_paths.contains(&tray_norm);
        let squirrel_hit = target_paths.iter().any(|pin_exe| {
            shell_win32::squirrel_stub_matches(
                pin_exe,
                target.squirrel_process_start.as_deref(),
                &tray_path,
            )
        });
        let dir_hit = shares_app_install_dir(&install_dirs, &tray_norm);
        let leaf_hit = squirrel_leaf.as_deref() == Some(tray_leaf.as_str())
            || (matches_tray_leaf(&target_leaves, &tray_leaf) && tray_leaf != "update.exe");

        if exact_hit || squirrel_hit || dir_hit || leaf_hit {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_spec(exe: &str, title: &str) -> AppTargetSpec {
        AppTargetSpec {
            app_id: normalize_path_key(Path::new(exe)),
            title: title.to_string(),
            exe_path: Some(PathBuf::from(exe)),
            launch_path: Some(PathBuf::from(exe)),
            ..Default::default()
        }
    }

    fn proc_rec(pid: u32, exe: &str) -> ProcessRecord {
        let exe_name = Path::new(exe)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        ProcessRecord {
            pid,
            ppid: 1,
            session_id: 1,
            exe_name,
            exe_path: Some(PathBuf::from(exe)),
        }
    }

    fn tray_entry(id: &str, exe: &str) -> TrayIconEntry {
        TrayIconEntry {
            id: id.to_string(),
            exe_name: exe.to_string(),
            is_visible: true,
            ..Default::default()
        }
    }

    #[test]
    fn shared_parent_dirs_never_cross_match_processes_or_tray_icons() {
        let cases = [
            (
                r"D:\soft\aDrive\aDrive.exe",
                "aDrive",
                r"D:\soft\CC Switch\cc-switch.exe",
                "cc-switch-soft",
            ),
            (
                r"D:\my_custom_dir\AppA\appa.exe",
                "AppA",
                r"D:\my_custom_dir\AppB\appb.exe",
                "app-b-custom",
            ),
            (
                r"D:\常用软件\aDrive\aDrive.exe",
                "aDrive",
                r"D:\常用软件\CC Switch\cc-switch.exe",
                "cc-switch-cn",
            ),
            (
                r"D:\my_custom_dir\bin\appa.exe",
                "AppA",
                r"D:\my_custom_dir\AppB\appb.exe",
                "app-b-after-bin",
            ),
        ];

        for (target_exe, title, other_exe, tray_id) in cases {
            let target = target_spec(target_exe, title);
            let other_procs = [proc_rec(5100, other_exe)];
            let other_tray = [tray_entry(tray_id, other_exe)];

            assert!(
                !entry_matches_live_tray_icon(&target, &other_tray),
                "{target_exe} must not claim live tray icon of {other_exe}"
            );
            let (matched_tray, tray_pids) =
                resolve_matching_tray_and_pids(&target, &other_procs, &other_tray);
            assert!(
                matched_tray.is_none() && tray_pids.is_empty(),
                "{target_exe} must not resolve tray wake target of {other_exe}"
            );
            assert!(
                match_running_app_pids(&target, &other_procs, 1, &HashSet::new()).is_empty(),
                "{target_exe} must not match running PID of {other_exe}"
            );
        }
    }

    #[test]
    fn nested_app_helpers_and_versions_still_match_processes_and_tray_icons() {
        // Steam main exe <-> deeply nested `Steam\bin\cef\cef.win7x64\steamwebhelper.exe`
        let steam = target_spec(r"D:\soft\Steam\steam.exe", "Steam");
        let steam_procs = [
            proc_rec(6101, r"D:\soft\Steam\bin\cef\cef.win7x64\steamwebhelper.exe"),
            proc_rec(6102, r"D:\soft\CC Switch\cc-switch.exe"),
        ];
        assert_eq!(
            match_running_app_pids(&steam, &steam_procs, 1, &HashSet::new()),
            vec![6101]
        );

        // Discord Squirrel stub <-> `D:\soft\Discord\app-1.0.9001\Discord.exe`
        let mut discord = target_spec(r"D:\soft\Discord\Update.exe", "Discord");
        discord.squirrel_process_start = Some("Discord.exe".to_string());
        let discord_procs = [
            proc_rec(6201, r"D:\soft\Discord\app-1.0.9001\Discord.exe"),
            proc_rec(6202, r"D:\soft\CC Switch\cc-switch.exe"),
        ];
        let discord_tray = [tray_entry(
            "discord-tray",
            r"D:\soft\Discord\app-1.0.9001\Discord.exe",
        )];
        assert!(entry_matches_live_tray_icon(&discord, &discord_tray));
        let (icon, tray_pids) =
            resolve_matching_tray_and_pids(&discord, &discord_procs, &discord_tray);
        assert_eq!(icon.map(|t| t.id), Some("discord-tray".to_string()));
        assert_eq!(
            match_running_app_pids(&discord, &discord_procs, 1, &tray_pids),
            vec![6201]
        );

        // Huorong nested `Sysdiag\bin\HipsMain.exe` <-> `HipsTray.exe`
        let huorong = target_spec(r"C:\Program Files\Huorong\Sysdiag\bin\HipsMain.exe", "Huorong");
        let huorong_tray = [tray_entry(
            "huorong-tray",
            r"C:\Program Files\Huorong\Sysdiag\bin\HipsTray.exe",
        )];
        let huorong_procs = [proc_rec(
            6301,
            r"C:\Program Files\Huorong\Sysdiag\bin\HipsTray.exe",
        )];
        assert!(entry_matches_live_tray_icon(&huorong, &huorong_tray));
        let (hr_icon, hr_pids) =
            resolve_matching_tray_and_pids(&huorong, &huorong_procs, &huorong_tray);
        assert_eq!(hr_icon.map(|t| t.id), Some("huorong-tray".to_string()));
        assert_eq!(
            match_running_app_pids(&huorong, &huorong_procs, 1, &hr_pids),
            vec![6301]
        );
    }
}
