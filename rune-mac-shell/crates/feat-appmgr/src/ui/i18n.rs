//! Full 4-locale localization (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for NanoAppManager.
//!
//! All user-visible copy uses natural product wording without low-level internal jargon.

use nano_i18n::UiLocale;

use super::i18n_en::EN_US;
use super::i18n_zh::{ZH_CN, ZH_HK, ZH_TW};
use super::model::{
    AppDetailTab, AppFilter, AppMgrNav, AppSortMode, PermissionKind, PrivacyPageFilter,
    StartupImpact, StartupSource,
};

/// Complete localized string table for NanoAppManager.
#[derive(Clone, Copy, Debug)]
pub struct AppMgrStrings {
    pub window_title: &'static str,
    pub nav_apps: &'static str,
    pub nav_startup: &'static str,
    pub nav_privacy: &'static str,
    pub nav_quarantine: &'static str,
    pub nav_settings: &'static str,
    pub badge_live: &'static str,
    pub refresh_tooltip: &'static str,

    pub search_placeholder: &'static str,
    pub clear_search: &'static str,
    pub batch_select_tooltip: &'static str,
    pub filter_prefix: &'static str,
    pub filter_all: &'static str,
    pub filter_all_short: &'static str,
    pub filter_running: &'static str,
    pub filter_running_short: &'static str,
    pub filter_large: &'static str,
    pub filter_large_short: &'static str,
    pub filter_startup: &'static str,
    pub filter_startup_short: &'static str,
    pub filter_attention: &'static str,
    pub filter_attention_short: &'static str,

    pub sort_size: &'static str,
    pub sort_cache: &'static str,
    pub sort_name: &'static str,
    pub health_reclaim_prefix: &'static str,
    pub health_cache_word: &'static str,
    pub health_broken_suffix: &'static str,
    pub clean_all_now: &'static str,
    pub list_count_unit: &'static str,
    pub list_total_prefix: &'static str,
    pub list_empty: &'static str,
    pub status_broken_short: &'static str,
    pub status_live_cam: &'static str,
    pub status_blocked_short: &'static str,
    pub status_cache_prefix: &'static str,
    pub status_running: &'static str,
    pub batch_selected_prefix: &'static str,
    pub batch_selected_suffix: &'static str,
    pub clean_cache: &'static str,
    pub batch_uninstall: &'static str,

    pub select_app_prompt: &'static str,
    pub pill_running: &'static str,
    pub pill_live_camera: &'static str,
    pub pill_blocked: &'static str,
    pub pill_migrated: &'static str,
    pub pill_broken: &'static str,
    pub open_location: &'static str,
    pub tab_overview: &'static str,
    pub tab_storage: &'static str,
    pub tab_permissions: &'static str,
    pub backup_config: &'static str,
    pub clean_broken_entry: &'static str,
    pub force_clean: &'static str,
    pub uninstall_and_clean: &'static str,

    pub disk_usage: &'static str,
    pub seg_app: &'static str,
    pub seg_data: &'static str,
    pub seg_cache: &'static str,
    pub move_to_d_drive: &'static str,
    pub already_migrated: &'static str,
    pub section_common_controls: &'static str,
    pub section_system_perms: &'static str,
    pub section_app_perms: &'static str,
    pub run_as_admin_title: &'static str,
    pub run_as_admin_desc: &'static str,
    pub run_as_admin_unavailable: &'static str,
    pub resize_list_divider: &'static str,
    pub startup_toggle_title: &'static str,
    pub stealth_task_pill: &'static str,
    pub startup_none_desc: &'static str,
    pub startup_enabled_desc_prefix: &'static str,
    pub startup_enabled_desc_suffix: &'static str,
    pub startup_disabled_desc: &'static str,
    pub firewall_toggle_title: &'static str,
    pub firewall_blocked_pill: &'static str,
    pub firewall_desc: &'static str,
    pub running_status_title: &'static str,
    pub running_status_idle: &'static str,
    pub running_procs_unit: &'static str,
    pub mem_label: &'static str,
    pub safe_end_all: &'static str,
    pub not_running_pill: &'static str,

