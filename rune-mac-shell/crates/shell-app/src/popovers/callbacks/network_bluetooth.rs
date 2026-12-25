//! Control Center independent Wired, Wi-Fi, Bluetooth, sheet-change, and settings dispatch.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;

use nano_i18n::AppUserError;
use shell_ui::{ControlCenterSheetKind, NetworkMenuTab, PopoverAction, PopoverContent};
use shell_win32::{DragTarget, MenuSessionEvent, copy_text_to_clipboard, open_settings_uri};

use crate::state::ShellRuntime;

use super::super::control_center::build_control_center_state;
use super::super::controller::PopoverController;

fn handle_wired_toggle(if_index: u32, enable: bool, runtime: &Arc<ShellRuntime>) {
    let Some(hub) = runtime.os_services_hub() else {
        return;
    };
    let rt_done = Arc::clone(runtime);
    hub.set_ethernet_adapter_enabled_async(if_index, enable, move |res| match res {
        crate::os_services::EthernetToggleResult::Success(snap) => {
            {
                let mut guard = rt_done
                    .telemetry
                    .last_ethernet_status
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                *guard = snap;
            }
            rt_done.sync_menubar_network_icon();
            *rt_done
                .telemetry
                .cc_wired_permission_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
            let next_cc = build_control_center_state(&rt_done);
            rt_done.windows.popover_handle.update(move |state, _| {
                state.update_control_center(next_cc.clone());
                state.update_network_menu(next_cc);
            });
        }
        crate::os_services::EthernetToggleResult::PermissionDenied
        | crate::os_services::EthernetToggleResult::Failed(_) => {
            let hint = rt_done.locale().strings().cc_wired_admin_hint.to_string();
            *rt_done
                .telemetry
                .cc_wired_permission_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(hint);
            let next_cc = build_control_center_state(&rt_done);
            rt_done.windows.popover_handle.update(move |state, tx| {
                if matches!(state.content, PopoverContent::NetworkMenu(_)) {
                    state.update_network_menu(next_cc);
                    state.switch_cc_network_sheet(ControlCenterSheetKind::Wired);
                } else {
                    state.update_control_center(next_cc);
                    state.open_cc_floating_sheet(ControlCenterSheetKind::Wired, Some(tx));
                }
            });
        }
    });
}

fn handle_wifi_connect_saved(ssid: String, guid: u128, runtime: &Arc<ShellRuntime>) {
    *runtime
        .telemetry
        .cc_wifi_connecting_ssid
        .write()
        .unwrap_or_else(|e| e.into_inner()) = Some(ssid.clone());
    *runtime
        .telemetry
        .cc_wifi_status_error
        .write()
        .unwrap_or_else(|e| e.into_inner()) = None;
    let Some(hub) = runtime.os_services_hub() else {
        return;
    };
    let rt_done = Arc::clone(runtime);
    let adapter_guid = (guid != 0).then_some(guid);
    hub.connect_wifi_saved_async(ssid, adapter_guid, move |res| {
        *rt_done
            .telemetry
            .cc_wifi_connecting_ssid
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        if let Err(err) = res {
            *rt_done
                .telemetry
                .cc_wifi_status_error
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(err);
        }
        let next_cc = build_control_center_state(&rt_done);
        rt_done.windows.popover_handle.update(move |state, _| {
            state.update_control_center(next_cc.clone());
            state.update_network_menu(next_cc);
        });
    });
}

fn handle_wifi_connect_password(
    ssid: String,
    mut key_bytes: Vec<u8>,
    sec_tag: String,
    cipher_tag: String,
    guid: u128,
    runtime: &Arc<ShellRuntime>,
) {
    *runtime
        .telemetry
        .cc_wifi_connecting_ssid
        .write()
        .unwrap_or_else(|e| e.into_inner()) = Some(ssid.clone());
    *runtime
        .telemetry
        .cc_wifi_status_error
        .write()
        .unwrap_or_else(|e| e.into_inner()) = None;
    let tkip = cipher_tag.eq_ignore_ascii_case("TKIP");
    let security = match sec_tag.as_str() {
        "WPA3" => crate::os_services::WifiSecurity::Wpa3,
        "WPA" => crate::os_services::WifiSecurity::Wpa { tkip },
        "Open" => crate::os_services::WifiSecurity::Open,
        "WEP" => crate::os_services::WifiSecurity::Wep { shared: false },
        _ => crate::os_services::WifiSecurity::Wpa2 { tkip },
    };
    let raw_ssid = runtime
        .telemetry
        .last_wifi_networks
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|n| n.ssid == ssid)
        .map(|n| n.raw_ssid.clone())
        .unwrap_or_else(|| ssid.as_bytes().to_vec());
    if let Some(hub) = runtime.os_services_hub() {
        let rt_done = Arc::clone(runtime);
        let adapter_guid = (guid != 0).then_some(guid);
        hub.connect_wifi_personal_async(
            ssid,
            raw_ssid,
            security,
            key_bytes,
            adapter_guid,
            move |res| {
                *rt_done
                    .telemetry
                    .cc_wifi_connecting_ssid
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = None;
                if let Err(err) = res {
                    *rt_done
                        .telemetry
                        .cc_wifi_status_error
                        .write()
                        .unwrap_or_else(|e| e.into_inner()) = Some(err);
                }
                let next_cc = build_control_center_state(&rt_done);
                rt_done.windows.popover_handle.update(move |state, _| {
                    state.update_control_center(next_cc.clone());
                    state.update_network_menu(next_cc);
                });
            },
        );
    } else {
        key_bytes.fill(0);
    }
}

