//! Contract and behavioral tests for [`crate::StageManagerFeature`] covering:
//! - [`nano_shell_api::MinimizeArbitrator`] routing across enabled/disabled states, all
//!   [`MinimizeSource`] origins, Genie fallback priority, and duplicate Dock minimized-tile prevention;
//! - [`nano_shell_api::ShellFeature`] lifecycle (`init`, `handle_command`, `on_settings_changed`,
//!   `on_display_topology_changed`, reverse-order `shutdown`);
//! - [`nano_shell_api::SettingsContributor`] 4-locale navigation registration and page rendering;
//! - 3D [`crate::StagePreviewRuntime`] alignment with `macos-optical` & [`RenderRuntimeSignals`]
//!   (quality tier switching + TDR device-lost broadcast recovery).

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use macos_optical::{OPTICAL_FLAG_LOW_COST_IGPU, OpticalQualityTier};
use nano_config::ShellSettings;
use nano_core::{OpticalQualityLevel, RenderRuntimeSignals};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayInfo, DisplayRect, DisplayTopology, FeatureId,
    FeatureInitCtx, FeatureRegistry, FeatureRuntimeCtx, MinimizeArbitrator, MinimizeDecision,
    MinimizeSource, SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature,
    WindowFocusAction,
};

use crate::feature::{
    STAGE_MANAGER_FEATURE_ID, STAGE_MANAGER_SETTINGS_PAGE_GENERAL,
    STAGE_MANAGER_VERB_DEVICE_LOST, STAGE_MANAGER_VERB_REVEAL_DESKTOP,
    STAGE_MANAGER_VERB_SET_ANIM_MODE, STAGE_MANAGER_VERB_SET_ENABLED,
    STAGE_MANAGER_VERB_SET_FORCE_LEFT, STAGE_MANAGER_VERB_SET_GROUP_SAME_APP,
    STAGE_MANAGER_VERB_SET_LIVE_THUMBNAILS, STAGE_MANAGER_VERB_SET_SHOW_THUMBNAILS,
    STAGE_MANAGER_VERB_SET_SIDEBAR, STAGE_MANAGER_VERB_SET_SPRING_PRESET,
    STAGE_MANAGER_VERB_SET_WALLPAPER_REVEAL, STAGE_MANAGER_VERB_TOGGLE, StageManagerFeature,
    StageManagerHandledCommand,
};
use crate::host::{StageManagerHostBridge, StageManagerService};
use crate::preview::{
    StagePreviewQualityBudget, StagePreviewRuntime, optical_level_from_tier,
    optical_tier_from_level,
};
use crate::ui::{StageAnimMode, StageManagerConfig, StageSpringPreset};

const FALLBACK_GENIE_ID: FeatureId = FeatureId::new("test.genie");

struct FallbackGenieArbitrator;

impl MinimizeArbitrator for FallbackGenieArbitrator {
    fn claim_minimize(&self, hwnd: isize, _source: MinimizeSource) -> MinimizeDecision {
        if hwnd != 0 {
            MinimizeDecision::ClaimedBy {
                owner: FALLBACK_GENIE_ID,
            }
        } else {
            MinimizeDecision::PassThrough
        }
    }

    fn is_window_managed(&self, _hwnd: isize) -> bool {
        false
    }
}

struct RecordingBridge {
    signals: Arc<RenderRuntimeSignals>,
    config_changes: Mutex<Vec<StageManagerConfig>>,
    desktop_reveals: AtomicUsize,
    device_lost_count: AtomicUsize,
    claimed_minimizes: Mutex<Vec<(isize, MinimizeSource)>>,
}

impl RecordingBridge {
    fn new(signals: Arc<RenderRuntimeSignals>) -> Self {
        Self {
            signals,
            config_changes: Mutex::new(Vec::new()),
            desktop_reveals: AtomicUsize::new(0),
            device_lost_count: AtomicUsize::new(0),
            claimed_minimizes: Mutex::new(Vec::new()),
        }
    }
}