    pub section_dir_breakdown: &'static str,
    pub clean_btn: &'static str,
    pub section_migration: &'static str,
    pub migration_done_title: &'static str,
    pub migration_ready_title: &'static str,
    pub migration_done_desc_prefix: &'static str,
    pub migration_done_desc_suffix: &'static str,
    pub migration_ready_desc: &'static str,
    pub revert_to_c: &'static str,
    pub start_migration: &'static str,

    pub section_privacy_perms: &'static str,
    pub no_privacy_records: &'static str,
    pub last_used_prefix: &'static str,
    pub pill_in_use: &'static str,
    pub system_settings_btn: &'static str,
    pub perm_allowed: &'static str,
    pub perm_denied: &'static str,
    pub perm_not_recorded: &'static str,
    pub perm_system_managed: &'static str,
    pub perm_notifications_desc: &'static str,
    pub perm_location: &'static str,
    pub perm_camera: &'static str,
    pub perm_microphone: &'static str,
    pub perm_voice_activation: &'static str,
    pub perm_notifications: &'static str,
    pub perm_account_info: &'static str,
    pub perm_contacts: &'static str,
    pub perm_calendar: &'static str,
    pub perm_phone_calls: &'static str,
    pub perm_call_history: &'static str,
    pub perm_email: &'static str,
    pub perm_tasks: &'static str,
    pub perm_messaging: &'static str,
    pub perm_radios: &'static str,
    pub perm_other_devices: &'static str,
    pub perm_app_diagnostics: &'static str,
    pub perm_auto_downloads: &'static str,
    pub perm_documents: &'static str,
    pub perm_downloads_folder: &'static str,
    pub perm_music_library: &'static str,
    pub perm_pictures: &'static str,
    pub perm_videos: &'static str,
    pub perm_file_system: &'static str,
    pub perm_screenshot_borders: &'static str,
    pub perm_screen_capture: &'static str,
    pub perm_text_image_gen: &'static str,
    pub perm_passkeys: &'static str,
    pub perm_background: &'static str,
    pub section_startup_details: &'static str,
    pub impact_prefix: &'static str,
    pub impact_low: &'static str,
    pub impact_medium: &'static str,
    pub impact_high: &'static str,
    pub section_active_procs: &'static str,
    pub open_in_monitor: &'static str,
    pub no_active_procs: &'static str,
    pub pill_frozen: &'static str,
    pub pill_eco: &'static str,
    pub eco_tooltip: &'static str,
    pub pause_proc: &'static str,
    pub resume_proc: &'static str,
    pub end_proc: &'static str,

    pub startup_page_title: &'static str,
    pub startup_page_sub: &'static str,
    pub startup_enabled_ratio_prefix: &'static str,
    pub source_all: &'static str,
    pub source_login_item: &'static str,
    pub source_scheduled_task: &'static str,
    pub source_service: &'static str,
    pub source_store_startup: &'static str,
    pub source_startup_folder: &'static str,

    pub privacy_page_title: &'static str,
    pub privacy_page_sub: &'static str,
    pub privacy_filter_all: &'static str,
    pub privacy_filter_live: &'static str,
    pub privacy_filter_camera: &'static str,
    pub privacy_filter_mic: &'static str,
    pub privacy_filter_firewall: &'static str,
    pub privacy_empty: &'static str,
    pub firewall_rule_title: &'static str,
    pub firewall_rule_sub: &'static str,
    pub restore_network: &'static str,
    pub manage_btn: &'static str,

    pub quarantine_page_title: &'static str,
    pub quarantine_page_sub: &'static str,
    pub empty_quarantine_prefix: &'static str,
    pub quarantine_empty: &'static str,
    pub quarantine_cleaned_suffix: &'static str,
    pub quarantine_files_unit: &'static str,
    pub quarantine_reg_unit: &'static str,
    pub quarantine_days_prefix: &'static str,
    pub quarantine_days_suffix: &'static str,
    pub details_btn: &'static str,
    pub collapse_btn: &'static str,
    pub restore_batch_btn: &'static str,
    pub registry_tag: &'static str,

