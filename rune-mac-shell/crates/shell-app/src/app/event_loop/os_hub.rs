//! Event-driven [`crate::os_services::OsServicesHub`] bridge and per-subsystem dispatchers.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::os_services::{
    AudioVolumeEvent, MediaPlaybackSnapshot, NetworkStatusSnapshot, OsServiceEvent, OsServicesHub,
    PowerStatusSnapshot, SystemNotificationsSnapshot, WifiAcmEvent,
    filter_dismissed_notifications,
};
use crate::popovers::{PopoverController, VolumeHudController};
use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

use super::super::bootstrap::{
    enqueue_volume_hud_show, push_control_center_update_if_open,
    push_notification_center_update_if_open,
};

type SeenImNotifsMap = HashMap<u32, (i64, String, String)>;

/// Starts the event-driven [`OsServicesHub`] (0 Hz idle polling for Audio, Output Devices, Power,
/// Network + Wi-Fi ACM, Bluetooth/Wi-Fi Radios, GSMTC Media, Night Light, Energy Saver, Hotspot,
/// Personalize, and UWP discovery).
pub(crate) fn start_os_services_hub(
    runtime: Arc<ShellRuntime>,
    volume_hud: Arc<Mutex<VolumeHudController>>,
    popovers: Arc<Mutex<PopoverController>>,
) -> Arc<OsServicesHub> {
    let rt = Arc::clone(&runtime);
    let hud = Arc::clone(&volume_hud);
    let pop = Arc::clone(&popovers);
    let enabled = {
        let store = runtime.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let prefs = &store.settings().preferences;
        prefs.media || (prefs.island.enabled && prefs.island.show_media_lyrics)
    };
    let seen_im_notif_ids: Arc<Mutex<Option<SeenImNotifsMap>>> = Arc::new(Mutex::new(None));
    let hub = Arc::new(OsServicesHub::start_with_media(
        Arc::new(move |event| dispatch_os_service_event(event, &rt, &hud, &pop, &seen_im_notif_ids)),
        enabled,
    ));
    runtime.set_os_services_hub(Some(Arc::clone(&hub)));
    let weak_runtime = Arc::downgrade(&runtime);
    let weak_pop = Arc::downgrade(&popovers);
    crate::app::core_hooks::set_refresh_service_panels(Arc::new(move || {
        if let (Some(rt), Some(pop)) = (weak_runtime.upgrade(), weak_pop.upgrade()) {
            push_control_center_update_if_open(&rt, &pop);
            push_notification_center_update_if_open(&rt, &pop);
        }
    }));
    // A settings change can race the asynchronous startup of the other watchers.
    let current = {
        let store = runtime.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let prefs = &store.settings().preferences;
        prefs.media || (prefs.island.enabled && prefs.island.show_media_lyrics)
    };
    hub.set_media_collection(current);
    seed_initial_os_hub_snapshot(&runtime, &hub);
    runtime.sync_menubar_network_icon();
    hub.refresh_uwp_apps_async();
    hub
}

fn seed_initial_os_hub_snapshot(runtime: &ShellRuntime, hub: &OsServicesHub) {
    let initial_snap = hub.snapshot();
    sync_bt_devices_to_island(runtime, &initial_snap.bluetooth_devices);
    *runtime
        .telemetry.last_network_status
        .write()
        .unwrap_or_else(|e| e.into_inner()) = initial_snap.network.clone();
    *runtime
        .telemetry.last_ethernet_status
        .write()
        .unwrap_or_else(|e| e.into_inner()) = initial_snap.ethernet.clone();
    *runtime
        .telemetry.last_bluetooth_status
        .write()
        .unwrap_or_else(|e| e.into_inner()) = initial_snap.bluetooth.clone();
    *runtime
        .telemetry.last_bluetooth_devices
        .write()
        .unwrap_or_else(|e| e.into_inner()) = initial_snap.bluetooth_devices.clone();
    runtime.telemetry.last_wifi_radio_on.store(
        initial_snap.network.wifi_radio_on || initial_snap.network.wifi_connected,
        Ordering::Release,
    );
}

