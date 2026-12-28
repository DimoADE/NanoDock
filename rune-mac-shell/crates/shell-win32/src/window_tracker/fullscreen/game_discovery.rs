//! Installed-game discovery and game-path heuristics for NanoIsland auto-shielding.
//!
//! Scans Steam libraries (`libraryfolders.vdf` + `appmanifest_*.acf`), Epic Games manifests
//! (`%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests\*.item`), Windows Uninstall registry
//! keys, and Start Menu / Desktop `.lnk` shortcuts with bounded depth and zero external process
//! spawns.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

use super::monitor_modes::is_game_executable;
use super::predicates::{is_screenshot_or_overlay_exe, is_wallpaper_engine_or_lively_exe};

/// An installed game auto-detected on the user's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedGameApp {
    /// Human-readable game title (e.g. `"Counter-Strike 2"`, `"原神"`).
    pub display_name: String,
    /// Primary executable basename (e.g. `"cs2.exe"`, `"YuanShen.exe"`).
    pub exe_name: String,
    /// Discovery source tag (`"Steam"`, `"Epic"`, `"Shortcut"`, `"Installed"`).
    pub source: &'static str,
}

const NON_GAME_STEAM_TOOLS: &[&str] = &[
    "228980", // Steamworks Common Redistributables
    "250820", // SteamVR
    "431960", // Wallpaper Engine
    "993090", // Lossless Scaling
    "629520", // Soundpad
    "388080", // Borderless Gaming
    "1070560", // Steam Linux Runtime
    "1391110", // Steam Linux Runtime - Soldier
    "1628350", // Steam Linux Runtime - Sniper
    "1493710", // Proton Experimental
];

const GAME_DIR_MARKERS: &[&str] = &[
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\wegameapps\\",
    "\\riot games\\",
    "\\xboxgames\\",
    "\\gog galaxy\\games\\",
    "\\ubisoft game launcher\\games\\",
    "\\ea games\\",
    "\\origin games\\",
    "\\hoyoplay\\games\\",
    "\\mihoyo\\",
    "\\kuro games\\",
    "\\genshin impact\\",
    "\\star rail\\",
    "\\zenlesszonezero\\",
    "\\wuthering waves\\",
];

const EXCLUDED_GAME_PATH_SEGMENTS: &[&str] = &[
    "\\wallpaper_engine\\",
    "\\lossless scaling\\",
    "\\steamvr\\",
    "\\steamworks shared\\",
    "\\soundpad\\",
    "\\borderless gaming\\",
    "\\blender\\",
    "\\aseprite\\",
    "\\obs studio\\",
    "\\directx\\",
    "\\vcredist\\",
    "\\_commonredist\\",
    "\\easyanticheat\\",
    "\\battleye\\",
];

const NON_GAME_EXE_NAMES: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "wegame.exe",
    "tgp_daemon.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "battle.net.exe",
    "hoyoplay.exe",
    "launcher.exe",
    "zfgamebrowser.exe",
    "ue4prereqsetup_x64.exe",
    "ueprereqsetup_x64.exe",
    "vc_redist.x64.exe",
    "vc_redist.x86.exe",
    "dxsetup.exe",
    "losslessscaling.exe",
    "soundpad.exe",
    "borderlessgaming.exe",
    "unitycrashhandler64.exe",
    "unitycrashhandler32.exe",
    "crashreportclient.exe",
    "crashreporter.exe",
    "blender.exe",
    "aseprite.exe",
    "obs64.exe",
];

fn is_non_game_helper_exe(exe_name: &str) -> bool {
    let lower = exe_name.trim().to_ascii_lowercase();
    if lower.is_empty() || !lower.ends_with(".exe") {
        return true;
    }
    if is_wallpaper_engine_or_lively_exe(&lower) || is_screenshot_or_overlay_exe(&lower) {
        return true;
    }
    if NON_GAME_EXE_NAMES.iter().any(|&n| lower == n) {
        return true;
    }
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    stem.starts_with("unins")
        || stem.starts_with("uninstall")
        || stem.starts_with("vcredist")
        || stem.starts_with("vc_redist")
        || stem.starts_with("dxsetup")
        || stem.starts_with("dotnet")
        || stem.starts_with("setup")
        || stem.contains("crashhandler")
        || stem.contains("crashreport")
        || stem.contains("prereq")
        || stem.contains("redist")
        || stem.contains("anticheat")
        || stem.contains("battleye")
        || stem.ends_with("_be")
        || stem.ends_with("updater")
        || stem.ends_with("update")
        || stem.ends_with("helper")
}

