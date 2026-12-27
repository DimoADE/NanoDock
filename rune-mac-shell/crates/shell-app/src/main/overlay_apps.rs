//! Secondary and transient Rune overlay `App` builders (`popover`, `spotlight`,
//! `apps_launcher`, `volume_hud`, and `toast_banner`).

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use rune::{App, AppHandle, AppSpec};
use shell_ui::FolderPresentation;
use shell_ui::{
    AppsLauncherCallbacks, AppsLauncherState, CONTROL_CENTER_TOTAL_HEIGHT_DIP,
    CONTROL_CENTER_WIDTH_DIP, POPOVER_SHADOW_MARGIN_DIP, PopoverCallbacks, PopoverContent,
    PopoverState, SPOTLIGHT_SEARCH_ROW_HEIGHT_DIP, SPOTLIGHT_WIDTH_DIP, SpotlightCallbacks,
    SpotlightState, TOAST_BANNER_DEFAULT_HEIGHT_DIP, TOAST_BANNER_WIDTH_DIP, ToastBannerCallbacks,
    ToastBannerState, UiLocale, VOLUME_HUD_HEIGHT_DIP, VOLUME_HUD_WIDTH_DIP, popover_poll,
    popover_view, spotlight_view, toast_banner_poll, toast_banner_view,
};

use crate::app::bootstrap::{
    popover_scene_apple_menu, popover_scene_apple_menu_light, popover_scene_apple_menu_power,
    popover_scene_apple_menu_rt, popover_scene_apple_menu_tools, popover_scene_battery_dark,
    popover_scene_battery_light, popover_scene_battery_rt, popover_scene_cc_bluetooth,
    popover_scene_cc_main, popover_scene_cc_main_light, popover_scene_cc_main_rt,
    popover_scene_cc_stage_manager_dark, popover_scene_cc_stage_manager_light,
    popover_scene_cc_stage_manager_rt, popover_scene_cc_wifi, popover_scene_cc_wired,
    popover_scene_menubar_network_wifi, popover_scene_menubar_network_wired,
    popover_scene_window_fan_dark, popover_scene_window_fan_light, popover_scene_window_fan_rt,
};
use crate::app::dock_compositor::{OpticalBridgeHandle, TrackedOpticalCompositor};
use crate::popovers::{
    ToastBannerController, VolumeHudController, popover_scene_ime_dark, popover_scene_ime_light,
    popover_scene_ime_rt,
};
#[cfg(feature = "feat-widgets")]
use crate::features::widgets_bridge::{
    popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light, popover_scene_nc_widgets_rt,
    popover_scene_stack_editor_dark, popover_scene_stack_editor_light,
    popover_scene_stack_editor_rt, popover_scene_widget_gallery_dark,
    popover_scene_widget_gallery_drag_dark, popover_scene_widget_gallery_drag_light,
    popover_scene_widget_gallery_drag_rt, popover_scene_widget_gallery_en,
    popover_scene_widget_gallery_light, popover_scene_widget_gallery_rt,
    popover_scene_widget_settings_dark, popover_scene_widget_settings_en,
    popover_scene_widget_settings_light, popover_scene_widget_settings_rt,
};

use super::host_bundle::ShellHostBundle;
use super::startup::StartupLaunchConfig;

pub(super) struct OverlayAppsBundle {
    pub(super) popover_app: App<PopoverState>,
    pub(super) popover_handle: AppHandle<PopoverState>,
    pub(super) popover_size_dip: (f32, f32),
    pub(super) spotlight_app: App<SpotlightState>,
    pub(super) spotlight_handle: AppHandle<SpotlightState>,
    pub(super) apps_launcher_app: App<AppsLauncherState>,
    pub(super) apps_launcher_handle: AppHandle<AppsLauncherState>,
    pub(super) volume_hud_app: App<PopoverState>,
    pub(super) volume_hud_handle: AppHandle<PopoverState>,
    pub(super) volume_hud_controller: Arc<Mutex<VolumeHudController>>,
    pub(super) volume_hud_visible: Arc<AtomicBool>,
    pub(super) toast_banner_app: Option<App<ToastBannerState>>,
    pub(super) toast_banner_handle: Option<AppHandle<ToastBannerState>>,
    pub(super) toast_banner_controller: Option<Arc<Mutex<ToastBannerController>>>,
    pub(super) toast_banner_callbacks_slot: Option<Arc<Mutex<Option<ToastBannerCallbacks>>>>,
    #[cfg(feature = "feat-island")]
    pub(super) island_app: App<crate::features::island_bridge::NanoIslandState>,
    #[cfg(feature = "feat-island")]
    pub(super) island_handle: AppHandle<crate::features::island_bridge::NanoIslandState>,
    #[cfg(feature = "feat-island")]
    pub(super) island_size_dip: (f32, f32),
}

