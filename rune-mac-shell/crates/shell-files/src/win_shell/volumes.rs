//! Enumeration of Windows mounted volumes, cloud sync roots, WSL distros, and Known Folders.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{GUID, PCWSTR};

use crate::model::{KnownFolderInfo, KnownFolderKind, VolumeInfo, VolumeKind};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

/// Enumerates mounted Windows logical drives plus detected cloud drives and WSL distros.
#[must_use]
pub fn enumerate_volumes() -> Vec<VolumeInfo> {
    let mut volumes = Vec::new();
    // SAFETY: Pure Win32 query returning a 26-bit drive presence mask.
    let mask = unsafe { GetLogicalDrives() };

    for bit in 0u32..26 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root_str = format!("{letter}:\\");
        let wide_root: Vec<u16> = format!("{root_str}\0").encode_utf16().collect();

        // SAFETY: `wide_root` is a NUL-terminated UTF-16 drive root string.
        let drive_type = unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) };
        let kind = match drive_type {
            DRIVE_FIXED => VolumeKind::LocalFixed,
            DRIVE_REMOVABLE => VolumeKind::Removable,
            DRIVE_REMOTE => VolumeKind::Network,
            DRIVE_CDROM => VolumeKind::Optical,
            _ => continue,
        };

        let raw_label = read_volume_label(&wide_root);
        let cloud = cloud_label(&raw_label);
        let kind = if cloud.is_some() {
            VolumeKind::CloudDrive
        } else {
            kind
        };
        let label = if let Some(provider) = cloud {
            format!("{provider} ({letter}:)")
        } else if raw_label.is_empty() {
            format!("Local Disk ({letter}:)")
        } else {
            format!("{raw_label} ({letter}:)")
        };

        let (total_bytes, free_bytes) = if kind == VolumeKind::Optical {
            (0, 0)
        } else {
            read_disk_space(&wide_root)
        };

        volumes.push(VolumeInfo {
            id: format!("drive-{}", letter.to_ascii_lowercase()),
            label,
            path: PathBuf::from(&root_str),
            kind,
            total_bytes,
            free_bytes,
        });
    }

    let mut roots = detect_onedrive_paths();
    roots.extend(registered_sync_roots());
    let mut bases: Vec<PathBuf> = volumes
        .iter()
        .filter(|v| v.kind == VolumeKind::LocalFixed)
        .map(|v| v.path.clone())
        .collect();
    if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        bases.extend([profile.join("Documents"), profile]);
    }
    for (label, vars, names) in [
        (
            "夸克网盘",
            ["QuarkCloudDrive", "QuarkPan"],
            [
                "夸克网盘",
                "夸克云盘",
                "QuarkCloudDrive",
                "QuarkPan",
                "夸克网盘同步空间",
            ],
        ),
        (
            "百度网盘",
            ["BaiduNetdisk", "BaiduSyncdisk"],
            [
                "百度网盘",
                "百度云盘",
                "BaiduNetdisk",
                "BaiduSyncdisk",
                "百度网盘同步空间",
            ],
        ),
    ] {
        let candidates = vars
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .chain(
                bases
                    .iter()
                    .flat_map(|base| names.iter().map(move |name| base.join(name))),
            );
        for path in candidates {
            if path.is_absolute() && path.is_dir() {
                roots.push((label.to_owned(), path));
            }
        }
    }
    for (idx, (label, path)) in roots.into_iter().enumerate() {
        if volumes
            .iter()
            .any(|vol| vol.path.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        {
            continue;
        }
        volumes.push(VolumeInfo {
            id: format!("cloud-{idx}"),
            label,
            path,
            kind: VolumeKind::CloudDrive,
            total_bytes: 0,
            free_bytes: 0,
        });
    }

    append_wsl_volumes(&mut volumes);
    volumes
}

fn append_wsl_volumes(volumes: &mut Vec<VolumeInfo>) {
    for wsl_vol in crate::vfs::wsl::discover_wsl_volumes() {
        if volumes
            .iter()
            .any(|vol| vol.path.as_os_str().eq_ignore_ascii_case(wsl_vol.path.as_os_str()))
        {
            continue;
        }
        volumes.push(wsl_vol);
    }
}

fn registered_sync_roots() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    let Ok(providers) = windows_registry::CURRENT_USER.open(r"Software\SyncEngines\Providers")
    else {
        return roots;
    };
    let Ok(keys) = providers.keys() else {
        return roots;
    };
    for name in keys {
        let Ok(key) = providers.open(&name) else {
            continue;
        };
        let Some(label) =
            cloud_label(&name).or_else(|| cloud_label(&key.get_string("DisplayName").ok()?))
        else {
            continue;
        };
        if let Ok(path) = key.get_string("MountPoint") {
            let path = PathBuf::from(path);
            if path.is_absolute() && path.is_dir() {
                roots.push((label.to_owned(), path));
            }
        }
    }
    roots
}

