//! Popover/Control Center/Notification Center/Apps Launcher/Window Fan overlay state,
//! hover machines, tooltip release scheduling, and notification-to-app activation matching.

mod apps_launcher;
mod notification_match;
mod notifications;
mod popover_flags;
mod tray_overflow;
mod window_fan;

#[allow(unused_imports)]
pub(crate) use apps_launcher::{
    APPS_LAUNCHER_IDLE_RETAIN_ICONS, bump_launchpad_layout_cache_epoch,
    launchpad_layout_cache_epoch,
};
#[cfg(test)]
pub(super) use notification_match::{
    NotificationActivatePlan, match_dock_entry_for_notification, plan_notification_activation,
};
pub use tray_overflow::{
    TRAY_OVERFLOW_OPEN_DWELL_MS, TRAY_OVERFLOW_SEAM_GRACE_MS, TrayCollectionSlotSnapshot,
    TrayOverflowAction, TrayOverflowCorridorGeometry, TrayOverflowHoverMachine,
    TrayOverflowTickInput,
};
pub use window_fan::{
    WINDOW_FAN_SEAM_GRACE_MS, WindowFanAction, WindowFanCorridorGeometry, WindowFanHoverMachine,
    WindowFanHoveredSlot, WindowFanTickInput,
};