type PopoverSceneEntry = (&'static str, fn(&mut PopoverState));

fn dock_menu_scene(state: &mut PopoverState, dark: bool, rt: bool) {
    state.dark = dark;
    state.frosted = false;
    state.force_frosted = true;
    state.set_reduce_transparency(rt);
    state.set_shadow_margin_dip(0.0);
    let items = shell_ui::build_dock_settings_menu(UiLocale::ZhCn, false, true, true, true, 48, 148);
    state.open(PopoverContent::Menu {
        title: None,
        items,
    });
}

fn stack_scene(state: &mut PopoverState, presentation: FolderPresentation, dark: bool, rt: bool) {
    state.dark = dark;
    state.set_reduce_transparency(rt);
    state.set_shadow_margin_dip(0.0);
    let items = ["Projects", "Notes", "Readme.md", "Report.pdf", "Design.png", "Archive.zip"]
        .into_iter().enumerate().map(|(index, name)| {
            shell_ui::DownloadsStackItem::new(name, format!(r"C:\Demo\{name}"), index < 2, format!("{}m", index + 1))
        }).collect();
    state.open(PopoverContent::DownloadsStack {
        presentation,
        folder_title: "Demo".to_owned(),
        folder_path: r"C:\Demo".to_owned(),
        items,
        error_or_empty_hint: None,
        locale: UiLocale::EnUs,
    });
}

const POPOVER_SCENES: &[PopoverSceneEntry] = &[
    ("dock-menu-dark", |s| dock_menu_scene(s, true, false)),
    ("dock-menu-light", |s| dock_menu_scene(s, false, false)),
    ("dock-menu-rt", |s| dock_menu_scene(s, true, true)),
    ("stack-list-dark", |s| stack_scene(s, FolderPresentation::List, true, false)),
    ("stack-list-light", |s| stack_scene(s, FolderPresentation::List, false, false)),
    ("stack-list-rt", |s| stack_scene(s, FolderPresentation::List, true, true)),
    ("stack-grid-dark", |s| stack_scene(s, FolderPresentation::Grid, true, false)),
    ("stack-grid-light", |s| stack_scene(s, FolderPresentation::Grid, false, false)),
    ("stack-grid-rt", |s| stack_scene(s, FolderPresentation::Grid, true, true)),
    ("stack-fan-dark", |s| stack_scene(s, FolderPresentation::Fan, true, false)),
    ("stack-fan-light", |s| stack_scene(s, FolderPresentation::Fan, false, false)),
    ("stack-fan-rt", |s| stack_scene(s, FolderPresentation::Fan, true, true)),
    ("cc-main", popover_scene_cc_main),
    ("cc-main-light", popover_scene_cc_main_light),
    ("cc-main-rt", popover_scene_cc_main_rt),
    ("cc-wired", popover_scene_cc_wired),
    ("cc-wifi", popover_scene_cc_wifi),
    ("cc-bluetooth", popover_scene_cc_bluetooth),
    ("cc-stage-manager-dark", popover_scene_cc_stage_manager_dark),
    ("cc-stage-manager-light", popover_scene_cc_stage_manager_light),
    ("cc-stage-manager-rt", popover_scene_cc_stage_manager_rt),
    ("menubar-network-wifi", popover_scene_menubar_network_wifi),
    ("menubar-network-wifi-light", |s| {
        popover_scene_menubar_network_wifi(s);
        s.dark = false;
    }),
    ("menubar-network-wifi-rt", |s| {
        popover_scene_menubar_network_wifi(s);
        s.set_reduce_transparency(true);
    }),
    ("menubar-network-wired", popover_scene_menubar_network_wired),
    ("menubar-network-wired-light", |s| {
        popover_scene_menubar_network_wired(s);
        s.dark = false;
    }),
    ("menubar-network-wired-rt", |s| {
        popover_scene_menubar_network_wired(s);
        s.set_reduce_transparency(true);
    }),
    ("apple-menu", popover_scene_apple_menu),
    ("apple-menu-tools", popover_scene_apple_menu_tools),
    ("apple-menu-power", popover_scene_apple_menu_power),
    ("apple-menu-light", popover_scene_apple_menu_light),
    ("apple-menu-rt", popover_scene_apple_menu_rt),
    ("window-fan-dark", popover_scene_window_fan_dark),
    ("window-fan-light", popover_scene_window_fan_light),
    ("window-fan-rt", popover_scene_window_fan_rt),
    ("battery-dark", popover_scene_battery_dark),
    ("battery-light", popover_scene_battery_light),
    ("battery-rt", popover_scene_battery_rt),
    ("ime-dark", popover_scene_ime_dark),
    ("ime-light", popover_scene_ime_light),
    ("ime-rt", popover_scene_ime_rt),
    ("tray-overflow-dark", crate::popovers::popover_scene_tray_overflow_dark),
    ("tray-overflow-light", crate::popovers::popover_scene_tray_overflow_light),
    ("tray-overflow-rt", crate::popovers::popover_scene_tray_overflow_rt),
    #[cfg(feature = "feat-widgets")]
    ("nc-widgets-dark", popover_scene_nc_widgets_dark),
    #[cfg(feature = "feat-widgets")]
    ("nc-widgets-light", popover_scene_nc_widgets_light),
    #[cfg(feature = "feat-widgets")]
    ("nc-widgets-rt", popover_scene_nc_widgets_rt),
    #[cfg(feature = "feat-widgets")]
    ("widget-settings-dark", popover_scene_widget_settings_dark),
    #[cfg(feature = "feat-widgets")]
    ("widget-settings-light", popover_scene_widget_settings_light),
    #[cfg(feature = "feat-widgets")]
    ("widget-settings-rt", popover_scene_widget_settings_rt),
    #[cfg(feature = "feat-widgets")]
    ("widget-settings-en", popover_scene_widget_settings_en),
    #[cfg(feature = "feat-widgets")]
    ("stack-editor-dark", popover_scene_stack_editor_dark),
    #[cfg(feature = "feat-widgets")]
    ("stack-editor-light", popover_scene_stack_editor_light),
    #[cfg(feature = "feat-widgets")]
    ("stack-editor-rt", popover_scene_stack_editor_rt),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-dark", popover_scene_widget_gallery_dark),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-light", popover_scene_widget_gallery_light),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-rt", popover_scene_widget_gallery_rt),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-en", popover_scene_widget_gallery_en),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-drag-dark", popover_scene_widget_gallery_drag_dark),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-drag-light", popover_scene_widget_gallery_drag_light),
    #[cfg(feature = "feat-widgets")]
    ("widget-gallery-drag-rt", popover_scene_widget_gallery_drag_rt),
];

