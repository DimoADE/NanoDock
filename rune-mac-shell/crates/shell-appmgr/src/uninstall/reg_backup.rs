//! UTF-16LE `.reg` backup export, lossless parsing/restoration, and safe registry key deletion.
//!
//! Uses `windows_registry` exclusively (zero raw `Reg*W` Win32 calls).

use std::path::Path;

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type, Value};

use crate::model::{AppMgrError, AppMgrResult};

const REG_FILE_HEADER: &str = "Windows Registry Editor Version 5.00\r\n\r\n";
const MAX_REGISTRY_EXPORT_DEPTH: usize = 16;

/// Supported Windows registry root hives for leftover backup/restore operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryHive {
    CurrentUser,
    LocalMachine,
}

impl RegistryHive {
    pub fn canonical_prefix(self) -> &'static str {
        match self {
            Self::CurrentUser => "HKEY_CURRENT_USER",
            Self::LocalMachine => "HKEY_LOCAL_MACHINE",
        }
    }

    fn root_key(self) -> &'static Key {
        match self {
            Self::CurrentUser => CURRENT_USER,
            Self::LocalMachine => LOCAL_MACHINE,
        }
    }
}

/// Parses a registry path such as `HKCU\Software\Demo` or `HKEY_LOCAL_MACHINE\SOFTWARE\Demo`.
pub fn parse_registry_path(raw: &str) -> AppMgrResult<(RegistryHive, String)> {
    if raw.contains(['\0', '\r', '\n']) {
        return Err(AppMgrError::InvalidInput(
            "registry path contains forbidden control characters".into(),
        ));
    }
    let trimmed = raw.trim().replace('/', r"\");
    let (hive_part, subkey_raw) = trimmed.split_once('\\').ok_or_else(|| {
        AppMgrError::InvalidInput(format!("registry path missing hive separator: {raw}"))
    })?;
    let segments: Vec<&str> = subkey_raw
        .split('\\')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to target hive root: {raw}"
        )));
    }
    let subkey = segments.join(r"\");
    let hive = match hive_part.trim().to_ascii_uppercase().as_str() {
        "HKCU" | "HKEY_CURRENT_USER" => RegistryHive::CurrentUser,
        "HKLM" | "HKEY_LOCAL_MACHINE" => RegistryHive::LocalMachine,
        _ => {
            return Err(AppMgrError::InvalidInput(format!(
                "unsupported registry hive '{hive_part}' in '{raw}'"
            )));
        }
    };
    Ok((hive, subkey))
}

/// Returns `true` when `raw` points to a critical Windows registry hive, persistence/hijack
/// location (IFEO, Winlogon, Services, Run/RunOnce, Policies, Classes, etc.), or NanoDock key
/// that must never be modified, restored, or deleted by leftover cleanup.
pub fn is_protected_registry_path(raw: &str) -> bool {
    let Ok((hive, subkey)) = parse_registry_path(raw) else {
        return true;
    };
    let lower = subkey.to_ascii_lowercase();
    let segments: Vec<&str> = lower.split('\\').filter(|s| !s.is_empty()).collect();
    // Never touch hive roots or top-level keys like `Software`, `System`, `Hardware`, `SAM`, `Security`.
    if segments.len() <= 1 {
        return true;
    }
    if matches!(
        segments[0],
        "system" | "hardware" | "sam" | "security" | "bcd00000000" | "environment"
    ) {
        return true;
    }
    if lower.contains("nanodock") {
        return true;
    }
    if is_protected_normalized_subkey(hive, &lower) {
        return true;
    }
    // Also evaluate the WOW6432Node-collapsed view so 32-bit redirected keys cannot bypass guards.
    if let Some(rest) = lower.strip_prefix(r"software\wow6432node\") {
        let logical = format!(r"software\{rest}");
        if is_protected_normalized_subkey(hive, &logical) {
            return true;
        }
    }
    false
}