impl StageManagerHostBridge for RecordingBridge {
    fn render_runtime_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
        Some(Arc::clone(&self.signals))
    }

    fn on_config_changed(&self, cfg: &StageManagerConfig) {
        self.config_changes.lock().unwrap().push(cfg.clone());
    }

    fn on_desktop_revealed(&self) {
        self.desktop_reveals.fetch_add(1, Ordering::AcqRel);
    }

    fn on_device_lost(&self) {
        self.device_lost_count.fetch_add(1, Ordering::AcqRel);
    }

    fn on_minimize_claimed(&self, hwnd: isize, source: MinimizeSource) {
        self.claimed_minimizes.lock().unwrap().push((hwnd, source));
    }
}

fn sample_topology(generation: u64) -> DisplayTopology {
    DisplayTopology {
        generation,
        displays: vec![DisplayInfo {
            id: r"\\.\DISPLAY1".to_owned(),
            primary: true,
            scale: 2.0,
            bounds_px: DisplayRect {
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
            },
            work_area_px: DisplayRect {
                x: 0,
                y: 64,
                width: 3840,
                height: 2096,
            },
        }],
    }
}

fn init_ctx() -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::ZhCn,
        Arc::new(sample_topology(1)),
    )
}

fn runtime_ctx() -> FeatureRuntimeCtx {
    FeatureRuntimeCtx::from_init(&init_ctx())
}

// ---------------------------------------------------------------------------
// 1. MinimizeArbitrator routing & duplicate Dock minimized-tile prevention
// ---------------------------------------------------------------------------

#[test]
fn minimize_arbitrator_passes_through_when_stage_manager_disabled() {
    let feature = Arc::new(StageManagerFeature::detached_with_config(
        StageManagerConfig {
            enabled: false,
            ..Default::default()
        },
        None,
    ));
    feature.set_detached_managed_hwnds(HashSet::from([0x1001, 0x1002]));
    feature.set_detached_minimized_fallback_hwnds(HashSet::from([0x2001]));

    let all_sources = [
        MinimizeSource::TitlebarButton,
        MinimizeSource::Shortcut,
        MinimizeSource::DockClick,
        MinimizeSource::TaskbarAction,
        MinimizeSource::ExternalMessage,
        MinimizeSource::Programmatic,
    ];
    for source in all_sources {
        assert_eq!(
            feature.claim_minimize(0x1001, source),
            MinimizeDecision::PassThrough,
            "disabled Stage Manager must pass through for {source:?}"
        );
        assert_eq!(
            feature.claim_minimize(0x2001, source),
            MinimizeDecision::PassThrough,
            "disabled Stage Manager must pass through fallback hwnd for {source:?}"
        );
    }
    assert!(!feature.is_window_managed(0x1001));
    assert!(!feature.is_window_managed(0x2001));
    assert!(!feature.should_hide_from_dock_minimized(0x1001));
    assert!(!feature.should_hide_from_dock_minimized(0x2001));
}

#[test]
fn minimize_arbitrator_claims_all_sources_when_enabled_and_blocks_own_or_unmanaged_hwnds() {
    let feature = Arc::new(StageManagerFeature::detached_with_config(
        StageManagerConfig {
            enabled: true,
            ..Default::default()
        },
        None,
    ));
    feature.set_detached_managed_hwnds(HashSet::from([0x3001]));
    feature.set_detached_own_hwnds(HashSet::from([0x9001]));

    let all_sources = [
        MinimizeSource::TitlebarButton,
        MinimizeSource::Shortcut,
        MinimizeSource::DockClick,
        MinimizeSource::TaskbarAction,
        MinimizeSource::ExternalMessage,
        MinimizeSource::Programmatic,
    ];
    for source in all_sources {
        assert_eq!(
            feature.claim_minimize(0x3001, source),
            MinimizeDecision::ClaimedBy {
                owner: STAGE_MANAGER_FEATURE_ID
            },
            "enabled Stage Manager must claim managed window for {source:?}"
        );
        assert_eq!(
            feature.claim_minimize(0x9001, source),
            MinimizeDecision::PassThrough,
            "own shell overlay window must never be claimed for {source:?}"
        );
        assert_eq!(
            feature.claim_minimize(0x7777, source),
            MinimizeDecision::PassThrough,
            "unmanaged window must pass through for {source:?}"
        );
        assert_eq!(
            feature.claim_minimize(0, source),
            MinimizeDecision::PassThrough,
            "zero HWND must pass through for {source:?}"
        );
    }

    let claimed = feature.detached_claimed_minimizes();
    assert_eq!(claimed.len(), all_sources.len());
    for (idx, source) in all_sources.iter().enumerate() {
        assert_eq!(claimed[idx], (0x3001, *source));
    }
    assert!(feature.is_window_managed(0x3001));
    assert!(feature.should_hide_from_dock_minimized(0x3001));
    assert!(!feature.is_window_managed(0x9001));
}