/// Returns `true` when `exe_path` lies inside a recognized PC game library directory and is not a
/// launcher, redistributable, crash handler, or non-game desktop utility (such as Wallpaper Engine).
#[must_use]
pub fn is_game_install_path(exe_path: &Path) -> bool {
    let Some(exe_name) = exe_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if is_non_game_helper_exe(exe_name) {
        return false;
    }
    let normalized = exe_path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if EXCLUDED_GAME_PATH_SEGMENTS
        .iter()
        .any(|seg| normalized.contains(seg))
    {
        return false;
    }
    GAME_DIR_MARKERS
        .iter()
        .any(|marker| normalized.contains(marker))
}

/// Returns `true` when a live window's executable basename, full path, or window class indicates
/// an auto-detected game (excluding launchers and desktop utilities).
#[must_use]
pub fn is_auto_detected_game_window(
    exe_name: &str,
    exe_path: Option<&Path>,
    class_name: &str,
    is_d3d_fullscreen: bool,
) -> bool {
    if is_non_game_helper_exe(exe_name) && !is_game_executable(exe_name) {
        return false;
    }
    if is_game_executable(exe_name)
        || super::monitor_modes::is_game_engine_window_class(class_name)
        || is_d3d_fullscreen
    {
        return true;
    }
    exe_path.is_some_and(is_game_install_path)
}

/// Discovers installed PC games across Steam, Epic Games, Windows Uninstall registry entries,
/// and Start Menu / Desktop shortcuts. Deduplicates by executable basename (case-insensitive)
/// and sorts alphabetically by display name.
#[must_use]
pub fn discover_installed_games() -> Vec<DetectedGameApp> {
    let mut out = Vec::new();
    let mut seen_exes: HashSet<String> = HashSet::new();

    collect_steam_games(&mut out, &mut seen_exes);
    collect_epic_games(&mut out, &mut seen_exes);
    collect_uninstall_registry_games(&mut out, &mut seen_exes);
    collect_shortcut_games(&mut out, &mut seen_exes);

    out.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
            .then_with(|| {
                a.exe_name
                    .to_ascii_lowercase()
                    .cmp(&b.exe_name.to_ascii_lowercase())
            })
    });
    out
}

fn push_detected(
    out: &mut Vec<DetectedGameApp>,
    seen_exes: &mut HashSet<String>,
    display_name: String,
    exe_name: String,
    source: &'static str,
) {
    let clean_exe = exe_name.trim().to_owned();
    if clean_exe.is_empty() || (is_non_game_helper_exe(&clean_exe) && !is_game_executable(&clean_exe))
    {
        return;
    }
    let clean_name = display_name.trim().to_owned();
    let title = if clean_name.is_empty() {
        clean_exe
            .strip_suffix(".exe")
            .or_else(|| clean_exe.strip_suffix(".EXE"))
            .unwrap_or(&clean_exe)
            .to_owned()
    } else {
        clean_name
    };
    if seen_exes.insert(clean_exe.to_ascii_lowercase()) {
        out.push(DetectedGameApp {
            display_name: title,
            exe_name: clean_exe,
            source,
        });
    }
}

