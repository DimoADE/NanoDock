//! Application identity normalization, CLI arg parsing, helper collapsing, and alias stems.

use std::path::{Path, PathBuf};

/// Extracts a normalized lowercase MSIX/UWP `PackageFamilyName` (`<Name>_<PublisherId>`) from
/// either an AUMID (e.g. `Microsoft.WindowsTerminal_8wekyb3d8bbwe!App` or
/// `shell:AppsFolder\...`) or a `\WindowsApps\<PackageFullName>\...` filesystem path.
pub fn extract_msix_package_family_name(aumid_or_path: &str) -> Option<String> {
    let trimmed = aumid_or_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let stripped = if let Some(rest) = trimmed
        .get(..17)
        .filter(|p| p.eq_ignore_ascii_case("shell:appsfolder\\"))
        .map(|_| &trimmed[17..])
    {
        rest.trim()
    } else {
        trimmed
    };
    let lower = stripped.to_ascii_lowercase().replace('/', "\\");

    if let Some((pkg, _)) = lower.split_once('!')
        && !pkg.contains('\\')
        && let Some((_, pub_hash)) = pkg.rsplit_once('_')
        && pub_hash.len() >= 11
        && pub_hash.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Some(pkg.to_string());
    }

    if let Some(after) = lower
        .split_once("\\windowsapps\\")
        .map(|(_, rest)| rest)
    {
        let folder = after.split('\\').next().unwrap_or("");
        let parts: Vec<&str> = folder.split('_').collect();
        if parts.len() >= 3
            && let (Some(name), Some(pub_hash)) = (parts.first(), parts.last())
            && !name.is_empty()
            && pub_hash.len() >= 11
            && pub_hash.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return Some(format!("{name}_{pub_hash}"));
        }
    }

    None
}