#[test]
fn minimize_arbitrator_prevents_duplicate_dock_tiles_and_suppresses_fallback_echoes() {
    let feature = Arc::new(StageManagerFeature::detached_with_config(
        StageManagerConfig {
            enabled: true,
            ..Default::default()
        },
        None,
    ));
    feature.set_detached_managed_hwnds(HashSet::from([0x4001]));
    feature.set_detached_minimized_fallback_hwnds(HashSet::from([0x4002]));

    // Both active/sidebar managed windows and MinimizedFallback windows are hidden from the
    // Dock minimized-tile strip to prevent duplicate minimized tiles.
    assert!(feature.is_window_managed(0x4001));
    assert!(feature.is_window_managed(0x4002));
    assert!(feature.should_hide_from_dock_minimized(0x4001));
    assert!(feature.should_hide_from_dock_minimized(0x4002));

    // Redundant Win32 external/taskbar minimize echoes on a MinimizedFallback window are
    // suppressed rather than passing through to Genie or spawning a Dock minimized tile.
    assert_eq!(
        feature.claim_minimize(0x4002, MinimizeSource::ExternalMessage),
        MinimizeDecision::Suppress
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(StageManagerHandledCommand::MinimizeSuppressed {
            hwnd: 0x4002,
            source: MinimizeSource::ExternalMessage,
        })
    );
    assert_eq!(
        feature.claim_minimize(0x4002, MinimizeSource::TaskbarAction),
        MinimizeDecision::Suppress
    );

    // Explicit interactive minimize sources on a fallback window remain claimed by Stage Manager.
    assert_eq!(
        feature.claim_minimize(0x4002, MinimizeSource::DockClick),
        MinimizeDecision::ClaimedBy {
            owner: STAGE_MANAGER_FEATURE_ID
        }
    );

    // Once Stage Manager is disabled, Dock minimized-tile strip regains visibility immediately.
    let next = feature.toggle_enabled();
    assert!(!next.enabled);
    assert!(!feature.is_window_managed(0x4001));
    assert!(!feature.is_window_managed(0x4002));
    assert!(!feature.should_hide_from_dock_minimized(0x4002));
}

#[test]
fn registry_minimize_arbitration_preempts_genie_when_enabled_and_falls_back_when_disabled() {
    let registry = FeatureRegistry::new();
    let stage = Arc::new(StageManagerFeature::detached_with_config(
        StageManagerConfig {
            enabled: true,
            ..Default::default()
        },
        None,
    ));
    stage.set_detached_managed_hwnds(HashSet::from([0x5001]));

    registry
        .register_minimize_arbitrator(STAGE_MANAGER_FEATURE_ID, Arc::clone(&stage) as _)
        .expect("register stage arbitrator");
    registry
        .register_minimize_arbitrator(FALLBACK_GENIE_ID, Arc::new(FallbackGenieArbitrator))
        .expect("register fallback genie arbitrator");

    // Stage Manager enabled: preempts Genie and reports managed to Dock strip.
    assert_eq!(
        registry.arbitrate_minimize(0x5001, MinimizeSource::TitlebarButton),
        MinimizeDecision::ClaimedBy {
            owner: STAGE_MANAGER_FEATURE_ID
        }
    );
    assert!(registry.is_window_managed(0x5001));

    // Unmanaged window falls through Stage Manager to Genie.
    assert_eq!(
        registry.arbitrate_minimize(0x5002, MinimizeSource::TitlebarButton),
        MinimizeDecision::ClaimedBy {
            owner: FALLBACK_GENIE_ID
        }
    );
    assert!(!registry.is_window_managed(0x5002));

    // Disable Stage Manager: even previously managed HWND passes through cleanly to Genie.
    let _ = stage.toggle_enabled();
    assert_eq!(
        registry.arbitrate_minimize(0x5001, MinimizeSource::TitlebarButton),
        MinimizeDecision::ClaimedBy {
            owner: FALLBACK_GENIE_ID
        }
    );
    assert!(!registry.is_window_managed(0x5001));
}