pub(super) fn resolve_headless_popover_size_dip(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
    initial_locale: UiLocale,
) -> (f32, f32) {
    if is_headless {
        if let Some(explicit) = launch_cfg.requested_size_dip {
            return explicit;
        }
        if !launch_cfg.is_virtual_desktop
            && launch_cfg
                .targeted_window
                .as_deref()
                .is_none_or(|w| w == "popover")
            && let Some(scene_name) = launch_cfg.targeted_scene.as_deref()
            && let Some((_, apply_scene)) =
                POPOVER_SCENES.iter().find(|(name, _)| *name == scene_name)
        {
            let mut st = PopoverState::new(PopoverContent::default(), PopoverCallbacks::default());
            st.set_locale(initial_locale);
            apply_scene(&mut st);
            let (w, h) = st.window_size_dip();
            if w.is_finite() && h.is_finite() && w > 1.0 && h > 1.0 {
                return (w.ceil(), h.ceil());
            }
        }
    }
    (CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_TOTAL_HEIGHT_DIP)
}

pub(super) fn build_secondary_overlay_apps(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
    initial_locale: UiLocale,
    apps_launcher_initial_size_dip: (f32, f32),
    apps_launcher_initial_fullscreen: bool,
    initial_island_prefs: &shell_win32::NanoIslandPreferences,
    hosts: &ShellHostBundle,
) -> OverlayAppsBundle {
    let popover_size_dip =
        resolve_headless_popover_size_dip(is_headless, launch_cfg, initial_locale);
    let (popover_app, popover_handle) =
        build_popover_app(is_headless, initial_locale, popover_size_dip, hosts);
    let (spotlight_app, spotlight_handle) = build_spotlight_app(is_headless, initial_locale);
    let (apps_launcher_app, apps_launcher_handle) = build_apps_launcher_app(
        is_headless,
        initial_locale,
        apps_launcher_initial_size_dip,
        apps_launcher_initial_fullscreen,
        hosts,
    );
    let (volume_hud_app, volume_hud_handle, volume_hud_controller, volume_hud_visible) =
        build_volume_hud_app_and_controller(is_headless, initial_locale, hosts);
    let (
        toast_banner_app,
        toast_banner_handle,
        toast_banner_controller,
        toast_banner_callbacks_slot,
    ) = build_toast_banner_app_and_controller(is_headless, launch_cfg, initial_locale);
    #[cfg(feature = "feat-island")]
    let (island_app, island_handle, island_size_dip) = {
        let island_opts = feat_island::IslandLaunchOptions {
            is_virtual_desktop: launch_cfg.is_virtual_desktop,
            targeted_window: launch_cfg.targeted_window.clone(),
            targeted_scene: launch_cfg.targeted_scene.clone(),
            requested_size_dip: launch_cfg.requested_size_dip,
        };
        crate::features::island_bridge::build_island_app(
            is_headless,
            &island_opts,
            initial_locale,
            initial_island_prefs,
        )
    };
    #[cfg(not(feature = "feat-island"))]
    let _ = initial_island_prefs;

    OverlayAppsBundle {
        popover_app,
        popover_handle,
        popover_size_dip,
        spotlight_app,
        spotlight_handle,
        apps_launcher_app,
        apps_launcher_handle,
        volume_hud_app,
        volume_hud_handle,
        volume_hud_controller,
        volume_hud_visible,
        toast_banner_app,
        toast_banner_handle,
        toast_banner_controller,
        toast_banner_callbacks_slot,
        #[cfg(feature = "feat-island")]
        island_app,
        #[cfg(feature = "feat-island")]
        island_handle,
        #[cfg(feature = "feat-island")]
        island_size_dip,
    }
}