/// Normalizes a path string for case-insensitive comparison across pinned `.lnk` and running EXEs.
pub fn normalize_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    let without_ns = if let Some(unc) = trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix(r"\??\UNC\"))
    {
        format!(r"\\{unc}")
    } else {
        trimmed
            .strip_prefix(r"\\?\")
            .or_else(|| trimmed.strip_prefix(r"\??\"))
            .unwrap_or(trimmed)
            .to_string()
    };
    let slash_norm = without_ns.replace('/', "\\");
    let has_unc_prefix = slash_norm.starts_with(r"\\");
    let mut collapsed = String::with_capacity(slash_norm.len());
    let mut prev_backslash = false;
    for (idx, ch) in slash_norm.chars().enumerate() {
        if ch == '\\' {
            if (idx < 2 && has_unc_prefix) || !prev_backslash {
                collapsed.push(ch);
            }
            prev_backslash = true;
        } else {
            collapsed.push(ch);
            prev_backslash = false;
        }
    }
    collapsed.to_lowercase()
}

pub(crate) fn normalize_app_id(id: &str) -> String {
    id.trim().to_lowercase()
}

/// Extracts `--profile-directory=<name>` from Chromium/Edge shortcut arguments or window
/// `PKEY_AppUserModel_RelaunchCommand`, returning a normalized lowercase key for multi-profile
/// pin isolation.
pub fn extract_profile_directory_arg(cmd_or_args: &str) -> Option<String> {
    let lower = cmd_or_args.to_ascii_lowercase();
    let needle = "--profile-directory";
    let idx = lower.find(needle)?;
    let mut rest = &cmd_or_args[idx + needle.len()..];
    rest = rest.trim_start();
    if let Some(after_eq) = rest.strip_prefix('=') {
        rest = after_eq.trim_start();
    } else if rest.is_empty() {
        return None;
    }
    let val = if let Some(after_q) = rest.strip_prefix('"') {
        let end = after_q.find('"').unwrap_or(after_q.len());
        &after_q[..end]
    } else if let Some(after_sq) = rest.strip_prefix('\'') {
        let end = after_sq.find('\'').unwrap_or(after_sq.len());
        &after_sq[..end]
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        &rest[..end]
    };
    let normalized = val.trim().to_ascii_lowercase();
    (!normalized.is_empty()).then_some(normalized)
}

/// Extracts the target executable filename from Squirrel `Update.exe` shortcut arguments
/// (e.g. `--processStart Discord.exe`, `--processStart="GitHub Desktop.exe"`), returning a
/// lowercase normalized executable filename.
pub fn extract_squirrel_process_start_arg(cmd_or_args: &str) -> Option<String> {
    let bytes = cmd_or_args.as_bytes();
    let lower = cmd_or_args.to_ascii_lowercase();
    let needle = "--processstart";
    let mut search_from = 0usize;

    while let Some(rel_idx) = lower[search_from..].find(needle) {
        let idx = search_from + rel_idx;
        let after_idx = idx + needle.len();
        search_from = after_idx;

        let boundary_before = idx == 0 || bytes[idx - 1].is_ascii_whitespace();
        if !boundary_before {
            continue;
        }
        let &next_b = bytes.get(after_idx)?;
        if next_b != b'=' && !next_b.is_ascii_whitespace() {
            continue;
        }

        let mut rest = cmd_or_args[after_idx..].trim_start();
        if let Some(after_eq) = rest.strip_prefix('=') {
            rest = after_eq.trim_start();
        }
        if rest.is_empty() {
            return None;
        }

        let raw_val = if let Some(after_q) = rest.strip_prefix('"') {
            let end = after_q.find('"').unwrap_or(after_q.len());
            &after_q[..end]
        } else if let Some(after_sq) = rest.strip_prefix('\'') {
            let end = after_sq.find('\'').unwrap_or(after_sq.len());
            &after_sq[..end]
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let token = &rest[..end];
            if token.starts_with('-') {
                return None;
            }
            token
        };

        let trimmed = raw_val.trim();
        if trimmed.is_empty() {
            return None;
        }
        let leaf = trimmed
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(trimmed)
            .trim()
            .to_ascii_lowercase();
        if !leaf.is_empty() {
            return Some(leaf);
        }
    }
    None
}

/// Returns `true` when `pin_exe` is a Squirrel `Update.exe` launcher stub inside directory `D`
/// and `win_exe` resides inside an immediate versioned subdirectory `D\app-*\*.exe`, matching
/// `process_start` (`--processStart <exe>`) when provided.
pub fn squirrel_stub_matches(
    pin_exe: &Path,
    process_start: Option<&str>,
    win_exe: &Path,
) -> bool {
    let norm_pin = normalize_path_key(pin_exe);
    let norm_win = normalize_path_key(win_exe);
    if norm_pin.is_empty() || norm_win.is_empty() {
        return false;
    }

    let pin_path = Path::new(&norm_pin);
    let Some(pin_file) = pin_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if pin_file != "update.exe" {
        return false;
    }
    let Some(pin_dir) = pin_path.parent() else {
        return false;
    };
    // Require at least `<drive>\<dir>\update.exe` (reject bare drive roots like `c:\update.exe`).
    if pin_dir.parent().is_none() || pin_dir.file_name().is_none() {
        return false;
    }

    let win_path = Path::new(&norm_win);
    let Some(win_file) = win_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !win_file.ends_with(".exe") || win_file == "update.exe" {
        return false;
    }

    let Some(win_app_dir) = win_path.parent() else {
        return false;
    };
    let Some(app_dir_name) = win_app_dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !app_dir_name.starts_with("app-") || app_dir_name.len() <= 4 {
        return false;
    }

    let Some(win_parent_dir) = win_app_dir.parent() else {
        return false;
    };
    if win_parent_dir != pin_dir {
        return false;
    }

    if let Some(expected_raw) = process_start {
        let expected = expected_raw
            .trim()
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !expected.is_empty() {
            let expected_stem = expected.strip_suffix(".exe").unwrap_or(&expected);
            let win_stem = win_file.strip_suffix(".exe").unwrap_or(win_file);
            return win_file == expected || win_stem == expected_stem;
        }
    }

    true
}

/// Returns `true` when the given shortcut/window identity refers to Windows File Explorer
/// (including `explorer.exe`, `Microsoft.Windows.Explorer`, the File Explorer Shell CLSID
/// `{52205fd8-5dfb-447d-801a-d0b52f2e83e1}`, or localized Taskbar `File Explorer.lnk` shortcuts
/// whose `IShellLinkW::GetPath` returns empty).
pub(crate) fn is_explorer_file_manager(
    app_id: &str,
    title: &str,
    exe_path: Option<&Path>,
    launch_path: Option<&Path>,
) -> bool {
    let id_low = app_id.trim().to_ascii_lowercase().replace('/', "\\");
    if id_low.starts_with("rune:") || crate::window_tracker::is_own_managed_app_id(&id_low) {
        return false;
    }
    if id_low == "microsoft.windows.explorer"
        || id_low == "explorer.exe"
        || id_low.ends_with("\\explorer.exe")
        || id_low.contains("{52205fd8-5dfb-447d-801a-d0b52f2e83e1}")
    {
        return true;
    }

    for p in [exe_path, launch_path].into_iter().flatten() {
        let full = p.to_string_lossy().trim().to_ascii_lowercase();
        if full.contains("{52205fd8-5dfb-447d-801a-d0b52f2e83e1}") {
            return true;
        }
        if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
            let f_low = fname.trim().to_lowercase();
            if matches!(
                f_low.as_str(),
                "explorer.exe"
                    | "file explorer.lnk"
                    | "windows explorer.lnk"
                    | "文件资源管理器.lnk"
                    | "檔案總管.lnk"
                    | "资源管理器.lnk"
            ) {
                return true;
            }
        }
    }

    if exe_path.is_none() {
        let t_low = title.trim().to_lowercase();
        if matches!(
            t_low.as_str(),
            "file explorer" | "windows explorer" | "文件资源管理器" | "檔案總管"
        ) {
            return true;
        }
    }

    false
}

pub(crate) fn known_alias_family_stem(raw_stem: &str) -> Option<&'static str> {
    let lower = raw_stem.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        "explorer" => Some("explorer"),
        "wt" | "windowsterminal" | "windowsterminalpreview" => Some("windowsterminal"),
        "weixin" | "wechat" | "wechatappex" | "weixinappex" | "wechatplayer" | "wechatbrowser" => {
            Some("weixin")
        }
        "msedge" => Some("msedge"),
        _ => None,
    }
}

