//! Pinned Windows Taskbar `.lnk` shortcut loading and `IShellLinkW` target resolution.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItem2, IShellLinkW, SHCreateItemFromIDList, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY, ShellLink,
};
use windows::core::{HSTRING, Interface};
use windows_registry::{CURRENT_USER, Type};

use crate::raii::OwnedCoTaskMemPwstr;
use crate::{ComGuard, PKEY_APP_USER_MODEL_ID, utf16_slice_to_string};

use super::identity::{
    extract_profile_directory_arg, extract_squirrel_process_start_arg, is_explorer_file_manager,
    normalize_app_id, normalize_path_key,
};
use super::types::{LnkResolvedMeta, PinnedShortcut, ShortcutTargetMeta};

/// Resolves executable target, AUMID, Chromium `--profile-directory`, and Squirrel
/// `--processStart` metadata from `launch_path` when it points to an on-disk `.lnk`.
pub fn resolve_shortcut_target_meta(launch_path: &Path) -> ShortcutTargetMeta {
    let meta = resolve_lnk_if_existing(launch_path);
    ShortcutTargetMeta {
        exe_path: meta.exe_path,
        aumid: meta.aumid,
        profile_directory: meta.profile_directory,
        squirrel_process_start: meta.squirrel_process_start,
    }
}

pub(in crate::window_tracker) fn resolve_lnk_if_existing(launch_path: &Path) -> LnkResolvedMeta {
    let is_lnk = launch_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if is_lnk && launch_path.exists() {
        let _com = ComGuard::init_sta();
        resolve_lnk_target(launch_path)
    } else {
        LnkResolvedMeta::default()
    }
}

const TASKBAND_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband";

/// Parses the Windows `Taskband\Favorites` binary blob into validated raw `ITEMIDLIST` slices in
/// exact user-arranged Windows Taskbar order (`[tag: u8][len: u32 LE][pidl: len]` until `0xFF`).
pub(crate) fn parse_taskband_favorites_pidls(blob: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < blob.len() {
        let tag = blob[i];
        if tag == 0xFF {
            break;
        }
        if i + 5 > blob.len() {
            break;
        }
        let len = u32::from_le_bytes([blob[i + 1], blob[i + 2], blob[i + 3], blob[i + 4]]) as usize;
        let start = i + 5;
        let Some(end) = start.checked_add(len) else {
            break;
        };
        if end > blob.len() {
            break;
        }
        if tag == 0x00 && is_valid_pidl(&blob[start..end]) {
            out.push(&blob[start..end]);
        }
        i = end;
    }
    out
}

fn is_valid_pidl(bytes: &[u8]) -> bool {
    let mut offset = 0usize;
    while offset + 2 <= bytes.len() {
        let cb = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        if cb == 0 {
            return offset > 0;
        }
        if cb < 2 || offset + cb > bytes.len() {
            return false;
        }
        offset += cb;
    }
    false
}

fn system_explorer_exe() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    let explorer = PathBuf::from(root).join("explorer.exe");
    explorer.is_file().then_some(explorer)
}

fn shortcut_from_lnk_path(lnk_path: PathBuf) -> PinnedShortcut {
    let title = lnk_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("App")
        .to_string();

    let resolved = resolve_lnk_target(&lnk_path);
    let mut exe_path = resolved.exe_path;
    let aumid = resolved.aumid;
    let profile_directory = resolved.profile_directory;
    if exe_path.is_none()
        && is_explorer_file_manager(
            aumid.as_deref().unwrap_or(""),
            &title,
            None,
            Some(&lnk_path),
        )
    {
        exe_path = system_explorer_exe();
    }
    let base_id = aumid
        .map(|s| normalize_app_id(&s))
        .filter(|s| !s.is_empty())
        .or_else(|| exe_path.as_deref().map(normalize_path_key))
        .unwrap_or_else(|| normalize_path_key(&lnk_path));
    let app_id = match &profile_directory {
        Some(prof) => format!("{base_id}::profile={prof}"),
        None => base_id,
    };

    PinnedShortcut {
        app_id,
        title,
        exe_path,
        launch_path: lnk_path,
        profile_directory,
    }
}

