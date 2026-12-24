//! MSIX / AppX package discovery via current-user AppModel repository registry and manifest XML.
//!
//! Reads `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages`
//! using `windows_registry` without blocking WinRT async calls.

use std::path::{Path, PathBuf};

use windows_registry::CURRENT_USER;

use crate::model::{AppHealthFlags, AppKind, AppRecord, AppStorageBreakdown};
use crate::system_tools::system32_tool_path;

const APPX_REPO_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// Parsed components of a Windows MSIX / AppX `PackageFullName`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAppxIdentity {
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub publisher_id: String,
    pub family_name: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AppxManifestMeta {
    pub display_name: Option<String>,
    pub publisher_display_name: Option<String>,
    pub version: Option<String>,
    pub logo_rel: Option<String>,
    pub executable_rel: Option<String>,
    pub is_framework: bool,
}

/// Enumerates MSIX / AppX packages registered for the current user.
pub fn scan_appx_packages() -> Vec<AppRecord> {
    let Ok(parent) = CURRENT_USER.open(APPX_REPO_SUBKEY) else {
        return Vec::new();
    };
    let Ok(pkg_keys) = parent.keys() else {
        return Vec::new();
    };

    let mut records = Vec::new();
    for full_name in pkg_keys {
        let Ok(pkg_key) = parent.open(&full_name) else {
            continue;
        };
        if let Some(rec) = build_appx_record(&full_name, &pkg_key) {
            records.push(rec);
        }
    }
    records
}

fn build_appx_record(full_name: &str, key: &windows_registry::Key) -> Option<AppRecord> {
    let identity = parse_appx_package_full_name(full_name)?;
    let root_folder = key
        .get_string("PackageRootFolder")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let reg_display = key
        .get_string("DisplayName")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let manifest_meta = root_folder
        .as_deref()
        .and_then(|dir| std::fs::read_to_string(dir.join("AppxManifest.xml")).ok())
        .map(|xml| parse_appx_manifest_xml(&xml))
        .unwrap_or_default();

    if manifest_meta.is_framework || is_framework_package_name(&identity.name) {
        return None;
    }

    let name = choose_friendly_appx_name(
        manifest_meta.display_name.as_deref(),
        reg_display.as_deref(),
        &identity.name,
    );
    let publisher = manifest_meta
        .publisher_display_name
        .filter(|s| !is_indirect_resource(s))
        .unwrap_or_else(|| infer_publisher_from_pkg_name(&identity.name));
    let version = manifest_meta.version.unwrap_or(identity.version);

    let executable_path = root_folder.as_deref().and_then(|dir| {
        manifest_meta
            .executable_rel
            .as_deref()
            .map(|rel| dir.join(rel.trim_start_matches(['\\', '/'])))
    });
    let display_icon_path = root_folder.as_deref().and_then(|dir| {
        manifest_meta
            .logo_rel
            .as_deref()
            .and_then(|rel| resolve_manifest_logo(dir, rel))
    });

    let broken = root_folder.as_deref().is_some_and(|dir| !dir.exists());
    let is_system_component = is_system_appx_package(&identity.name, root_folder.as_deref());
    let kind = if broken {
        AppKind::Broken
    } else {
        AppKind::AppxStore
    };

    let ps_exe = system32_tool_path(r"WindowsPowerShell\v1.0\powershell.exe");
    let uninstall_cmd = format!(
        "\"{}\" -NoProfile -Command \"Remove-AppxPackage -Package '{full_name}'\"",
        ps_exe.display()
    );

    Some(AppRecord {
        id: format!("appx:{}", identity.family_name.to_ascii_lowercase()),
        name,
        publisher,
        version,
        kind,
        registry_key_path: Some(format!(r"HKCU\{APPX_REPO_SUBKEY}\{full_name}")),
        package_full_name: Some(full_name.to_owned()),
        package_family_name: Some(identity.family_name),
        install_dir: root_folder,
        executable_path,
        display_icon_path,
        uninstall_command: Some(uninstall_cmd.clone()),
        quiet_uninstall_command: Some(uninstall_cmd),
        install_date: None,
        is_system_component,
        storage: AppStorageBreakdown::default(),
        data_paths: Vec::new(),
        migrated_to: None,
        health: AppHealthFlags {
            broken_install: broken,
            ..AppHealthFlags::default()
        },
    })
}

/// Parses `<Name>_<Version>_<Arch>_<ResourceId>_<PublisherId>` into structured fields.
pub fn parse_appx_package_full_name(full_name: &str) -> Option<ParsedAppxIdentity> {
    let parts: Vec<&str> = full_name.trim().split('_').collect();
    if parts.len() < 5 {
        return None;
    }
    let name = parts.first()?.trim();
    let version = parts.get(1)?.trim();
    let architecture = parts.get(2)?.trim();
    let publisher_id = parts.last()?.trim();
    if name.is_empty() || publisher_id.is_empty() {
        return None;
    }
    Some(ParsedAppxIdentity {
        name: name.to_owned(),
        version: version.to_owned(),
        architecture: architecture.to_owned(),
        publisher_id: publisher_id.to_owned(),
        family_name: format!("{name}_{publisher_id}"),
    })
}

