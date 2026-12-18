//! Pure parser for `AppxManifest.xml` privacy & device capability declarations.

use std::fs;
use std::path::Path;

use crate::model::PrivacyCapability;

/// Parses privacy capabilities declared in an `AppxManifest.xml` document.
///
/// Inspects `<Capability Name="..."/>`, `<uap:Capability Name="..."/>`,
/// `<DeviceCapability Name="..."/>`, and background task `<Extension Category="..."/>` tags.
pub fn parse_appx_manifest_capabilities(xml: &str) -> Vec<PrivacyCapability> {
    let mut found = Vec::new();
    let bytes = xml.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        let Some(rel_lt) = xml[idx..].find('<') else {
            break;
        };
        let tag_start = idx + rel_lt;
        let rest = &xml[tag_start..];

        // Skip XML comments `<!-- ... -->`.
        if rest.starts_with("<!--") {
            if let Some(end_comment) = rest.find("-->") {
                idx = tag_start + end_comment + 3;
                continue;
            }
            break;
        }

        let Some(rel_gt) = find_tag_end(rest) else {
            break;
        };
        let tag_body = &rest[1..rel_gt];
        idx = tag_start + rel_gt + 1;

        if let Some(cap) = extract_capability_from_tag(tag_body)
            && !found.contains(&cap)
        {
            found.push(cap);
        }
    }

    found
}

/// Reads `<install_dir>\AppxManifest.xml` (if present) and extracts declared capabilities.
pub fn read_manifest_capabilities(install_dir: &Path) -> Vec<PrivacyCapability> {
    let manifest_path = install_dir.join("AppxManifest.xml");
    let Ok(xml) = fs::read_to_string(manifest_path) else {
        return Vec::new();
    };
    parse_appx_manifest_capabilities(&xml)
}

/// Finds the closing `>` of an XML tag while respecting single and double quoted attributes.
fn find_tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

fn extract_capability_from_tag(tag_body: &str) -> Option<PrivacyCapability> {
    let trimmed = tag_body.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('?') || trimmed.starts_with('!') {
        return None;
    }

    let name_end = trimmed
        .find(|c: char| c.is_ascii_whitespace() || c == '/')
        .unwrap_or(trimmed.len());
    let raw_tag = &trimmed[..name_end];
    let local_name = raw_tag.rsplit(':').next().unwrap_or(raw_tag);
    let attrs = &trimmed[name_end..];

    if local_name.eq_ignore_ascii_case("Capability")
        || local_name.eq_ignore_ascii_case("DeviceCapability")
    {
        let cap_name = extract_xml_attr(attrs, "Name")?;
        return map_manifest_capability_name(cap_name);
    }

    if local_name.eq_ignore_ascii_case("Extension") {
        let category = extract_xml_attr(attrs, "Category")?;
        if category.eq_ignore_ascii_case("windows.backgroundTasks")
            || category.eq_ignore_ascii_case("windows.preInstalledConfigTask")
        {
            return Some(PrivacyCapability::BackgroundApps);
        }
    }

    None
}

/// Extracts the value of an XML attribute (case-insensitive attribute name, single or double quotes).
fn extract_xml_attr<'a>(attrs: &'a str, target_name: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let key_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let key = &attrs[key_start..i];

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val = &attrs[val_start..i];
        if i < bytes.len() {
            i += 1;
        }

        if key.eq_ignore_ascii_case(target_name) {
            return Some(val);
        }
    }

    None
}

fn map_manifest_capability_name(name: &str) -> Option<PrivacyCapability> {
    let clean = name.trim();
    if clean.eq_ignore_ascii_case("webcam") {
        Some(PrivacyCapability::Webcam)
    } else if clean.eq_ignore_ascii_case("microphone") {
        Some(PrivacyCapability::Microphone)
    } else if clean.eq_ignore_ascii_case("location") {
        Some(PrivacyCapability::Location)
    } else if clean.eq_ignore_ascii_case("documentsLibrary") {
        Some(PrivacyCapability::Documents)
    } else if clean.eq_ignore_ascii_case("picturesLibrary") {
        Some(PrivacyCapability::Pictures)
    } else if clean.eq_ignore_ascii_case("videosLibrary") {
        Some(PrivacyCapability::Videos)
    } else if clean.eq_ignore_ascii_case("musicLibrary") {
        Some(PrivacyCapability::MusicLibrary)
    } else if clean.eq_ignore_ascii_case("downloadsFolder") {
        Some(PrivacyCapability::DownloadsFolder)
    } else if clean.eq_ignore_ascii_case("broadFileSystemAccess") {
        Some(PrivacyCapability::FileSystem)
    } else if clean.eq_ignore_ascii_case("contacts") {
        Some(PrivacyCapability::Contacts)
    } else if clean.eq_ignore_ascii_case("appointments") {
        Some(PrivacyCapability::Calendar)
    } else if clean.eq_ignore_ascii_case("userAccountInformation") {
        Some(PrivacyCapability::AccountInfo)
    } else if clean.eq_ignore_ascii_case("phoneCall") {
        Some(PrivacyCapability::PhoneCalls)
    } else if clean.eq_ignore_ascii_case("phoneCallHistory") {
        Some(PrivacyCapability::CallHistory)
    } else if clean.eq_ignore_ascii_case("email") {
        Some(PrivacyCapability::Email)
    } else if clean.eq_ignore_ascii_case("userDataTasks") {
        Some(PrivacyCapability::Tasks)
    } else if clean.eq_ignore_ascii_case("chat") {
        Some(PrivacyCapability::Messaging)
    } else if clean.eq_ignore_ascii_case("radios") {
        Some(PrivacyCapability::Radios)
    } else if clean.eq_ignore_ascii_case("bluetooth") {
        Some(PrivacyCapability::OtherDevices)
    } else if clean.eq_ignore_ascii_case("appDiagnostics") {
        Some(PrivacyCapability::AppDiagnostics)
    } else if clean.eq_ignore_ascii_case("userNotificationListener") {
        Some(PrivacyCapability::Notifications)
    } else if clean.eq_ignore_ascii_case("graphicsCaptureWithoutBorder") {
        Some(PrivacyCapability::ScreenshotBorders)
    } else if clean.eq_ignore_ascii_case("graphicsCaptureProgrammatic") {
        Some(PrivacyCapability::ScreenCapture)
    } else if clean.eq_ignore_ascii_case("backgroundApps")
        || clean.eq_ignore_ascii_case("backgroundTasks")
        || clean.eq_ignore_ascii_case("backgroundMediaPlayback")
        || clean.eq_ignore_ascii_case("extendedExecutionBackgroundAudio")
    {
        Some(PrivacyCapability::BackgroundApps)
    } else {
        None
    }
}
