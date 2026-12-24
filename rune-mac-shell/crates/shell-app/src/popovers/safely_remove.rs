//! NanoDock Safely Remove Hardware popover controller & async Win32 PnP eject orchestration.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use shell_compositor::PopoverAnchor;
use shell_ui::{
    MENUBAR_HEIGHT_DIP, PopoverContent, SAFELY_REMOVE_POPOVER_WIDTH_DIP, SafelyRemoveAction,
    SafelyRemoveDeviceItem, SafelyRemoveDeviceKind, SafelyRemoveFeedback, SafelyRemoveState,
    SafelyRemoveVolumeItem, UiLocale,
};
use shell_win32::{
    EjectDeviceOutcome, RemovableDeviceInfo, RemovableDeviceKind, eject_removable_device,
    enumerate_removable_devices, open_devices_and_printers, open_path_safely,
};

use crate::state::ShellRuntime;

use super::controller::{ActivePopoverSource, PopoverController, PopoverMonitorContext};

static SAFELY_REMOVE_REQ_GEN: AtomicU64 = AtomicU64::new(0);

fn map_device_kind(kind: RemovableDeviceKind) -> SafelyRemoveDeviceKind {
    match kind {
        RemovableDeviceKind::UsbDrive => SafelyRemoveDeviceKind::UsbDrive,
        RemovableDeviceKind::OpticalDrive => SafelyRemoveDeviceKind::OpticalDrive,
        RemovableDeviceKind::ExternalDisk => SafelyRemoveDeviceKind::ExternalDisk,
        RemovableDeviceKind::UsbDevice => SafelyRemoveDeviceKind::UsbDevice,
    }
}

fn map_devices(raw: Vec<RemovableDeviceInfo>) -> Vec<SafelyRemoveDeviceItem> {
    raw.into_iter()
        .map(|d| SafelyRemoveDeviceItem {
            device_instance_id: d.device_instance_id,
            name: d.name,
            kind: map_device_kind(d.kind),
            volumes: d
                .volumes
                .into_iter()
                .map(|v| SafelyRemoveVolumeItem {
                    drive_letter: v.drive_letter,
                    root_path: v.root_path,
                    label: v.label,
                    is_optical: v.is_optical,
                })
                .collect(),
            ejecting: false,
        })
        .collect()
}

fn localized_feedback(locale: UiLocale, zh_cn: &str, zh_tw: &str, en: &str) -> String {
    match locale {
        UiLocale::ZhCn => zh_cn.to_string(),
        UiLocale::ZhTw | UiLocale::ZhHk => zh_tw.to_string(),
        UiLocale::EnUs => en.to_string(),
    }
}

/// Opens or toggles the NanoDock-styled Safely Remove Hardware popover anchored directly beneath
/// the clicked MenuBar tray icon (`icon_center_x_dip`).
pub fn open_or_toggle_safely_remove_popover(
    icon_center_x_dip: f32,
    monitor_ctx: PopoverMonitorContext,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    let anchor = PopoverAnchor::BelowMenuBar {
        anchor_x_dip: (icon_center_x_dip - SAFELY_REMOVE_POPOVER_WIDTH_DIP * 0.5).max(6.0),
        menubar_height_dip: MENUBAR_HEIGHT_DIP,
    };
    let locale = runtime.locale();

    if let Ok(mut ctrl) = popovers.lock() {
        if ctrl.active_source == Some(ActivePopoverSource::TraySafelyRemove) {
            ctrl.close(runtime);
            return;
        }
        let initial = PopoverContent::SafelyRemove(SafelyRemoveState {
            locale,
            loading: true,
            devices: Vec::new(),
            feedback: None,
        });
        ctrl.show_content_on_monitor(
            ActivePopoverSource::TraySafelyRemove,
            anchor,
            Some(monitor_ctx),
            initial,
            true,
            true,
            runtime,
            popovers,
        );
    }

    kickoff_safely_remove_scan(None, runtime, popovers);
}

