//! Resolves a GSMTC `SourceAppUserModelId` (e.g. `"Spotify.exe"`, `"Chrome"`,
//! `"SpotifyAB.SpotifyMusic_...!Spotify"`, or a Firefox 16-hex install hash) to the root PID
//! of the matching running process tree so WASAPI process-tree loopback and per-app audio
//! session matching target the right application.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

/// A process entry from ToolHelp32; `exe` is the lower-cased filename stem without `.exe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcEntry {
    pub(crate) pid: u32,
    pub(crate) parent: u32,
    pub(crate) exe: String,
}

/// Extracts a clean lowercase executable stem without path or `.exe` suffix.
pub(crate) fn exe_stem(name: &str) -> String {
    let leaf = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let lower = leaf.to_ascii_lowercase();
    lower.strip_suffix(".exe").map(str::to_owned).unwrap_or(lower)
}

/// Formats a user-facing concise app label from an executable path.
pub fn exe_display_name(exe_path: &str) -> String {
    let stem = exe_stem(exe_path);
    match stem.as_str() {
        "cloudmusic" => "网易云音乐".to_owned(),
        "qqmusic" => "QQ 音乐".to_owned(),
        "kugou" => "酷狗音乐".to_owned(),
        "kwmusic" | "kuwo" => "酷我音乐".to_owned(),
        "soda" | "qishui" => "汽水音乐".to_owned(),
        "spotify" => "Spotify".to_owned(),
        "applemusic" => "Apple Music".to_owned(),
        "chrome" => "Chrome".to_owned(),
        "msedge" => "Edge".to_owned(),
        "firefox" => "Firefox".to_owned(),
        "brave" => "Brave".to_owned(),
        "discord" => "Discord".to_owned(),
        "wechat" | "weixin" => "微信".to_owned(),
        "qq" => "QQ".to_owned(),
        "vlc" => "VLC".to_owned(),
        "foobar2000" => "foobar2000".to_owned(),
        "potplayermini64" | "potplayermini" | "potplayer" => "PotPlayer".to_owned(),
        "wemeetapp" => "腾讯会议".to_owned(),
        "feishu" | "lark" => "飞书".to_owned(),
        "dingtalk" => "钉钉".to_owned(),
        _ => {
            let leaf = exe_path.rsplit(['\\', '/']).next().unwrap_or(exe_path);
            let raw = leaf
                .strip_suffix(".exe")
                .or_else(|| leaf.strip_suffix(".EXE"))
                .unwrap_or(leaf);
            let mut chars = raw.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "App".to_owned(),
            }
        }
    }
}

pub(crate) fn snapshot_processes() -> Vec<ProcEntry> {
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        out.push(ProcEntry {
            pid: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            exe: exe_stem(&name),
        });
        ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snap) };
    out
}

/// Queries the full Win32 executable path for `pid`, if accessible.
pub(crate) fn query_process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle =
        shell_win32::raii::OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Gecko browsers register a 16-hex install hash as their GSMTC AUMID.
const GECKO_STEMS: &[&str] = &["firefox", "librewolf", "waterfox", "zen", "floorp"];

fn package_family(aumid: &str) -> Option<&str> {
    let (family, _) = aumid.split_once('!')?;
    family.contains('_').then_some(family)
}

fn exe_candidates(aumid: &str) -> Vec<String> {
    let aumid = aumid.trim();
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let s = exe_stem(s);
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    if aumid.len() == 16 && aumid.bytes().all(|b| b.is_ascii_hexdigit()) {
        for g in GECKO_STEMS {
            push(g);
        }
        return out;
    }
    if let Some((_, app)) = aumid.split_once('!') {
        if !app.eq_ignore_ascii_case("app") {
            push(app);
        }
        return out;
    }
    let stem = exe_stem(aumid);
    push(&stem);
    if let Some((_, last)) = stem.rsplit_once('.') {
        push(last);
    }
    if let Some((first, _)) = stem.split_once('.') {
        push(first);
    }
    out
}