/// Lightweight, allocation-minimal XML metadata extractor for `AppxManifest.xml`.
pub(crate) fn parse_appx_manifest_xml(xml: &str) -> AppxManifestMeta {
    let mut meta = AppxManifestMeta {
        display_name: extract_xml_tag_text(xml, "DisplayName"),
        publisher_display_name: extract_xml_tag_text(xml, "PublisherDisplayName"),
        version: extract_xml_tag_attr(xml, "Identity", "Version"),
        logo_rel: extract_xml_tag_text(xml, "Logo"),
        executable_rel: extract_xml_tag_attr(xml, "Application", "Executable"),
        is_framework: false,
    };
    if let Some(fw) = extract_xml_tag_text(xml, "Framework")
        && fw.eq_ignore_ascii_case("true")
    {
        meta.is_framework = true;
    }
    if meta.logo_rel.is_none() {
        meta.logo_rel = extract_xml_tag_attr(xml, "uap:VisualElements", "Square44x44Logo")
            .or_else(|| extract_xml_tag_attr(xml, "uap:VisualElements", "Square150x150Logo"));
    }
    meta
}

fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rest = xml.get(start..)?;
    let end = rest.find(&close)?;
    let text = rest.get(..end)?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn extract_xml_tag_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let marker = format!("<{tag}");
    let attr_eq = format!("{attr}=\"");
    let mut search_from = 0usize;
    while let Some(rel) = xml.get(search_from..).and_then(|s| s.find(&marker)) {
        let start = search_from + rel;
        let after_tag_idx = start + marker.len();
        search_from = after_tag_idx;
        let next_ch = xml.as_bytes().get(after_tag_idx).copied();
        let is_tag_boundary =
            matches!(next_ch, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/'));
        if !is_tag_boundary {
            continue;
        }
        let rest = xml.get(start..)?;
        let tag_end = rest.find('>')?;
        let header = rest.get(..tag_end)?;
        if let Some(attr_pos) = header.find(&attr_eq) {
            let val_rest = header.get(attr_pos + attr_eq.len()..)?;
            let val_end = val_rest.find('"')?;
            let val = val_rest.get(..val_end)?.trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn is_indirect_resource(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.starts_with("@{")
        || trimmed
            .get(..12)
            .is_some_and(|p| p.eq_ignore_ascii_case("ms-resource:"))
}

fn choose_friendly_appx_name(
    manifest_name: Option<&str>,
    reg_name: Option<&str>,
    pkg_name: &str,
) -> String {
    for cand in [manifest_name, reg_name].into_iter().flatten() {
        let trimmed = cand.trim();
        if !trimmed.is_empty() && !is_indirect_resource(trimmed) {
            return trimmed.to_owned();
        }
    }
    let last_segment = pkg_name.rsplit('.').next().unwrap_or(pkg_name).trim();
    if last_segment.is_empty() {
        pkg_name.to_owned()
    } else {
        split_camel_case(last_segment)
    }
}

fn split_camel_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev_lower = false;
    for ch in s.chars() {
        if ch.is_ascii_uppercase() && prev_lower {
            out.push(' ');
        }
        out.push(ch);
        prev_lower = ch.is_ascii_lowercase();
    }
    out
}

fn infer_publisher_from_pkg_name(pkg_name: &str) -> String {
    let first = pkg_name.split('.').next().unwrap_or_default();
    if first.eq_ignore_ascii_case("microsoft") || first.eq_ignore_ascii_case("windows") {
        "Microsoft Corporation".to_owned()
    } else if !first.is_empty() && first.len() >= 3 && !first.chars().all(|c| c.is_ascii_digit()) {
        first.to_owned()
    } else {
        String::new()
    }
}

fn is_framework_package_name(pkg_name: &str) -> bool {
    let lower = pkg_name.to_ascii_lowercase();
    lower.starts_with("microsoft.vclibs")
        || lower.starts_with("microsoft.net.native")
        || lower.starts_with("microsoft.ui.xaml")
        || lower.starts_with("microsoft.windowsappruntime")
        || lower.starts_with("microsoft.directx")
        || lower.starts_with("microsoft.services.store.engagement")
        || lower.starts_with("microsoft.advertising.")
        || lower.contains(".framework.")
}

fn is_system_appx_package(pkg_name: &str, root: Option<&Path>) -> bool {
    let lower = pkg_name.to_ascii_lowercase();
    if lower.starts_with("windows.")
        || lower.starts_with("microsoft.windows.")
        || lower.starts_with("microsoftwindows.")
        || lower.starts_with("microsoft.aad.")
        || lower.starts_with("microsoft.bioenrollment")
        || lower.starts_with("microsoft.creddialoghost")
        || lower.starts_with("microsoft.ecapp")
        || lower.starts_with("microsoft.lockapp")
        || lower.starts_with("microsoft.sechealthui")
        || lower.starts_with("microsoft.win32webviewhost")
    {
        return true;
    }
    root.is_some_and(|p| {
        let s = p.to_string_lossy().to_ascii_lowercase();
        s.contains(r"\windows\systemapps\") || s.contains(r"\windows\immersivecontrolpanel")
    })
}

fn resolve_manifest_logo(root: &Path, rel: &str) -> Option<PathBuf> {
    let direct = root.join(rel.trim_start_matches(['\\', '/']));
    if direct.is_file() {
        return Some(direct);
    }
    let parent = direct.parent()?;
    let stem = direct.file_stem()?.to_str()?.to_ascii_lowercase();
    let entries = std::fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let fname = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if fname.starts_with(&stem) && fname.ends_with(".png") {
            return Some(p);
        }
    }
    None
}
