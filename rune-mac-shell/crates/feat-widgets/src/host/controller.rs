//! Live coordinator owning mounted desktop widgets, Smart Stacks, Accessory Notification Center
//! slots, background `widget-worker`, Dev Mode diagnostics, and frame-locked compositor sync.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, Weak};

use nano_i18n::UiLocale;
use rune::AppHandle;
use shell_compositor::{
    DesktopWidgetsSurfaceController, DesktopWidgetsSurfaceWakeHandle, RectPx,
};
use shell_ui::GlobalSurfaceStyle;
use shell_widget_ir::{CallbackToken, WidgetDevSnapshot, WidgetSize, WidgetTree};
use shell_widgets::{WidgetCommand, WidgetInstanceUpdate, WidgetMountSpec, WidgetRuntimeHandle};

use crate::ui::{
    DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsState, audit_widget_elements,
    resolve_widget_palette,
};

use super::backdrop_crop::sync_widget_backdrop_capture;
use super::bridge::{
    NoopOpticalLensProbe, WidgetBackdropCaptureHandle, WidgetOpticalLensProbe,
    WidgetRuntimeSummary, WidgetUiStage, WidgetsHostBridge,
    should_hide_host_backdrop_for_optical_lens,
};
use super::display_helpers::{default_item_view_with_locale, localized_widget_display_name};
use super::island_bridge::IslandPluginMountState;
use super::layout_store::{
    WidgetsLayoutFile, default_first_boot_layout, ensure_builtin_scripts_seeded,
    load_or_init_layout_for_work_area, reconcile_layout_cards_for_work_area,
    resolve_widget_data_dirs, save_layout_atomic, script_path_for,
};
use super::monitor_surfaces::SecondaryWidgetSurfaceEntry;
use super::occlusion_park::{OcclusionParkTracker, handle_frame_drawn_park_state};
use super::smart_stack::clear_builtin_preview_cache_if_idle;
use super::telemetry_bridge::{
    OsTelemetrySample, assemble_telemetry_snapshot, build_telemetry_snapshot, dispatch_host_action,
    sample_os_telemetry_background,
};

/// Top-level controller managing desktop widget lifecycle & synchronization across `shell-widgets`,
/// `feat-widgets::ui`, `shell-compositor`, and [`WidgetsHostBridge`].
pub struct DesktopWidgetsController {
    pub(crate) is_headless: bool,
    pub layout_path: PathBuf,
    pub(crate) scripts_dir: PathBuf,
    pub(crate) kv_dir: PathBuf,
    pub layout: WidgetsLayoutFile,
    pub(crate) work_area_dip: [f32; 4],
    pub(crate) work_area_origin_px: (i32, i32),
    pub(crate) dpi_scale: f32,
    pub(crate) dark: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) desktop_focused: bool,
    pub(crate) dev_mode: bool,
    pub(crate) wireframe_on: bool,
    pub(crate) surface_style: GlobalSurfaceStyle,
    pub(crate) allow_screenshots: bool,
    pub(crate) locale: UiLocale,
    pub(crate) cards: Vec<DesktopWidgetCardView>,
    pub(crate) accessory_items: Vec<DesktopWidgetItemView>,
    pub(crate) dev_snapshots: HashMap<u64, WidgetDevSnapshot>,
    pub(crate) drag_preview_cache: HashMap<(String, WidgetSize), WidgetTree>,
    pub(crate) photo_decode_inflight: HashSet<String>,
    pub(crate) decoded_photo_paths: HashSet<String>,
    pub(crate) decoded_photo_order: VecDeque<String>,
    pub(crate) runtime_handle: Option<WidgetRuntimeHandle>,
    pub(crate) app_handle: Option<AppHandle<DesktopWidgetsState>>,
    pub(crate) surface_wake: DesktopWidgetsSurfaceWakeHandle,
    pub(crate) primary_backdrop_capture: Arc<Mutex<Option<Box<dyn WidgetBackdropCaptureHandle>>>>,
    pub(crate) primary_optical_lens: Arc<dyn WidgetOpticalLensProbe>,
    pub(crate) primary_monitor_id: isize,
    pub(crate) last_active_widget_monitor_id: isize,
    pub(crate) active_preview_monitor_id: Option<isize>,
    pub(crate) active_drag_monitor_id: Option<isize>,
    pub(crate) occluded_monitors: HashSet<isize>,
    pub(crate) occlusion_park: OcclusionParkTracker,
    pub(crate) virtual_desktop_mode: bool,
    pub(crate) secondary_surfaces: HashMap<isize, SecondaryWidgetSurfaceEntry>,
    pub(crate) last_active_worker_instances: HashSet<u64>,
    pub(crate) last_nc_open_for_worker: bool,
    pub(crate) stack_manual_hold_until: HashMap<u64, std::time::Instant>,
    pub(crate) stack_last_auto_rotate_at: HashMap<u64, std::time::Instant>,
    pub(crate) next_id: u64,
    pub(crate) clipboard_seq: u64,
    pub(crate) last_hw_clip_seq: u32,
    pub(crate) last_clip: String,
    pub(crate) cpu_history: Vec<u8>,
    pub(crate) weather_loc_gen: Arc<AtomicU64>,
    pub(crate) weather_search_gen: Arc<AtomicU64>,
    pub(crate) island_plugins: IslandPluginMountState,
    pub(crate) self_weak: Weak<Mutex<Self>>,
}