pub(crate) fn descendants(procs: &[ProcEntry], root: u32) -> HashSet<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs.iter().filter(|p| p.pid != p.parent) {
        children.entry(p.parent).or_default().push(p.pid);
    }
    let mut seen = HashSet::from([root]);
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        for &child in children.get(&pid).into_iter().flatten() {
            if seen.insert(child) {
                stack.push(child);
            }
        }
    }
    seen
}

fn tree_root(procs: &[ProcEntry], is_match: impl Fn(&ProcEntry) -> bool) -> Option<u32> {
    let matching: HashSet<u32> = procs.iter().filter(|p| is_match(p)).map(|p| p.pid).collect();
    matching
        .iter()
        .copied()
        .filter(|&pid| {
            procs
                .iter()
                .find(|p| p.pid == pid)
                .is_some_and(|p| p.parent == pid || !matching.contains(&p.parent))
        })
        .map(|root| {
            let count = descendants(procs, root)
                .iter()
                .filter(|d| matching.contains(d))
                .count();
            (count, root)
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
        .map(|(_, root)| root)
}

fn process_package_family(pid: u32) -> Option<String> {
    let handle =
        shell_win32::raii::OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .ok()?;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let rc = unsafe { GetPackageFamilyName(handle.0, &mut len, Some(PWSTR(buf.as_mut_ptr()))) };
    (rc == ERROR_SUCCESS).then(|| {
        let valid = (len as usize).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..valid])
    })
}

/// Resolves a GSMTC `SourceAppUserModelId` to the root PID of its running process tree.
/// Returns `None` if no matching process is running.
pub fn process_for_aumid(aumid: &str) -> Option<u32> {
    let trimmed = aumid.trim();
    if trimmed.is_empty() {
        return None;
    }
    let procs = snapshot_processes();
    if let Some(family) = package_family(trimmed) {
        let families: HashMap<u32, String> = procs
            .iter()
            .filter(|p| p.pid > 4)
            .filter_map(|p| Some((p.pid, process_package_family(p.pid)?)))
            .collect();
        if let Some(hit) = tree_root(&procs, |p| {
            families
                .get(&p.pid)
                .is_some_and(|f| f.eq_ignore_ascii_case(family))
        }) {
            return Some(hit);
        }
    }
    exe_candidates(trimmed)
        .iter()
        .find_map(|exe| tree_root(&procs, |p| &p.exe == exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(list: &[(u32, u32, &str)]) -> Vec<ProcEntry> {
        list.iter()
            .map(|&(pid, parent, exe)| ProcEntry {
                pid,
                parent,
                exe: exe_stem(exe),
            })
            .collect()
    }

    #[test]
    fn exe_candidates_cover_win32_pwa_squirrel_and_gecko() {
        assert_eq!(exe_candidates("Spotify.exe"), ["spotify"]);
        assert_eq!(exe_candidates("Chrome"), ["chrome"]);
        assert_eq!(
            exe_candidates(r"{6D809377-6AF0-444B-8957-A3773F02200E}\VideoLAN\VLC\vlc.exe"),
            ["vlc"]
        );
        assert_eq!(
            exe_candidates("com.squirrel.Discord.Discord"),
            ["com.squirrel.discord.discord", "discord", "com"]
        );
        assert_eq!(exe_candidates("308046B0AF4A39CB")[0], "firefox");
        assert_eq!(
            exe_candidates("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            ["spotify"]
        );
        assert!(exe_candidates("").is_empty());
    }

    #[test]
    fn tree_root_prefers_largest_matching_root_tree() {
        let procs = mk(&[
            (4, 0, "System"),
            (100, 4, "explorer.exe"),
            (200, 100, "chrome.exe"),
            (201, 200, "chrome.exe"),
            (202, 200, "chrome.exe"),
            (300, 100, "chrome.exe"),
            (400, 999, "Spotify.exe"),
            (401, 400, "Spotify.exe"),
        ]);
        assert_eq!(tree_root(&procs, |p| p.exe == "chrome"), Some(200));
        assert_eq!(tree_root(&procs, |p| p.exe == "spotify"), Some(400));
        assert_eq!(tree_root(&procs, |p| p.exe == "firefox"), None);
    }
}
