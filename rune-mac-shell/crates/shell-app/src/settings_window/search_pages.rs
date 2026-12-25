//! NanoSearch settings page definitions (`PAGE_SEARCH_GENERAL = 25`, `PAGE_SEARCH_INDEX = 26`),
//! preference setters, and service/index maintenance command dispatch.

use shell_search::ipc::{ServiceStatus, query_service_status};
use shell_search::service::IndexBackendTier;
use shell_ui::UiLocale;
use shell_ui::settings_window::{Control, Label, PAGE_SEARCH_GENERAL, PAGE_SEARCH_INDEX};

fn format_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        let rem = s.len() - i;
        if i > 0 && rem.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
use shell_win32::{NanoSearchPreferences, ShellSettings};

use crate::state::ShellRuntime;

use Control::*;
use Label::*;

use super::Pages;

pub(super) fn build_search_settings_pages(
    runtime: &ShellRuntime,
    cfg: &ShellSettings,
    pages: &mut Pages,
) {
    let locale = runtime.locale();
    let s = &cfg.preferences.search;

    pages[PAGE_SEARCH_GENERAL] = vec![
        (SearchSectionGeneral, Section),
        (SearchEnabled, Switch(s.enabled)),
        (SearchMatchPinyin, Switch(s.match_pinyin_initials)),
        (SearchMatchCaseDefault, Switch(s.match_case_default)),
        (SearchMatchPathDefault, Switch(s.match_path_default)),
        (SearchOpenSingleClick, Switch(s.open_single_click)),
        (SearchCloseOnOpen, Switch(s.close_on_open)),
        (SearchShowPreviewPane, Switch(s.show_preview_pane)),
        (SearchCompactRows, Switch(s.compact_rows)),
        (SearchShowHidden, Switch(s.show_hidden_files)),
        (SearchTrackRunFrequency, Switch(s.track_run_frequency)),
        (SearchSectionIntegration, Section),
        (SearchIntegrateSpotlight, Switch(s.integrate_spotlight)),
        (
            SearchMaxSpotlightResults,
            Step(s.max_spotlight_results, 3, 10, 1),
        ),
        (
            SearchAccelerateNanoFiles,
            Switch(s.accelerate_nanofiles_search),
        ),
        (SearchRevealInNanoFiles, Switch(s.reveal_in_nanofiles)),
        (SearchOpenNow, Command),
    ];

    let (backend_detail, stats_detail, svc_status) = query_live_search_summary(runtime, locale);
    let mut idx_rows = vec![
        (SearchSectionService, Section),
        (SearchBackendStatus, Detail(backend_detail)),
        (SearchIndexStats, Detail(stats_detail)),
        (SearchPreferNtfsService, Switch(s.prefer_ntfs_service)),
        (SearchIndexRemovableNtfs, Switch(s.index_removable_ntfs)),
    ];
    match svc_status {
        ServiceStatus::Running => {
            idx_rows.push((SearchUninstallService, ConfirmAction));
        }
        ServiceStatus::Stopped => {
            idx_rows.push((SearchInstallService, Command));
            idx_rows.push((SearchUninstallService, ConfirmAction));
        }
        ServiceStatus::NotInstalled | ServiceStatus::AccessDenied => {
            idx_rows.push((SearchInstallService, Command));
        }
    }
    idx_rows.extend([
        (SearchSectionMaintenance, Section),
        (SearchRebuildIndex, Command),
        (SearchClearCacheAndFrecency, ConfirmAction),
        (SearchExcludedPatternsSection, Section),
        (
            SearchExcludedPatternsSummary,
            Detail(format_exclusion_summary(&s.excluded_patterns, locale)),
        ),
        (SearchResetExcludedPatterns, Command),
    ]);
    pages[PAGE_SEARCH_INDEX] = idx_rows;
}

/// Applies a NanoSearch `Change::Set(label, v)` mutation. Returns `true` if handled.
pub(crate) fn apply_search_set_value(
    search: &mut NanoSearchPreferences,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    match label {
        SearchEnabled => search.enabled = on,
        SearchMatchPinyin => search.match_pinyin_initials = on,
        SearchMatchCaseDefault => search.match_case_default = on,
        SearchMatchPathDefault => search.match_path_default = on,
        SearchOpenSingleClick => search.open_single_click = on,
        SearchCloseOnOpen => search.close_on_open = on,
        SearchShowPreviewPane => search.show_preview_pane = on,
        SearchCompactRows => search.compact_rows = on,
        SearchShowHidden => search.show_hidden_files = on,
        SearchTrackRunFrequency => search.track_run_frequency = on,
        SearchIntegrateSpotlight => search.integrate_spotlight = on,
        SearchMaxSpotlightResults => search.max_spotlight_results = v.clamp(3, 10),
        SearchAccelerateNanoFiles => search.accelerate_nanofiles_search = on,
        SearchRevealInNanoFiles => search.reveal_in_nanofiles = on,
        SearchPreferNtfsService => search.prefer_ntfs_service = on,
        SearchIndexRemovableNtfs => search.index_removable_ntfs = on,
        _ => return false,
    }
    true
}