/// Maps Windows launcher/host/alias executable stems to a canonical application family key so
/// launcher pins (`wt.exe`, `WeChat.exe`, etc.) unify seamlessly with real runtime host windows
/// (`WindowsTerminal.exe`, `Weixin.exe`).
pub fn canonical_app_family_stem(raw_stem: &str) -> String {
    let lower = raw_stem.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        "wt" | "windowsterminal" | "windowsterminalpreview" => "windowsterminal".to_string(),
        "weixin" | "wechat" | "wechatappex" | "weixinappex" | "wechatplayer"
        | "wechatbrowser" => "weixin".to_string(),
        _ => stem.to_string(),
    }
}

pub(super) fn aumid_package_family(norm_id: &str) -> Option<&str> {
    let (pkg, _) = norm_id.split_once('!')?;
    (!pkg.is_empty()).then_some(pkg)
}

pub(crate) fn aumid_family_stem(norm_id: &str) -> Option<String> {
    let lower = norm_id.trim().to_ascii_lowercase();
    if lower == "microsoft.windows.explorer"
        || lower.contains("{52205fd8-5dfb-447d-801a-d0b52f2e83e1}")
    {
        return Some("explorer".to_string());
    }
    if lower.contains("microsoft.windowsterminal") {
        return Some("windowsterminal".to_string());
    }
    if lower.contains("tencent.weixin") || lower.contains("tencent.wechat") {
        return Some("weixin".to_string());
    }
    if lower == "msedge" || lower.starts_with("microsoft.microsoftedge.stable") {
        return Some("msedge".to_string());
    }
    None
}