fn read_steam_root() -> Option<PathBuf> {
    if let Ok(key) = CURRENT_USER.open(r"Software\Valve\Steam")
        && let Ok(val) = key.get_string("SteamPath")
        && !val.trim().is_empty()
    {
        let p = PathBuf::from(val.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(key) = LOCAL_MACHINE.open(r"SOFTWARE\WOW6432Node\Valve\Steam")
        && let Ok(val) = key.get_string("InstallPath")
        && !val.trim().is_empty()
    {
        let p = PathBuf::from(val.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    let fallback = PathBuf::from(r"C:\Program Files (x86)\Steam");
    fallback.is_dir().then_some(fallback)
}

/// Parses Steam `libraryfolders.vdf` text and returns all library root paths found.
pub(crate) fn parse_steam_library_folders(vdf: &str) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    for line in vdf.lines() {
        let Some((key, val)) = parse_vdf_kv_line(line) else {
            continue;
        };
        let is_legacy_index = !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit());
        if key.eq_ignore_ascii_case("path") || (is_legacy_index && val.contains(':')) {
            let unescaped = val.replace("\\\\", "\\");
            if !unescaped.is_empty() && seen.insert(unescaped.to_ascii_lowercase()) {
                folders.push(PathBuf::from(unescaped));
            }
        }
    }
    folders
}

/// Parses a Steam `appmanifest_*.acf` file into `(appid, name, installdir)`.
pub(crate) fn parse_steam_acf_manifest(acf: &str) -> Option<(String, String, String)> {
    let mut appid = String::new();
    let mut name = String::new();
    let mut installdir = String::new();
    for line in acf.lines() {
        let Some((key, val)) = parse_vdf_kv_line(line) else {
            continue;
        };
        if key.eq_ignore_ascii_case("appid") && appid.is_empty() {
            appid = val.to_owned();
        } else if key.eq_ignore_ascii_case("name") && name.is_empty() {
            name = val.to_owned();
        } else if key.eq_ignore_ascii_case("installdir") && installdir.is_empty() {
            installdir = val.to_owned();
        }
        if !appid.is_empty() && !name.is_empty() && !installdir.is_empty() {
            break;
        }
    }
    (!name.is_empty() && !installdir.is_empty()).then_some((appid, name, installdir))
}

fn parse_vdf_kv_line(line: &str) -> Option<(&str, &str)> {
    let mut iter = line.split('"');
    let _before = iter.next()?;
    let key = iter.next()?;
    let between = iter.next()?;
    if !between.trim().is_empty() {
        return None;
    }
    let val = iter.next()?;
    Some((key, val))
}

fn collect_steam_games(out: &mut Vec<DetectedGameApp>, seen_exes: &mut HashSet<String>) {
    let Some(steam_root) = read_steam_root() else {
        return;
    };
    let mut libs = vec![steam_root.clone()];
    let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(vdf) = fs::read_to_string(&vdf_path) {
        for lib in parse_steam_library_folders(&vdf) {
            if !libs
                .iter()
                .any(|p| p.to_string_lossy().eq_ignore_ascii_case(&lib.to_string_lossy()))
            {
                libs.push(lib);
            }
        }
    }

    for lib in libs {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(fname_str) = fname.to_str() else {
                continue;
            };
            if !(fname_str.starts_with("appmanifest_") && fname_str.ends_with(".acf")) {
                continue;
            }
            let Ok(content) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Some((appid, name, installdir)) = parse_steam_acf_manifest(&content) else {
                continue;
            };
            if NON_GAME_STEAM_TOOLS.contains(&appid.as_str()) {
                continue;
            }
            let lower_name = name.to_ascii_lowercase();
            if lower_name.contains("proton")
                || lower_name.contains("steam linux runtime")
                || lower_name.contains("redistributable")
                || lower_name.contains("wallpaper engine")
                || lower_name.contains("lossless scaling")
                || lower_name.contains("soundpad")
            {
                continue;
            }
            let game_dir = steamapps.join("common").join(&installdir);
            if !game_dir.is_dir() {
                continue;
            }
            if let Some(exe_name) = pick_primary_game_exe(&game_dir, &name) {
                push_detected(out, seen_exes, name, exe_name, "Steam");
            }
        }
    }
}

fn pick_primary_game_exe(dir: &Path, game_name: &str) -> Option<String> {
    let mut candidates: Vec<(String, u64, usize)> = Vec::new();
    collect_candidate_exes(dir, 0, 3, &mut candidates);
    if candidates.is_empty() {
        return None;
    }
    let name_tokens: Vec<String> = game_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(str::to_owned)
        .collect();

    candidates.sort_by(|a, b| {
        let score = |(exe, size, depth): &(String, u64, usize)| -> (u8, u8, u8, u64, usize) {
            let known = u8::from(is_game_executable(exe));
            let lower = exe.to_ascii_lowercase();
            let shipping = u8::from(lower.ends_with("-win64-shipping.exe"));
            let name_hit = u8::from(name_tokens.iter().any(|tok| lower.contains(tok)));
            (known, shipping, name_hit, *size, usize::MAX - *depth)
        };
        score(b).cmp(&score(a))
    });
    candidates.into_iter().next().map(|(exe, _, _)| exe)
}

fn collect_candidate_exes(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<(String, u64, usize)>,
) {
    if depth > max_depth || out.len() >= 24 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if depth < max_depth {
                let dname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !matches!(
                    dname.as_str(),
                    "_commonredist"
                        | "redist"
                        | "directx"
                        | "easyanticheat"
                        | "battleye"
                        | "crashreport"
                        | "crashhandler"
                        | "locales"
                        | "logs"
                        | "saved"
                ) {
                    collect_candidate_exes(&path, depth + 1, max_depth, out);
                }
            }
        } else if ft.is_file()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.to_ascii_lowercase().ends_with(".exe")
            && (!is_non_game_helper_exe(name) || is_game_executable(name))
        {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((name.to_owned(), size, depth));
        }
    }
}

