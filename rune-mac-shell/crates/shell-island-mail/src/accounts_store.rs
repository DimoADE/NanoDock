//! Atomic JSON persistence for non-secret [`MailAccountConfig`] metadata.
//!
//! Secrets (IMAP authorization codes / app passwords) are NEVER written here and live
//! exclusively inside [`crate::vault::SecretVault`] (Windows Credential Manager).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use shell_island_core::{MailAccountConfig, MailAccountSummary, MailProviderKind};

use crate::imap_client::{detect_unsupported_outlook_account, resolve_host_port};
use crate::service::AccountRuntimeStatus;

/// Default JSON file name persisted under `%APPDATA%\rune-mac-shell\`.
pub const DEFAULT_ACCOUNTS_FILE_NAME: &str = "island_mail_accounts.json";

const ACCOUNTS_SCHEMA_VERSION: u32 = 1;

/// Returns the default persistence path (`%APPDATA%\rune-mac-shell\island_mail_accounts.json`).
pub fn default_accounts_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join(DEFAULT_ACCOUNTS_FILE_NAME)
}

/// Loads persisted non-secret mail account metadata from `path`.
/// Returns `Ok(Vec::new())` if the file does not exist yet.
pub(crate) fn load_accounts_from_file(path: &Path) -> Result<Vec<MailAccountConfig>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("读取邮箱账号配置失败: {e}"))?;
    parse_accounts_json(&raw)
}

/// Atomically persists non-secret mail account metadata to `path` as pretty-printed JSON.
pub(crate) fn save_accounts_to_file(
    path: &Path,
    accounts: &[MailAccountConfig],
) -> Result<(), String> {
    let json = serialize_accounts_json(accounts);
    write_atomic(path, json.as_bytes())
}

pub(crate) fn normalize_account_config(config: &mut MailAccountConfig) -> Result<(), String> {
    config.account_id = config.account_id.trim().to_owned();
    config.label = config.label.trim().to_owned();
    config.email = config.email.trim().to_owned();
    config.imap_host = config.imap_host.trim().to_owned();
    config.username = config.username.trim().to_owned();

    if config.email.is_empty() {
        return Err("邮箱地址不能为空".to_owned());
    }
    if config.account_id.is_empty() {
        config.account_id = config.email.to_ascii_lowercase();
    }
    let (default_host, default_port) = config.provider.default_host_port();
    if config.imap_host.is_empty() {
        config.imap_host = default_host.to_owned();
    }
    if config.imap_port == 0 {
        config.imap_port = default_port;
    }
    if config.provider == MailProviderKind::CustomImap && config.imap_host.is_empty() {
        return Err("自定义 IMAP 服务器地址不能为空".to_owned());
    }
    if config.label.is_empty() {
        config.label = config.provider.display_name().to_owned();
    }
    if config.username.is_empty() {
        config.username = config.email.clone();
    }
    Ok(())
}

