//! Layer 2 microkernel integration for NanoArchive: [`ArchiveFeature`] implementing both
//! [`ShellFeature`] and [`SettingsContributor`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use macos_kit::icons::MacIcon;
use macos_kit::{MacTextStyleExt, MacTheme};
use nano_config::{NanoArchivePreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, FeatureError, FeatureId, FeatureInitCtx, FeatureRuntimeCtx,
    SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{El, TextStyle, col, el, icon, row, spacer, text};
use serde::Deserialize;
use shell_archive::ExtractMode;
use shell_ui::colors::{MonitorPalette, monitor_palette};
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use crate::host::ArchiveHostHandle;

/// Stable Layer 2 feature identifier for NanoArchive.
pub const ARCHIVE_FEATURE_ID: FeatureId = FeatureId::new("feat.archive");

/// Settings page identifier for NanoArchive general extraction/compression/security preferences.
pub const ARCHIVE_SETTINGS_PAGE_GENERAL: &str = "archive.general";

/// Settings page identifier for NanoArchive Per-User file associations & Explorer menu preferences.
pub const ARCHIVE_SETTINGS_PAGE_ASSOCIATION: &str = "archive.association";

/// Layer 3 vertical feature entry point mounting NanoArchive onto the Layer 2 microkernel.
pub struct ArchiveFeature {
    host: RwLock<Option<ArchiveHostHandle>>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    initialized: AtomicBool,
    auto_start_ipc: bool,
}

impl ArchiveFeature {
    /// Creates an [`ArchiveFeature`] bound to a live or headless [`ArchiveHostHandle`].
    #[must_use]
    pub fn new(host: ArchiveHostHandle) -> Self {
        Self {
            host: RwLock::new(Some(host)),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            initialized: AtomicBool::new(false),
            auto_start_ipc: true,
        }
    }

    /// Creates a detached [`ArchiveFeature`] without a mounted Rune host (e.g. for early
    /// registry bootstrapping, settings rendering, or contract verification tests).
    #[must_use]
    pub fn detached() -> Self {
        Self {
            host: RwLock::new(None),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            initialized: AtomicBool::new(false),
            auto_start_ipc: false,
        }
    }

    /// Attaches or replaces the underlying [`ArchiveHostHandle`].
    pub fn attach_host(&self, host: ArchiveHostHandle) {
        let should_sync = self.initialized.load(Ordering::Acquire);
        if should_sync {
            let prefs = self.latest_settings().preferences.archive.clone();
            host.apply_preferences(&prefs);
            if self.auto_start_ipc {
                let _ = host.start_live_ipc_server();
            }
        }
        *self.host.write().unwrap_or_else(PoisonError::into_inner) = Some(host);
    }

    /// Returns a cloned [`ArchiveHostHandle`] when one is attached.
    #[must_use]
    pub fn host(&self) -> Option<ArchiveHostHandle> {
        self.host
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns `true` when [`ShellFeature::init`] has run and [`ShellFeature::shutdown`] has not.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns the most recently observed [`ShellSettings`] snapshot.
    #[must_use]
    pub fn latest_settings(&self) -> Arc<ShellSettings> {
        Arc::clone(
            &self
                .latest_settings
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Starts the owned single-instance IPC server when a live host handle is attached.
    pub fn start_live_ipc_server(&self) -> Result<(), String> {
        match self.host() {
            Some(host) => host.start_live_ipc_server(),
            None => Ok(()),
        }
    }

    fn handle_custom_command(&self, verb: &str, payload: &str) -> CommandHandled {
        let host = self.host();
        match verb {
            "extract" => {
                let Some(req) = parse_extract_payload(payload) else {
                    return CommandHandled::Handled;
                };
                if let Some(h) = host {
                    h.start_extract(req.archive, req.mode, req.dest);
                }
                CommandHandled::Handled
            }
            "smart_extract" => {
                let Some(path) = parse_single_path_payload(payload, "archive") else {
                    return CommandHandled::Handled;
                };
                if let Some(h) = host {
                    h.open_archive_smart_extract(path);
                }
                CommandHandled::Handled
            }
            "compress" => {
                let req = parse_compress_payload(payload);
                if let Some(h) = host {
                    if req.wizard || req.sources.is_empty() {
                        h.open_compress_wizard(req.sources);
                    } else {
                        h.start_quick_compress(req.sources, req.use_7z);
                    }
                }
                CommandHandled::Handled
            }
            "test" => {
                let Some(path) = parse_single_path_payload(payload, "archive") else {
                    return CommandHandled::Handled;
                };
                if let Some(h) = host {
                    h.start_test(path);
                }
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for ArchiveFeature {
    fn id(&self) -> FeatureId {
        ARCHIVE_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::clone(&ctx.settings);
        self.initialized.store(true, Ordering::Release);
        if let Some(host) = self.host() {
            host.apply_preferences(&ctx.settings.preferences.archive);
            if self.auto_start_ipc {
                host.start_live_ipc_server()
                    .map_err(FeatureError::Internal)?;
            }
        }
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Archive { path }) => {
                if let Some(host) = self.host() {
                    match path {
                        Some(p) if !p.trim().is_empty() => host.open_archive(PathBuf::from(p)),
                        _ => host.open_hub(),
                    }
                }
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::Archive { .. }) => {
                if let Some(host) = self.host() {
                    host.close_archive_window();
                }
                CommandHandled::Handled
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if *feature == ARCHIVE_FEATURE_ID => {
                self.handle_custom_command(verb.as_str(), payload.as_str())
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::clone(settings);
        if let Some(host) = self.host() {
            host.apply_preferences(&settings.preferences.archive);
        }
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        if let Some(host) = self.host() {
            host.shutdown();
        }
    }
}

impl SettingsContributor for ArchiveFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Productivity
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let (gen_title, gen_sub, gen_kw) = match locale {
            UiLocale::ZhCn => (
                "NanoArchive 归档",
                "解压行为、编码检测与安全防护",
                vec!["归档", "压缩", "解压", "zip", "7z", "rar", "archive"],
            ),
            UiLocale::ZhTw => (
                "NanoArchive 歸檔",
                "解壓行為、編碼偵測與安全防護",
                vec!["歸檔", "壓縮", "解壓", "zip", "7z", "rar", "archive"],
            ),
            UiLocale::ZhHk => (
                "NanoArchive 歸檔",
                "解壓行為、編碼偵測與安全防護",
                vec!["歸檔", "壓縮", "解壓", "zip", "7z", "rar", "archive"],
            ),
            UiLocale::EnUs => (
                "NanoArchive",
                "Extraction, encoding detection, and security",
                vec!["archive", "extract", "compress", "zip", "7z", "rar"],
            ),
        };
        let (assoc_title, assoc_sub, assoc_kw) = match locale {
            UiLocale::ZhCn => (
                "格式关联与右键菜单",
                "Per-User 文件关联、资源管理器菜单与外部 7z",
                vec!["关联", "右键", "默认应用", "7z", "association"],
            ),
            UiLocale::ZhTw => (
                "格式關聯與右鍵選單",
                "Per-User 檔案關聯、檔案總管選單與外部 7z",
                vec!["關聯", "右鍵", "預設應用", "7z", "association"],
            ),
            UiLocale::ZhHk => (
                "格式關聯與右鍵選單",
                "Per-User 檔案關聯、檔案總管選單與外部 7z",
                vec!["關聯", "右鍵", "預設應用", "7z", "association"],
            ),
            UiLocale::EnUs => (
                "Archive Associations",
                "Per-User file associations, Explorer menu, and external 7z",
                vec!["association", "context menu", "default apps", "7z"],
            ),
        };

        vec![
            SettingsNavItem {
                page_id: ARCHIVE_SETTINGS_PAGE_GENERAL.to_owned(),
                group: SettingsGroup::Productivity,
                order: 10,
                title: gen_title.to_owned(),
                subtitle: Some(gen_sub.to_owned()),
                icon_name: "archivebox".to_owned(),
                keywords: gen_kw.into_iter().map(str::to_owned).collect(),
            },
            SettingsNavItem {
                page_id: ARCHIVE_SETTINGS_PAGE_ASSOCIATION.to_owned(),
                group: SettingsGroup::Productivity,
                order: 11,
                title: assoc_title.to_owned(),
                subtitle: Some(assoc_sub.to_owned()),
                icon_name: "checkmark.shield".to_owned(),
                keywords: assoc_kw.into_iter().map(str::to_owned).collect(),
            },
        ]
    }

    fn owns_page(&self, page_id: &str) -> bool {
        matches!(
            page_id,
            ARCHIVE_SETTINGS_PAGE_GENERAL | ARCHIVE_SETTINGS_PAGE_ASSOCIATION
        )
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        let theme = MacTheme {
            dark: ctx.dark,
            reduce_transparency: ctx.reduce_transparency,
            reduce_motion: ctx.reduce_motion,
            ..Default::default()
        };
        let mon = monitor_palette(ctx.dark, ctx.reduce_transparency);
        let s = archive_strings(ctx.locale);
        let prefs = &ctx.settings.preferences.archive;

        match page_id {
            ARCHIVE_SETTINGS_PAGE_ASSOCIATION => {
                render_association_settings_page(prefs, ctx.locale, s, &theme, &mon)
            }
            _ => render_general_settings_page(prefs, ctx.locale, s, &theme, &mon),
        }
    }
}

fn render_general_settings_page(
    prefs: &NanoArchivePreferences,
    locale: UiLocale,
    s: &ArchiveStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let on_off = |enabled: bool| localized_on_off(locale, enabled);
    let format_name = match prefs.default_create_format {
        1 => "7z",
        2 => "TAR.XZ",
        3 => "TAR.GZ",
        4 => "TAR",
        _ => "ZIP",
    };
    let codepage_name = match prefs.default_codepage {
        1 => "UTF-8",
        2 => "GBK",
        3 => "Big5",
        4 => "Shift-JIS",
        5 => "EUC-KR",
        6 => "Windows-1252",
        _ => s.codepage_auto,
    };

    col()
        .key("feat-archive-settings-general")
        .w_full()
        .gap(12.0)
        .child(settings_header(s.app_name, s.hub_title, &MacIcon::ARCHIVE_BOX, theme))
        .child(settings_card(
            "feat-archive-settings-extract-card",
            vec![
                settings_kv_row(s.smart_extract, on_off(prefs.smart_extract_default), theme),
                settings_kv_row(s.extract_open_after, on_off(prefs.open_dest_after_extract), theme),
                settings_kv_row(s.codepage_auto, codepage_name, theme),
                settings_kv_row(s.dialog_bomb_title, on_off(prefs.zip_bomb_guard), theme),
            ],
            theme,
            mon,
        ))
        .child(settings_card(
            "feat-archive-settings-compress-card",
            vec![
                settings_kv_row(s.wizard_format, format_name, theme),
                settings_kv_row(
                    s.wizard_level,
                    &format!("L{}", prefs.default_compress_level.min(4)),
                    theme,
                ),
                settings_kv_row(s.wizard_encrypt_names, on_off(prefs.sevenz_encrypt_headers), theme),
                settings_kv_row(
                    s.queue_parallel,
                    &format!("{}", prefs.max_parallel_tasks.clamp(1, 3)),
                    theme,
                ),
            ],
            theme,
            mon,
        ))
}

fn render_association_settings_page(
    prefs: &NanoArchivePreferences,
    locale: UiLocale,
    s: &ArchiveStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let on_off = |enabled: bool| localized_on_off(locale, enabled);
    let ext_summary = if prefs.associated_extensions.is_empty() {
        "0".to_owned()
    } else {
        prefs.associated_extensions.join(" · ")
    };
    let ext7z_label = prefs
        .external_7z_path
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or("Pure Rust");

    col()
        .key("feat-archive-settings-association")
        .w_full()
        .gap(12.0)
        .child(settings_header(
            s.assoc_title,
            s.assoc_subtitle,
            &MacIcon::SHIELD_CHECK,
            theme,
        ))
        .child(settings_card(
            "feat-archive-settings-assoc-card",
            vec![
                settings_kv_row(s.nav_assoc, on_off(prefs.register_file_associations), theme),
                settings_kv_row(s.open_in_nanoarchive, on_off(prefs.register_explorer_menu), theme),
                settings_kv_row(s.wizard_format, &ext_summary, theme),
                settings_kv_row("7z Engine", ext7z_label, theme),
            ],
            theme,
            mon,
        ))
}

fn settings_header(
    title: &str,
    subtitle: &str,
    glyph: &'static rune::Icon,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            el().size(32.0, 32.0)
                .radius(8.0)
                .continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.22 } else { 0.12 }))
                .center()
                .child(icon(glyph, 16.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(TextStyle::new(15.0, 640.0))
                        .color(p.label_primary)
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        )
}

fn settings_card(key: &'static str, rows: Vec<El>, theme: &MacTheme, mon: &MonitorPalette) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .px(14.0)
        .py(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border);
    let total = rows.len();
    for (idx, item) in rows.into_iter().enumerate() {
        card = card.child(item);
        if idx + 1 < total {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(mon.card_border)
                    .a11y_hidden(),
            );
        }
    }
    card
}

fn settings_kv_row(label: &str, value: &str, theme: &MacTheme) -> El {
    let p = theme.palette();
    row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(12.5, 500.0))
                .color(p.label_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(spacer())
        .child(
            text(value)
                .font(TextStyle::new(12.0, 520.0).tabular_nums())
                .color(p.label_secondary)
                .truncate(),
        )
}

fn localized_on_off(locale: UiLocale, enabled: bool) -> &'static str {
    match (locale, enabled) {
        (UiLocale::EnUs, true) => "Enabled",
        (UiLocale::EnUs, false) => "Disabled",
        (UiLocale::ZhTw | UiLocale::ZhHk, true) => "已啟用",
        (UiLocale::ZhTw | UiLocale::ZhHk, false) => "已停用",
        (UiLocale::ZhCn, true) => "已启用",
        (UiLocale::ZhCn, false) => "已停用",
    }
}

struct ParsedExtractPayload {
    archive: PathBuf,
    mode: ExtractMode,
    dest: Option<PathBuf>,
}

#[derive(Deserialize)]
struct JsonExtractPayload {
    archive: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    dest: Option<String>,
}

fn parse_extract_payload(raw: &str) -> Option<ParsedExtractPayload> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(parsed) = serde_json::from_str::<JsonExtractPayload>(trimmed)
    {
        if parsed.archive.trim().is_empty() {
            return None;
        }
        let mode = match parsed.mode.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("here") => ExtractMode::Here,
            Some("subfolder" | "folder") => ExtractMode::Subfolder,
            Some("custom" | "custom_dir") => ExtractMode::CustomDir,
            _ => ExtractMode::Smart,
        };
        let dest = parsed
            .dest
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from);
        return Some(ParsedExtractPayload {
            archive: PathBuf::from(parsed.archive),
            mode,
            dest,
        });
    }
    Some(ParsedExtractPayload {
        archive: PathBuf::from(trimmed),
        mode: ExtractMode::Smart,
        dest: None,
    })
}

struct ParsedCompressPayload {
    sources: Vec<PathBuf>,
    use_7z: bool,
    wizard: bool,
}

#[derive(Deserialize)]
struct JsonCompressPayload {
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    use_7z: bool,
    #[serde(default)]
    wizard: bool,
}

fn parse_compress_payload(raw: &str) -> ParsedCompressPayload {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedCompressPayload {
            sources: Vec::new(),
            use_7z: false,
            wizard: true,
        };
    }
    if trimmed.starts_with('{')
        && let Ok(parsed) = serde_json::from_str::<JsonCompressPayload>(trimmed)
    {
        return ParsedCompressPayload {
            sources: parsed
                .sources
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .collect(),
            use_7z: parsed.use_7z,
            wizard: parsed.wizard,
        };
    }
    let sources: Vec<PathBuf> = trimmed
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    ParsedCompressPayload {
        sources,
        use_7z: false,
        wizard: false,
    }
}

fn parse_single_path_payload(raw: &str, json_key: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(path) = val.get(json_key).and_then(serde_json::Value::as_str)
    {
        let p = path.trim();
        return (!p.is_empty()).then(|| PathBuf::from(p));
    }
    Some(PathBuf::from(trimmed))
}