#[test]
fn live_dormant_handle_arbitration_and_dock_dedup_integration() {
    let signals = Arc::new(RenderRuntimeSignals::new());
    let bridge = Arc::new(RecordingBridge::new(Arc::clone(&signals)));
    let svc = StageManagerService::start_in_memory(
        StageManagerConfig {
            enabled: false,
            ..Default::default()
        },
        Some(Arc::clone(&bridge) as Arc<dyn StageManagerHostBridge>),
    )
    .expect("start dormant in-memory StageManagerService");
    let handle = svc.handle();
    handle.set_test_managed_hwnds(HashSet::from([0x6001]));
    handle.set_test_minimized_fallback_hwnds(HashSet::from([0x6002]));

    let feature = StageManagerFeature::from_service(
        svc,
        Some(Arc::clone(&bridge) as Arc<dyn StageManagerHostBridge>),
    );
    assert!(!feature.is_enabled());
    assert!(!feature.is_window_managed(0x6001));
    assert_eq!(
        feature.claim_minimize(0x6001, MinimizeSource::Shortcut),
        MinimizeDecision::PassThrough
    );
    feature.shutdown();
    assert!(feature.is_shutdown());
}

// ---------------------------------------------------------------------------
// 2. ShellFeature lifecycle & AppCommand dispatch
// ---------------------------------------------------------------------------

