//! Feed connection changes through the existing notification history and DND policy.
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::os_services::wpn::{WpnEvent, WpnNotification};
use crate::popovers::{
    PopoverController, ToastBannerController, allocate_tray_balloon_id, handle_incoming_wpn_event,
};
use crate::state::ShellRuntime;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::PCWSTR;

#[derive(Default)]
pub(super) struct ConnectionAlerts {
    drives: Option<u32>,
    paired: Option<HashSet<String>>,
    watcher: Option<crate::os_services::bluetooth::BluetoothConnectionWatcher>,
}

fn new_drives(previous: &mut Option<u32>, current: u32) -> u32 {
    if current == 0 {
        // GetLogicalDrives returns zero on failure. Keep the previous baseline.
        return 0;
    }
    previous.replace(current).map_or(0, |old| current & !old)
}

fn collect_new_bluetooth_arrivals(
    paired_devices: &[crate::os_services::bluetooth::BluetoothDeviceEntry],
    previous: Option<&HashSet<String>>,
) -> (HashSet<String>, Vec<String>) {
    let mut connected = HashSet::new();
    let mut seen_names = HashSet::new();
    if let Some(old) = previous {
        for device in paired_devices.iter().filter(|d| d.connected) {
            let id = device.container_id.as_ref().unwrap_or(&device.id);
            if old.contains(id) {
                let norm = device.name.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    seen_names.insert(norm);
                }
            }
        }
    }
    let mut arrivals = Vec::new();
    for device in paired_devices.iter().filter(|d| d.connected) {
        let id = device.container_id.as_ref().unwrap_or(&device.id);
        if connected.insert(id.clone()) && previous.is_some_and(|old| !old.contains(id)) {
            let norm_name = device.name.trim().to_ascii_lowercase();
            if norm_name.is_empty() || seen_names.insert(norm_name) {
                arrivals.push(device.name.clone());
            }
        }
    }
    (connected, arrivals)
}

fn system_notification_sender(locale: shell_ui::UiLocale) -> &'static str {
    match locale {
        shell_ui::UiLocale::ZhCn => "系统通知",
        shell_ui::UiLocale::ZhTw | shell_ui::UiLocale::ZhHk => "系統通知",
        shell_ui::UiLocale::EnUs => "System Notification",
    }
}