fn extract_aumid_from_parsing_name(parsing: &str) -> Option<String> {
    let trimmed = parsing.trim();
    if let Some(rest) = trimmed
        .get(..17)
        .filter(|p| p.eq_ignore_ascii_case("shell:appsfolder\\"))
        .map(|_| trimmed[17..].trim())
        && !rest.is_empty()
    {
        return Some(rest.to_string());
    }
    // AppsFolder CLSID parsing prefix: `::{4234d49b-0245-4df3-b780-3893943456e1}\<AUMID>`
    let lower = trimmed.to_ascii_lowercase();
    if let Some(idx) = lower.find("{4234d49b-0245-4df3-b780-3893943456e1}\\") {
        let rest = trimmed[idx + "{4234d49b-0245-4df3-b780-3893943456e1}\\".len()..].trim();
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
    }
    None
}

fn resolve_taskband_pidl_shortcut(pidl: &[u8]) -> Option<PinnedShortcut> {
    let item: IShellItem =
        unsafe { SHCreateItemFromIDList(pidl.as_ptr() as *const ITEMIDLIST) }.ok()?;

    let parsing = unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }
        .ok()
        .and_then(OwnedCoTaskMemPwstr::from_raw)
        .map(|g| g.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref parse_str) = parsing {
        let p = PathBuf::from(parse_str);
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            return p.is_file().then(|| shortcut_from_lnk_path(p));
        }
    }

    let display_name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
        .ok()
        .and_then(OwnedCoTaskMemPwstr::from_raw)
        .map(|g| g.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty());

    let prop_aumid = item.cast::<IShellItem2>().ok().and_then(|item2| {
        let raw = unsafe { item2.GetString(&PKEY_APP_USER_MODEL_ID) }.ok()?;
        let guard = OwnedCoTaskMemPwstr::from_raw(raw)?;
        let s = guard.to_string_lossy().trim().to_string();
        (!s.is_empty()).then_some(s)
    });

    let aumid = prop_aumid.or_else(|| {
        parsing
            .as_deref()
            .and_then(extract_aumid_from_parsing_name)
    });

    if let Some(aumid_val) = aumid {
        let norm_id = normalize_app_id(&aumid_val);
        let title = display_name.unwrap_or_else(|| aumid_val.clone());
        let exe_path = is_explorer_file_manager(&norm_id, &title, None, None)
            .then(system_explorer_exe)
            .flatten();
        let launch_path = exe_path
            .clone()
            .unwrap_or_else(|| PathBuf::from(format!(r"shell:AppsFolder\{aumid_val}")));
        return Some(PinnedShortcut {
            app_id: norm_id,
            title,
            exe_path,
            launch_path,
            profile_directory: None,
        });
    }

    None
}

fn load_pinned_taskbar_from_registry() -> Vec<PinnedShortcut> {
    let Ok(key) = CURRENT_USER.open(TASKBAND_SUBKEY) else {
        return Vec::new();
    };
    let Ok(val) = key.get_value("Favorites") else {
        return Vec::new();
    };
    if val.ty() != Type::Bytes {
        return Vec::new();
    }
    let bytes = val.to_vec();
    let pidls = parse_taskband_favorites_pidls(&bytes);
    if pidls.is_empty() {
        return Vec::new();
    }
    let _com = ComGuard::init_sta();
    pidls
        .into_iter()
        .filter_map(resolve_taskband_pidl_shortcut)
        .collect()
}

/// Loads live Windows Taskbar pinned applications in exact taskbar order:
/// 1. Reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband\Favorites` PIDLs
///    so both Win32 `.lnk` pins and pinned UWP/MSIX apps are captured without stale unpinned `.lnk`
///    ghosts.
/// 2. Falls back to scanning `%AppData%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`
///    when `Taskband\Favorites` is absent or empty.
pub fn load_pinned_taskbar_shortcuts() -> Vec<PinnedShortcut> {
    let from_reg = load_pinned_taskbar_from_registry();
    if !from_reg.is_empty() {
        return from_reg;
    }
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let dir = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Internet Explorer")
        .join("Quick Launch")
        .join("User Pinned")
        .join("TaskBar");
    load_pinned_shortcuts_from_dir(&dir)
}