fn is_generic_container_dir(dir_name: &str) -> bool {
    matches!(
        dir_name,
        "" | "windows"
            | "system32"
            | "syswow64"
            | "winsxs"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "common files"
            | "users"
            | "appdata"
            | "local"
            | "roaming"
            | "program"
            | "programs"
            | "windowsapps"
            | "microsoft"
            | "tencent"
            | "google"
            | "adobe"
            | "jetbrains"
            | "bin"
            | "bin32"
            | "bin64"
            | "binaries"
            | "app"
            | "apps"
            | "application"
            | "applications"
            | "resources"
            | "cef"
            | "x64"
            | "x86"
            | "x86_64"
            | "win64"
            | "win32"
            | "amd64"
            | "arm64"
            | "lib"
            | "libexec"
            | "libexec64"
            | "runtime"
            | "desktop"
            | "downloads"
            | "documents"
            | "onedrive"
            | "temp"
            | "tmp"
            | "public"
            | "tools"
            | "utilities"
            | "utils"
            | "games"
            | "software"
            | "softwares"
            | "soft"
            | "portable"
            | "portableapps"
            | "green"
            | "greenapps"
            | "install"
            | "installed"
            | "installs"
            | "dev"
            | "work"
            | "workspace"
            | "myapps"
            | "my_apps"
            | "opt"
            | "scoop"
            | "chocolatey"
            | "winget"
            | "packages"
            | "steamapps"
            | "common"
    )
}

fn is_version_dir_name(dir_name: &str) -> bool {
    if dir_name.starts_with("app-") && dir_name.len() > 4 {
        return true;
    }
    if let Some(rest) = dir_name.strip_prefix('v')
        && let Some(first) = rest.as_bytes().first()
        && first.is_ascii_digit()
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
    {
        return true;
    }
    dir_name.contains('.')
        && dir_name
            .split('.')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

fn is_app_internal_subdir(dir_name: &str) -> bool {
    if is_version_dir_name(dir_name)
        || dir_name.starts_with("cef.")
        || dir_name.starts_with("cef-")
        || dir_name.starts_with("cef_")
    {
        return true;
    }
    matches!(
        dir_name,
        "bin"
            | "bin32"
            | "bin64"
            | "binaries"
            | "app"
            | "apps"
            | "application"
            | "resources"
            | "res"
            | "cef"
            | "x64"
            | "x86"
            | "x86_64"
            | "win64"
            | "win32"
            | "amd64"
            | "arm64"
            | "current"
            | "latest"
            | "release"
            | "dist"
            | "client"
            | "runtime"
            | "lib"
            | "libs"
            | "libexec"
            | "libexec64"
            | "engine"
            | "core"
            | "service"
            | "services"
            | "daemon"
            | "sysdiag"
            | "helper"
            | "helpers"
            | "tools"
            | "updater"
            | "update"
            | "tray"
            | "system_tray"
            | "popblock"
            | "plugins"
            | "plugin"
            | "modules"
            | "module"
            | "components"
            | "component"
    )
}

fn is_user_home_dir(dir: &Path) -> bool {
    dir.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|p| p.eq_ignore_ascii_case("users"))
}