fn handle_bt_toggle_device(
    device_id: String,
    container_id: Option<String>,
    currently_connected: bool,
    runtime: &Arc<ShellRuntime>,
) {
    runtime
        .telemetry
        .cc_bt_connecting_ids
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(device_id.clone());
    let Some(hub) = runtime.os_services_hub() else {
        return;
    };
    let rt_done = Arc::clone(runtime);
    let id_done = device_id.clone();
    let target_connect = !currently_connected;
    hub.toggle_bluetooth_audio_async(device_id, container_id, target_connect, move |res| {
        rt_done
            .telemetry
            .cc_bt_connecting_ids
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id_done);
        if res.is_err() {
            let hint = if target_connect {
                AppUserError::BluetoothAudioConnectUnsupported
            } else {
                AppUserError::BluetoothAudioDisconnectUnsupported
            }
            .localize(rt_done.locale());
            *rt_done
                .telemetry
                .cc_bt_status_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(hint);
        } else {
            *rt_done
                .telemetry
                .cc_bt_status_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        if let Some(h) = rt_done.os_services_hub() {
            h.refresh_bluetooth_devices_async();
        }
        let next_cc = build_control_center_state(&rt_done);
        rt_done.windows.popover_handle.update(move |state, _| {
            state.update_control_center(next_cc);
        });
    });
}

fn handle_bt_pair_device(device_id: String, runtime: &Arc<ShellRuntime>) {
    runtime
        .telemetry
        .cc_bt_connecting_ids
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(device_id.clone());
    let Some(hub) = runtime.os_services_hub() else {
        return;
    };
    let rt_done = Arc::clone(runtime);
    let id_done = device_id.clone();
    hub.pair_bluetooth_device_async(device_id, None, move |outcome| {
        rt_done
            .telemetry
            .cc_bt_connecting_ids
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id_done);
        if !outcome.paired {
            let msg = outcome.localized_message(rt_done.locale());
            *rt_done
                .telemetry
                .cc_bt_status_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = (!msg.trim().is_empty()).then_some(msg);
        } else {
            *rt_done
                .telemetry
                .cc_bt_status_hint
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        let next_cc = build_control_center_state(&rt_done);
        rt_done.windows.popover_handle.update(move |state, _| {
            state.update_control_center(next_cc);
        });
    });
}