pub(crate) fn build_account_summaries(
    accounts: &[MailAccountConfig],
    statuses: &HashMap<String, AccountRuntimeStatus>,
) -> Vec<MailAccountSummary> {
    accounts
        .iter()
        .map(|acc| {
            let (imap_host, imap_port) = resolve_host_port(acc);
            let label = if acc.label.trim().is_empty() {
                acc.provider.display_name().to_owned()
            } else {
                acc.label.clone()
            };
            let (status_text, healthy) = if let Some(rt) = statuses.get(&acc.account_id) {
                (rt.status_text.clone(), rt.healthy)
            } else if let Some(reason) = detect_unsupported_outlook_account(acc) {
                (reason, false)
            } else if !acc.enabled {
                ("已停用".to_owned(), true)
            } else {
                ("等待同步".to_owned(), true)
            };
            MailAccountSummary {
                account_id: acc.account_id.clone(),
                label,
                provider: acc.provider,
                email: acc.email.clone(),
                imap_host,
                imap_port,
                use_windows_proxy: acc.use_windows_proxy,
                enabled: acc.enabled,
                status_text,
                healthy,
            }
        })
        .collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建邮箱配置目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file =
            File::create(&tmp).map_err(|e| format!("创建临时邮箱配置文件失败: {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时邮箱配置文件失败: {e}"))?;
        let _ = file.sync_all();
    }
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, bytes).map_err(|e| format!("写入邮箱配置文件失败: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

pub(crate) fn serialize_accounts_json(accounts: &[MailAccountConfig]) -> String {
    let mut out = String::with_capacity(64 + accounts.len() * 240);
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"schema_version\": {ACCOUNTS_SCHEMA_VERSION},");
    if accounts.is_empty() {
        let _ = writeln!(out, "  \"accounts\": []");
        out.push('}');
        return out;
    }
    let _ = writeln!(out, "  \"accounts\": [");
    for (idx, acc) in accounts.iter().enumerate() {
        let _ = writeln!(out, "    {{");
        write_kv_str(&mut out, "account_id", &acc.account_id, true);
        write_kv_str(&mut out, "label", &acc.label, true);
        write_kv_str(&mut out, "provider", provider_to_str(acc.provider), true);
        write_kv_str(&mut out, "email", &acc.email, true);
        write_kv_str(&mut out, "imap_host", &acc.imap_host, true);
        let _ = writeln!(out, "      \"imap_port\": {},", acc.imap_port);
        write_kv_str(&mut out, "username", &acc.username, true);
        let _ = writeln!(
            out,
            "      \"use_windows_proxy\": {},",
            acc.use_windows_proxy
        );
        let _ = writeln!(out, "      \"enabled\": {}", acc.enabled);
        if idx + 1 < accounts.len() {
            let _ = writeln!(out, "    }},");
        } else {
            let _ = writeln!(out, "    }}");
        }
    }
    let _ = writeln!(out, "  ]");
    out.push('}');
    out
}

fn write_kv_str(out: &mut String, key: &str, value: &str, trailing_comma: bool) {
    out.push_str("      \"");
    out.push_str(key);
    out.push_str("\": ");
    push_json_string(out, value);
    if trailing_comma {
        out.push(',');
    }
    out.push('\n');
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

const fn provider_to_str(provider: MailProviderKind) -> &'static str {
    match provider {
        MailProviderKind::Qq => "qq",
        MailProviderKind::NetEase163 => "net_ease163",
        MailProviderKind::NetEase126 => "net_ease126",
        MailProviderKind::TencentExmail => "tencent_exmail",
        MailProviderKind::ICloud => "i_cloud",
        MailProviderKind::Gmail => "gmail",
        MailProviderKind::Outlook => "outlook",
        MailProviderKind::CustomImap => "custom_imap",
    }
}

fn str_to_provider(raw: &str) -> Result<MailProviderKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "qq" => Ok(MailProviderKind::Qq),
        "net_ease163" | "netease163" | "netease_163" => Ok(MailProviderKind::NetEase163),
        "net_ease126" | "netease126" | "netease_126" => Ok(MailProviderKind::NetEase126),
        "tencent_exmail" => Ok(MailProviderKind::TencentExmail),
        "i_cloud" | "icloud" => Ok(MailProviderKind::ICloud),
        "gmail" => Ok(MailProviderKind::Gmail),
        "outlook" | "microsoft" | "hotmail" | "live" => Ok(MailProviderKind::Outlook),
        "custom_imap" => Ok(MailProviderKind::CustomImap),
        other => Err(format!("未知邮箱服务商: {other}")),
    }
}