/// Parses an Epic Games `.item` manifest JSON into `(display_name, exe_basename)`.
pub(crate) fn parse_epic_manifest_json(json: &str) -> Option<(String, String)> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    if let Some(cats) = val.get("AppCategories").and_then(|c| c.as_array()) {
        let is_engine_or_editor = cats.iter().filter_map(|c| c.as_str()).any(|c| {
            c.eq_ignore_ascii_case("engines")
                || c.eq_ignore_ascii_case("editors")
                || c.eq_ignore_ascii_case("plugins")
        });
        if is_engine_or_editor {
            return None;
        }
    }
    let name = val.get("DisplayName")?.as_str()?.trim();
    let launch_exe = val.get("LaunchExecutable")?.as_str()?.trim();
    let exe_name = launch_exe.rsplit(['\\', '/']).next()?.trim();
    if name.is_empty() || !exe_name.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    Some((name.to_owned(), exe_name.to_owned()))
}

fn collect_epic_games(out: &mut Vec<DetectedGameApp>, seen_exes: &mut HashSet<String>) {
    let program_data =
        std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    let manifests_dir = PathBuf::from(program_data)
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    let Ok(entries) = fs::read_dir(&manifests_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("item"))
            && let Ok(content) = fs::read_to_string(&path)
            && let Some((name, exe_name)) = parse_epic_manifest_json(&content)
        {
            push_detected(out, seen_exes, name, exe_name, "Epic");
        }
    }
}

