//! NanoArchive settings pages (`PAGE_ARCHIVE_GENERAL = 25` & `PAGE_ARCHIVE_ASSOCIATION = 26`).

use std::path::Path;

use shell_archive::{codecs::probe_external_7z, win_assoc};
use shell_ui::UiLocale;
use shell_ui::settings_window::{
    Control::{Choice, Command, ConfirmAction, Detail, Section, Step, Switch},
    Label::{self, *},
    PAGE_ARCHIVE_ASSOCIATION, PAGE_ARCHIVE_GENERAL,
};
use shell_win32::{DEFAULT_ARCHIVE_EXTENSIONS, NanoArchivePreferences, ShellSettings};

use super::{Pages, choices};
use crate::state::ShellRuntime;

impl ShellRuntime {
    pub(super) fn archive_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let choice = choices(locale);
        let arc = &cfg.preferences.archive;
        let auto_word = Auto.text(locale);

        pages[PAGE_ARCHIVE_GENERAL] = vec![
            (General, Section),
            (ArchiveEnabled, Switch(arc.enabled)),
            (ArchiveSmartExtract, Switch(arc.smart_extract_default)),
            (ArchiveOpenDest, Switch(arc.open_dest_after_extract)),
            (ArchiveOpenInNanoFiles, Switch(arc.open_dest_in_nanofiles)),
            (
                ArchiveConflictPolicy,
                choice(
                    (arc.default_conflict_policy as usize).min(4),
                    &[
                        ArchiveConflictAsk,
                        ArchiveConflictRename,
                        ArchiveConflictOverwrite,
                        ArchiveConflictSkip,
                        ArchiveConflictOlder,
                    ],
                ),
            ),
            (
                ArchiveDefaultCodepage,
                Choice(
                    (arc.default_codepage as usize).min(6),
                    vec![
                        auto_word,
                        "UTF-8",
                        "GBK",
                        "Big5",
                        "Shift-JIS",
                        "EUC-KR",
                        "Windows-1252",
                    ],
                ),
            ),
            (Security, Section),
            (ArchiveInheritMotw, Switch(arc.inherit_motw_zone)),
            (ArchiveZipBombGuard, Switch(arc.zip_bomb_guard)),
            (ArchiveAutoTryVault, Switch(arc.auto_try_saved_passwords)),
            (ArchiveClearVault, ConfirmAction),
            (Preferences, Section),
            (
                ArchiveDefaultFormat,
                Choice(
                    (arc.default_create_format as usize).min(4),
                    vec!["ZIP", "7z", "TAR.XZ", "TAR.GZ", "TAR"],
                ),
            ),
            (ArchiveCompressLevel, Step(arc.default_compress_level.min(4), 0, 4, 1)),
            (ArchiveZipAes256, Switch(arc.zip_use_aes256)),
            (ArchiveSevenzEncryptNames, Switch(arc.sevenz_encrypt_headers)),
            (ArchiveExcludeOsJunk, Switch(arc.exclude_os_junk_files)),
            (ArchiveExcludeDevDirs, Switch(arc.exclude_dev_build_dirs)),
            (Interface, Section),
            (ArchiveShowTreeSidebar, Switch(arc.show_tree_sidebar)),
            (
                ArchiveMaxParallelTasks,
                Step(arc.max_parallel_tasks.clamp(1, 3), 1, 3, 1),
            ),
        ];

        let assoc_summary = format_assoc_status(self.is_headless, &arc.associated_extensions, locale);
        let ext7z_summary = format_external_7z_status(
            self.is_headless,
            arc.external_7z_path.as_deref(),
            locale,
        );

        pages[PAGE_ARCHIVE_ASSOCIATION] = vec![
            (Behavior, Section),
            (
                ArchiveDoubleClickMode,
                choice(
                    (arc.nanofiles_double_click_mode as usize).min(1),
                    &[ArchiveBrowseVirtual, ArchiveOpenStandalone],
                ),
            ),
            (ArchiveAssociation, Section),
            (ArchiveRegisterAssoc, Switch(arc.register_file_associations)),
            (ArchiveAssocStatus, Detail(assoc_summary)),
            (ArchiveOpenDefaultApps, Command),
            (ArchiveRegisterExplorerMenu, Switch(arc.register_explorer_menu)),
            (ArchiveExternal7zStatus, Detail(ext7z_summary)),
            (ArchiveRestoreAssoc, ConfirmAction),
        ];
    }
}