pub(crate) fn parse_accounts_json(input: &str) -> Result<Vec<MailAccountConfig>, String> {
    let mut parser = JsonCursor::new(input);
    parser.skip_ws();
    let accounts = match parser.peek_byte() {
        Some(b'[') => parser.parse_account_array()?,
        Some(b'{') => parser.parse_envelope_object()?,
        _ => return Err("邮箱配置 JSON 根节点必须是对象或数组".to_owned()),
    };
    parser.skip_ws();
    if parser.peek_byte().is_some() {
        return Err("邮箱配置 JSON 末尾存在多余字符".to_owned());
    }
    Ok(accounts)
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(src: &'a str) -> Self {
        let trimmed = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        Self {
            bytes: trimmed.as_bytes(),
            pos: 0,
        }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.peek_byte()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek_byte() {
            if matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.next_byte() {
            Some(b) if b == expected => Ok(()),
            _ => Err(format!(
                "JSON 语法错误：期望 '{}' (offset {})",
                expected as char, self.pos
            )),
        }
    }

    fn parse_envelope_object(&mut self) -> Result<Vec<MailAccountConfig>, String> {
        self.expect_byte(b'{')?;
        let mut accounts = Vec::new();
        self.skip_ws();
        if self.peek_byte() == Some(b'}') {
            self.pos += 1;
            return Ok(accounts);
        }
        loop {
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            self.skip_ws();
            if key == "accounts" {
                accounts = self.parse_account_array()?;
            } else {
                self.skip_value()?;
            }
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(format!("JSON 对象缺少分隔符或 '}}' (offset {})", self.pos)),
            }
        }
        Ok(accounts)
    }

    fn parse_account_array(&mut self) -> Result<Vec<MailAccountConfig>, String> {
        self.expect_byte(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek_byte() == Some(b']') {
            self.pos += 1;
            return Ok(items);
        }
        loop {
            items.push(self.parse_account_object()?);
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err(format!("JSON 数组缺少分隔符或 ']' (offset {})", self.pos)),
            }
        }
        Ok(items)
    }

    fn parse_account_object(&mut self) -> Result<MailAccountConfig, String> {
        self.expect_byte(b'{')?;
        let mut acc = MailAccountConfig::default();
        self.skip_ws();
        if self.peek_byte() == Some(b'}') {
            self.pos += 1;
            return Ok(acc);
        }
        loop {
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            self.skip_ws();
            match key.as_str() {
                "account_id" => acc.account_id = self.parse_string()?,
                "label" => acc.label = self.parse_string()?,
                "provider" => {
                    let raw = self.parse_string()?;
                    acc.provider = str_to_provider(&raw)?;
                }
                "email" => acc.email = self.parse_string()?,
                "imap_host" => acc.imap_host = self.parse_string()?,
                "imap_port" => acc.imap_port = self.parse_u16()?,
                "username" => acc.username = self.parse_string()?,
                "use_windows_proxy" => acc.use_windows_proxy = self.parse_bool()?,
                "enabled" => acc.enabled = self.parse_bool()?,
                _ => self.skip_value()?,
            }
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(format!("JSON 账号对象语法错误 (offset {})", self.pos)),
            }
        }
        Ok(acc)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.next_byte() {
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self
                        .next_byte()
                        .ok_or_else(|| "JSON 字符串转义未闭合".to_owned())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.next_byte() != Some(b'\\') || self.next_byte() != Some(b'u')
                                {
                                    return Err("JSON 无效 UTF-16 代理对".to_owned());
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("JSON 无效 UTF-16 低代理项".to_owned());
                                }
                                let combined = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                let ch = char::from_u32(combined)
                                    .ok_or_else(|| "JSON 无效 Unicode 码点".to_owned())?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(u32::from(code))
                                    .ok_or_else(|| "JSON 无效 Unicode 码点".to_owned())?;
                                out.push(ch);
                            }
                        }
                        _ => return Err(format!("JSON 未知转义字符 '\\{}'", esc as char)),
                    }
                }
                _ => {
                    let start = self.pos - 1;
                    let tail = std::str::from_utf8(&self.bytes[start..])
                        .map_err(|_| "JSON 字符串包含非法 UTF-8".to_owned())?;
                    let ch = tail
                        .chars()
                        .next()
                        .ok_or_else(|| "JSON 字符串意外结束".to_owned())?;
                    self.pos = start + ch.len_utf8();
                    out.push(ch);
                }
            }
        }
        Err("JSON 字符串未闭合".to_owned())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self
                .next_byte()
                .ok_or_else(|| "JSON \\u 转义长度不足".to_owned())?;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err("JSON \\u 转义包含非法十六进制字符".to_owned()),
            };
            val = (val << 4) | digit;
        }
        Ok(val)
    }

    fn parse_bool(&mut self) -> Result<bool, String> {
        self.skip_ws();
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(true)
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(false)
        } else {
            Err(format!("JSON 布尔值语法错误 (offset {})", self.pos))
        }
    }

    fn parse_u16(&mut self) -> Result<u16, String> {
        self.skip_ws();
        let start = self.pos;
        while let Some(b) = self.peek_byte() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!("JSON 端口号缺失 (offset {})", self.pos));
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "JSON 数字编码异常".to_owned())?;
        raw.parse::<u16>()
            .map_err(|_| format!("JSON 端口号超出范围: {raw}"))
    }

    fn skip_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek_byte() {
            Some(b'"') => {
                let _ = self.parse_string()?;
                Ok(())
            }
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek_byte() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    let _ = self.parse_string()?;
                    self.expect_byte(b':')?;
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next_byte() {
                        Some(b',') => continue,
                        Some(b'}') => return Ok(()),
                        _ => return Err("JSON 跳过对象失败".to_owned()),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek_byte() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value()?;
                    self.skip_ws();
                    match self.next_byte() {
                        Some(b',') => continue,
                        Some(b']') => return Ok(()),
                        _ => return Err("JSON 跳过数组失败".to_owned()),
                    }
                }
            }
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(())
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'-' | b'0'..=b'9') => {
                while let Some(b) = self.peek_byte() {
                    if matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Ok(())
            }
            _ => Err(format!("JSON 非法值 (offset {})", self.pos)),
        }
    }
}