fn collect_uninstall_registry_games(
    out: &mut Vec<DetectedGameApp>,
    seen_exes: &mut HashSet<String>,
) {
    let roots = [
        (
            &LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            &LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            &CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    for (hive, path) in roots {
        let Ok(root) = hive.open(path) else {
            continue;
        };
        let Ok(keys) = root.keys() else {
            continue;
        };
        for sub_name in keys {
            let Ok(sub) = root.open(&sub_name) else {
                continue;
            };
            let display_name = sub.get_string("DisplayName").unwrap_or_default();
            if display_name.trim().is_empty() {
                continue;
            }
            let icon_exe = sub
                .get_string("DisplayIcon")
                .ok()
                .and_then(|raw| extract_exe_path_from_display_icon(&raw));
            if let Some(exe_path) = icon_exe
                && let Some(exe_name) = exe_path.file_name().and_then(|n| n.to_str())
                && (is_game_executable(exe_name) || is_game_install_path(&exe_path))
            {
                push_detected(
                    out,
                    seen_exes,
                    display_name,
                    exe_name.to_owned(),
                    "Installed",
                );
            }
        }
    }
}

pub(crate) fn extract_exe_path_from_display_icon(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        trimmed.split(',').next()?
    }
    .trim();
    if candidate.to_ascii_lowercase().ends_with(".exe") {
        Some(PathBuf::from(candidate))
    } else {
        None
    }
}

fn collect_shortcut_games(out: &mut Vec<DetectedGameApp>, seen_exes: &mut HashSet<String>) {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(programdata) = std::env::var_os("ProgramData") {
        dirs.push(PathBuf::from(programdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(profile).join("Desktop"));
    }
    if let Some(public_dir) = std::env::var_os("PUBLIC") {
        dirs.push(PathBuf::from(public_dir).join("Desktop"));
    }
    for dir in dirs {
        scan_shortcut_dir(&dir, 0, 2, out, seen_exes);
    }
}

fn scan_shortcut_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<DetectedGameApp>,
    seen_exes: &mut HashSet<String>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if depth < max_depth {
                scan_shortcut_dir(&path, depth + 1, max_depth, out, seen_exes);
            }
            continue;
        }
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let Some(target) = crate::resolve_shortcut_target_path(&path) else {
            continue;
        };
        let Some(exe_name) = target.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_game_executable(exe_name) || is_game_install_path(&target) {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(exe_name)
                .to_owned();
            push_detected(out, seen_exes, title, exe_name.to_owned(), "Shortcut");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_vdf_and_acf_parsers_extract_libraries_and_game_metadata() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"      "D:\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders(vdf);
        assert_eq!(
            libs,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
            ]
        );

        let acf = r#"
"AppState"
{
    "appid"     "730"
    "name"      "Counter-Strike 2"
    "installdir" "Counter-Strike Global Offensive"
}
"#;
        let parsed = parse_steam_acf_manifest(acf).expect("acf parses");
        assert_eq!(
            parsed,
            (
                "730".to_owned(),
                "Counter-Strike 2".to_owned(),
                "Counter-Strike Global Offensive".to_owned()
            )
        );
    }

    #[test]
    fn epic_manifest_parser_accepts_games_and_rejects_engines() {
        let game = r#"{
            "DisplayName": "Alan Wake 2",
            "LaunchExecutable": "AlanWake2.exe",
            "AppCategories": ["public", "games"]
        }"#;
        assert_eq!(
            parse_epic_manifest_json(game),
            Some(("Alan Wake 2".to_owned(), "AlanWake2.exe".to_owned()))
        );

        let engine = r#"{
            "DisplayName": "Unreal Engine 5.4",
            "LaunchExecutable": "Engine/Binaries/Win64/UnrealEditor.exe",
            "AppCategories": ["public", "engines"]
        }"#;
        assert_eq!(parse_epic_manifest_json(engine), None);
    }

    #[test]
    fn game_install_path_recognizes_games_and_filters_utilities_and_helpers() {
        assert!(is_game_install_path(Path::new(
            r"D:\SteamLibrary\steamapps\common\Hades II\Ship\Hades2.exe"
        )));
        assert!(is_game_install_path(Path::new(
            r"E:\Epic Games\Control\Control_DX12.exe"
        )));
        assert!(!is_game_install_path(Path::new(
            r"E:\Steam\steamapps\common\wallpaper_engine\bin\wallpaper64.exe"
        )));
        assert!(!is_game_install_path(Path::new(
            r"D:\SteamLibrary\steamapps\common\Foo\vcredist_x64.exe"
        )));
        assert!(!is_game_install_path(Path::new(
            r"C:\Program Files\Google\Chrome\Application\chrome.exe"
        )));
        assert_eq!(
            extract_exe_path_from_display_icon(r#""D:\Games\Genshin Impact\YuanShen.exe",0"#),
            Some(PathBuf::from(r"D:\Games\Genshin Impact\YuanShen.exe"))
        );
    }

    #[test]
    fn auto_detected_game_window_matches_exe_class_path_or_d3d() {
        assert!(is_auto_detected_game_window("cs2.exe", None, "SDL_app", false));
        assert!(is_auto_detected_game_window(
            "MyCustomGame.exe",
            None,
            "UnrealWindow",
            false
        ));
        assert!(is_auto_detected_game_window(
            "MyIndie.exe",
            Some(Path::new(r"D:\SteamLibrary\steamapps\common\MyIndie\MyIndie.exe")),
            "CustomWnd",
            false
        ));
        assert!(!is_auto_detected_game_window(
            "chrome.exe",
            Some(Path::new(r"C:\Program Files\Google\Chrome\Application\chrome.exe")),
            "Chrome_WidgetWin_1",
            false
        ));
        assert!(!is_auto_detected_game_window(
            "steam.exe",
            Some(Path::new(r"C:\Program Files (x86)\Steam\steam.exe")),
            "SDL_app",
            false
        ));
    }
}