#[test]
fn shell_feature_lifecycle_commands_settings_and_topology_sync() {
    let registry = FeatureRegistry::new();
    let signals = Arc::new(RenderRuntimeSignals::new());
    let feature = Arc::new(StageManagerFeature::detached_with_config(
        StageManagerConfig::default(),
        Some(Arc::clone(&signals)),
    ));
    feature.set_detached_managed_hwnds(HashSet::from([0x8001]));

    registry
        .register_feature(Arc::clone(&feature) as _)
        .expect("register StageManagerFeature");
    assert_eq!(registry.feature_ids(), vec![STAGE_MANAGER_FEATURE_ID]);

    let init = init_ctx();
    registry.init_all(&init).expect("init_all");
    assert!(feature.is_initialized());
    assert!(!feature.is_shutdown());
    assert_eq!(feature.latest_topology().generation, 1);

    let ctx = runtime_ctx();

    // Custom toggle enables Stage Manager.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_TOGGLE.to_owned(),
                payload: String::new(),
            },
            &ctx,
        ),
        CommandHandled::Handled
    );
    assert!(feature.is_enabled());
    assert_eq!(
        feature.last_handled_command(),
        Some(StageManagerHandledCommand::Toggle { enabled: true })
    );

    // WindowFocus::Minimize claims managed window while enabled.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::WindowFocus(WindowFocusAction::Minimize(0x8001)),
            &ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::WindowFocus(WindowFocusAction::Minimize(0x8999)),
            &ctx,
        ),
        CommandHandled::Ignored
    );

    // Custom configuration verbs mutate StageManagerConfig deterministically.
    for (verb, payload) in [
        (STAGE_MANAGER_VERB_SET_SIDEBAR, "false"),
        (STAGE_MANAGER_VERB_SET_WALLPAPER_REVEAL, "false"),
        (STAGE_MANAGER_VERB_SET_GROUP_SAME_APP, "false"),
        (STAGE_MANAGER_VERB_SET_FORCE_LEFT, "true"),
        (STAGE_MANAGER_VERB_SET_ANIM_MODE, "arc"),
        (STAGE_MANAGER_VERB_SET_SPRING_PRESET, "bouncy"),
        (STAGE_MANAGER_VERB_SET_SHOW_THUMBNAILS, "false"),
        (STAGE_MANAGER_VERB_SET_LIVE_THUMBNAILS, "false"),
    ] {
        assert_eq!(
            registry.dispatch_command(
                &AppCommand::Custom {
                    feature: STAGE_MANAGER_FEATURE_ID,
                    verb: verb.to_owned(),
                    payload: payload.to_owned(),
                },
                &ctx,
            ),
            CommandHandled::Handled,
            "verb `{verb}` must be handled"
        );
    }
    let cfg = feature.current_config();
    assert!(!cfg.show_recent_apps_sidebar);
    assert!(!cfg.click_wallpaper_to_reveal_desktop);
    assert!(!cfg.group_same_app_windows_together);
    assert!(cfg.force_left_on_all_monitors);
    assert_eq!(cfg.anim_mode, StageAnimMode::Arc);
    assert_eq!(cfg.spring_preset, StageSpringPreset::Bouncy);
    assert!(!cfg.show_thumbnails);
    assert!(!cfg.live_thumbnails);

    // Invalid enum payloads and unknown verbs return Ignored cleanly.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_SET_ANIM_MODE.to_owned(),
                payload: "invalid_mode".to_owned(),
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_SET_SPRING_PRESET.to_owned(),
                payload: "invalid_preset".to_owned(),
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: "unknown_verb".to_owned(),
                payload: String::new(),
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );

    // Broadcast commands (SyncSettings, DisplayTopologyChanged, ScreenshotYield) update state
    // and return Ignored so sibling features also receive them.
    let mut updated_settings = ShellSettings::default();
    updated_settings.preferences.animations = false;
    assert_eq!(
        registry.dispatch_command(&AppCommand::SyncSettings(Arc::new(updated_settings)), &ctx),
        CommandHandled::Ignored
    );
    assert!(!feature.latest_settings().preferences.animations);

    let topo2 = Arc::new(sample_topology(2));
    assert_eq!(
        registry.dispatch_command(&AppCommand::DisplayTopologyChanged(topo2), &ctx),
        CommandHandled::Ignored
    );
    assert_eq!(feature.latest_topology().generation, 2);

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::ScreenshotYield {
                active: true,
                target_hwnd: Some(0xABC),
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(StageManagerHandledCommand::ScreenshotYield {
            active: true,
            target_hwnd: Some(0xABC),
        })
    );

    // Desktop reveal & explicit set_enabled(false).
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_REVEAL_DESKTOP.to_owned(),
                payload: String::new(),
            },
            &ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_SET_ENABLED.to_owned(),
                payload: "false".to_owned(),
            },
            &ctx,
        ),
        CommandHandled::Handled
    );
    assert!(!feature.is_enabled());

    // Shutdown cleanly marks feature torn down.
    registry.shutdown_all();
    assert!(!feature.is_initialized());
    assert!(feature.is_shutdown());
}

// ---------------------------------------------------------------------------
// 3. SettingsContributor registration & 4-locale page rendering
// ---------------------------------------------------------------------------

#[test]
fn settings_contributor_registers_nav_items_and_renders_pages_across_locales_and_themes() {
    let registry = FeatureRegistry::new();
    let feature = Arc::new(StageManagerFeature::detached());
    registry
        .register_settings_contributor(STAGE_MANAGER_FEATURE_ID, Arc::clone(&feature) as _)
        .expect("register SettingsContributor");

    assert_eq!(feature.group(), SettingsGroup::Desktop);
    assert!(feature.owns_page(STAGE_MANAGER_SETTINGS_PAGE_GENERAL));
    assert!(!feature.owns_page("unknown.page"));

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = registry.settings_nav_items(locale);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.page_id, STAGE_MANAGER_SETTINGS_PAGE_GENERAL);
        assert_eq!(item.group, SettingsGroup::Desktop);
        assert!(!item.title.is_empty());
        assert!(item.subtitle.as_deref().is_some_and(|s| !s.is_empty()));
        assert!(!item.keywords.is_empty());

        for (dark, reduce_transparency) in [(false, false), (true, false), (true, true)] {
            let ctx = SettingsRenderCtx::new(
                Arc::new(ShellSettings::default()),
                locale,
                dark,
                reduce_transparency,
                false,
                640.0,
            );
            let page = registry.render_settings_page(STAGE_MANAGER_SETTINGS_PAGE_GENERAL, &ctx);
            assert!(
                page.is_some(),
                "expected settings page for locale={locale:?} dark={dark} rt={reduce_transparency}"
            );
        }
    }

    let ctx = SettingsRenderCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::EnUs,
        true,
        false,
        false,
        640.0,
    );
    assert!(registry.render_settings_page("nonexistent.page", &ctx).is_none());
}