impl DesktopWidgetsController {
    /// Constructs the initial widget state (in-memory in headless mode; disk-persisted in live mode).
    pub fn new(
        is_headless: bool,
        dev_mode: bool,
        work_area_dip: [f32; 4],
        work_area_origin_px: (i32, i32),
        dpi_scale: f32,
        dark: bool,
        reduce_transparency: bool,
    ) -> Self {
        let (layout_path, scripts_dir, kv_dir) = resolve_widget_data_dirs();
        let layout = if is_headless {
            default_first_boot_layout()
        } else {
            ensure_builtin_scripts_seeded(&scripts_dir);
            load_or_init_layout_for_work_area(&layout_path, work_area_dip)
        };
        let mut ctrl = Self {
            is_headless,
            layout_path,
            scripts_dir,
            kv_dir,
            layout,
            work_area_dip,
            work_area_origin_px,
            dpi_scale: dpi_scale.max(0.5),
            dark,
            reduce_transparency,
            reduce_motion: false,
            desktop_focused: false,
            dev_mode,
            wireframe_on: false,
            surface_style: GlobalSurfaceStyle::default(),
            allow_screenshots: true,
            locale: UiLocale::ZhCn,
            cards: Vec::new(),
            accessory_items: Vec::new(),
            dev_snapshots: HashMap::new(),
            drag_preview_cache: HashMap::new(),
            photo_decode_inflight: HashSet::new(),
            decoded_photo_paths: HashSet::new(),
            decoded_photo_order: VecDeque::new(),
            runtime_handle: None,
            app_handle: None,
            surface_wake: DesktopWidgetsSurfaceWakeHandle::new(dpi_scale),
            primary_backdrop_capture: Arc::new(Mutex::new(None)),
            primary_optical_lens: Arc::new(NoopOpticalLensProbe),
            primary_monitor_id: 0,
            last_active_widget_monitor_id: 0,
            active_preview_monitor_id: None,
            active_drag_monitor_id: None,
            occluded_monitors: HashSet::new(),
            occlusion_park: OcclusionParkTracker::new(),
            virtual_desktop_mode: false,
            secondary_surfaces: HashMap::new(),
            last_active_worker_instances: HashSet::new(),
            last_nc_open_for_worker: false,
            stack_manual_hold_until: HashMap::new(),
            stack_last_auto_rotate_at: HashMap::new(),
            next_id: 500,
            clipboard_seq: 1,
            last_hw_clip_seq: 0,
            last_clip: String::new(),
            cpu_history: Vec::new(),
            weather_loc_gen: Arc::new(AtomicU64::new(0)),
            weather_search_gen: Arc::new(AtomicU64::new(0)),
            island_plugins: Default::default(),
            self_weak: Weak::new(),
        };
        ctrl.rebuild_views_from_layout();
        ctrl
    }

    /// Constructs a shared `Arc<Mutex<Self>>` with its internal weak self-reference bound.
    pub fn new_shared(
        is_headless: bool,
        dev_mode: bool,
        work_area_dip: [f32; 4],
        work_area_origin_px: (i32, i32),
        dpi_scale: f32,
        dark: bool,
        reduce_transparency: bool,
    ) -> Arc<Mutex<Self>> {
        let arc = Arc::new(Mutex::new(Self::new(
            is_headless,
            dev_mode,
            work_area_dip,
            work_area_origin_px,
            dpi_scale,
            dark,
            reduce_transparency,
        )));
        let weak = Arc::downgrade(&arc);
        if let Ok(mut guard) = arc.lock() {
            guard.set_self_weak(weak);
        }
        arc
    }

    /// Binds a weak reference to the owning `Arc<Mutex<DesktopWidgetsController>>`.
    pub fn set_self_weak(&mut self, weak: Weak<Mutex<Self>>) {
        self.self_weak = weak;
    }