fn is_protected_normalized_subkey(hive: RegistryHive, lower: &str) -> bool {
    const EXACT_PROTECTED_ROOTS: [&str; 10] = [
        r"software\microsoft",
        r"software\policies",
        r"software\classes",
        r"software\wow6432node",
        r"software\clients",
        r"software\registeredapplications",
        r"software\microsoft\windows",
        r"software\microsoft\windows\currentversion",
        r"software\microsoft\windows\currentversion\uninstall",
        r"software\microsoft\windows\currentversion\explorer",
    ];
    if EXACT_PROTECTED_ROOTS.contains(&lower) {
        return true;
    }

    const PROTECTED_SUBTREES: [&str; 22] = [
        // Covers Image File Execution Options (IFEO), Winlogon, AppInit_DLLs, SilentProcessExit,
        // Schedule, AppCompatFlags, AeDebug, Drivers32, ProfileList, Accessibility, etc.
        r"software\microsoft\windows nt",
        r"software\microsoft\windows\currentversion\run",
        r"software\microsoft\windows\currentversion\runonce",
        r"software\microsoft\windows\currentversion\runonceex",
        r"software\microsoft\windows\currentversion\runservices",
        r"software\microsoft\windows\currentversion\runservicesonce",
        r"software\microsoft\windows\currentversion\policies",
        r"software\microsoft\windows\currentversion\explorer\startupapproved",
        r"software\microsoft\windows\currentversion\explorer\shellexecutehooks",
        r"software\microsoft\windows\currentversion\explorer\browser helper objects",
        r"software\microsoft\windows\currentversion\explorer\shell folders",
        r"software\microsoft\windows\currentversion\explorer\user shell folders",
        r"software\microsoft\windows\currentversion\shellserviceobjectdelayload",
        r"software\microsoft\windows\currentversion\authentication",
        r"software\microsoft\windows\currentversion\group policy",
        r"software\microsoft\windows\currentversion\app paths",
        r"software\policies\microsoft\windows",
        r"software\microsoft\windows defender",
        r"software\microsoft\command processor",
        r"software\microsoft\active setup",
        r"software\microsoft\cryptography",
        r"software\microsoft\systemcertificates",
    ];
    for prefix in PROTECTED_SUBTREES {
        if lower == prefix || starts_with_reg_segment(lower, prefix) {
            return true;
        }
    }

    if lower == r"software\classes" || starts_with_reg_segment(lower, r"software\classes") {
        return true;
    }

    if hive == RegistryHive::LocalMachine
        && (lower == r"software\policies" || starts_with_reg_segment(lower, r"software\policies"))
    {
        return true;
    }
    false
}