/// Applies a numeric/toggle preference change onto [`NanoArchivePreferences`].
pub(crate) fn apply_archive_set_value(
    archive: &mut NanoArchivePreferences,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    match label {
        ArchiveEnabled => {
            archive.enabled = on;
            if on {
                archive.onboarding_prompt_dismissed = true;
            }
        }
        ArchiveSmartExtract => archive.smart_extract_default = on,
        ArchiveOpenDest => archive.open_dest_after_extract = on,
        ArchiveOpenInNanoFiles => archive.open_dest_in_nanofiles = on,
        ArchiveConflictPolicy => archive.default_conflict_policy = v.min(4),
        ArchiveDefaultCodepage => archive.default_codepage = v.min(6),
        ArchiveInheritMotw => archive.inherit_motw_zone = on,
        ArchiveZipBombGuard => archive.zip_bomb_guard = on,
        ArchiveDefaultFormat => archive.default_create_format = v.min(4),
        ArchiveCompressLevel => archive.default_compress_level = v.min(4),
        ArchiveZipAes256 => archive.zip_use_aes256 = on,
        ArchiveSevenzEncryptNames => archive.sevenz_encrypt_headers = on,
        ArchiveExcludeOsJunk => archive.exclude_os_junk_files = on,
        ArchiveExcludeDevDirs => archive.exclude_dev_build_dirs = on,
        ArchiveAutoTryVault => archive.auto_try_saved_passwords = on,
        ArchiveShowTreeSidebar => archive.show_tree_sidebar = on,
        ArchiveDoubleClickMode => archive.nanofiles_double_click_mode = v.min(1),
        ArchiveMaxParallelTasks => archive.max_parallel_tasks = v.clamp(1, 3),
        ArchiveRegisterAssoc => archive.register_file_associations = on,
        ArchiveRegisterExplorerMenu => archive.register_explorer_menu = on,
        _ => return false,
    }
    true
}

/// Applies Per-User Windows archive file associations & cascading context menus when toggled.
pub(crate) fn sync_live_archive_associations(
    prev: &NanoArchivePreferences,
    next: &NanoArchivePreferences,
    is_headless: bool,
) {
    if is_headless {
        return;
    }
    let prev_active = prev.enabled && (prev.register_file_associations || prev.register_explorer_menu);
    let next_active = next.enabled && (next.register_file_associations || next.register_explorer_menu);
    let assoc_changed = prev_active != next_active
        || (next_active
            && (prev.register_file_associations != next.register_file_associations
                || prev.register_explorer_menu != next.register_explorer_menu
                || prev.associated_extensions != next.associated_extensions));
    if !assoc_changed {
        return;
    }
    if next_active {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exts = if next.associated_extensions.is_empty() {
            DEFAULT_ARCHIVE_EXTENSIONS
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        } else {
            next.associated_extensions.clone()
        };
        if let Err(err) = win_assoc::apply_associations(&exe, &exts, next.register_explorer_menu) {
            shell_win32::log_warn(format!("NanoArchive apply_associations failed: {err}"));
        }
    } else if let Err(err) = win_assoc::restore_all_associations() {
        shell_win32::log_warn(format!("NanoArchive restore_all_associations failed: {err}"));
    }
}

fn format_assoc_status(is_headless: bool, exts: &[String], locale: UiLocale) -> String {
    if is_headless {
        return match locale {
            UiLocale::EnUs => "Offline preview".to_owned(),
            UiLocale::ZhTw | UiLocale::ZhHk => "離線預覽".to_owned(),
            UiLocale::ZhCn => "离线预览".to_owned(),
        };
    }
    let statuses = win_assoc::query_association_status(exts);
    let total = statuses.len();
    let registered = statuses.iter().filter(|s| s.registered_open_with).count();
    let defaults = statuses.iter().filter(|s| s.is_user_default).count();
    match locale {
        UiLocale::EnUs => format!("{registered}/{total} registered · {defaults} default"),
        UiLocale::ZhTw | UiLocale::ZhHk => format!("已註冊 {registered}/{total} · 預設 {defaults} 項"),
        UiLocale::ZhCn => format!("已注册 {registered}/{total} · 默认 {defaults} 项"),
    }
}

fn format_external_7z_status(
    is_headless: bool,
    override_path: Option<&str>,
    locale: UiLocale,
) -> String {
    if is_headless {
        return match locale {
            UiLocale::EnUs => "Pure Rust built-in (offline)".to_owned(),
            UiLocale::ZhTw | UiLocale::ZhHk => "純 Rust 內建（離線）".to_owned(),
            UiLocale::ZhCn => "纯 Rust 内置（离线）".to_owned(),
        };
    }
    let probe = probe_external_7z(override_path.map(Path::new));
    if probe.available
        && let Some(path) = probe.detected_path
    {
        return path.display().to_string();
    }
    match locale {
        UiLocale::EnUs => "Not detected (Pure Rust built-in active)".to_owned(),
        UiLocale::ZhTw | UiLocale::ZhHk => "未偵測到（使用純 Rust 內建引擎）".to_owned(),
        UiLocale::ZhCn => "未检测到（使用纯 Rust 内置引擎）".to_owned(),
    }
}