    /// Rebuilds in-memory card/accessory views from `self.layout` while preserving any already
    /// hydrated trees or Dev snapshots for existing instance IDs.
    pub fn rebuild_views_from_layout(&mut self) {
        self.occlusion_park.clear_all();
        let mut existing: HashMap<u64, DesktopWidgetItemView> = HashMap::new();
        for card in self.cards.drain(..) {
            for e in card.entries {
                existing.insert(e.instance_id, e);
            }
        }
        for acc in self.accessory_items.drain(..) {
            existing.insert(acc.instance_id, acc);
        }

        let mut max_id = self.next_id;
        for card in &self.layout.cards {
            max_id = max_id.max(card.card_id + 1);
            let mut entries = Vec::with_capacity(card.entries.len());
            for item in &card.entries {
                max_id = max_id.max(item.instance_id + 1);
                let mut view = existing.remove(&item.instance_id).unwrap_or_else(|| {
                    default_item_view_with_locale(item.instance_id, &item.widget_id, self.locale)
                });
                view.display_name = localized_widget_display_name(
                    &item.widget_id,
                    Some(&view.display_name),
                    self.locale,
                );
                view.enabled = item.enabled;
                if view.tree.as_ref().is_some_and(|t| t.size != card.size) {
                    view.tree = None;
                }
                entries.push(view);
            }
            self.cards.push(DesktopWidgetCardView {
                card_id: card.card_id,
                x_dip: card.x_dip,
                y_dip: card.y_dip,
                size: card.size,
                mode_override: card.mode_override,
                smart_rotate_enabled: card.smart_rotate_enabled,
                active_index: card.active_index,
                entries,
            });
        }
        for acc in &self.layout.accessory_slots {
            max_id = max_id.max(acc.instance_id + 1);
            let mut view = existing.remove(&acc.instance_id).unwrap_or_else(|| {
                default_item_view_with_locale(acc.instance_id, &acc.widget_id, self.locale)
            });
            view.display_name = localized_widget_display_name(
                &acc.widget_id,
                Some(&view.display_name),
                self.locale,
            );
            self.accessory_items.push(view);
        }
        self.next_id = max_id;
    }

    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(crate) fn persist_layout(&self) {
        if !self.is_headless
            && let Err(err) = save_layout_atomic(&self.layout_path, &self.layout)
        {
            eprintln!("[feat-widgets] save widgets_layout.json failed: {err}");
        }
    }

    /// Builds a read-only [`WidgetRuntimeSummary`] snapshot for host consumers.
    pub fn build_runtime_summary(&self) -> WidgetRuntimeSummary {
        WidgetRuntimeSummary {
            appearance_policy: self.layout.appearance_policy,
            nc_card_style: self.layout.nc_card_style,
            show_desktop_widgets: self.layout.show_desktop_widgets,
            has_visible_desktop_widgets: self.has_any_active_visible_cards(),
            dev_mode: self.dev_mode,
            aod_mode: self.layout.aod_mode,
            accessory_items: self.accessory_items.clone(),
        }
    }

    /// Returns a lock-free clone of the Win32 UI-thread wakeup handle for this controller.
    pub fn surface_wake(&self) -> DesktopWidgetsSurfaceWakeHandle {
        self.surface_wake.clone()
    }

    /// Returns a cloned primary `AppHandle` if bound.
    pub fn app_handle(&self) -> Option<AppHandle<DesktopWidgetsState>> {
        self.app_handle.clone()
    }

    /// Returns current hydrated desktop card views.
    pub fn cards(&self) -> &[DesktopWidgetCardView] {
        &self.cards
    }

    /// Returns current hydrated Notification Center accessory widget views.
    pub fn accessory_items(&self) -> &[DesktopWidgetItemView] {
        &self.accessory_items
    }

    /// Returns whether the Dev Mode wireframe overlay is currently enabled.
    pub fn is_wireframe_on(&self) -> bool {
        self.wireframe_on
    }

    /// Returns the currently propagated global surface material style.
    pub fn surface_style(&self) -> GlobalSurfaceStyle {
        self.surface_style
    }

    /// Returns a cached live NanoIsland plugin [`WidgetTree`] by deterministic instance ID.
    pub fn cached_island_plugin_tree(&self, instance_id: u64) -> Option<&WidgetTree> {
        self.island_plugins.trees.get(&instance_id)
    }

    /// Resets the persisted desktop widget layout to first-boot defaults for the current work area.
    pub fn reset_layout_to_default(&mut self, bridge: &dyn WidgetsHostBridge) -> Result<(), String> {
        let mut layout = default_first_boot_layout();
        super::layout_store::reconcile_layout_cards_for_work_area(
            &mut layout,
            None,
            self.work_area_dip,
            false,
        );
        save_layout_atomic(&self.layout_path, &layout).map_err(|e| e.to_string())?;
        self.layout = layout;
        self.rebuild_views_from_layout();
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
        Ok(())
    }