fn compact_alnum(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn dir_strongly_matches_exe_stem(
    dir_name: &str,
    exe_stem: &str,
    helper_base: Option<&str>,
) -> bool {
    let dir_clean = compact_alnum(dir_name);
    let dir_len = dir_clean.chars().count();
    if dir_len < 3 {
        return false;
    }
    let stem_clean = compact_alnum(exe_stem);
    if stem_clean.chars().count() >= 3 && dir_clean == stem_clean {
        return true;
    }
    if let Some(base) = helper_base {
        let base_clean = compact_alnum(base);
        if base_clean.chars().count() >= 3 && dir_clean == base_clean {
            return true;
        }
    }
    if dir_len >= 4
        && let Some(first_tok) = exe_stem.split(['_', '-', '.', ' ']).next()
    {
        let tok_clean = compact_alnum(first_tok);
        if tok_clean.chars().count() >= 4 && tok_clean == dir_clean {
            return true;
        }
    }
    false
}

pub(super) fn is_generic_wrapper_stem(stem: &str) -> bool {
    matches!(
        stem,
        "update" | "updater" | "setup" | "uninstall" | "installer" | "bootstrapper" | "launcher"
    )
}

pub fn extract_app_install_dirs(norm_path: &str) -> Vec<String> {
    let normalized = normalize_path_key(Path::new(norm_path));
    if normalized.is_empty() {
        return Vec::new();
    }
    let p = Path::new(&normalized);
    let exe_stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let helper_base = helper_base_stem(p);

    let ancestors: Vec<&Path> = p.ancestors().skip(1).take(5).collect();
    let mut dirs = Vec::new();
    let mut idx = 0usize;

    while let Some(&anc) = ancestors.get(idx) {
        // Require at least `<drive>\<dir>` depth and never treat a user profile root as a
        // dedicated single-application install directory.
        if anc.parent().is_none() || is_user_home_dir(anc) {
            break;
        }
        let Some(leaf) = anc.file_name().and_then(|n| n.to_str()) else {
            break;
        };
        let leaf_lower = leaf.to_ascii_lowercase();
        let is_generic = is_generic_container_dir(&leaf_lower);
        let is_internal = is_app_internal_subdir(&leaf_lower);

        if !is_generic {
            let key = normalize_path_key(anc);
            if !key.is_empty() && !dirs.contains(&key) {
                dirs.push(key);
            }
            if dir_strongly_matches_exe_stem(&leaf_lower, &exe_stem, helper_base.as_deref()) {
                break;
            }
        }

        if is_internal {
            idx += 1;
            continue;
        }

        // Never climb out of a non-internal generic container (e.g. `D:\soft\tool.exe` or
        // `C:\Users\alice\Downloads\tool.exe`).
        if is_generic {
            break;
        }

        // Only ascend past a non-internal folder when a higher non-generic ancestor strongly
        // matches the executable stem (e.g. `LGHUB\agent\lghub_agent.exe` -> `LGHUB`).
        let mut matched_higher = None;
        for (j, &higher) in ancestors.iter().enumerate().skip(idx + 1).take(2) {
            if higher.parent().is_none() || is_user_home_dir(higher) {
                break;
            }
            let Some(h_leaf) = higher.file_name().and_then(|n| n.to_str()) else {
                break;
            };
            let h_lower = h_leaf.to_ascii_lowercase();
            if is_generic_container_dir(&h_lower) {
                break;
            }
            if dir_strongly_matches_exe_stem(&h_lower, &exe_stem, helper_base.as_deref()) {
                matched_higher = Some(j);
                break;
            }
        }
        if let Some(target_j) = matched_higher {
            idx = target_j;
            continue;
        }
        break;
    }

    dirs
}

/// Normalizes known helper/CEF executables (such as `steamwebhelper.exe` -> `steam.exe`,
/// or `*webhelper.exe` / `*helper.exe` alongside a sibling/ancestor main executable) into
/// their parent application's canonical executable path so helper windows NEVER create
/// duplicate Dock icons.
pub fn normalize_helper_exe_path(exe_path: &Path) -> Option<PathBuf> {
    let file_name = exe_path.file_name()?.to_str()?;
    let lower_name = file_name.to_ascii_lowercase();
    let stem = lower_name.strip_suffix(".exe")?;

    // 1. Well-known CEF/webhelper mapping: Steam (`.../Steam/bin/cef/.../steamwebhelper.exe` -> `.../Steam/steam.exe`)
    if stem == "steamwebhelper" {
        for anc in exe_path.ancestors().skip(1) {
            if anc
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("steam"))
            {
                return Some(anc.join("steam.exe"));
            }
        }
        if let Some(parent) = exe_path.parent() {
            return Some(parent.join("steam.exe"));
        }
    }

    // 2. Generic helper executable suffix stripping (`*webhelper.exe`, `*helper.exe`, etc.)
    let base_stem = [
        "_webhelper",
        "-webhelper",
        "webhelper",
        "_helper",
        "-helper",
        "helper",
    ]
    .iter()
    .find_map(|suffix| stem.strip_suffix(suffix))
    .filter(|base| base.len() >= 2)?;

    let parent_exe_name = format!("{base_stem}.exe");

    // Probe parent & up to 3 ancestor directories on disk for the real parent executable.
    for anc in exe_path.ancestors().skip(1).take(4) {
        let candidate = anc.join(&parent_exe_name);
        if candidate.exists() {
            return Some(candidate);
        }
    }

    // Also handle virtual/test paths where an ancestor folder name matches `base_stem`
    // (e.g. `C:\Apps\Foo\bin\foohelper.exe` -> `C:\Apps\Foo\foo.exe`).
    for anc in exe_path.ancestors().skip(1).take(4) {
        if anc
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(base_stem))
        {
            return Some(anc.join(&parent_exe_name));
        }
    }

    None
}