fn dispatch_os_service_event(
    event: OsServiceEvent,
    rt: &Arc<ShellRuntime>,
    hud: &Arc<Mutex<VolumeHudController>>,
    pop: &Arc<Mutex<PopoverController>>,
    seen_im_notif_ids: &Arc<Mutex<Option<SeenImNotifsMap>>>,
) {
    match event {
        OsServiceEvent::AudioChanged(evt) => handle_audio_changed(evt, rt, hud, pop),
        OsServiceEvent::AudioOutputsChanged(devices) => {
            *rt.telemetry.last_audio_outputs
                .write()
                .unwrap_or_else(|e| e.into_inner()) = devices;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::PowerChanged(pwr) => handle_power_changed(pwr, rt, pop),
        OsServiceEvent::NetworkChanged(net) => handle_network_changed(net, rt, pop),
        OsServiceEvent::EthernetChanged(eth) => {
            *rt.telemetry.last_ethernet_status
                .write()
                .unwrap_or_else(|e| e.into_inner()) = eth;
            rt.sync_menubar_network_icon();
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::WifiNetworksChanged(nets) => {
            rt.telemetry.cc_wifi_scanning.store(false, Ordering::Release);
            *rt.telemetry.last_wifi_networks
                .write()
                .unwrap_or_else(|e| e.into_inner()) = nets;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::WifiAcmNotification(acm) => handle_wifi_acm_notification(acm, rt, pop),
        OsServiceEvent::BluetoothChanged(bt) => {
            *rt.telemetry.last_bluetooth_status
                .write()
                .unwrap_or_else(|e| e.into_inner()) = bt;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::BluetoothDevicesChanged(snap) => {
            sync_bt_devices_to_island(rt, &snap);
            *rt.telemetry.last_bluetooth_devices
                .write()
                .unwrap_or_else(|e| e.into_inner()) = snap;
            rt.telemetry.cc_bt_connecting_ids
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::BluetoothNearbyChanged(devs) => {
            *rt.telemetry.last_bluetooth_nearby
                .write()
                .unwrap_or_else(|e| e.into_inner()) = devs;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::MediaChanged(media) => handle_media_changed(media, rt, pop),
        OsServiceEvent::PersonalizeChanged(p) => rt.apply_personalize_snapshot(p),
        OsServiceEvent::NightLightChanged(nl) => {
            *rt.telemetry.last_night_light
                .write()
                .unwrap_or_else(|e| e.into_inner()) = nl;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::EnergySaverChanged(es) => {
            *rt.telemetry.last_energy_saver
                .write()
                .unwrap_or_else(|e| e.into_inner()) = es;
            push_control_center_update_if_open(rt, pop);
        }
        OsServiceEvent::HotspotChanged(hs) => {
            *rt.telemetry.last_hotspot
                .write()
                .unwrap_or_else(|e| e.into_inner()) = hs;
        }
        OsServiceEvent::NotificationsChanged(notifs) => {
            handle_notifications_changed(notifs, rt, pop, seen_im_notif_ids);
        }
        OsServiceEvent::UwpAppsDiscovered(apps) => {
            let changed = {
                let prev = rt.discovered_uwp_apps_snapshot();
                prev.len() != apps.len()
                    || prev.iter().zip(apps.iter()).any(|(a, b)| {
                        !a.aumid.eq_ignore_ascii_case(&b.aumid) || a.display_name != b.display_name
                    })
            };
            rt.set_discovered_uwp_apps(apps);
            if rt.is_apps_launcher_open() {
                rt.refresh_apps_launcher();
            }
            if changed {
                rt.rebuild_and_push_dock_items();
            }
        }
    }
}

fn handle_audio_changed(
    evt: AudioVolumeEvent,
    rt: &Arc<ShellRuntime>,
    hud: &Arc<Mutex<VolumeHudController>>,
    pop: &Arc<Mutex<PopoverController>>,
) {
    let prev_audio = {
        let guard = rt
            .telemetry.last_system_status
            .read()
            .unwrap_or_else(|e| e.into_inner());
        (guard.volume_percent, guard.is_muted)
    };
    if !rt.accept_polled_system_volume(evt.volume_percent, evt.muted) {
        return;
    }
    let changed = prev_audio.0 != Some(evt.volume_percent) || prev_audio.1 != evt.muted;
    if prev_audio.0.is_some() && changed && !rt.is_control_center_open() {
        let handled_by_island = if rt.is_island_hud_active() {
            let hud_act = crate::features::island_bridge::format_volume_hud_payload(
                evt.volume_percent,
                evt.muted,
                rt.locale(),
            );
            rt.push_island_hud(hud_act.kind, hud_act.title, hud_act.detail, hud_act.level_01)
        } else {
            false
        };
        if !handled_by_island {
            enqueue_volume_hud_show(rt, hud, evt.volume_percent, evt.muted);
        }
    }
    if changed || prev_audio.0.is_none() {
        let vol = evt.volume_percent;
        let muted = evt.muted;
        rt.push_island_media_volume(f32::from(vol.min(100)) / 100.0, muted);
        rt.broadcast_to_all_menubars_if(move |state| {
            let _stage = enter_ui_stage(UiStage::StatusApply);
            if state.volume_percent != vol || state.is_muted != muted {
                state.volume_percent = vol;
                state.is_muted = muted;
                true
            } else {
                false
            }
        });
        rt.wake_all_menubar_surfaces();
        push_control_center_update_if_open(rt, pop);
    }
}

fn handle_power_changed(
    pwr: PowerStatusSnapshot,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
) {
    let battery_pct = if pwr.has_battery {
        pwr.battery_percent
    } else {
        None
    };
    // Plugged in counts as "on power" for the glyph: a full battery on AC reports
    // `BatteryStatus::Idle`, yet macOS keeps the green fill + lightning bolt.
    let charging = pwr.has_battery && pwr.power_plugged_or_charging;
    {
        let mut guard = rt
            .telemetry.last_system_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        guard.has_battery = pwr.has_battery;
        guard.battery_percent = battery_pct;
        guard.is_charging = charging;
    }
    rt.broadcast_to_all_menubars_if(move |state| {
        let _stage = enter_ui_stage(UiStage::StatusApply);
        if state.battery_percent != battery_pct || state.is_charging != charging {
            state.battery_percent = battery_pct;
            state.is_charging = charging;
            true
        } else {
            false
        }
    });
    rt.wake_all_menubar_surfaces();
    if rt.is_battery_popover_open() {
        crate::popovers::kickoff_battery_popover_refresh(rt, pop);
    }
}

fn handle_network_changed(
    net: NetworkStatusSnapshot,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
) {
    let wifi_radio_on = net.wifi_radio_on || net.wifi_connected;
    rt.telemetry.last_wifi_radio_on.store(wifi_radio_on, Ordering::Release);
    {
        let mut guard = rt
            .telemetry.last_network_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = net.clone();
    }
    {
        let mut legacy = rt
            .telemetry.last_wifi_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        legacy.connected = net.wifi_connected;
        legacy.has_adapter = net.has_wifi_adapter || wifi_radio_on;
        legacy.radio_on = wifi_radio_on;
        legacy.ssid = if net.wifi_connected {
            net.ssid.unwrap_or_default()
        } else {
            String::new()
        };
        legacy.signal_percent = net.signal_quality.unwrap_or_else(|| {
            net.signal_bars
                .map(|b| b.saturating_mul(33).min(100))
                .unwrap_or(0)
        });
    }
    rt.sync_menubar_network_icon();
    push_control_center_update_if_open(rt, pop);
}

fn handle_wifi_acm_notification(
    acm: WifiAcmEvent,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
) {
    match acm {
        WifiAcmEvent::ConnectionSucceeded { .. } => {
            *rt.telemetry.cc_wifi_connecting_ssid
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
            *rt.telemetry.cc_wifi_status_error
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
            push_control_center_update_if_open(rt, pop);
        }
        WifiAcmEvent::ConnectionFailed {
            profile_name,
            message,
            deleted_new_profile,
            ..
        } => {
            shell_win32::log_warn(format!(
                "wifi connection failed profile='{profile_name}' deleted_profile={deleted_new_profile}: {message}"
            ));
            *rt.telemetry.cc_wifi_connecting_ssid
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
            let err_msg = rt
                .locale()
                .format_wifi_join_error(&profile_name, &message, deleted_new_profile);
            *rt.telemetry.cc_wifi_status_error
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(err_msg);
            push_control_center_update_if_open(rt, pop);
        }
        _ => {}
    }
}

fn handle_media_changed(
    media: MediaPlaybackSnapshot,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
) {
    let (media_enabled, island_media_enabled) = {
        let store = rt.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let prefs = &store.settings().preferences;
        (prefs.media, prefs.island.enabled && prefs.island.show_media_lyrics)
    };
    if !media_enabled && !island_media_enabled {
        return;
    }
    if island_media_enabled {
        rt.push_island_media_snapshot(media.clone());
    }
    {
        let mut guard = rt
            .telemetry.last_media_playback
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = media.clone();
    }
    if !media_enabled {
        return;
    }
    {
        let mut legacy = rt
            .telemetry.last_media_status
            .write()
            .unwrap_or_else(|e| e.into_inner());
        legacy.has_session = media.active;
        legacy.title = media.title;
        legacy.artist = media.artist;
        legacy.is_playing = media.is_playing;
        legacy.can_prev = media.can_prev;
        legacy.can_next = media.can_next;
    }
    push_control_center_update_if_open(rt, pop);
}

fn handle_notifications_changed(
    mut notifs: SystemNotificationsSnapshot,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    seen_im_notif_ids: &Arc<Mutex<Option<SeenImNotifsMap>>>,
) {
    let island_im_enabled = {
        let store = rt.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let prefs = &store.settings().preferences;
        notifs
            .items
            .retain(|n| prefs.allows_notification(&n.app_id, &n.app_name));
        prefs.island.enabled && prefs.island.enable_messages
    };
    filter_dismissed_notifications(&mut notifs.items);
    let badge_items = notifs.items.clone();
    {
        let mut guard = rt
            .telemetry.last_notifications
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *guard = notifs;
    }
    let (newly_arrived_indices, is_initial_seed): (Vec<usize>, bool) = {
        let mut seen_guard = seen_im_notif_ids.lock().unwrap_or_else(|e| e.into_inner());
        let current_sigs: HashMap<u32, (i64, String, String)> = badge_items
            .iter()
            .map(|item| {
                (
                    item.id,
                    (
                        item.creation_filetime,
                        item.title.clone(),
                        item.body.clone(),
                    ),
                )
            })
            .collect();
        let (indices, initial) = if let Some(prev_sigs) = seen_guard.as_ref() {
            if island_im_enabled {
                (
                    badge_items
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, item)| {
                            let is_new_or_updated = match prev_sigs.get(&item.id) {
                                None => true,
                                Some((prev_ft, prev_t, prev_b)) => {
                                    *prev_ft != item.creation_filetime
                                        || prev_t != &item.title
                                        || prev_b != &item.body
                                }
                            };
                            is_new_or_updated.then_some(idx)
                        })
                        .collect(),
                    false,
                )
            } else {
                (Vec::new(), false)
            }
        } else if island_im_enabled {
            // Seed existing unread IM notifications silently without replaying startup banners.
            ((0..badge_items.len()).collect(), true)
        } else {
            (Vec::new(), true)
        };
        *seen_guard = Some(current_sigs);
        (indices, initial)
    };
    for idx in newly_arrived_indices {
        let item = &badge_items[idx];
        rt.ingest_island_im_notification_ex(
            &item.app_id,
            &item.app_name,
            &item.title,
            &item.body,
            !is_initial_seed,
        );
    }
    rt.sync_dock_badges_from_notifications(&badge_items);
    push_notification_center_update_if_open(rt, pop);
}

fn sync_bt_devices_to_island(
    rt: &ShellRuntime,
    snap: &crate::os_services::BluetoothDevicesSnapshot,
) {
    let raw: Vec<shell_island_sense::RawWirelessDevice> = snap
        .paired
        .iter()
        .map(|d| shell_island_sense::RawWirelessDevice {
            device_id: d.id.clone(),
            name: d.name.clone(),
            class_of_device: d.class_of_device,
            connected: d.connected,
            battery_percent: d.battery_percent,
            transport_hint: Some(shell_island_core::WirelessTransport::Bluetooth),
        })
        .collect();
    rt.sync_island_wireless_devices(raw);
}