    pub(crate) fn sync_runtime_summary(&self, bridge: &dyn WidgetsHostBridge) {
        bridge.set_widget_summary(self.build_runtime_summary());
    }

    /// Starts the isolated `widget-worker` OS thread and mounts all configured cards & Accessory slots.
    pub fn start_worker(
        &mut self,
        bridge: Arc<dyn WidgetsHostBridge>,
        controller_arc: Arc<Mutex<Self>>,
    ) {
        self.self_weak = Arc::downgrade(&controller_arc);
        if self.is_headless || self.runtime_handle.is_some() {
            return;
        }
        let bridge_upd = Arc::clone(&bridge);
        let ctrl_weak = Arc::downgrade(&controller_arc);
        let handle = WidgetRuntimeHandle::start(
            self.scripts_dir.clone(),
            self.kv_dir.clone(),
            self.dev_mode,
            Arc::new(move |updates| {
                let Some(ctrl_arc) = ctrl_weak.upgrade() else {
                    return;
                };
                let mut island_dirty = false;
                if let Ok(mut ctrl) = ctrl_arc.lock() {
                    for upd in updates {
                        ctrl.apply_worker_update(upd, &bridge_upd);
                    }
                    island_dirty = ctrl.take_island_plugins_dirty();
                }
                if island_dirty {
                    bridge_upd.sync_island_widget_trees();
                }
            }),
        );

        let snap = build_telemetry_snapshot(
            bridge.as_ref(),
            &mut self.clipboard_seq,
            &mut self.last_clip,
            &mut self.cpu_history,
        );
        handle.send(WidgetCommand::UpdateTelemetry(Arc::new(snap)));

        let mut mounts: Vec<WidgetMountSpec> = Vec::new();
        for card in &self.layout.cards {
            for item in &card.entries {
                mounts.push(WidgetMountSpec {
                    instance_id: item.instance_id,
                    widget_id: item.widget_id.clone(),
                    script_path: script_path_for(&self.scripts_dir, &item.widget_id),
                    size: card.size,
                    settings: item.settings.clone(),
                });
            }
        }
        for acc in &self.layout.accessory_slots {
            mounts.push(WidgetMountSpec {
                instance_id: acc.instance_id,
                widget_id: acc.widget_id.clone(),
                script_path: script_path_for(&self.scripts_dir, &acc.widget_id),
                size: acc.size,
                settings: acc.settings.clone(),
            });
        }

        self.runtime_handle = Some(handle);
        let nc_open = bridge.is_notification_center_open();
        let active = self.compute_active_worker_instances(nc_open);
        self.last_nc_open_for_worker = nc_open;
        self.last_active_worker_instances = active.clone();
        if let Some(handle) = &self.runtime_handle {
            handle.send(WidgetCommand::SetActiveInstances(active));
            for spec in mounts {
                handle.send(WidgetCommand::Mount(spec));
            }
        }
        self.island_plugins.mounted_instances.clear();
        self.sync_island_plugin_mounts_from_bridge(bridge.as_ref());
        self.sync_runtime_summary(bridge.as_ref());
        self.sync_ui_and_surface();
    }

    fn mount_desktop_cards(&self, handle: &WidgetRuntimeHandle) {
        for card in &self.layout.cards {
            for item in &card.entries {
                handle.send(WidgetMountSpec::to_mount_cmd(
                    item.instance_id,
                    &item.widget_id,
                    script_path_for(&self.scripts_dir, &item.widget_id),
                    card.size,
                    item.settings.clone(),
                ));
            }
        }
    }

    /// Seeds an empty desktop once, leaving all user-placed cards and accessory IDs intact.
    pub fn populate_empty_desktop(&mut self, bridge: &dyn WidgetsHostBridge) {
        if !self.layout.cards.is_empty() {
            return;
        }
        let mut cards = default_first_boot_layout().cards;
        for card in &mut cards {
            card.card_id = self.alloc_id();
            for item in &mut card.entries {
                item.instance_id = self.alloc_id();
            }
        }
        self.layout.cards = cards;
        self.layout.show_desktop_widgets = true;
        reconcile_layout_cards_for_work_area(&mut self.layout, None, self.work_area_dip, false);
        self.rebuild_views_from_layout();
        if let Some(handle) = &self.runtime_handle {
            self.mount_desktop_cards(handle);
        }
        self.sync_active_worker_instances(bridge.is_notification_center_open());
        self.persist_layout();
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
    }

    /// Forces a reload of all mounted scripts in `widget-worker`.
    pub fn reload_all_scripts(&self) {
        if let Some(h) = &self.runtime_handle {
            h.send(WidgetCommand::ForceReloadAll);
        }
    }