/// Refreshes the open Safely Remove Hardware popover on a background MTA worker (zero UI stall).
pub fn kickoff_safely_remove_scan(
    feedback: Option<SafelyRemoveFeedback>,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    let req = SAFELY_REMOVE_REQ_GEN
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    let rt_bg = Arc::clone(runtime);
    let pop_bg = Arc::clone(popovers);
    crate::os_services::thread_pool::submit_mta(move || {
        let devices = map_devices(enumerate_removable_devices());
        let locale = rt_bg.locale();
        let content = PopoverContent::SafelyRemove(SafelyRemoveState {
            locale,
            loading: false,
            devices,
            feedback,
        });
        let rt_ui = Arc::clone(&rt_bg);
        let pop_ui = Arc::clone(&pop_bg);
        rt_bg.windows.menubar_handle.update_if(move |_, _| {
            if SAFELY_REMOVE_REQ_GEN.load(Ordering::Acquire) != req {
                return false;
            }
            if let Ok(mut ctrl) = pop_ui.lock()
                && ctrl.active_source == Some(ActivePopoverSource::TraySafelyRemove)
                && let Some(anchor) = ctrl.last_anchor()
            {
                let mon = ctrl.last_monitor_ctx();
                ctrl.show_content_on_monitor(
                    ActivePopoverSource::TraySafelyRemove,
                    anchor,
                    mon,
                    content,
                    false,
                    true,
                    &rt_ui,
                    &pop_ui,
                );
            }
            false
        });
    });
}

/// Dispatches an interactive click inside [`PopoverContent::SafelyRemove`].
pub fn handle_safely_remove_action(
    action: SafelyRemoveAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    match action {
        SafelyRemoveAction::Refresh => {
            runtime.windows.popover_handle.update(|st, _| {
                if let PopoverContent::SafelyRemove(sr) = &mut st.content {
                    sr.loading = true;
                    sr.feedback = None;
                }
            });
            kickoff_safely_remove_scan(None, runtime, popovers);
        }
        SafelyRemoveAction::OpenDevicesAndPrinters => {
            crate::os_services::thread_pool::submit_mta(move || {
                let _ = open_devices_and_printers();
            });
        }
        SafelyRemoveAction::OpenDrive(root_path) => {
            if let Ok(mut ctrl) = popovers.lock() {
                ctrl.close(runtime);
            }
            let trimmed = root_path.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            if runtime.should_route_dock_finder_to_files() {
                runtime.open_files(Some(PathBuf::from(trimmed)));
            } else {
                thread::spawn(move || {
                    if let Err(err) = open_path_safely(std::path::Path::new(&trimmed)) {
                        eprintln!("[shell-app] open_path_safely({trimmed}) failed: {err}");
                    }
                });
            }
        }
        SafelyRemoveAction::Eject(device_instance_id) => {
            let id_mark = device_instance_id.clone();
            runtime.windows.popover_handle.update(move |st, _| {
                if let PopoverContent::SafelyRemove(sr) = &mut st.content {
                    sr.feedback = None;
                    for dev in &mut sr.devices {
                        if dev.device_instance_id == id_mark {
                            dev.ejecting = true;
                        }
                    }
                }
            });
            let rt_bg = Arc::clone(runtime);
            let pop_bg = Arc::clone(popovers);
            crate::os_services::thread_pool::submit_mta(move || {
                let locale = rt_bg.locale();
                let feedback = match eject_removable_device(&device_instance_id) {
                    Ok(EjectDeviceOutcome::Ejected) => SafelyRemoveFeedback {
                        is_error: false,
                        message: localized_feedback(
                            locale,
                            "已安全移除，现在可以拔出设备",
                            "已安全移除，現在可以拔除裝置",
                            "Safe to remove hardware",
                        ),
                    },
                    Ok(EjectDeviceOutcome::Vetoed { reason }) => {
                        let base = localized_feedback(
                            locale,
                            "设备正在使用中，请关闭相关程序后重试",
                            "裝置正在使用中，請關閉相關程式後重試",
                            "Device is currently in use — close apps using it and retry",
                        );
                        let message = if reason.is_empty() {
                            base
                        } else {
                            format!("{base} ({reason})")
                        };
                        SafelyRemoveFeedback {
                            is_error: true,
                            message,
                        }
                    }
                    Err(_) => SafelyRemoveFeedback {
                        is_error: true,
                        message: localized_feedback(
                            locale,
                            "未能弹出设备，请稍后重试",
                            "無法退出裝置，請稍後重試",
                            "Could not eject device — please try again",
                        ),
                    },
                };
                kickoff_safely_remove_scan(Some(feedback), &rt_bg, &pop_bg);
            });
        }
    }
}