/// Loads and resolves `.lnk` files from a specific directory using `IShellLinkW` / `IPersistFile`.
pub fn load_pinned_shortcuts_from_dir(dir: &Path) -> Vec<PinnedShortcut> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let _com = ComGuard::init_sta();
    let mut lnk_paths: Vec<PathBuf> = read_dir
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        })
        .collect();
    lnk_paths.sort();

    lnk_paths.into_iter().map(shortcut_from_lnk_path).collect()
}

pub(super) fn resolve_lnk_target(lnk_path: &Path) -> LnkResolvedMeta {
    let link: IShellLinkW = match unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
    {
        Ok(l) => l,
        Err(_) => return LnkResolvedMeta::default(),
    };

    let persist: IPersistFile = match link.cast() {
        Ok(p) => p,
        Err(_) => return LnkResolvedMeta::default(),
    };

    let wide_lnk = HSTRING::from(lnk_path.as_os_str());
    if unsafe { persist.Load(&wide_lnk, STGM_READ) }.is_err() {
        return LnkResolvedMeta::default();
    }

    let mut target_buf = [0u16; 1024];
    let mut exe_path = if unsafe { link.GetPath(&mut target_buf, std::ptr::null_mut(), 0) }.is_ok() {
        let s = utf16_slice_to_string(&target_buf);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    } else {
        None
    };

    let mut aumid = link.cast::<IPropertyStore>().ok().and_then(|store| {
        let prop = unsafe { store.GetValue(&PKEY_APP_USER_MODEL_ID) }.ok()?;
        let s = prop.to_string();
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    });

    if let Some(ref p) = exe_path
        && let Some(alias) = crate::icons::resolve_app_exec_alias(p)
    {
        if !alias.aumid.is_empty() && aumid.is_none() {
            aumid = Some(alias.aumid);
        }
        if !alias.exe_path.as_os_str().is_empty() {
            exe_path = Some(alias.exe_path);
        }
    }

    let mut args_buf = [0u16; 1024];
    let (profile_directory, squirrel_process_start) =
        if unsafe { link.GetArguments(&mut args_buf) }.is_ok() {
            let args_str = utf16_slice_to_string(&args_buf);
            (
                extract_profile_directory_arg(&args_str),
                extract_squirrel_process_start_arg(&args_str),
            )
        } else {
            (None, None)
        };

    LnkResolvedMeta {
        exe_path,
        aumid,
        profile_directory,
        squirrel_process_start,
    }
}

#[cfg(test)]
mod taskband_tests {
    use super::parse_taskband_favorites_pidls;

    #[test]
    fn parses_valid_taskband_favorites_pidls_and_rejects_truncated_records() {
        let mut blob = Vec::new();
        // Entry 0: valid 6-byte PIDL (cb=4 + 2 payload bytes + cb=0 terminator)
        let pidl0: [u8; 6] = [0x04, 0x00, 0x1F, 0x80, 0x00, 0x00];
        blob.push(0x00);
        blob.extend_from_slice(&(pidl0.len() as u32).to_le_bytes());
        blob.extend_from_slice(&pidl0);

        // Entry 1: valid 8-byte PIDL
        let pidl1: [u8; 8] = [0x06, 0x00, 0xAA, 0xBB, 0xCC, 0xDD, 0x00, 0x00];
        blob.push(0x00);
        blob.extend_from_slice(&(pidl1.len() as u32).to_le_bytes());
        blob.extend_from_slice(&pidl1);

        // End marker
        blob.push(0xFF);

        let parsed = parse_taskband_favorites_pidls(&blob);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], &pidl0[..]);
        assert_eq!(parsed[1], &pidl1[..]);

        // Truncated or missing-terminator PIDLs must be skipped safely.
        let corrupt = [0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x00, 0x1F, 0x80, 0xFF];
        assert!(parse_taskband_favorites_pidls(&corrupt).is_empty());
    }
}