    /// Binds the desktop widget Rune `AppHandle` for UI updates.
    pub fn set_app_handle(&mut self, handle: AppHandle<DesktopWidgetsState>) {
        self.app_handle = Some(handle);
        self.sync_ui_and_surface();
    }

    /// Reconciles desktop widget canvas bounds and card clamping cleanly after display/monitor changes.
    pub fn on_display_layout_changed(
        &mut self,
        work_area_dip: [f32; 4],
        work_area_origin_px: (i32, i32),
        dpi_scale: f32,
    ) {
        let prev_work_area = self.work_area_dip;
        self.work_area_dip = work_area_dip;
        self.work_area_origin_px = work_area_origin_px;
        self.dpi_scale = dpi_scale.max(0.5);
        if reconcile_layout_cards_for_work_area(
            &mut self.layout,
            Some(prev_work_area),
            work_area_dip,
            false,
        ) {
            self.rebuild_views_from_layout();
            self.persist_layout();
        }
        self.sync_ui_and_surface_with_zorder();
    }

    /// Applies an evaluation update arriving from `widget-worker`.
    pub fn apply_worker_update(
        &mut self,
        upd: WidgetInstanceUpdate,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        for act in upd.actions {
            dispatch_host_action(act, bridge.as_ref());
        }
        if let Some(ref tree) = upd.tree {
            self.maybe_enqueue_local_photo_decode(tree, bridge);
        }
        if let Some(mut snap) = upd.dev_snapshot {
            if let Some(prev) = self.dev_snapshots.get(&upd.instance_id) {
                snap.ui_issues = prev.ui_issues.clone();
            }
            self.dev_snapshots.insert(upd.instance_id, snap);
        }
        let disp_name = upd
            .manifest
            .as_ref()
            .map(|m| localized_widget_display_name(&m.id, Some(&m.name), self.locale));
        let (dirty_cards, touched_accessory) = self.diff_worker_update_into_views(
            upd.instance_id,
            disp_name.as_ref(),
            &upd.tree,
            &upd.health,
        );

        if touched_accessory {
            self.sync_runtime_summary(bridge.as_ref());
        }
        if !dirty_cards.is_empty() {
            let mut dirty_monitors: Vec<isize> = Vec::new();
            for cid in dirty_cards {
                if let Some(mon_id) = self.card_monitor_id(cid)
                    && !dirty_monitors.contains(&mon_id)
                {
                    dirty_monitors.push(mon_id);
                }
            }
            for mon_id in dirty_monitors {
                self.sync_single_monitor_surface(mon_id);
            }
        }
        if touched_accessory && bridge.is_notification_center_open() {
            bridge.refresh_notification_center();
        }
    }

    fn refresh_display_names(&mut self, locale: UiLocale) {
        for card in &mut self.cards {
            for entry in &mut card.entries {
                entry.display_name = localized_widget_display_name(
                    &entry.widget_id,
                    Some(&entry.display_name),
                    locale,
                );
            }
        }
        for acc in &mut self.accessory_items {
            acc.display_name =
                localized_widget_display_name(&acc.widget_id, Some(&acc.display_name), locale);
        }
    }

    /// Updates active UI locale, rewrites widget metadata display names, clears cached drag previews,
    /// and pushes an updated telemetry snapshot so `widget-worker` re-evaluates all instances.
    pub fn refresh_locale(&mut self, locale: UiLocale, bridge: &dyn WidgetsHostBridge) {
        self.locale = locale;
        self.drag_preview_cache.clear();
        self.refresh_display_names(locale);
        let sample = sample_os_telemetry_background(bridge, None);
        self.apply_telemetry_sample(sample, true);
    }

    /// Samples OS telemetry OUTSIDE any controller lock and applies updates non-blockingly (`try_lock`).
    /// Skips kernel/network/clipboard syscalls completely while no worker is running or no widgets are visible.
    pub fn push_telemetry_from_background(
        ctrl_arc: &Arc<Mutex<Self>>,
        bridge: &dyn WidgetsHostBridge,
    ) {
        if !bridge.is_gallery_window_visible() {
            clear_builtin_preview_cache_if_idle(std::time::Duration::from_secs(30));
        }
        let occluded_keys = Self::collect_and_sync_occlusion_from_bridge(bridge);
        let nc_open = bridge.is_notification_center_open();
        let clip_hint = {
            let Ok(mut ctrl) = ctrl_arc.try_lock() else {
                return;
            };
            ctrl.update_occluded_monitors_from_surface_keys(&occluded_keys);
            ctrl.sync_occlusion_park_now();
            if ctrl.runtime_handle.is_none() {
                ctrl.sync_appearance_flags_when_idle(bridge);
                return;
            }
            let active_any = !ctrl.compute_active_worker_instances(nc_open).is_empty();
            if !active_any {
                ctrl.sync_active_worker_instances(nc_open);
                ctrl.sync_appearance_flags_when_idle(bridge);
                return;
            }
            (ctrl.last_hw_clip_seq != 0)
                .then(|| (ctrl.last_hw_clip_seq, ctrl.last_clip.clone()))
        };
        let sample = sample_os_telemetry_background(
            bridge,
            clip_hint.as_ref().map(|(seq, text)| (*seq, text.as_str())),
        );
        if let Ok(mut ctrl) = ctrl_arc.try_lock() {
            // Send fresh telemetry before activating NC / un-occluded widgets so `clock_calendar` never renders stale time.
            ctrl.apply_telemetry_sample(sample, false);
            ctrl.sync_active_worker_instances(nc_open);
        }
    }

