//! Strongly-typed thread-safe controller handles ([`WidgetsHostHandle`] and
//! [`WeakWidgetsHostHandle`]) eliminating `Weak<dyn Any>` downcasting in Layer 4 `ShellRuntime`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};

use nano_i18n::UiLocale;
use shell_compositor::DesktopWidgetsSurfaceWakeHandle;
use shell_ui::GlobalSurfaceStyle;
use shell_widget_ir::{CallbackToken, WidgetAppearancePolicy, WidgetSize, WidgetTree};

use super::bridge::{WidgetRuntimeSummary, WidgetsHostBridge};
use super::controller::DesktopWidgetsController;

/// Strongly-typed handle pairing a shared [`DesktopWidgetsController`] with its
/// [`WidgetsHostBridge`].
///
/// Designed to be stored directly on Layer 4 runtime state (or inside [`crate::WidgetsFeature`])
/// with zero `dyn Any` type erasure.
#[derive(Clone)]
pub struct WidgetsHostHandle {
    controller: Arc<Mutex<DesktopWidgetsController>>,
    bridge: Arc<dyn WidgetsHostBridge>,
}

impl WidgetsHostHandle {
    /// Creates a new [`WidgetsHostHandle`] and binds `controller`'s internal weak self-reference.
    #[must_use]
    pub fn new(
        controller: Arc<Mutex<DesktopWidgetsController>>,
        bridge: Arc<dyn WidgetsHostBridge>,
    ) -> Self {
        let weak = Arc::downgrade(&controller);
        controller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_self_weak(weak);
        Self { controller, bridge }
    }

    /// Creates a [`WeakWidgetsHostHandle`] that does not keep the controller or bridge alive.
    #[must_use]
    pub fn downgrade(&self) -> WeakWidgetsHostHandle {
        WeakWidgetsHostHandle {
            controller: Arc::downgrade(&self.controller),
            bridge: Arc::downgrade(&self.bridge),
        }
    }

    /// Returns a reference to the underlying `Arc<Mutex<DesktopWidgetsController>>`.
    #[inline]
    #[must_use]
    pub fn controller(&self) -> &Arc<Mutex<DesktopWidgetsController>> {
        &self.controller
    }

    /// Returns a reference to the bound [`WidgetsHostBridge`].
    #[inline]
    #[must_use]
    pub fn bridge(&self) -> &Arc<dyn WidgetsHostBridge> {
        &self.bridge
    }

    /// Acquires the controller mutex, recovering cleanly if poisoned.
    pub fn lock(&self) -> MutexGuard<'_, DesktopWidgetsController> {
        self.controller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Attempts to acquire the controller mutex without blocking.
    pub fn try_lock(
        &self,
    ) -> Result<MutexGuard<'_, DesktopWidgetsController>, TryLockError<MutexGuard<'_, DesktopWidgetsController>>>
    {
        self.controller.try_lock()
    }

    /// Returns a cloned [`WidgetRuntimeSummary`] snapshot.
    #[must_use]
    pub fn summary(&self) -> WidgetRuntimeSummary {
        self.lock().build_runtime_summary()
    }

    /// Returns a lock-free clone of the primary surface wake handle.
    #[must_use]
    pub fn surface_wake(&self) -> DesktopWidgetsSurfaceWakeHandle {
        self.lock().surface_wake()
    }

    /// Starts the isolated `widget-worker` OS thread and mounts configured widgets.
    pub fn start_worker(&self) {
        self.lock()
            .start_worker(Arc::clone(&self.bridge), Arc::clone(&self.controller));
    }

    /// Samples OS telemetry off-lock and pushes updates non-blockingly into `widget-worker`.
    pub fn push_telemetry_from_background(&self) {
        DesktopWidgetsController::push_telemetry_from_background(
            &self.controller,
            self.bridge.as_ref(),
        );
    }

    /// Opens the Widget Gallery window (desktop widgets or Notification Center tab).
    pub fn open_gallery(&self, nc: bool) {
        self.lock().open_gallery(&self.bridge, nc);
    }

    /// Opens the Widget Gallery directly on the Workshop / DIY Studio tab.
    pub fn open_gallery_workshop(&self) {
        self.lock().open_gallery_workshop(&self.bridge);
    }

    /// Opens the Widget Gallery directly on the NanoIsland Studio tab.
    pub fn open_gallery_island(&self) {
        self.lock().open_gallery_island(&self.bridge);
    }

    /// Opens the Component Library directly on the NanoIsland studio pre-focused on `page_id`.
    pub fn open_gallery_island_page(&self, page_id: &str) {
        self.lock()
            .open_gallery_island_page(&self.bridge, Some(page_id));
    }

    /// Updates propagated global surface material style across all mounted monitors.
    pub fn set_surface_style(&self, style: GlobalSurfaceStyle) {
        self.lock().set_surface_style(style);
    }

    /// Updates whether desktop widget Liquid Glass capture remains screenshot-visible.
    pub fn set_allow_screenshots(&self, allow: bool) {
        self.lock().set_allow_screenshots(allow);
    }

    /// Toggles or sets Widget Dev Mode.
    pub fn set_dev_mode(&self, dev: bool) {
        self.lock().set_dev_mode(dev, self.bridge.as_ref());
    }