fn build_popover_app(
    is_headless: bool,
    initial_locale: UiLocale,
    popover_size_dip: (f32, f32),
    hosts: &ShellHostBundle,
) -> (App<PopoverState>, AppHandle<PopoverState>) {
    // Popover window (lazily created & GPU-released on close in live mode, WS_EX_NOACTIVATE).
    let popover_spec = AppSpec {
        scenes: POPOVER_SCENES,
        poll: Some(popover_poll),
        ..AppSpec::new(
            "Rune Popover",
            popover_size_dip,
            PopoverState::default,
            popover_view,
        )
    };
    let mut optics = macos_optical::OpticalCompositor::new();
    let surface = (!is_headless).then(rune::NativeSurface::new);
    let lens_tint = (!is_headless).then(macos_optical::LensBackdropTint::new);
    if let Some(surface) = &surface {
        optics = optics.with_lens_surface(surface.clone());
    }
    if let Some(tint) = &lens_tint {
        optics = optics.with_lens_backdrop_tint(tint.clone());
    }
    let popover_app = App::new(popover_spec)
        .compositor(TrackedOpticalCompositor::new(
            optics,
            OpticalBridgeHandle::new(),
        ))
        .frame_latency(1)
        .init(move || {
            let mut st = PopoverState::new(PopoverContent::default(), PopoverCallbacks::default());
            st.set_locale(initial_locale);
            if !is_headless {
                st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
                st.set_host_backdrop_unavailable(!shell_compositor::is_host_backdrop_supported());
            }
            st
        });
    let popover_handle = popover_app.handle();
    if let Some(surface) = surface && let Ok(mut controller) = hosts.popover_controller.lock() {
        let wake = popover_handle.clone();
        controller.lens_backdrop_tint = lens_tint;
        controller.capture = crate::os_services::live_window_capture::dock::worker::BackdropCapture::start(
            surface,
            move || wake.wake(),
        );
    }
    (popover_app, popover_handle)
}