    pub settings_page_title: &'static str,
    pub settings_page_sub: &'static str,
    pub open_unified_settings: &'static str,
    pub pref_store_title: &'static str,
    pub pref_store_desc: &'static str,
    pub pref_games_title: &'static str,
    pub pref_games_desc: &'static str,
    pub pref_auto_scan_title: &'static str,
    pub pref_auto_scan_desc: &'static str,
    pub pref_quarantine_title: &'static str,
    pub pref_quarantine_desc: &'static str,
    pub pref_fast_scan_title: &'static str,
    pub pref_fast_scan_desc: &'static str,
    pub pref_migrate_root_title: &'static str,
    pub volume_ready_pill: &'static str,

    pub wizard_title_standard: &'static str,
    pub wizard_title_force: &'static str,
    pub step_close_locks: &'static str,
    pub step_uninstall: &'static str,
    pub step_leftovers: &'static str,
    pub step_done: &'static str,
    pub lock_running_suffix: &'static str,
    pub lock_desc_prefix: &'static str,
    pub lock_desc_suffix: &'static str,
    pub cancel_btn: &'static str,
    pub close_locks_and_continue: &'static str,
    pub uninstalling_prefix: &'static str,
    pub uninstalling_desc: &'static str,
    pub skip_wait_btn: &'static str,
    pub scan_done_prefix: &'static str,
    pub quarantine_hint: &'static str,
    pub show_protected_prefix: &'static str,
    pub hide_protected_prefix: &'static str,
    pub protected_suffix: &'static str,
    pub release_prefix: &'static str,
    pub skip_clean_btn: &'static str,
    pub move_to_quarantine_btn: &'static str,
    pub wizard_done_title: &'static str,
    pub wizard_done_desc_prefix: &'static str,
    pub wizard_done_desc_suffix: &'static str,
    pub view_quarantine_btn: &'static str,
    pub done_btn: &'static str,

    pub wizard_lo_install_reason: &'static str,
    pub wizard_lo_shortcut_prefix: &'static str,
    pub wizard_lo_shortcut_reason: &'static str,
    pub wizard_lo_appdata_reason: &'static str,
    pub wizard_lo_registry_path: &'static str,
    pub wizard_lo_registry_reason: &'static str,
    pub wizard_lo_shared_reason: &'static str,

    pub migrate_sheet_title: &'static str,
    pub migrate_sheet_sub_prefix: &'static str,
    pub migrate_sheet_sub_suffix: &'static str,
    pub migrate_src_title: &'static str,
    pub migrate_dst_title: &'static str,
    pub migrate_choose_drive: &'static str,
    pub migrate_no_drives: &'static str,
    pub system_drive_tag: &'static str,
    pub free_space_prefix: &'static str,
    pub migrate_step_1: &'static str,
    pub migrate_step_2: &'static str,
    pub migrate_step_3: &'static str,
    pub migrate_step_4: &'static str,
    pub migrate_rollback_note: &'static str,
    pub migrating_btn: &'static str,
}

/// Resolves the localized string table for `locale`.
pub fn app_mgr_strings(locale: UiLocale) -> &'static AppMgrStrings {
    match locale {
        UiLocale::ZhCn => &ZH_CN,
        UiLocale::ZhTw => &ZH_TW,
        UiLocale::ZhHk => &ZH_HK,
        UiLocale::EnUs => &EN_US,
    }
}