    /// Toggles Widget Dev Mode and returns the new state.
    pub fn toggle_dev_mode(&self) -> bool {
        let mut ctrl = self.lock();
        let next = !ctrl.is_dev_mode();
        ctrl.set_dev_mode(next, self.bridge.as_ref());
        next
    }

    /// Enables or disables Always-On-Display widget dimming mode.
    pub fn set_aod_mode(&self, aod: bool) {
        self.lock().set_aod_mode(aod, self.bridge.as_ref());
    }

    /// Shows or hides all desktop widget cards without unmounting persisted layout entries.
    pub fn set_show_desktop_widgets(&self, show: bool) {
        let mut ctrl = self.lock();
        ctrl.layout.show_desktop_widgets = show;
        ctrl.persist_layout();
        ctrl.sync_runtime_summary(self.bridge.as_ref());
        ctrl.sync_ui_and_surface();
    }

    /// Toggles desktop widget visibility and returns the new visibility state.
    pub fn toggle_desktop_widgets(&self) -> bool {
        let mut ctrl = self.lock();
        let next = !ctrl.layout.show_desktop_widgets;
        ctrl.layout.show_desktop_widgets = next;
        ctrl.persist_layout();
        ctrl.sync_runtime_summary(self.bridge.as_ref());
        ctrl.sync_ui_and_surface();
        next
    }

    /// Updates global widget rendering appearance policy (`Auto`, `AlwaysFullColor`, etc.).
    pub fn set_appearance_policy(&self, policy: WidgetAppearancePolicy) {
        let mut ctrl = self.lock();
        ctrl.layout.appearance_policy = policy;
        ctrl.persist_layout();
        ctrl.sync_runtime_summary(self.bridge.as_ref());
        ctrl.sync_ui_and_surface();
    }

    /// Forces a reload of all mounted widget scripts.
    pub fn reload_all(&self) {
        self.lock().reload_all_scripts();
    }

    /// Populates an empty desktop with first-boot default cards once.
    pub fn populate_empty_desktop(&self) {
        self.lock().populate_empty_desktop(self.bridge.as_ref());
    }

    /// Refreshes locale, localized names, preview cache, and telemetry snapshot.
    pub fn refresh_locale(&self, locale: UiLocale) {
        self.lock().refresh_locale(locale, self.bridge.as_ref());
    }

    /// Reconciles primary desktop widget surface bounds after display/DPI changes.
    pub fn on_display_layout_changed(
        &self,
        work_area_dip: [f32; 4],
        work_area_origin_px: (i32, i32),
        dpi_scale: f32,
    ) {
        self.lock()
            .on_display_layout_changed(work_area_dip, work_area_origin_px, dpi_scale);
    }

    /// Dispatches a `"widgets:*"` MenuBar / Gallery action on `trigger_monitor_id`.
    pub fn handle_widgets_menu_action_on_monitor(
        &self,
        action_id: &str,
        trigger_monitor_id: Option<isize>,
    ) -> bool {
        self.lock().handle_widgets_menu_action_on_monitor(
            action_id,
            trigger_monitor_id,
            &self.bridge,
        )
    }

    /// Dispatches a `"wcard:*"` context-menu action on `trigger_monitor_id`.
    pub fn handle_card_menu_action_on_monitor(
        &self,
        action_id: &str,
        trigger_monitor_id: Option<isize>,
    ) -> bool {
        self.lock().handle_card_menu_action_on_monitor(
            action_id,
            trigger_monitor_id,
            &self.bridge,
        )
    }

    /// Reconciles NanoIsland `.rn` plugin mounts from current bridge preferences.
    pub fn sync_island_plugin_mounts_from_bridge(&self) {
        self.lock()
            .sync_island_plugin_mounts_from_bridge(self.bridge.as_ref());
    }

    /// Resolves the best available [`WidgetTree`] for a NanoIsland `.rn` plugin slot.
    #[must_use]
    pub fn resolve_island_plugin_tree(
        &self,
        widget_id: &str,
        size: WidgetSize,
        locale: UiLocale,
    ) -> Option<WidgetTree> {
        self.lock()
            .resolve_island_plugin_tree(widget_id, size, locale)
    }

    /// Dispatches an interactive [`CallbackToken`] into the sandboxed widget worker.
    pub fn invoke_callback(&self, token: CallbackToken) {
        self.lock().invoke_callback(token);
    }

    /// Shuts down the background worker and hides all mounted widget surfaces.
    pub fn shutdown(&self) {
        self.lock().shutdown();
    }
}

/// Weak strongly-typed reference to a [`WidgetsHostHandle`] (replacing `Weak<dyn Any>`).
#[derive(Clone)]
pub struct WeakWidgetsHostHandle {
    controller: Weak<Mutex<DesktopWidgetsController>>,
    bridge: Weak<dyn WidgetsHostBridge>,
}

impl WeakWidgetsHostHandle {
    /// Upgrades to a strong [`WidgetsHostHandle`] when both controller and bridge are alive.
    #[must_use]
    pub fn upgrade(&self) -> Option<WidgetsHostHandle> {
        let controller = self.controller.upgrade()?;
        let bridge = self.bridge.upgrade()?;
        Some(WidgetsHostHandle { controller, bridge })
    }
}