    fn sync_appearance_flags_when_idle(&mut self, bridge: &dyn WidgetsHostBridge) {
        let dark_now = bridge.effective_dark_theme();
        let rt_now = bridge.effective_reduce_transparency();
        let rm_now = bridge.effective_reduce_motion();
        let loc_now = bridge.locale();
        let focused_now = bridge.active_foreground_hwnd() == 0;
        let loc_changed = self.locale != loc_now;
        let ui_changed = self.dark != dark_now
            || self.reduce_transparency != rt_now
            || self.reduce_motion != rm_now
            || loc_changed
            || self.desktop_focused != focused_now;
        self.dark = dark_now;
        self.reduce_transparency = rt_now;
        self.reduce_motion = rm_now;
        self.desktop_focused = focused_now;
        if loc_changed {
            self.locale = loc_now;
            self.drag_preview_cache.clear();
            self.refresh_display_names(loc_now);
        }
        if ui_changed {
            self.sync_ui_and_surface();
        }
    }

    /// Applies an [`OsTelemetrySample`] into `widget-worker` and schedules Rune UI sync when needed.
    pub(crate) fn apply_telemetry_sample(
        &mut self,
        sample: OsTelemetrySample,
        force_sync_ui: bool,
    ) {
        let dark_now = sample.dark;
        let rt_now = sample.reduce_transparency;
        let rm_now = sample.reduce_motion;
        let loc_now = sample.locale;
        let focused_now = sample.desktop_focused;
        self.last_hw_clip_seq = sample.hw_clip_seq;
        let loc_changed = self.locale != loc_now;
        let ui_changed = self.dark != dark_now
            || self.reduce_transparency != rt_now
            || self.reduce_motion != rm_now
            || loc_changed
            || self.desktop_focused != focused_now;

        self.dark = dark_now;
        self.reduce_transparency = rt_now;
        self.reduce_motion = rm_now;
        self.desktop_focused = focused_now;
        if loc_changed {
            self.locale = loc_now;
            self.drag_preview_cache.clear();
            self.refresh_display_names(loc_now);
        }

        if let Some(handle) = &self.runtime_handle {
            let snap = assemble_telemetry_snapshot(
                sample,
                &mut self.clipboard_seq,
                &mut self.last_clip,
                &mut self.cpu_history,
            );
            handle.send(WidgetCommand::UpdateTelemetry(Arc::new(snap)));
        }
        if ui_changed || force_sync_ui {
            self.sync_ui_and_surface();
        }
    }

