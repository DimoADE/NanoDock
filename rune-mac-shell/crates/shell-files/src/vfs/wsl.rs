//! WSL distribution discovery (via `windows-registry` metadata only) and WSL-specific path
//! classification & I/O policy helpers (`FS-P1-05`).
//!
//! Discovery strictly reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` without probing
//! `\\wsl.localhost\` or `\\wsl$\` on disk so stopped WSL2 VMs are never woken during sidebar
//! enumeration.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::model::{VolumeInfo, VolumeKind, is_wsl_path};

/// Metadata describing a registered Windows Subsystem for Linux distribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WslDistroInfo {
    pub name: String,
    pub version: u32,
    pub is_default: bool,
    pub root_path: PathBuf,
}

/// Discovers installed WSL distributions purely from the `HKCU\...\Lxss` registry hive.
///
/// Never touches `\\wsl.localhost\` or `\\wsl$\` on disk so idle/stopped WSL instances are not
/// started during enumeration. Default distribution is ordered first, followed by alphabetical
/// order.
#[must_use]
pub fn discover_wsl_distros() -> Vec<WslDistroInfo> {
    #[cfg(windows)]
    {
        discover_wsl_distros_registry()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Discovers installed WSL distributions as sidebar [`VolumeInfo`] entries tagged with
/// [`VolumeKind::WslDistro`].
///
/// Never blocks or launches stopped WSL distributions; the OS wakes the distro on demand only when
/// the user explicitly navigates into its root path.
#[must_use]
pub fn discover_wsl_volumes() -> Vec<VolumeInfo> {
    let mut used_ids = HashSet::new();
    let mut volumes = Vec::new();
    for distro in discover_wsl_distros() {
        let mut vol = build_wsl_volume_info(&distro.name);
        if !used_ids.insert(vol.id.clone()) {
            let mut suffix = 2u32;
            loop {
                let candidate = format!("{}-{suffix}", vol.id);
                if used_ids.insert(candidate.clone()) {
                    vol.id = candidate;
                    break;
                }
                suffix += 1;
            }
        }
        volumes.push(vol);
    }
    volumes
}

/// Builds a canonical sidebar [`VolumeInfo`] for a WSL distribution name.
#[must_use]
pub fn build_wsl_volume_info(distro_name: &str) -> VolumeInfo {
    let clean = distro_name.trim();
    let slug = slugify_wsl_distro_name(clean);
    VolumeInfo {
        id: format!("wsl-{slug}"),
        label: format!("WSL: {clean}"),
        path: wsl_distro_root_path(clean),
        kind: VolumeKind::WslDistro,
        total_bytes: 0,
        free_bytes: 0,
    }
}

/// Converts a WSL distribution display name into a stable lowercase ASCII slug for volume IDs.
#[must_use]
pub fn slugify_wsl_distro_name(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "distro".to_owned()
    } else {
        slug
    }
}

/// Constructs the modern Windows 10/11 UNC root path `\\wsl.localhost\<Distro>\`.
#[must_use]
pub fn wsl_distro_root_path(distro_name: &str) -> PathBuf {
    PathBuf::from(format!(r"\\wsl.localhost\{}\", distro_name.trim()))
}

/// Constructs the legacy Windows 10 UNC root path `\\wsl$\<Distro>\`.
#[must_use]
pub fn wsl_legacy_root_path(distro_name: &str) -> PathBuf {
    PathBuf::from(format!(r"\\wsl$\{}\", distro_name.trim()))
}

/// Resolves the active UNC root for `distro_name` **on demand** (only when a user explicitly opens
/// the distribution): prefers `\\wsl.localhost\<Distro>\` and falls back to `\\wsl$\<Distro>\` if
/// the modern namespace is unavailable.
#[must_use]
pub fn resolve_wsl_root_on_demand(distro_name: &str) -> PathBuf {
    let modern = wsl_distro_root_path(distro_name);
    if modern.is_dir() {
        return modern;
    }
    let legacy = wsl_legacy_root_path(distro_name);
    if legacy.is_dir() {
        return legacy;
    }
    modern
}

/// Returns `true` when `path` addresses the WSL UNC namespace (`\\wsl.localhost\...`,
/// `\\wsl$\...`, or `\\?\UNC\wsl.localhost\...`).
#[must_use]
pub fn is_wsl_unc_path(path: &Path) -> bool {
    is_wsl_path(path)
}

/// Extracts the WSL distribution name from a WSL UNC path (e.g. `\\wsl.localhost\Ubuntu\home` ->
/// `Some("Ubuntu")`). Returns `None` for non-WSL paths or bare namespace roots (`\\wsl.localhost`).
#[must_use]
pub fn extract_wsl_distro_name(path: &Path) -> Option<String> {
    if !is_wsl_unc_path(path) {
        return None;
    }
    let raw = path.to_string_lossy();
    let norm = raw.trim().replace('/', "\\");
    let without_ext = norm
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
        .map_or(norm.as_str(), |_| &norm[8..]);
    let trimmed = without_ext.trim_start_matches('\\');
    let mut parts = trimmed.split('\\').filter(|seg| !seg.is_empty());
    let host = parts.next()?;
    if !host.eq_ignore_ascii_case("wsl.localhost") && !host.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let distro = parts.next()?.trim();
    (!distro.is_empty()).then(|| distro.to_owned())
}

/// Returns `true` when `path` resides on a case-sensitive WSL Linux filesystem where `README` and
/// `readme` are distinct sibling entries.
#[must_use]
pub fn is_case_sensitive_wsl_path(path: &Path) -> bool {
    is_wsl_unc_path(path)
}

/// Returns `true` when `path` belongs to WSL and must preserve trailing dots/spaces in filenames
/// without Windows Win32 normalization stripping them.
#[must_use]
pub fn preserves_trailing_dots_and_spaces(path: &Path) -> bool {
    is_wsl_unc_path(path)
}

/// Returns `true` when file operations on `path` must bypass Windows Shell `IFileOperation` and
/// execute through NanoFiles' streaming I/O engine instead.
#[must_use]
pub fn requires_streaming_io(path: &Path) -> bool {
    is_wsl_unc_path(path)
}

#[cfg(windows)]
fn discover_wsl_distros_registry() -> Vec<WslDistroInfo> {
    const LXSS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let Ok(lxss) = windows_registry::CURRENT_USER.open(LXSS_KEY) else {
        return Vec::new();
    };
    let default_guid = lxss.get_string("DefaultDistribution").ok();
    let Ok(subkeys) = lxss.keys() else {
        return Vec::new();
    };

    let mut seen_names = HashSet::new();
    let mut distros = Vec::new();
    for guid in subkeys {
        let Ok(entry_key) = lxss.open(&guid) else {
            continue;
        };
        let Ok(raw_name) = entry_key.get_string("DistributionName") else {
            continue;
        };
        let name = raw_name.trim().to_owned();
        if name.is_empty() || !seen_names.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let version = entry_key.get_u32("Version").unwrap_or(2);
        let is_default = default_guid
            .as_deref()
            .is_some_and(|def| def.eq_ignore_ascii_case(&guid));
        let root_path = wsl_distro_root_path(&name);
        distros.push(WslDistroInfo {
            name,
            version,
            is_default,
            root_path,
        });
    }

    distros.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    distros
}