fn handle_cc_sheet_changed(
    sheet: Option<ControlCenterSheetKind>,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    runtime.set_cc_floating_sheet_open(sheet.is_some());
    if sheet.is_none() {
        if runtime.menu_session_active_drag() == Some(DragTarget::VolumeSlider) {
            let _ = runtime.handle_menu_session(MenuSessionEvent::EndDrag);
        }
        if let Ok(mut ctrl) = popovers.try_lock() {
            ctrl.resume_dismiss_guard_after_sheet(runtime, popovers);
        }
    }
    if let Some(next_tab) = match sheet {
        Some(ControlCenterSheetKind::Wifi) => Some(NetworkMenuTab::Wifi),
        Some(ControlCenterSheetKind::Wired) => Some(NetworkMenuTab::Wired),
        _ => None,
    } && let Ok(mut ctrl) = popovers.try_lock()
        && let Some(PopoverContent::NetworkMenu(ref mut nm)) = ctrl.active_content
    {
        nm.active_tab = next_tab;
    }
    let Some(hub) = runtime.os_services_hub() else {
        return;
    };
    match sheet {
        Some(ControlCenterSheetKind::Wired) => {
            hub.stop_bluetooth_nearby_scan();
            runtime
                .telemetry
                .cc_bt_scanning_nearby
                .store(false, Ordering::Release);
            hub.refresh_ethernet_async();
        }
        Some(ControlCenterSheetKind::Wifi) => {
            hub.stop_bluetooth_nearby_scan();
            runtime
                .telemetry
                .cc_bt_scanning_nearby
                .store(false, Ordering::Release);
            runtime
                .telemetry
                .cc_wifi_scanning
                .store(true, Ordering::Release);
            let next_cc = build_control_center_state(runtime);
            runtime.windows.popover_handle.update(move |state, _| {
                state.update_control_center(next_cc.clone());
                state.update_network_menu(next_cc);
            });
            hub.open_wifi_sheet_scan_async();
        }
        Some(ControlCenterSheetKind::Bluetooth) => {
            runtime
                .telemetry
                .cc_bt_scanning_nearby
                .store(true, Ordering::Release);
            let next_cc = build_control_center_state(runtime);
            runtime.windows.popover_handle.update(move |state, _| {
                state.update_control_center(next_cc);
            });
            hub.refresh_bluetooth_devices_async();
            hub.start_bluetooth_nearby_scan();
        }
        Some(ControlCenterSheetKind::Sound)
        | Some(ControlCenterSheetKind::StageManager)
        | Some(ControlCenterSheetKind::Screenshot)
        | None => {
            hub.stop_bluetooth_nearby_scan();
            runtime.clear_cc_transient_sheet_state();
        }
    }
}

fn open_sheet_settings_uri(
    uri: &'static str,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    if let Ok(mut ctrl) = popovers.lock() {
        ctrl.close(runtime);
    }
    thread::spawn(move || {
        if let Err(err) = open_settings_uri(uri) {
            eprintln!("[shell-app] open {uri} failed: {err}");
        }
    });
}

pub(super) fn handle_network_bluetooth_action(
    action: PopoverAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) -> Result<(), PopoverAction> {
    match action {
        PopoverAction::ToggleWired {
            interface_index,
            enable,
        } => handle_wired_toggle(interface_index, enable, runtime),
        PopoverAction::CopyIp(ip) => {
            if let Err(err) = copy_text_to_clipboard(&ip) {
                eprintln!("[shell-app] copy_text_to_clipboard failed: {err}");
            }
        }
        PopoverAction::ToggleWifi => {
            let next = !runtime.telemetry.last_wifi_radio_on.load(Ordering::Acquire);
            runtime.set_wifi_radio_enabled(next);
        }
        PopoverAction::WifiConnectSaved {
            ssid,
            interface_guid_u128,
        } => handle_wifi_connect_saved(ssid, interface_guid_u128, runtime),
        PopoverAction::WifiConnectPassword {
            ssid,
            password_bytes,
            security_tag,
            cipher_tag,
            interface_guid_u128,
        } => handle_wifi_connect_password(
            ssid,
            password_bytes,
            security_tag,
            cipher_tag,
            interface_guid_u128,
            runtime,
        ),
        PopoverAction::WifiDisconnect => {
            if let Some(hub) = runtime.os_services_hub() {
                hub.disconnect_wifi_async();
            }
        }
        PopoverAction::WifiPasswordFocusChanged(wants_focus) => {
            if let Ok(ctrl) = popovers.lock() {
                ctrl.set_keyboard_focusable(wants_focus);
            }
        }
        PopoverAction::ToggleBluetooth => {
            let next = {
                let bt = runtime
                    .telemetry
                    .last_bluetooth_status
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                !bt.enabled
            };
            runtime.set_bluetooth_radio_enabled(next);
        }
        PopoverAction::BluetoothToggleDevice {
            device_id,
            container_id,
            currently_connected,
        } => handle_bt_toggle_device(device_id, container_id, currently_connected, runtime),
        PopoverAction::BluetoothPairDevice(device_id) => handle_bt_pair_device(device_id, runtime),
        PopoverAction::ControlCenterSheetChanged(sheet) => {
            handle_cc_sheet_changed(sheet, runtime, popovers);
        }
        PopoverAction::OpenEthernetSettings => {
            open_sheet_settings_uri("ms-settings:network-ethernet", runtime, popovers);
        }
        PopoverAction::OpenWifiSettings => {
            open_sheet_settings_uri("ms-settings:network-wifi", runtime, popovers);
        }
        PopoverAction::OpenBluetoothSettings => {
            open_sheet_settings_uri("ms-settings:bluetooth", runtime, popovers);
        }
        PopoverAction::OpenSoundSettings => {
            open_sheet_settings_uri("ms-settings:sound", runtime, popovers);
        }
        other => return Err(other),
    }
    Ok(())
}