fn build_spotlight_app(
    is_headless: bool,
    initial_locale: UiLocale,
) -> (App<SpotlightState>, AppHandle<SpotlightState>) {
    // Spotlight window (lazily created & GPU-released on close in live mode, focusable).
    let spotlight_spec = AppSpec::new(
        "Rune Spotlight",
        (SPOTLIGHT_WIDTH_DIP, SPOTLIGHT_SEARCH_ROW_HEIGHT_DIP + 2.0),
        SpotlightState::default,
        spotlight_view,
    );
    let spotlight_app = App::new(spotlight_spec)
        .compositor(macos_optical::OpticalCompositor::new())
        .frame_latency(1)
        .init(move || {
            let mut st = SpotlightState::new(SpotlightCallbacks::default());
            st.set_locale(initial_locale);
            if !is_headless {
                st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
            }
            st
        });
    let spotlight_handle = spotlight_app.handle();
    (spotlight_app, spotlight_handle)
}

fn build_apps_launcher_app(
    is_headless: bool,
    initial_locale: UiLocale,
    initial_size_dip: (f32, f32),
    initial_fullscreen: bool,
    hosts: &ShellHostBundle,
) -> (App<AppsLauncherState>, AppHandle<AppsLauncherState>) {
    // Dock Apps Launcher window (lazily created on first open and kept warm while hidden for
    // near-zero reopen latency). Initialized at fullscreen display size in ClassicFullscreen mode
    // to avoid a cold double SwapChain resize on Frame 0.
    let apps_launcher_spec = AppSpec {
        scenes: APPS_LAUNCHER_SCENES,
        poll: Some(shell_ui::apps_launcher_classic::launcher_poll),
        ..AppSpec::new(
            "Rune Apps Launcher",
            initial_size_dip,
            AppsLauncherState::default,
            shell_ui::apps_launcher_classic::launcher_view,
        )
    };
    let mut optics = macos_optical::OpticalCompositor::new();
    let surface = (!is_headless).then(rune::NativeSurface::new);
    if let Some(surface) = &surface {
        optics = optics.with_lens_surface(surface.clone());
    }
    let apps_launcher_app = App::new(apps_launcher_spec)
        .compositor(TrackedOpticalCompositor::new(
            optics,
            OpticalBridgeHandle::new(),
        ))
        .frame_latency(1)
        .init(move || {
            let mut st = AppsLauncherState::new(AppsLauncherCallbacks::default());
            st.set_locale(initial_locale);
            if !is_headless {
                st.set_shadow_margin_dip(if initial_fullscreen {
                    0.0
                } else {
                    POPOVER_SHADOW_MARGIN_DIP
                });
            }
            st
        });
    let apps_launcher_handle = apps_launcher_app.handle();
    if let Some(surface) = surface
        && let Ok(mut controller) = hosts.apps_launcher_controller.lock()
    {
        let wake = apps_launcher_handle.clone();
        controller.capture =
            crate::os_services::live_window_capture::dock::worker::BackdropCapture::start(
                surface,
                move || wake.wake(),
            );
    }
    (apps_launcher_app, apps_launcher_handle)
}

type AppsLauncherScene = (&'static str, fn(&mut AppsLauncherState));

const APPS_LAUNCHER_SCENES: &[AppsLauncherScene] = &[
    ("start-grid-light", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grid, false, false, false)),
    ("start-grid-dark", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grid, true, false, false)),
    ("start-grid-rt", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grid, true, true, false)),
    ("start-grouped-light", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grouped, false, false, true)),
    ("start-grouped-dark", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grouped, true, false, true)),
    ("start-grouped-rt", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::Grouped, true, true, true)),
    ("start-list-light", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::List, false, false, false)),
    ("start-list-dark", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::List, true, false, false)),
    ("start-list-rt", |s| start_menu_snap_scene(s, shell_ui::StartMenuViewMode::List, true, true, false)),
];