// ---------------------------------------------------------------------------
// 4. 3D Preview runtime + macos-optical + RenderRuntimeSignals + TDR broadcast
// ---------------------------------------------------------------------------

#[test]
fn preview_runtime_tracks_render_signals_quality_tier_and_tdr_device_lost_broadcast() {
    assert_eq!(
        optical_tier_from_level(OpticalQualityLevel::Unknown),
        None
    );
    assert_eq!(
        optical_tier_from_level(OpticalQualityLevel::Full),
        Some(OpticalQualityTier::Full)
    );
    assert_eq!(
        optical_tier_from_level(OpticalQualityLevel::IntegratedGpu),
        Some(OpticalQualityTier::IntegratedGpu)
    );
    assert_eq!(
        optical_level_from_tier(OpticalQualityTier::Full),
        OpticalQualityLevel::Full
    );
    assert_eq!(
        optical_level_from_tier(OpticalQualityTier::IntegratedGpu),
        OpticalQualityLevel::IntegratedGpu
    );

    let signals = Arc::new(RenderRuntimeSignals::new());
    let runtime = StagePreviewRuntime::with_render_signals(Arc::clone(&signals));

    // Default Unknown quality level falls back to Full quality budget.
    assert_eq!(runtime.effective_quality_tier(), OpticalQualityTier::Full);
    let full_budget = runtime.resolve_budget(2.0);
    assert_eq!(
        full_budget,
        StagePreviewQualityBudget {
            quality_tier: OpticalQualityTier::Full,
            effective_scale: 2.0,
            max_mip_levels: 8,
            optical_flags: 0,
        }
    );
    assert!(!full_budget.is_low_cost_igpu());

    // Publishing IntegratedGpu into RenderRuntimeSignals switches preview budget immediately.
    signals.set_quality_tier(OpticalQualityLevel::IntegratedGpu);
    assert_eq!(
        runtime.effective_quality_tier(),
        OpticalQualityTier::IntegratedGpu
    );
    let igpu_budget = runtime.resolve_budget(2.0);
    assert_eq!(
        igpu_budget,
        StagePreviewQualityBudget {
            quality_tier: OpticalQualityTier::IntegratedGpu,
            effective_scale: 1.5,
            max_mip_levels: 5,
            optical_flags: OPTICAL_FLAG_LOW_COST_IGPU,
        }
    );
    assert!(igpu_budget.is_low_cost_igpu());

    // Broadcasting TDR / device-lost increments epoch monotonically.
    assert_eq!(runtime.device_lost_epoch(), 0);
    assert_eq!(runtime.on_device_lost(), 1);
    assert_eq!(runtime.device_lost_epoch(), 1);
    assert!(!runtime.has_cached_device());

    // StageManagerFeature wires TDR command & RenderRuntimeSignals end-to-end.
    let feature = StageManagerFeature::detached_with_config(
        StageManagerConfig::default(),
        Some(Arc::clone(&signals)),
    );
    assert_eq!(
        feature.effective_optical_quality(),
        OpticalQualityTier::IntegratedGpu
    );
    let ctx = runtime_ctx();
    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_DEVICE_LOST.to_owned(),
                payload: String::new(),
            },
            &ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(feature.preview_runtime().device_lost_epoch(), 1);
    assert_eq!(
        feature.last_handled_command(),
        Some(StageManagerHandledCommand::DeviceLost { epoch: 1 })
    );
}