impl ConnectionAlerts {
    pub(super) fn update(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        popovers: &Arc<Mutex<PopoverController>>,
        toast: Option<&Arc<Mutex<ToastBannerController>>>,
    ) {
        let (drives, bluetooth) = {
            let store = runtime
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prefs = &store.settings().preferences;
            (
                prefs.notifications && prefs.drive_alert,
                prefs.notifications && prefs.bluetooth_alert,
            )
        };
        let sender = system_notification_sender(runtime.locale());
        let send = |source: &str, title: &str, body: String| {
            let event = WpnNotification {
                id: allocate_tray_balloon_id(),
                aumid: source.into(),
                app_name: sender.into(),
                title: title.into(),
                body,
                arrival_time: shell_win32::current_windows_filetime(),
                ..Default::default()
            };
            handle_incoming_wpn_event(WpnEvent::Added(event), runtime, popovers, toast, true);
        };
        if drives {
            // SAFETY: reads the process drive mask, then checks only newly mapped roots.
            let mut added = new_drives(&mut self.drives, unsafe { GetLogicalDrives() });
            while added != 0 {
                let bit = added.trailing_zeros();
                added &= added - 1;
                let letter = char::from(b'A' + bit as u8);
                let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
                const DRIVE_REMOVABLE: u32 = 2;
                // SAFETY: root is a NUL-terminated UTF-16 drive root.
                if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } == DRIVE_REMOVABLE {
                    let title = if runtime.is_zh() {
                        "移动磁盘已连接"
                    } else {
                        "Drive connected"
                    };
                    let detail = format!("{letter}:");
                    if runtime.is_island_hud_active() {
                        let _ = runtime.push_island_hud(
                            crate::features::island_bridge::IslandHudKind::DriveInserted,
                            title.to_owned(),
                            detail.clone(),
                            None,
                        );
                    }
                    send("NanoDock.RemovableStorage", title, detail);
                }
            }
        } else {
            self.drives = None;
        }
        if !bluetooth {
            self.paired = None;
            self.watcher = None;
            return;
        }
        if self.watcher.is_none()
            && let Some(hub) = runtime.os_services_hub()
        {
            self.watcher = Some(
                crate::os_services::bluetooth::BluetoothConnectionWatcher::start(Arc::downgrade(
                    &hub,
                )),
            );
        }
        let devices = runtime
            .telemetry.last_bluetooth_devices
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if !devices.available {
            self.paired = None;
            return;
        }
        if let Some(previous) = &self.paired {
            let connected = devices.paired.iter().filter(|device| device.connected)
                .map(|device| device.container_id.as_ref().unwrap_or(&device.id));
            if connected.clone().all(|id| previous.contains(id))
                && previous.iter().all(|id| connected.clone().any(|current| current == id))
            {
                return;
            }
        }
        let (connected, arrivals) =
            collect_new_bluetooth_arrivals(&devices.paired, self.paired.as_ref());
        drop(devices);
        self.paired = Some(connected);
        for name in arrivals {
            let title = if runtime.is_zh() {
                "蓝牙设备已连接"
            } else {
                "Bluetooth device connected"
            };
            if runtime.is_island_hud_active() {
                let _ = runtime.push_island_hud(
                    crate::features::island_bridge::IslandHudKind::BluetoothBattery,
                    title.to_owned(),
                    name.clone(),
                    None,
                );
            }
            send("NanoDock.Bluetooth", title, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_alerts_only_report_new_connections_after_initial_scan() {
        let mut previous = None;
        assert_eq!(new_drives(&mut previous, 0b101), 0);
        assert_eq!(new_drives(&mut previous, 0), 0);
        assert_eq!(new_drives(&mut previous, 0b111), 0b010);
        assert_eq!(new_drives(&mut previous, 0b111), 0);
        assert_eq!(new_drives(&mut previous, 0b101), 0);
        assert_eq!(new_drives(&mut previous, 0b111), 0b010);
    }

    #[test]
    fn system_notification_sender_is_localized_not_nanodock() {
        assert_eq!(system_notification_sender(shell_ui::UiLocale::ZhCn), "系统通知");
        assert_eq!(system_notification_sender(shell_ui::UiLocale::ZhTw), "系統通知");
        assert_eq!(system_notification_sender(shell_ui::UiLocale::ZhHk), "系統通知");
        assert_eq!(
            system_notification_sender(shell_ui::UiLocale::EnUs),
            "System Notification"
        );
    }

    #[test]
    fn bluetooth_arrivals_deduplicate_simultaneous_and_staggered_endpoints_by_name() {
        use crate::os_services::bluetooth::BluetoothDeviceEntry;

        let mk = |id: &str, name: &str, connected: bool| BluetoothDeviceEntry {
            id: id.into(),
            name: name.into(),
            connected,
            container_id: None,
            battery_percent: None,
            class_of_device: 0,
        };

        // Initial scan establishes baseline without emitting toasts.
        let (baseline, init_arrivals) = collect_new_bluetooth_arrivals(
            &[mk("ep-a2dp", "Xiaomi Air 5", false)],
            None,
        );
        assert!(init_arrivals.is_empty());

        // Simultaneous A2DP + HFP endpoints sharing device name emit only ONE toast.
        let simultaneous = [
            mk("ep-a2dp", "Xiaomi Air 5", true),
            mk("ep-hfp", " xiaomi air 5 ", true),
            mk("mouse-1", "MX Master 3S", true),
        ];
        let (after_connect, arrivals) =
            collect_new_bluetooth_arrivals(&simultaneous, Some(&baseline));
        assert_eq!(arrivals, vec!["Xiaomi Air 5", "MX Master 3S"]);

        // Staggered third endpoint for the same already-connected headset emits 0 duplicates.
        let staggered = [
            mk("ep-a2dp", "Xiaomi Air 5", true),
            mk("ep-hfp", " xiaomi air 5 ", true),
            mk("ep-ble", "XIAOMI AIR 5", true),
            mk("mouse-1", "MX Master 3S", true),
        ];
        let (after_staggered, dup_arrivals) =
            collect_new_bluetooth_arrivals(&staggered, Some(&after_connect));
        assert!(dup_arrivals.is_empty());

        // Full disconnect followed by reconnect emits a single fresh toast again.
        let (after_disconnect, _) =
            collect_new_bluetooth_arrivals(&[mk("mouse-1", "MX Master 3S", true)], Some(&after_staggered));
        let (_, reconnect_arrivals) = collect_new_bluetooth_arrivals(
            &[
                mk("ep-a2dp", "Xiaomi Air 5", true),
                mk("ep-hfp", "Xiaomi Air 5", true),
                mk("mouse-1", "MX Master 3S", true),
            ],
            Some(&after_disconnect),
        );
        assert_eq!(reconnect_arrivals, vec!["Xiaomi Air 5"]);
    }
}