fn start_menu_snap_scene(
    s: &mut AppsLauncherState,
    mode: shell_ui::StartMenuViewMode,
    dark: bool,
    rt: bool,
    open_group_rename: bool,
) {
    use shell_ui::{AppsLauncherCategory as Cat, AppsLauncherItem};
    use shell_ui::apps_launcher_classic::Tile;

    s.dark = dark;
    s.set_reduce_transparency(rt);
    s.set_locale(UiLocale::ZhCn);
    s.set_shadow_margin_dip(0.0);
    let specs: &[(&str, &str, Cat)] = &[
        ("app:arc", "Arc Browser", Cat::Productivity),
        ("app:blender", "Blender", Cat::Media),
        ("app:chrome", "Chrome", Cat::Productivity),
        ("app:cursor", "Cursor", Cat::Developer),
        ("app:discord", "Discord", Cat::Social),
        ("app:edge", "Edge", Cat::Productivity),
        ("app:figma", "Figma", Cat::Media),
        ("app:git", "GitHub Desktop", Cat::Developer),
        ("app:idea", "IntelliJ IDEA", Cat::Developer),
        ("app:kdenlive", "Kdenlive", Cat::Media),
        ("app:linear", "Linear", Cat::Productivity),
        ("app:mail", "Mail", Cat::Social),
        ("app:notion", "Notion", Cat::Productivity),
        ("app:obs", "OBS Studio", Cat::Media),
        ("app:postman", "Postman", Cat::Developer),
        ("app:qq", "QQ", Cat::Social),
        ("app:rust", "RustRover", Cat::Developer),
        ("app:steam", "Steam", Cat::Games),
        ("app:terminal", "Terminal", Cat::Utilities),
        ("app:vscode", "VS Code", Cat::Developer),
        ("app:wechat", "微信", Cat::Social),
        ("app:feishu", "飞书", Cat::Social),
        ("app:music", "网易云音乐", Cat::Media),
        ("app:calc", "计算器", Cat::Utilities),
    ];
    let items: Vec<AppsLauncherItem> = specs
        .iter()
        .map(|(id, title, cat)| AppsLauncherItem::new(*id, *title, *cat))
        .collect();
    let tiles: Vec<Tile> = items.iter().map(|i| Tile::App(i.id.clone())).collect();
    s.set_recent_apps(items.iter().take(6).cloned().collect());
    s.set_all_apps(items);
    s.scroll_mode = false;
    s.set_floating_layout(tiles, None);
    s.set_view_mode(mode);
    if open_group_rename {
        s.open_category_group_for_rename(Cat::Developer, [-120.0, 20.0]);
    }
    s.snap_open_settled();
}

#[allow(clippy::type_complexity)]
fn build_volume_hud_app_and_controller(
    is_headless: bool,
    initial_locale: UiLocale,
    hosts: &ShellHostBundle,
) -> (
    App<PopoverState>,
    AppHandle<PopoverState>,
    Arc<Mutex<VolumeHudController>>,
    Arc<AtomicBool>,
) {
    // Tahoe Mini Volume HUD window (lazily created, WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).
    let volume_hud_spec = AppSpec {
        poll: Some(popover_poll),
        ..AppSpec::new(
            "Rune Volume HUD",
            (VOLUME_HUD_WIDTH_DIP, VOLUME_HUD_HEIGHT_DIP),
            PopoverState::default,
            popover_view,
        )
    };
    let volume_hud_app = App::new(volume_hud_spec)
        .compositor(TrackedOpticalCompositor::new(
            macos_optical::OpticalCompositor::new(),
            OpticalBridgeHandle::new(),
        ))
        .frame_latency(1)
        .init(move || {
            let mut st = PopoverState::new(
                PopoverContent::VolumeHud {
                    level: 0,
                    muted: false,
                    locale: initial_locale,
                },
                PopoverCallbacks::default(),
            );
            st.set_locale(initial_locale);
            if !is_headless {
                st.set_shadow_margin_dip(POPOVER_SHADOW_MARGIN_DIP);
                st.set_host_backdrop_unavailable(!shell_compositor::is_host_backdrop_supported());
                st.set_low_cost_igpu(crate::state::detected_low_cost_igpu().unwrap_or(false));
            }
            st
        });
    let volume_hud_handle = volume_hud_app.handle();
    let volume_hud_init = VolumeHudController::new(volume_hud_handle.clone(), !is_headless);
    let volume_hud_visible = volume_hud_init.visible_flag();
    let volume_hud_controller = Arc::new(Mutex::new(volume_hud_init));
    if let Ok(mut pop) = hosts.popover_controller.lock() {
        pop.set_volume_hud(Arc::downgrade(&volume_hud_controller));
    }
    (
        volume_hud_app,
        volume_hud_handle,
        volume_hud_controller,
        volume_hud_visible,
    )
}