pub(super) fn helper_base_stem(exe_path: &Path) -> Option<String> {
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())?
        .to_ascii_lowercase();
    if stem == "steamwebhelper" {
        return Some("steam".to_string());
    }
    [
        "_webhelper",
        "-webhelper",
        "webhelper",
        "_helper",
        "-helper",
        "helper",
    ]
    .iter()
    .find_map(|suffix| stem.strip_suffix(suffix))
    .filter(|base| base.len() >= 2)
    .map(ToString::to_string)
}

pub(super) fn normalize_optional_profile(profile: Option<&str>) -> Option<String> {
    profile
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

pub(super) fn normalize_optional_aumid(aumid: Option<&str>) -> Option<String> {
    aumid.map(normalize_app_id).filter(|s| !s.is_empty())
}

pub(super) fn exe_stem_lowercase(path: &Path) -> Option<String> {
    let norm = normalize_path_key(path);
    Path::new(&norm)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

pub(super) fn is_squirrel_update_exe_path(path: &Path) -> bool {
    let norm = normalize_path_key(path);
    Path::new(&norm)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "update.exe")
}

pub(super) fn friendly_app_name(exe_path: Option<&Path>, fallback_title: &str) -> String {
    if let Some(stem) = exe_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    {
        return prettify_process_stem(stem);
    }
    if !fallback_title.is_empty() {
        return fallback_title.to_string();
    }
    "Finder".to_string()
}

fn prettify_process_stem(stem: &str) -> String {
    match stem.to_lowercase().as_str() {
        "explorer" => "Finder".into(),
        "msedge" => "Microsoft Edge".into(),
        "chrome" => "Google Chrome".into(),
        "firefox" => "Firefox".into(),
        "code" => "Visual Studio Code".into(),
        "windowsterminal" => "Terminal".into(),
        "wt" => "Terminal".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "cmd" => "Command Prompt".into(),
        "notepad" => "Notepad".into(),
        "wechat" => "WeChat".into(),
        "discord" => "Discord".into(),
        "spotify" => "Spotify".into(),
        "steam" | "steamwebhelper" => "Steam".into(),
        "telegram" => "Telegram".into(),
        "obs64" => "OBS Studio".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => stem.to_string(),
            }
        }
    }
}
