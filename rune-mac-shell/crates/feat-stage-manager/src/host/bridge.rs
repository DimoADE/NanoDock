//! Layer 3 host adapter trait ([`StageManagerHostBridge`]) decoupling `feat-stage-manager`
//! from `shell-app` internals (Dock fallback icons, popover dismissal, shared D3D11 device,
//! `RenderRuntimeSignals`, shell overlay avoidance anchors, and settings sync callbacks).

use std::sync::Arc;
use std::time::Duration;

use nano_core::RenderRuntimeSignals;
use nano_shell_api::MinimizeSource;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

use crate::ui::StageManagerConfig;

use super::icon_extractor::DockIconLookupFn;
use super::service::DismissPopoversFn;

/// Snapshot of shell overlay avoidance anchors pushed from the host shell (Dock, MenuBars,
/// Popover, Island, Home Indicators, and Desktop Widgets canvases) so Stage Manager Z-ordering
/// and click-outside popover dismissal stay aligned without direct `shell-app` coupling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageOverlayAvoidanceSnapshot {
    pub overlay_anchors: Vec<isize>,
    pub popover_hwnd: isize,
    pub popover_exempt_hwnds: Vec<isize>,
    pub desktop_widgets_hwnds: Vec<isize>,
}

/// Host bridge contract injected by Layer 4 (`shell-app`) or standalone tests into
/// [`super::service::StageManagerService`].
///
/// Every method carries a safe no-op default so tests and headless harnesses only implement the
/// hooks they need.
pub trait StageManagerHostBridge: Send + Sync {
    /// Returns initial own shell window HWNDs that Stage Manager must exclude from window capture
    /// and grouping.
    fn initial_own_hwnds(&self) -> Vec<isize> {
        Vec::new()
    }

    /// Queries the host Dock icon cache for a pre-decoded RGBA fallback icon `(w, h, rgba)` for
    /// `(hwnd, app_key)`.
    fn lookup_dock_icon_rgba(&self, hwnd: isize, app_key: &str) -> Option<(u32, u32, Vec<u8>)> {
        let _ = (hwnd, app_key);
        None
    }

    /// Dismisses any currently open shell floating popover (Control Center, Notification Center,
    /// Window Fan, menus) when the user clicks an external desktop/sidebar surface.
    fn dismiss_popovers(&self) {}

    /// Supplies the host's process-wide multithread-protected BGRA D3D11 device + immediate
    /// context so Stage Manager shares one driver device with WGC/Dock backdrop capture.
    /// Returning `None` instructs `feat-stage-manager` to create a standalone LUID-aligned device.
    fn shared_d3d11_device(&self) -> Option<Result<(ID3D11Device, ID3D11DeviceContext), String>> {
        None
    }

    /// Returns the shared lock-free [`RenderRuntimeSignals`] bus so Stage Manager publishes
    /// `AnimationSlot::Stage` and reads `is_low_cost_igpu()` for VRAM shrink tuning.
    fn render_runtime_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
        None
    }

    /// Returns the current shell overlay avoidance anchors (Dock/MenuBar/Island/Popover/Widgets)
    /// when available on startup or topology sync.
    fn shell_overlay_avoidance(&self) -> Option<StageOverlayAvoidanceSnapshot> {
        None
    }

    /// Returns whether the host currently forces Reduce Motion.
    fn is_reduce_motion_enabled(&self) -> bool {
        false
    }

    /// Invoked whenever [`StageManagerConfig`] changes (enable/disable, sidebar toggles, presets)
    /// so the host can refresh Control Center, Settings, and Dock minimized-tile strips.
    fn on_config_changed(&self, cfg: &StageManagerConfig) {
        let _ = cfg;
    }

    /// Invoked after Stage Manager reveals the desktop so the host can sync Desktop Widgets or
    /// other wallpaper-adjacent surfaces.
    fn on_desktop_revealed(&self) {}

    /// Invoked when `T4` detects D3D11 device removal/TDR and recovers, allowing the host to
    /// synchronize shared GPU caches or broadcast recovery across sibling optical pipelines.
    fn on_device_lost(&self) {}

    /// Optional hook invoked whenever Stage Manager claims ownership of a window minimize
    /// transition via [`nano_shell_api::MinimizeArbitrator`].
    fn on_minimize_claimed(&self, hwnd: isize, source: MinimizeSource) {
        let _ = (hwnd, source);
    }

    /// Captures a bounded RGBA8 thumbnail (`<= max_w x max_h`) of an already-minimized window via
    /// DWM thumbnail composition + one-shot WGC readback.
    fn capture_minimized_dwm_thumbnail_rgba(
        &self,
        hwnd: isize,
        max_w: u32,
        max_h: u32,
        timeout: Duration,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let _ = (hwnd, max_w, max_h, timeout);
        None
    }

    /// Submits a background MTA work item onto the host thread pool (defaults to spawning a
    /// short-lived OS worker thread when no host pool is injected).
    fn submit_background_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("stage-thumb-backfill".into())
            .spawn(task);
    }
}

/// Standalone [`StageManagerHostBridge`] adapter constructed from optional closures and signal
/// handles (used by [`super::service::StageManagerService::start`] and unit tests).
pub struct DefaultStageManagerHostBridge {
    own_hwnds: Vec<isize>,
    dock_icon_lookup: Option<DockIconLookupFn>,
    dismiss_popovers: Option<DismissPopoversFn>,
    render_signals: Option<Arc<RenderRuntimeSignals>>,
}

impl DefaultStageManagerHostBridge {
    /// Creates a new standalone host bridge.
    #[must_use]
    pub fn new(
        own_hwnds: Vec<isize>,
        dock_icon_lookup: Option<DockIconLookupFn>,
        dismiss_popovers: Option<DismissPopoversFn>,
    ) -> Self {
        Self {
            own_hwnds,
            dock_icon_lookup,
            dismiss_popovers,
            render_signals: None,
        }
    }

    /// Attaches a shared [`RenderRuntimeSignals`] instance for animation-slot and iGPU signaling.
    #[must_use]
    pub fn with_render_signals(mut self, signals: Arc<RenderRuntimeSignals>) -> Self {
        self.render_signals = Some(signals);
        self
    }
}

impl StageManagerHostBridge for DefaultStageManagerHostBridge {
    fn initial_own_hwnds(&self) -> Vec<isize> {
        self.own_hwnds.clone()
    }

    fn lookup_dock_icon_rgba(&self, hwnd: isize, app_key: &str) -> Option<(u32, u32, Vec<u8>)> {
        self.dock_icon_lookup
            .as_ref()
            .and_then(|lookup| lookup(hwnd, app_key))
    }

    fn dismiss_popovers(&self) {
        if let Some(cb) = &self.dismiss_popovers {
            cb();
        }
    }

    fn render_runtime_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
        self.render_signals.clone()
    }
}