#[test]
fn screenshot_yield_preserves_existing_fullscreen_monitor_rects() {
    let svc = StageManagerService::start_in_memory(
        StageManagerConfig {
            enabled: false,
            ..Default::default()
        },
        None,
    )
    .expect("start dormant in-memory StageManagerService");
    let handle = svc.handle();
    let rects = vec![(0, 0, 1920, 1080), (1920, 0, 3840, 1080)];
    handle.set_overlay_yield_state(false, None, rects.clone());

    let feature = StageManagerFeature::from_service(svc, None);
    let ctx = runtime_ctx();

    assert_eq!(
        feature.handle_command(
            &AppCommand::ScreenshotYield {
                active: true,
                target_hwnd: Some(0xBEEF),
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );
    let snap = handle.overlay_yield_snapshot();
    assert!(snap.screenshot_yielded);
    assert_eq!(snap.non_topmost_target_hwnd, Some(0xBEEF));
    assert_eq!(
        snap.fullscreen_monitor_rects, rects,
        "ScreenshotYield(true) must preserve fullscreen_monitor_rects"
    );

    assert_eq!(
        feature.handle_command(
            &AppCommand::ScreenshotYield {
                active: false,
                target_hwnd: None,
            },
            &ctx,
        ),
        CommandHandled::Ignored
    );
    let snap_after = handle.overlay_yield_snapshot();
    assert!(!snap_after.screenshot_yielded);
    assert_eq!(snap_after.non_topmost_target_hwnd, None);
    assert_eq!(
        snap_after.fullscreen_monitor_rects, rects,
        "ScreenshotYield(false) must preserve fullscreen_monitor_rects"
    );
    feature.shutdown();
}

#[test]
fn on_settings_changed_prefers_bridge_reduce_motion_over_animations_flag() {
    use std::sync::atomic::AtomicBool;

    struct ReduceMotionBridge {
        reduce_motion: AtomicBool,
    }

    impl StageManagerHostBridge for ReduceMotionBridge {
        fn is_reduce_motion_enabled(&self) -> bool {
            self.reduce_motion.load(Ordering::Acquire)
        }
    }

    // 1. With a bridge reporting OS Reduce Motion == true, settings.preferences.animations == true
    //    must NOT overwrite reduce_motion_override back to false.
    let bridge = Arc::new(ReduceMotionBridge {
        reduce_motion: AtomicBool::new(true),
    });
    let svc = StageManagerService::start_in_memory(
        StageManagerConfig {
            enabled: false,
            ..Default::default()
        },
        Some(Arc::clone(&bridge) as Arc<dyn StageManagerHostBridge>),
    )
    .expect("start dormant in-memory StageManagerService");
    let handle = svc.handle();
    let feature = StageManagerFeature::from_service(
        svc,
        Some(Arc::clone(&bridge) as Arc<dyn StageManagerHostBridge>),
    );

    let mut settings = ShellSettings::default();
    settings.preferences.animations = true;
    feature.on_settings_changed(&Arc::new(settings.clone()));
    assert!(
        handle.reduce_motion_override(),
        "bridge.is_reduce_motion_enabled() == true must take precedence over animations == true"
    );

    bridge.reduce_motion.store(false, Ordering::Release);
    feature.on_settings_changed(&Arc::new(settings));
    assert!(!handle.reduce_motion_override());
    feature.shutdown();

    // 2. Without a bridge, on_settings_changed falls back cleanly to `!settings.preferences.animations`.
    let svc_no_bridge = StageManagerService::start_in_memory(
        StageManagerConfig {
            enabled: false,
            ..Default::default()
        },
        None,
    )
    .expect("start dormant in-memory StageManagerService without bridge");
    let handle_no_bridge = svc_no_bridge.handle();
    let feature_no_bridge = StageManagerFeature::from_service(svc_no_bridge, None);

    let mut anim_off = ShellSettings::default();
    anim_off.preferences.animations = false;
    feature_no_bridge.on_settings_changed(&Arc::new(anim_off));
    assert!(handle_no_bridge.reduce_motion_override());

    let mut anim_on = ShellSettings::default();
    anim_on.preferences.animations = true;
    feature_no_bridge.on_settings_changed(&Arc::new(anim_on));
    assert!(!handle_no_bridge.reduce_motion_override());
    feature_no_bridge.shutdown();
}