fn cloud_label(label: &str) -> Option<&'static str> {
    let label = label.to_ascii_lowercase().replace(' ', "");
    if ["夸克网盘", "夸克云盘", "quarkcloud", "quarkpan"]
        .iter()
        .any(|name| label.contains(name))
    {
        Some("夸克网盘")
    } else if ["百度网盘", "百度云盘", "baidunetdisk", "baidusyncdisk"]
        .iter()
        .any(|name| label.contains(name))
    {
        Some("百度网盘")
    } else {
        None
    }
}

#[test]
fn cloud_names_cover_mounted_drives_and_sync_clients() {
    assert_eq!(cloud_label("Quark Cloud Drive"), Some("夸克网盘"));
    assert_eq!(cloud_label("百度云盘 (D:)"), Some("百度网盘"));
    assert_eq!(cloud_label("BaiduSyncdisk"), Some("百度网盘"));
    assert_eq!(cloud_label("Data"), None);
}

/// Auto-detects existing OneDrive sync roots from standard Windows environment variables.
#[must_use]
pub fn detect_onedrive_paths() -> Vec<(String, PathBuf)> {
    let candidates = [
        ("OneDriveConsumer", "OneDrive"),
        ("OneDriveCommercial", "OneDrive (Work)"),
        ("OneDrive", "OneDrive"),
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for (env_key, label) in candidates {
        let Ok(val) = std::env::var(env_key) else {
            continue;
        };
        let trimmed = val.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if !path.is_dir() {
            continue;
        }
        let dedup_key = trimmed.to_ascii_lowercase();
        if seen.insert(dedup_key) {
            out.push((label.to_string(), path));
        }
    }
    out
}

/// Enumerates standard Windows Known Folders for the NanoFiles sidebar.
#[must_use]
pub fn enumerate_known_folders() -> Vec<KnownFolderInfo> {
    let specs: [(&str, KnownFolderKind, GUID); 7] = [
        ("known-desktop", KnownFolderKind::Desktop, FOLDERID_Desktop),
        (
            "known-downloads",
            KnownFolderKind::Downloads,
            FOLDERID_Downloads,
        ),
        (
            "known-documents",
            KnownFolderKind::Documents,
            FOLDERID_Documents,
        ),
        (
            "known-pictures",
            KnownFolderKind::Pictures,
            FOLDERID_Pictures,
        ),
        ("known-music", KnownFolderKind::Music, FOLDERID_Music),
        ("known-videos", KnownFolderKind::Videos, FOLDERID_Videos),
        ("known-home", KnownFolderKind::Home, FOLDERID_Profile),
    ];

    let mut folders = Vec::with_capacity(specs.len() + 1);
    for (id, kind, guid) in specs {
        if let Some(path) = resolve_known_folder(&guid) {
            folders.push(KnownFolderInfo {
                id: id.to_string(),
                kind,
                path,
            });
        }
    }

    folders.push(KnownFolderInfo {
        id: "known-recycle-bin".to_string(),
        kind: KnownFolderKind::RecycleBin,
        path: PathBuf::from("shell:RecycleBinFolder"),
    });

    folders
}

fn resolve_known_folder(folder_id: &GUID) -> Option<PathBuf> {
    // SAFETY: `SHGetKnownFolderPath` allocates a wide string via COM task allocator;
    // we always release it with `CoTaskMemFree` immediately after copying into `OsString`.
    let raw = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }.ok()?;
    let slice = unsafe { raw.as_wide() };
    let path = PathBuf::from(OsString::from_wide(slice));
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Some(path)
}

fn read_volume_label(wide_root: &[u16]) -> String {
    let mut name_buf = [0u16; 261];
    // SAFETY: `wide_root` is NUL-terminated; `name_buf` is a writable UTF-16 buffer.
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide_root.as_ptr()),
            Some(&mut name_buf),
            None,
            None,
            None,
            None,
        )
    };
    if ok.is_err() {
        return String::new();
    }
    let len = name_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(name_buf.len());
    OsString::from_wide(&name_buf[..len])
        .to_string_lossy()
        .into_owned()
}

fn read_disk_space(wide_root: &[u16]) -> (u64, u64) {
    let mut free_avail = 0u64;
    let mut total_bytes = 0u64;
    let mut total_free = 0u64;
    // SAFETY: `wide_root` is NUL-terminated; output pointers reference stack locals.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide_root.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total_bytes),
            Some(&mut total_free),
        )
    };
    if ok.is_ok() {
        (total_bytes, free_avail)
    } else {
        (0, 0)
    }
}