fn starts_with_reg_segment(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// Encodes `.reg` text into standard Windows UTF-16LE with BOM (`0xFF 0xFE`).
pub fn encode_reg_utf16le_bom(content: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + content.len() * 2);
    out.push(0xFF);
    out.push(0xFE);
    for unit in content.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// Decodes a UTF-16LE BOM `.reg` payload back into UTF-8 text.
pub fn decode_reg_utf16le_bom(bytes: &[u8]) -> AppMgrResult<String> {
    if bytes.len() < 2 || bytes[0] != 0xFF || bytes[1] != 0xFE {
        return Err(AppMgrError::InvalidInput(
            "registry backup file is missing UTF-16LE BOM".into(),
        ));
    }
    let payload = &bytes[2..];
    if !payload.len().is_multiple_of(2) {
        return Err(AppMgrError::InvalidInput(
            "registry backup file has odd UTF-16LE byte length".into(),
        ));
    }
    let units: Vec<u16> = payload
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    String::from_utf16(&units).map_err(|e| {
        AppMgrError::InvalidInput(format!("invalid UTF-16LE sequence in .reg backup: {e}"))
    })
}

/// Formats a single registry value line according to Windows Registry Editor Version 5.00 syntax.
pub fn format_reg_value_line(name: &str, value: &Value) -> String {
    let lhs = if name.is_empty() {
        "@".to_owned()
    } else {
        format!("\"{}\"", escape_reg_string(name))
    };
    let raw: &[u8] = value.as_ref();
    match value.ty() {
        Type::String => {
            let text = shell_win32::utf16_slice_to_string(value.as_wide());
            format!("{lhs}=\"{}\"", escape_reg_string(&text))
        }
        Type::U32 => {
            let num = raw
                .get(..4)
                .and_then(|s| <[u8; 4]>::try_from(s).ok())
                .map(u32::from_le_bytes)
                .unwrap_or(0);
            format!("{lhs}=dword:{num:08x}")
        }
        Type::U64 => {
            let num = raw
                .get(..8)
                .and_then(|s| <[u8; 8]>::try_from(s).ok())
                .map(u64::from_le_bytes)
                .unwrap_or(0);
            format!("{lhs}=hex(b):{}", format_hex_bytes(&num.to_le_bytes()))
        }
        Type::ExpandString => {
            format!("{lhs}=hex(2):{}", format_hex_bytes(raw))
        }
        Type::MultiString => {
            format!("{lhs}=hex(7):{}", format_hex_bytes(raw))
        }
        Type::Bytes => {
            format!("{lhs}=hex:{}", format_hex_bytes(raw))
        }
        Type::Other(code) => {
            format!("{lhs}=hex({code:x}):{}", format_hex_bytes(raw))
        }
    }
}

/// Exports the specified registry keys (and all their subkeys/values) into a UTF-16LE BOM `.reg`
/// file at `dest_path`. Returns the number of root keys exported.
pub fn export_registry_keys_to_reg_file(reg_paths: &[String], dest_path: &Path) -> AppMgrResult<usize> {
    let mut text = String::from(REG_FILE_HEADER);
    let mut exported = 0usize;

    for raw in reg_paths {
        if is_protected_registry_path(raw) {
            return Err(AppMgrError::ProtectedTarget(format!(
                "refusing to export/remove protected registry key: {raw}"
            )));
        }
        let (hive, subkey) = parse_registry_path(raw)?;
        let Ok(key) = hive.root_key().open(&subkey) else {
            continue;
        };
        export_key_recursive(hive, &subkey, &key, 0, &mut text);
        exported += 1;
    }

    if exported == 0 {
        return Ok(0);
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest_path, encode_reg_utf16le_bom(&text))?;
    Ok(exported)
}

fn export_key_recursive(
    hive: RegistryHive,
    subkey: &str,
    key: &Key,
    depth: usize,
    out: &mut String,
) {
    if depth > MAX_REGISTRY_EXPORT_DEPTH {
        return;
    }
    out.push('[');
    out.push_str(hive.canonical_prefix());
    out.push('\\');
    out.push_str(subkey);
    out.push_str("]\r\n");

    if let Ok(values) = key.values() {
        for (name, val) in values {
            out.push_str(&format_reg_value_line(&name, &val));
            out.push_str("\r\n");
        }
    }
    out.push_str("\r\n");

    if let Ok(subkeys) = key.keys() {
        for child_name in subkeys {
            if let Ok(child_key) = key.open(&child_name) {
                let child_path = format!(r"{subkey}\{child_name}");
                export_key_recursive(hive, &child_path, &child_key, depth + 1, out);
            }
        }
    }
}

/// Safely removes a non-protected registry key tree using `windows_registry`.
pub fn delete_registry_key_safely(raw_path: &str) -> AppMgrResult<()> {
    if is_protected_registry_path(raw_path) {
        return Err(AppMgrError::ProtectedTarget(format!(
            "refusing to delete protected registry key: {raw_path}"
        )));
    }
    let (hive, subkey) = parse_registry_path(raw_path)?;
    match hive.root_key().remove_tree(&subkey) {
        Ok(()) => Ok(()),
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("0x80070005") || msg.to_ascii_lowercase().contains("access") {
                Err(AppMgrError::ElevationRequired(format!(
                    "administrator privileges required to delete registry key '{raw_path}': {err}"
                )))
            } else {
                Err(AppMgrError::Io(format!(
                    "failed to delete registry key '{raw_path}': {err}"
                )))
            }
        }
    }
}

/// Restores all registry keys and values recorded in a UTF-16LE BOM `.reg` backup file.
/// Returns the number of registry keys restored.
pub fn restore_reg_backup_file(reg_path: &Path) -> AppMgrResult<usize> {
    let bytes = std::fs::read(reg_path)?;
    let content = decode_reg_utf16le_bom(&bytes)?;
    restore_reg_backup_text(&content)
}