#[allow(clippy::type_complexity)]
fn build_toast_banner_app_and_controller(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
    initial_locale: UiLocale,
) -> (
    Option<App<ToastBannerState>>,
    Option<AppHandle<ToastBannerState>>,
    Option<Arc<Mutex<ToastBannerController>>>,
    Option<Arc<Mutex<Option<ToastBannerCallbacks>>>>,
) {
    // Floating top-right desktop Toast Notification Banner window (strictly omitted in
    // headless modes and when both `--no-wpn-takeover` and `--no-tray-tap` are active;
    // 0 cards => 0 fps & GPU released).
    if !is_headless && (launch_cfg.wpn_takeover_enabled || launch_cfg.tray_tap_enabled) {
        let toast_banner_spec = AppSpec {
            poll: Some(toast_banner_poll),
            ..AppSpec::new(
                "Rune Toast Banner",
                (
                    TOAST_BANNER_WIDTH_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0,
                    TOAST_BANNER_DEFAULT_HEIGHT_DIP + POPOVER_SHADOW_MARGIN_DIP * 2.0,
                ),
                ToastBannerState::default,
                toast_banner_view,
            )
        };
        // Populate real `ToastBannerCallbacks` once `runtime` is built (before factory
        // returns), so `ToastBannerState::new(...)` receives live callbacks on Frame 0
        // without relying on deferred `update()` drains while windowless.
        let tb_callbacks_slot: Arc<Mutex<Option<ToastBannerCallbacks>>> =
            Arc::new(Mutex::new(None));
        let tb_callbacks_init = Arc::clone(&tb_callbacks_slot);
        let app = App::new(toast_banner_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || {
                let callbacks = tb_callbacks_init
                    .lock()
                    .ok()
                    .and_then(|mut slot| slot.take())
                    .unwrap_or_default();
                let mut st = ToastBannerState::new(callbacks);
                st.set_locale(initial_locale);
                st.shadow_margin_dip = POPOVER_SHADOW_MARGIN_DIP;
                st
            });
        let handle = app.handle();
        let ctrl = Arc::new(Mutex::new(ToastBannerController::new(handle.clone(), true)));
        (Some(app), Some(handle), Some(ctrl), Some(tb_callbacks_slot))
    } else {
        (None, None, None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ShellCliArgs;

    #[test]
    fn dynamic_headless_popover_size_adapts_to_submenus_gallery_and_explicit_override() {
        let cli_sub = ShellCliArgs::parse([
            "--window",
            "popover",
            "--scene",
            "apple-menu-tools",
            "--snap",
            "tools.png",
        ]);
        let cfg_sub = super::super::startup::resolve_launch_config(&cli_sub);
        let (sub_w, sub_h) = resolve_headless_popover_size_dip(true, &cfg_sub, UiLocale::ZhCn);
        assert!(
            sub_w > CONTROL_CENTER_WIDTH_DIP,
            "cascading submenu scene must expand canvas beyond 320 DIP (got {sub_w}x{sub_h})"
        );

        let cli_gal = ShellCliArgs::parse([
            "--window=popover",
            "--scene=widget-gallery-dark",
            "--snap=gal.png",
        ]);
        let cfg_gal = super::super::startup::resolve_launch_config(&cli_gal);
        let (gal_w, gal_h) = resolve_headless_popover_size_dip(true, &cfg_gal, UiLocale::ZhCn);
        assert!(gal_w > 500.0 && gal_h > 400.0, "gallery canvas got {gal_w}x{gal_h}");

        let cli_ov = ShellCliArgs::parse([
            "--window=popover",
            "--scene=apple-menu-tools",
            "--size=800x600",
            "--snap=ov.png",
        ]);
        let cfg_ov = super::super::startup::resolve_launch_config(&cli_ov);
        assert_eq!(
            resolve_headless_popover_size_dip(true, &cfg_ov, UiLocale::ZhCn),
            (800.0, 600.0)
        );
    }
}
