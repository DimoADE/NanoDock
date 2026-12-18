//! Enumerates fixed NTFS volumes available for application data migration (including the system
//! drive `C:`), with volume labels and live free/total disk space.

use crate::model::MigrationVolume;

/// Lists all fixed NTFS drives on the machine (including `%SystemDrive%`, e.g. `C:`), sorted by
/// drive letter so users can freely migrate app data to any NTFS disk.
pub fn list_ntfs_migration_volumes() -> Vec<MigrationVolume> {
    #[cfg(windows)]
    {
        list_ntfs_migration_volumes_win32()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn list_ntfs_migration_volumes_win32() -> Vec<MigrationVolume> {
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };
    use windows::core::PCWSTR;

    const DRIVE_FIXED: u32 = 3;

    let system_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_owned())
        .trim()
        .trim_end_matches('\\')
        .to_ascii_uppercase();

    let mut buf = vec![0u16; 512];
    // SAFETY: `buf` is a valid writable UTF-16 buffer of length `buf.len()`.
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 || len > buf.len() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for slice in buf[..len].split(|&c| c == 0) {
        if slice.is_empty() {
            continue;
        }
        let root_str = String::from_utf16_lossy(slice);
        let mut wide_root: Vec<u16> = slice.to_vec();
        wide_root.push(0);

        // SAFETY: `wide_root` is NUL-terminated UTF-16.
        let dtype = unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) };
        if dtype != DRIVE_FIXED {
            continue;
        }

        let mut vol_name = [0u16; 256];
        let mut fs_name = [0u16; 64];
        // SAFETY: NUL-terminated path + valid output buffers.
        let vol_ok = unsafe {
            GetVolumeInformationW(
                PCWSTR(wide_root.as_ptr()),
                Some(&mut vol_name),
                None,
                None,
                None,
                Some(&mut fs_name),
            )
            .is_ok()
        };
        if !vol_ok {
            continue;
        }
        let fs_len = fs_name.iter().position(|&c| c == 0).unwrap_or(fs_name.len());
        let fs_str = String::from_utf16_lossy(&fs_name[..fs_len]);
        if !fs_str.eq_ignore_ascii_case("NTFS") {
            continue;
        }

        let label_len = vol_name.iter().position(|&c| c == 0).unwrap_or(vol_name.len());
        let label = String::from_utf16_lossy(&vol_name[..label_len])
            .trim()
            .to_owned();

        let mut free_avail = 0u64;
        let mut total_bytes = 0u64;
        // SAFETY: NUL-terminated path + valid u64 pointers.
        let _ = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide_root.as_ptr()),
                Some(&mut free_avail),
                Some(&mut total_bytes),
                None,
            )
        };

        let drive_letter = root_str
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_default();
        if drive_letter.is_empty() {
            continue;
        }
        let drive_colon = format!("{drive_letter}:");
        let is_system_drive = drive_colon.eq_ignore_ascii_case(&system_drive);

        out.push(MigrationVolume {
            drive_letter,
            root_path: root_str,
            label,
            free_bytes: free_avail,
            total_bytes,
            is_system_drive,
        });
    }

    out.sort_by(|a, b| a.drive_letter.cmp(&b.drive_letter));
    out
}