/// Parses and applies Windows Registry Editor Version 5.00 text directly via `windows_registry`.
///
/// Validates every registry section header against [`is_protected_registry_path`] before creating
/// or modifying any key so a tampered `.reg` backup cannot write to protected system keys such as
/// IFEO, Winlogon, Services, or Run/RunOnce.
pub fn restore_reg_backup_text(content: &str) -> AppMgrResult<usize> {
    // Phase 1: pre-validate every section header atomically before touching the registry.
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            let raw_spec = &line[1..line.len() - 1];
            let key_spec = raw_spec.strip_prefix('-').unwrap_or(raw_spec);
            let _ = parse_registry_path(key_spec)?;
            if is_protected_registry_path(key_spec) {
                return Err(AppMgrError::ProtectedTarget(format!(
                    "refusing to restore protected registry key: {key_spec}"
                )));
            }
        }
    }

    // Phase 2: apply validated keys and values.
    let mut current_key: Option<Key> = None;
    let mut restored_keys = 0usize;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with(';')
            || line.eq_ignore_ascii_case("Windows Registry Editor Version 5.00")
        {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let key_spec = &line[1..line.len() - 1];
            if key_spec.starts_with('-') {
                current_key = None;
                continue;
            }
            if is_protected_registry_path(key_spec) {
                return Err(AppMgrError::ProtectedTarget(format!(
                    "refusing to restore protected registry key: {key_spec}"
                )));
            }
            let (hive, subkey) = parse_registry_path(key_spec)?;
            let created = hive.root_key().create(&subkey).map_err(|e| {
                AppMgrError::Io(format!("failed to recreate registry key '{key_spec}': {e}"))
            })?;
            current_key = Some(created);
            restored_keys += 1;
            continue;
        }
        if let Some(ref key) = current_key
            && let Some((name, rhs)) = split_reg_assignment(line)
        {
            apply_reg_value_assignment(key, &name, rhs)?;
        }
    }
    Ok(restored_keys)
}

fn apply_reg_value_assignment(key: &Key, name: &str, rhs: &str) -> AppMgrResult<()> {
    let rhs = rhs.trim();
    if let Some(quoted) = rhs.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let unescaped = unescape_reg_string(quoted);
        key.set_string(name, unescaped)
            .map_err(|e| AppMgrError::Io(format!("set_string({name}): {e}")))?;
        return Ok(());
    }
    if let Some(hex) = rhs.strip_prefix("dword:") {
        let val = u32::from_str_radix(hex.trim(), 16)
            .map_err(|e| AppMgrError::InvalidInput(format!("invalid dword '{hex}': {e}")))?;
        key.set_u32(name, val)
            .map_err(|e| AppMgrError::Io(format!("set_u32({name}): {e}")))?;
        return Ok(());
    }
    if let Some(hex_data) = rhs.strip_prefix("hex:") {
        let bytes = parse_hex_bytes(hex_data)?;
        key.set_bytes(name, Type::Bytes, &bytes)
            .map_err(|e| AppMgrError::Io(format!("set_bytes({name}): {e}")))?;
        return Ok(());
    }
    if let Some(rest) = rhs.strip_prefix("hex(")
        && let Some((type_hex, hex_data)) = rest.split_once("):")
    {
        let ty_code = u32::from_str_radix(type_hex.trim(), 16).map_err(|e| {
            AppMgrError::InvalidInput(format!("invalid hex type '{type_hex}': {e}"))
        })?;
        let bytes = parse_hex_bytes(hex_data)?;
        let ty = match ty_code {
            2 => Type::ExpandString,
            7 => Type::MultiString,
            11 => Type::U64,
            other => Type::Other(other),
        };
        key.set_bytes(name, ty, &bytes)
            .map_err(|e| AppMgrError::Io(format!("set_bytes({name}): {e}")))?;
    }
    Ok(())
}

fn split_reg_assignment(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix("@=") {
        return Some((String::new(), rest));
    }
    let after_open = line.strip_prefix('"')?;
    let mut escaped = false;
    let mut end_idx = None;
    for (idx, ch) in after_open.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            end_idx = Some(idx);
            break;
        }
    }
    let close = end_idx?;
    let name = unescape_reg_string(&after_open[..close]);
    let rhs = after_open[close + 1..].trim_start().strip_prefix('=')?;
    Some((name, rhs))
}

fn escape_reg_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_reg_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_hex_bytes(raw: &str) -> AppMgrResult<Vec<u8>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    trimmed
        .split(',')
        .map(str::trim)
        .filter(|tok| !tok.is_empty())
        .map(|tok| {
            u8::from_str_radix(tok, 16)
                .map_err(|e| AppMgrError::InvalidInput(format!("invalid hex byte '{tok}': {e}")))
        })
        .collect()
}