impl AppMgrStrings {
    pub const fn nav_label(&self, nav: AppMgrNav) -> &'static str {
        match nav {
            AppMgrNav::Apps => self.nav_apps,
            AppMgrNav::Startup => self.nav_startup,
            AppMgrNav::Privacy => self.nav_privacy,
            AppMgrNav::Quarantine => self.nav_quarantine,
            AppMgrNav::Settings => self.nav_settings,
        }
    }

    pub const fn filter_label(&self, f: AppFilter) -> &'static str {
        match f {
            AppFilter::All => self.filter_all,
            AppFilter::Running => self.filter_running,
            AppFilter::Large => self.filter_large,
            AppFilter::Startup => self.filter_startup,
            AppFilter::NeedsAttention => self.filter_attention,
        }
    }

    pub const fn filter_short_label(&self, f: AppFilter) -> &'static str {
        match f {
            AppFilter::All => self.filter_all_short,
            AppFilter::Running => self.filter_running_short,
            AppFilter::Large => self.filter_large_short,
            AppFilter::Startup => self.filter_startup_short,
            AppFilter::NeedsAttention => self.filter_attention_short,
        }
    }

    pub const fn sort_label(&self, sort: AppSortMode) -> &'static str {
        match sort {
            AppSortMode::Size => self.sort_size,
            AppSortMode::Cache => self.sort_cache,
            AppSortMode::Name => self.sort_name,
        }
    }

    pub const fn detail_tab_label(&self, tab: AppDetailTab) -> &'static str {
        match tab {
            AppDetailTab::Overview => self.tab_overview,
            AppDetailTab::Storage => self.tab_storage,
            AppDetailTab::Permissions => self.tab_permissions,
        }
    }

    pub const fn startup_source_label(&self, src: StartupSource) -> &'static str {
        match src {
            StartupSource::LoginItem => self.source_login_item,
            StartupSource::ScheduledTask => self.source_scheduled_task,
            StartupSource::BackgroundService => self.source_service,
            StartupSource::StoreStartup => self.source_store_startup,
            StartupSource::StartupFolder => self.source_startup_folder,
        }
    }

    pub const fn impact_label(&self, impact: StartupImpact) -> &'static str {
        match impact {
            StartupImpact::Low => self.impact_low,
            StartupImpact::Medium => self.impact_medium,
            StartupImpact::High => self.impact_high,
        }
    }

    pub const fn privacy_filter_label(&self, f: PrivacyPageFilter) -> &'static str {
        match f {
            PrivacyPageFilter::All => self.privacy_filter_all,
            PrivacyPageFilter::Live => self.privacy_filter_live,
            PrivacyPageFilter::Camera => self.privacy_filter_camera,
            PrivacyPageFilter::Microphone => self.privacy_filter_mic,
            PrivacyPageFilter::FirewallBlocked => self.privacy_filter_firewall,
        }
    }

    pub const fn permission_label(&self, kind: PermissionKind) -> &'static str {
        match kind {
            PermissionKind::Location => self.perm_location,
            PermissionKind::Camera => self.perm_camera,
            PermissionKind::Microphone => self.perm_microphone,
            PermissionKind::VoiceActivation => self.perm_voice_activation,
            PermissionKind::Notifications => self.perm_notifications,
            PermissionKind::AccountInfo => self.perm_account_info,
            PermissionKind::Contacts => self.perm_contacts,
            PermissionKind::Calendar => self.perm_calendar,
            PermissionKind::PhoneCalls => self.perm_phone_calls,
            PermissionKind::CallHistory => self.perm_call_history,
            PermissionKind::Email => self.perm_email,
            PermissionKind::Tasks => self.perm_tasks,
            PermissionKind::Messaging => self.perm_messaging,
            PermissionKind::Radios => self.perm_radios,
            PermissionKind::OtherDevices => self.perm_other_devices,
            PermissionKind::AppDiagnostics => self.perm_app_diagnostics,
            PermissionKind::AutomaticFileDownloads => self.perm_auto_downloads,
            PermissionKind::Documents => self.perm_documents,
            PermissionKind::DownloadsFolder => self.perm_downloads_folder,
            PermissionKind::MusicLibrary => self.perm_music_library,
            PermissionKind::Pictures => self.perm_pictures,
            PermissionKind::Videos => self.perm_videos,
            PermissionKind::FileSystem => self.perm_file_system,
            PermissionKind::ScreenshotBorders => self.perm_screenshot_borders,
            PermissionKind::ScreenCapture => self.perm_screen_capture,
            PermissionKind::TextImageGeneration => self.perm_text_image_gen,
            PermissionKind::Passkeys => self.perm_passkeys,
            PermissionKind::Background => self.perm_background,
        }
    }
}
