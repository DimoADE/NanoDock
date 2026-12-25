//! Lightweight paired-Bluetooth connection watcher (`BluetoothConnectionWatcher`) and safe
//! shutdown helper shared by [`super::BluetoothNearbyScanner`].

use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::TypedEventHandler;
use windows::core::{HSTRING, Ref};
use windows_collections::IIterable;

use super::{PROP_AEP_IS_CONNECTED, is_process_shutting_down};

/// Monitor paired endpoints without initiating a nearby-device scan.
#[derive(Default)]
pub(crate) struct BluetoothConnectionWatcher(Vec<DeviceWatcher>);

impl BluetoothConnectionWatcher {
    pub(crate) fn start(hub: std::sync::Weak<crate::os_services::OsServicesHub>) -> Self {
        let mut watchers = Vec::new();
        let fields = IIterable::<HSTRING>::from(vec![HSTRING::from(PROP_AEP_IS_CONNECTED)]);
        for selector in [
            BluetoothDevice::GetDeviceSelectorFromPairingState(true),
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
        ]
        .into_iter()
        .flatten()
        {
            let Ok(watcher) = DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(
                &selector, &fields,
            ) else {
                continue;
            };
            let weak = hub.clone();
            let _ = watcher
                .Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(|_, _| Ok(())));
            let _ = watcher.Removed(
                &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
            );
            let _ = watcher.Updated(
                &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
                    move |_, change: Ref<'_, DeviceInformationUpdate>| {
                        if let Some(update) = change.as_ref()
                            && update.Properties()?.HasKey(&HSTRING::from(PROP_AEP_IS_CONNECTED))?
                            && let Some(hub) = weak.upgrade()
                        {
                            hub.refresh_bluetooth_devices_async();
                        }
                        Ok(())
                    },
                ),
            );
            if watcher.Start().is_ok() {
                watchers.push(watcher);
            }
        }
        Self(watchers)
    }
}

impl Drop for BluetoothConnectionWatcher {
    fn drop(&mut self) {
        stop_watchers(std::mem::take(&mut self.0));
    }
}

pub(crate) fn stop_watchers(watchers: Vec<DeviceWatcher>) {
    if is_process_shutting_down() {
        return;
    }
    for w in watchers {
        if let Ok(status) = w.Status()
            && matches!(
                status,
                DeviceWatcherStatus::Started
                    | DeviceWatcherStatus::EnumerationCompleted
                    | DeviceWatcherStatus::Created
            )
        {
            let _ = w.Stop();
        }
    }
}