    pub(crate) fn maybe_enqueue_local_photo_decode(
        &mut self,
        tree: &WidgetTree,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        let shell_widget_ir::WidgetBackground::LocalPhoto { path, .. } = &tree.background else {
            return;
        };
        if path.is_empty() {
            return;
        }
        if self.decoded_photo_paths.contains(path) {
            self.touch_decoded_photo_path(path);
            return;
        }
        if !self.photo_decode_inflight.insert(path.clone()) {
            return;
        }
        let path_owned = path.clone();
        let ctrl_weak = self.self_weak.clone();
        let bridge_bg = Arc::clone(bridge);
        bridge.submit_mta(Box::new(move || {
            let res = shell_win32::decode_photo_file_rgba(std::path::Path::new(&path_owned), 720);
            if let Some(ctrl_arc) = ctrl_weak.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.photo_decode_inflight.remove(&path_owned);
                if let Ok(ref dec) = res {
                    ctrl.record_decoded_photo_path(&path_owned);
                    ctrl.publish_decoded_photo_to_surfaces(
                        path_owned.clone(),
                        dec.width,
                        dec.height,
                        dec.rgba.clone(),
                    );
                }
            }
            if let Ok(dec) = res {
                bridge_bg.update_popover_state(Box::new(move |st| {
                    st.set_photo_rgba(path_owned, dec.width, dec.height, dec.rgba);
                    st.is_open
                }));
            }
        }));
    }

    /// Dispatches an in-card interactive control token back into the sandboxed VM.
    pub fn invoke_callback(&self, token: CallbackToken) {
        if let Some(handle) = &self.runtime_handle {
            handle.send(WidgetCommand::InvokeCallback(token));
        }
    }

    /// Audits rendered widget elements strictly when Dev Mode is active.
    pub fn audit_dev_mode_frame(&mut self, rt: &rune::Runtime<DesktopWidgetsState>) {
        if !self.dev_mode {
            return;
        }
        let state_snap = &rt.state;
        let els = rt.elements();
        let mut changed_issues = false;
        for card in &mut self.cards {
            if !state_snap.cards.iter().any(|sc| sc.card_id == card.card_id) {
                continue;
            }
            let rect = state_snap.card_rect_surface_dip(card);
            let mode = card
                .mode_override
                .unwrap_or_else(|| state_snap.appearance_policy.resolve(state_snap.desktop_focused));
            let bg = card
                .active_entry()
                .and_then(|e| e.tree.as_ref())
                .map(|t| &t.background)
                .unwrap_or(&shell_widget_ir::WidgetBackground::SystemGlass);
            let palette = resolve_widget_palette(
                bg,
                mode,
                state_snap.dark,
                state_snap.reduce_transparency,
                false,
                state_snap.aod_mode,
            );
            let entry_count = card.entries.len().max(1);
            let active_idx = card.active_index % entry_count;
            if let Some(entry) = card.entries.get_mut(active_idx)
                && let Some(tree) = &entry.tree
            {
                let issues = audit_widget_elements(
                    [rect.x, rect.y, rect.w, rect.h],
                    card.size,
                    palette.effective_bg_rgb,
                    tree,
                    &els,
                );
                if entry.ui_issues != issues {
                    entry.ui_issues = issues.clone();
                    if let Some(snap) = self.dev_snapshots.get_mut(&entry.instance_id) {
                        snap.ui_issues = issues;
                    }
                    changed_issues = true;
                }
            }
        }
        if changed_issues {
            self.sync_all_monitor_surfaces(false);
        }
    }

    /// UI-thread `on_frame_drawn` handler: never blocks on controller lock and never calls `SetWindowPos`.
    pub(crate) fn handle_desktop_widgets_frame_drawn(
        rt: &rune::Runtime<DesktopWidgetsState>,
        bridge: &dyn WidgetsHostBridge,
        controller: &Arc<Mutex<Self>>,
        surface_slot: &Arc<Mutex<Option<DesktopWidgetsSurfaceController>>>,
        wake: &DesktopWidgetsSurfaceWakeHandle,
        capture_slot: &Arc<Mutex<Option<Box<dyn WidgetBackdropCaptureHandle>>>>,
        optical_lens: Option<&dyn WidgetOpticalLensProbe>,
    ) {
        let _stage = bridge.enter_ui_stage(WidgetUiStage::BoundsSync);
        if rt.state.dev_mode
            && let Ok(mut ctrl) = controller.try_lock()
        {
            ctrl.audit_dev_mode_frame(rt);
        }
        let dpi_scale = wake.cached_dpi_scale();
        let is_parked = handle_frame_drawn_park_state(rt, controller, wake, dpi_scale);
        let show_cards = !rt.state.cards.is_empty() && !is_parked;
        let has_preview = rt.state.external_drag_preview.is_some();
        let hit_rects = if show_cards {
            rt.state.compute_hit_rects_dip()
        } else {
            Vec::new()
        };
        let backdrop_specs = if show_cards || has_preview {
            rt.state.compute_backdrop_regions()
        } else {
            Vec::new()
        };
        let suppress_host_backdrop = rt.state.reduce_transparency
            || rt.state.occluded
            || wake.is_fullscreen_suspended()
            || (rt.state.card_style.is_liquid_glass()
                && should_hide_host_backdrop_for_optical_lens(
                    rt.state.reduce_transparency,
                    rt.state.frosted,
                    rt.state.blur_percent,
                    optical_lens.is_some_and(WidgetOpticalLensProbe::has_live_lens_frame),
                ));
        if let Ok(mut guard) = surface_slot.try_lock()
            && let Some(surf) = guard.as_mut()
        {
            surf.sync_blur_percent(rt.state.blur_percent);
            sync_widget_backdrop_capture(&rt.state, surf, &backdrop_specs, dpi_scale, capture_slot);
            if let Ok(true) = surf.sync_frame_drawn_ui(
                &hit_rects,
                &backdrop_specs,
                dpi_scale,
                suppress_host_backdrop,
            ) {
                let _ = wake.post_sync();
            }
        }
    }

    /// Attaches the Win32 `DesktopWidgetsSurfaceController` on the owning UI thread and wires
    /// non-blocking `WM_APP_DESKTOP_WIDGETS_SYNC` + `WM_DPICHANGED` handlers.
    pub fn attach_desktop_widgets_surface_on_ui_thread(
        hwnd: isize,
        bridge: &Arc<dyn WidgetsHostBridge>,
        controller: &Arc<Mutex<Self>>,
        surface_slot: &Arc<Mutex<Option<DesktopWidgetsSurfaceController>>>,
        wake: &DesktopWidgetsSurfaceWakeHandle,
    ) {
        bridge.set_desktop_widgets_hwnd(hwnd);

        let slot_sync = Arc::clone(surface_slot);
        let wake_sync = wake.clone();
        let bridge_sync = Arc::clone(bridge);
        let ctrl_sync = Arc::clone(controller);
        let on_sync: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _stage = bridge_sync.enter_ui_stage(WidgetUiStage::WindowLifecycle);
            let (target, zorder_dirty) = wake_sync.take_pending();
            if target.is_none() && !zorder_dirty {
                return;
            }
            match slot_sync.try_lock() {
                Ok(mut guard) => {
                    if let Some(surf) = guard.as_mut() {
                        let prev_rect = surf.last_rect_px();
                        let _ = surf.apply_pending_on_ui_thread(target, zorder_dirty);
                        if surf.last_rect_px() != prev_rect
                            && let Ok(c) = ctrl_sync.try_lock()
                            && let Some(app) = &c.app_handle
                        {
                            app.wake();
                        }
                    }
                }
                Err(_) => {
                    wake_sync.requeue_pending(target, zorder_dirty);
                }
            }
        });

        let bridge_dpi = Arc::clone(bridge);
        let wake_dpi = wake.clone();
        let on_display_change: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |_scale| {
            bridge_dpi.mark_display_dirty();
            wake_dpi.request_zorder_reanchor();
        });

        match DesktopWidgetsSurfaceController::attach(
            hwnd,
            wake.clone(),
            on_sync,
            Some(on_display_change),
        ) {
            Ok(surf) => {
                if let Ok(mut guard) = surface_slot.lock() {
                    *guard = Some(surf);
                }
                if let Ok(mut ctrl) = controller.lock() {
                    ctrl.dpi_scale = wake.cached_dpi_scale();
                    ctrl.sync_ui_and_surface_with_zorder();
                }
            }
            Err(err) => {
                eprintln!("[feat-widgets] DesktopWidgetsSurfaceController::attach failed: {err}");
            }
        }
    }

    pub(crate) fn work_area_window_rect_px(&self) -> RectPx {
        let w = (self.work_area_dip[2] * self.dpi_scale).round().max(1.0) as i32;
        let h = (self.work_area_dip[3] * self.dpi_scale).round().max(1.0) as i32;
        RectPx::new(
            self.work_area_origin_px.0,
            self.work_area_origin_px.1,
            self.work_area_origin_px.0 + w,
            self.work_area_origin_px.1 + h,
        )
    }

    pub fn sync_ui_and_surface(&mut self) {
        self.sync_all_monitor_surfaces(false);
    }

    pub(crate) fn sync_ui_and_surface_with_zorder(&mut self) {
        self.sync_all_monitor_surfaces(true);
    }

    pub fn is_dev_mode(&self) -> bool {
        self.dev_mode
    }

    pub fn set_dev_mode(&mut self, dev: bool, bridge: &dyn WidgetsHostBridge) {
        self.dev_mode = dev;
        if let Some(handle) = &self.runtime_handle {
            handle.send(WidgetCommand::SetDevMode(dev));
        }
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
    }

    pub fn set_aod_mode(&mut self, aod: bool, bridge: &dyn WidgetsHostBridge) {
        self.layout.aod_mode = aod;
        self.persist_layout();
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
    }
}

trait WidgetMountSpecExt {
    fn to_mount_cmd(
        instance_id: u64,
        widget_id: &str,
        script_path: PathBuf,
        size: WidgetSize,
        settings: std::collections::BTreeMap<String, String>,
    ) -> WidgetCommand;
}

impl WidgetMountSpecExt for WidgetMountSpec {
    fn to_mount_cmd(
        instance_id: u64,
        widget_id: &str,
        script_path: PathBuf,
        size: WidgetSize,
        settings: std::collections::BTreeMap<String, String>,
    ) -> WidgetCommand {
        WidgetCommand::Mount(WidgetMountSpec {
            instance_id,
            widget_id: widget_id.to_owned(),
            script_path,
            size,
            settings,
        })
    }
}