/// Handles imperative NanoSearch commands that do not require writing `settings.json`.
pub(crate) fn try_handle_search_command(
    runtime: &ShellRuntime,
    label: Label,
) -> Option<Result<(), String>> {
    match label {
        SearchOpenNow => {
            runtime.open_search_window(None);
            Some(Ok(()))
        }
        SearchInstallService => {
            if runtime.is_headless {
                return Some(Ok(()));
            }
            let res = install_service_from_sibling_exe();
            if res.is_ok()
                && let Some(engine) = runtime.search_engine()
            {
                engine.rebuild_index();
            }
            runtime.refresh_settings_window();
            Some(res)
        }
        SearchUninstallService => {
            if runtime.is_headless {
                return Some(Ok(()));
            }
            let res = shell_search::ipc::uninstall_service_elevated().map_err(|e| e.to_string());
            if res.is_ok()
                && let Some(engine) = runtime.search_engine()
            {
                engine.rebuild_index();
            }
            runtime.refresh_settings_window();
            Some(res)
        }
        SearchRebuildIndex => {
            if let Some(engine) = runtime.search_engine() {
                engine.rebuild_index();
            }
            runtime.refresh_settings_window();
            Some(Ok(()))
        }
        SearchClearCacheAndFrecency => {
            if let Some(engine) = runtime.search_engine() {
                engine.clear_frecency_and_snapshot();
            }
            runtime.refresh_settings_window();
            Some(Ok(()))
        }
        _ => None,
    }
}

fn query_live_search_summary(
    runtime: &ShellRuntime,
    locale: UiLocale,
) -> (String, String, ServiceStatus) {
    let svc_status = if runtime.is_headless {
        ServiceStatus::NotInstalled
    } else {
        query_service_status()
    };
    let is_en = matches!(locale, UiLocale::EnUs);
    let Some(engine) = runtime.search_engine() else {
        let idle = if is_en {
            "Engine standby"
        } else {
            "索引引擎待机"
        };
        return (idle.to_owned(), "--".to_owned(), svc_status);
    };
    let st = engine.status();
    let tier_text = match st.tier {
        IndexBackendTier::TierANtfsService => {
            if is_en {
                "NTFS/ReFS Live Service (Tier A)"
            } else {
                "NTFS/ReFS 实时后台服务 (Tier A)"
            }
        }
        IndexBackendTier::TierBDirectUsn => {
            if is_en {
                "Elevated Direct USN (Tier B)"
            } else {
                "管理员直连 USN 模式 (Tier B)"
            }
        }
        IndexBackendTier::TierCPortableFallback => {
            if is_en {
                "Portable Fallback Mode (Tier C)"
            } else {
                "免提权便携索引模式 (Tier C)"
            }
        }
    };
    let mem_mb = st.indexed_bytes_estimate as f64 / (1024.0 * 1024.0);
    let stats = if is_en {
        format!(
            "{} vols · {} entries · {:.1} MB",
            st.volume_count,
            format_thousands(st.total_entries),
            mem_mb
        )
    } else {
        format!(
            "{} 卷 · {} 项 · {:.1} MB",
            st.volume_count,
            format_thousands(st.total_entries),
            mem_mb
        )
    };
    (tier_text.to_owned(), stats, svc_status)
}

fn install_service_from_sibling_exe() -> Result<(), String> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("nanosearch-svc.exe")))
        .filter(|p| p.is_file())
        .ok_or_else(|| "nanosearch-svc.exe not found next to NanoDock.exe".to_owned())?;
    shell_search::ipc::install_service_elevated(&exe).map_err(|e| e.to_string())
}

fn format_exclusion_summary(patterns: &[String], locale: UiLocale) -> String {
    if patterns.is_empty() {
        return match locale {
            UiLocale::EnUs => "None".to_owned(),
            _ => "无".to_owned(),
        };
    }
    let preview: Vec<&str> = patterns.iter().take(4).map(String::as_str).collect();
    if patterns.len() > 4 {
        format!("{} (+{})", preview.join(", "), patterns.len() - 4)
    } else {
        preview.join(", ")
    }
}
