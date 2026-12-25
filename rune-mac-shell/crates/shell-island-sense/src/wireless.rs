//! Bluetooth & 2.4GHz USB receiver peripheral battery aggregator.
//!
//! - Discovers paired/connected Bluetooth devices via Win32 `BluetoothFindFirstDevice` /
//!   `BluetoothFindNextDevice` (non-inquiry cached enumeration, zero radio-scan stalls).
//! - Applies a pluggable compatibility rule table mapping device names & Bluetooth Class of
//!   Device (CoD) to normalized categories (`headset`, `keyboard`, `mouse`, `gamepad`, `speaker`)
//!   and transport (`Bluetooth` vs `Receiver24Ghz`).
//! - Enforces a maximum of 2 pinned devices on the resident island capsule and emits low-battery
//!   alerts when connected battery level drops to or below the configured threshold (default 20%).

use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use serde::{Deserialize, Serialize};
use shell_island_core::{
    IslandAlertBanner, IslandAlertKind, WirelessDeviceEntry, WirelessTransport,
};
use windows::Win32::Devices::Bluetooth::{
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BluetoothFindDeviceClose,
    BluetoothFindFirstDevice, BluetoothFindNextDevice, HBLUETOOTH_DEVICE_FIND,
};
use windows::Win32::Foundation::HANDLE;

/// Hard upper bound on resident-bar pinned wireless peripherals.
pub const MAX_PINNED_WIRELESS_DEVICES: usize = 2;

/// Default low-battery alert threshold (inclusive, percent).
pub const DEFAULT_LOW_BATTERY_THRESHOLD: u8 = 20;

const LOW_BATTERY_HYSTERESIS: u8 = 5;

/// Pluggable matching rule mapping a device-name substring to a category and transport link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCompatRule {
    pub name_pattern: String,
    pub category: String,
    pub transport: WirelessTransport,
}

impl DeviceCompatRule {
    pub fn new(
        name_pattern: impl Into<String>,
        category: impl Into<String>,
        transport: WirelessTransport,
    ) -> Self {
        Self {
            name_pattern: name_pattern.into(),
            category: category.into(),
            transport,
        }
    }
}

/// Raw peripheral observation produced by Win32 Bluetooth discovery or external 2.4G HID feeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawWirelessDevice {
    pub device_id: String,
    pub name: String,
    pub class_of_device: u32,
    pub connected: bool,
    pub battery_percent: Option<u8>,
    pub transport_hint: Option<WirelessTransport>,
}

/// Configuration for [`WirelessMonitor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WirelessMonitorConfig {
    pub enabled: bool,
    pub low_battery_threshold: u8,
}

impl Default for WirelessMonitorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            low_battery_threshold: DEFAULT_LOW_BATTERY_THRESHOLD,
        }
    }
}

/// Aggregates Bluetooth and 2.4GHz peripheral status, resident pinning, and low-battery alerts.
#[derive(Debug, Clone)]
pub struct WirelessMonitor {
    config: WirelessMonitorConfig,
    compat_rules: Vec<DeviceCompatRule>,
    /// External 2.4G receiver or vendor-SDK supplied devices merged alongside BT discovery.
    external_devices: HashMap<String, RawWirelessDevice>,
    /// Bulk-synced external Bluetooth devices (e.g. WinRT discovery from `OsServicesHub`),
    /// replaced wholesale on each sync so stale disconnected devices are pruned cleanly.
    external_bluetooth_devices: HashMap<String, RawWirelessDevice>,
    /// Latest Win32 `BluetoothFindFirstDevice` discovery results.
    last_win32_bt_devices: Vec<RawWirelessDevice>,
    /// Optional battery overrides (e.g. from GATT/HID probes) keyed by `device_id`.
    battery_overrides: HashMap<String, u8>,
    /// Ordered list of pinned `device_id`s (strictly `len() <= MAX_PINNED_WIRELESS_DEVICES`).
    pinned_ids: Vec<String>,
    /// Tracks devices that already triggered a low-battery warning until recharged/disconnected.
    alerted_low_battery: HashSet<String>,
    devices: Vec<WirelessDeviceEntry>,
    alert_seq: u64,
}

impl Default for WirelessMonitor {
    fn default() -> Self {
        Self::new(WirelessMonitorConfig::default())
    }
}

impl WirelessMonitor {
    pub fn new(config: WirelessMonitorConfig) -> Self {
        Self {
            config,
            compat_rules: default_compat_rules(),
            external_devices: HashMap::new(),
            external_bluetooth_devices: HashMap::new(),
            last_win32_bt_devices: Vec::new(),
            battery_overrides: HashMap::new(),
            pinned_ids: Vec::new(),
            alerted_low_battery: HashSet::new(),
            devices: Vec::new(),
            alert_seq: 0,
        }
    }

    pub fn config(&self) -> &WirelessMonitorConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: WirelessMonitorConfig) {
        self.config = config;
    }

    /// Prepends a custom compatibility rule so user/vendor overrides take precedence over built-ins.
    pub fn add_compat_rule(&mut self, rule: DeviceCompatRule) {
        if !rule.name_pattern.trim().is_empty() {
            self.compat_rules.insert(0, rule);
        }
    }

    pub fn compat_rules(&self) -> &[DeviceCompatRule] {
        &self.compat_rules
    }

    /// Registers or updates an external peripheral (e.g. 2.4GHz USB receiver dongle) and
    /// immediately reconciles device state + low-battery alerts.
    pub fn ingest_external_device(&mut self, device: RawWirelessDevice) -> Vec<IslandAlertBanner> {
        if device.device_id.trim().is_empty() {
            return Vec::new();
        }
        self.external_devices
            .insert(device.device_id.clone(), device);
        if !self.config.enabled {
            return Vec::new();
        }
        let merged = if self.last_win32_bt_devices.is_empty()
            && self.external_bluetooth_devices.is_empty()
        {
            self.collect_external_raw()
        } else {
            self.build_merged_raw()
        };
        self.reconcile_devices(&merged)
    }

    /// Bulk-replaces externally discovered Bluetooth peripherals (e.g. WinRT devices bridged
    /// from `OsServicesHub`), pruning stale/disconnected entries while preserving explicit
    /// 2.4GHz devices registered via [`Self::ingest_external_device`] and non-overlapping
    /// Win32 Bluetooth discoveries.
    pub fn sync_external_bluetooth_devices(
        &mut self,
        devices: Vec<RawWirelessDevice>,
    ) -> Vec<IslandAlertBanner> {
        self.external_bluetooth_devices.clear();
        for dev in devices {
            if !dev.device_id.trim().is_empty() {
                self.external_bluetooth_devices
                    .insert(dev.device_id.clone(), dev);
            }
        }
        if !self.config.enabled {
            return Vec::new();
        }
        let merged = self.build_merged_raw();
        self.reconcile_devices(&merged)
    }

    /// Updates the battery percentage of a known device (clamped to `0..=100`).
    pub fn update_battery(
        &mut self,
        device_id: &str,
        battery_percent: Option<u8>,
    ) -> Vec<IslandAlertBanner> {
        match battery_percent {
            Some(pct) => {
                self.battery_overrides
                    .insert(device_id.to_owned(), pct.min(100));
            }
            None => {
                self.battery_overrides.remove(device_id);
            }
        }
        if let Some(ext) = self.external_devices.get_mut(device_id) {
            ext.battery_percent = battery_percent.map(|p| p.min(100));
        }
        if let Some(ext_bt) = self.external_bluetooth_devices.get_mut(device_id) {
            ext_bt.battery_percent = battery_percent.map(|p| p.min(100));
        }
        if !self.config.enabled {
            return Vec::new();
        }
        let threshold = self.config.low_battery_threshold;
        let mut alerts = Vec::new();
        for entry in &mut self.devices {
            if entry.device_id == device_id {
                entry.battery_percent = battery_percent.map(|p| p.min(100));
                entry.low_battery = is_low_battery(entry.connected, entry.battery_percent, threshold);
            }
        }
        self.evaluate_low_battery_alerts(&mut alerts);
        alerts
    }

    /// Toggles resident-bar pinning for `device_id`.
    ///
    /// Enforces [`MAX_PINNED_WIRELESS_DEVICES`] (2): attempting to pin a 3rd device while 2
    /// devices are already pinned returns `false` without exceeding the cap.
    pub fn toggle_pin(&mut self, device_id: &str) -> bool {
        if let Some(pos) = self.pinned_ids.iter().position(|id| id == device_id) {
            self.pinned_ids.remove(pos);
            self.sync_pin_flags();
            return true;
        }
        if self.pinned_ids.len() >= MAX_PINNED_WIRELESS_DEVICES {
            return false;
        }
        self.pinned_ids.push(device_id.to_owned());
        self.sync_pin_flags();
        true
    }

    pub fn pinned_count(&self) -> usize {
        self.pinned_ids.len()
    }

    pub fn devices(&self) -> &[WirelessDeviceEntry] {
        &self.devices
    }

    /// Discovers live paired/connected Bluetooth devices via Win32 Bluetooth APIs, merges any
    /// registered 2.4GHz devices, and emits low-battery alerts. Zero Win32 calls when disabled.
    pub fn poll(&mut self) -> Vec<IslandAlertBanner> {
        if !self.config.enabled {
            return Vec::new();
        }
        let raw = discover_win32_bluetooth_devices();
        self.reconcile_discovered_bluetooth(raw)
    }

    /// Reconciles pre-discovered Bluetooth devices alongside synced external Bluetooth devices
    /// and registered external devices (e.g. 2.4GHz USB receivers) without invoking any blocking
    /// Win32 Bluetooth APIs.
    pub fn reconcile_discovered_bluetooth(
        &mut self,
        raw_bt: Vec<RawWirelessDevice>,
    ) -> Vec<IslandAlertBanner> {
        self.last_win32_bt_devices = raw_bt;
        if !self.config.enabled {
            return Vec::new();
        }
        let merged = self.build_merged_raw();
        self.reconcile_devices(&merged)
    }

    /// Deterministically reconciles a list of raw devices against compatibility rules, pin
    /// limits, and low-battery alert tracking.
    pub fn reconcile_devices(&mut self, raw: &[RawWirelessDevice]) -> Vec<IslandAlertBanner> {
        if !self.config.enabled {
            return Vec::new();
        }
        let threshold = self.config.low_battery_threshold;
        let mut dedup: HashMap<String, WirelessDeviceEntry> = HashMap::with_capacity(raw.len());

        for dev in raw {
            if dev.device_id.trim().is_empty() {
                continue;
            }
            let (category, rule_transport) =
                classify_wireless_device(&dev.name, dev.class_of_device, &self.compat_rules);
            let transport = dev.transport_hint.unwrap_or(rule_transport);
            let battery_percent = self
                .battery_overrides
                .get(&dev.device_id)
                .copied()
                .or(dev.battery_percent)
                .map(|p| p.min(100));
            let low_battery = is_low_battery(dev.connected, battery_percent, threshold);
            let pin_on_resident_bar = self.pinned_ids.iter().any(|id| id == &dev.device_id);

            dedup.insert(
                dev.device_id.clone(),
                WirelessDeviceEntry {
                    device_id: dev.device_id.clone(),
                    name: clean_device_name(&dev.name),
                    category,
                    transport,
                    connected: dev.connected,
                    battery_percent,
                    low_battery,
                    pin_on_resident_bar,
                },
            );
        }

        let mut list: Vec<WirelessDeviceEntry> = dedup.into_values().collect();
        list.sort_by(|a, b| {
            b.pin_on_resident_bar
                .cmp(&a.pin_on_resident_bar)
                .then_with(|| b.connected.cmp(&a.connected))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });

        // Hard invariant: never allow more than MAX_PINNED_WIRELESS_DEVICES pinned flags.
        let mut pinned_seen = 0usize;
        for item in &mut list {
            if item.pin_on_resident_bar {
                if pinned_seen < MAX_PINNED_WIRELESS_DEVICES {
                    pinned_seen += 1;
                } else {
                    item.pin_on_resident_bar = false;
                }
            }
        }

        self.devices = list;
        let mut alerts = Vec::new();
        self.evaluate_low_battery_alerts(&mut alerts);
        alerts
    }

    fn build_merged_raw(&self) -> Vec<RawWirelessDevice> {
        let mut ext_bt_list: Vec<RawWirelessDevice> =
            self.external_bluetooth_devices.values().cloned().collect();
        let ext_bt_ids: HashSet<String> = ext_bt_list.iter().map(|d| d.device_id.clone()).collect();
        let ext_bt_macs: HashSet<String> = ext_bt_list
            .iter()
            .filter_map(|d| extract_bt_mac_hex(&d.device_id))
            .collect();
        let ext_bt_names: HashSet<String> = ext_bt_list
            .iter()
            .map(|d| d.name.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
            .collect();

        // Inherit Bluetooth Class-of-Device from matching Win32 discoveries when WinRT leaves it 0.
        for ext_bt in &mut ext_bt_list {
            if ext_bt.class_of_device != 0 {
                continue;
            }
            let ext_mac = extract_bt_mac_hex(&ext_bt.device_id);
            let ext_name = ext_bt.name.trim().to_ascii_lowercase();
            if let Some(win32_match) = self.last_win32_bt_devices.iter().find(|w| {
                w.class_of_device != 0
                    && (w.device_id == ext_bt.device_id
                        || (ext_mac.is_some() && extract_bt_mac_hex(&w.device_id) == ext_mac)
                        || (!ext_name.is_empty()
                            && w.name.trim().to_ascii_lowercase() == ext_name))
            }) {
                ext_bt.class_of_device = win32_match.class_of_device;
            }
        }

        let mut out = Vec::with_capacity(
            self.last_win32_bt_devices.len() + ext_bt_list.len() + self.external_devices.len(),
        );
        for win32_dev in &self.last_win32_bt_devices {
            let mac_overlap = extract_bt_mac_hex(&win32_dev.device_id)
                .is_some_and(|mac| ext_bt_macs.contains(&mac));
            let name_overlap = {
                let name_low = win32_dev.name.trim().to_ascii_lowercase();
                !name_low.is_empty() && ext_bt_names.contains(&name_low)
            };
            if ext_bt_ids.contains(&win32_dev.device_id) || mac_overlap || name_overlap {
                continue;
            }
            if self.external_devices.contains_key(&win32_dev.device_id) {
                continue;
            }
            out.push(win32_dev.clone());
        }
        for ext_bt in ext_bt_list {
            if !self.external_devices.contains_key(&ext_bt.device_id) {
                out.push(ext_bt);
            }
        }
        out.extend(self.external_devices.values().cloned());
        out
    }

    fn collect_external_raw(&self) -> Vec<RawWirelessDevice> {
        let mut out: Vec<RawWirelessDevice> = self
            .devices
            .iter()
            .filter(|d| !self.external_devices.contains_key(&d.device_id))
            .map(|d| RawWirelessDevice {
                device_id: d.device_id.clone(),
                name: d.name.clone(),
                class_of_device: 0,
                connected: d.connected,
                battery_percent: d.battery_percent,
                transport_hint: Some(d.transport),
            })
            .collect();
        out.extend(self.external_devices.values().cloned());
        out
    }

    fn sync_pin_flags(&mut self) {
        self.pinned_ids.truncate(MAX_PINNED_WIRELESS_DEVICES);
        for dev in &mut self.devices {
            dev.pin_on_resident_bar = self.pinned_ids.iter().any(|id| id == &dev.device_id);
        }
    }

    fn evaluate_low_battery_alerts(&mut self, alerts: &mut Vec<IslandAlertBanner>) {
        let threshold = self.config.low_battery_threshold;
        let recover_above = threshold.saturating_add(LOW_BATTERY_HYSTERESIS);

        for dev in &self.devices {
            if !dev.connected {
                self.alerted_low_battery.remove(&dev.device_id);
                continue;
            }
            let Some(pct) = dev.battery_percent else {
                continue;
            };
            if pct > recover_above {
                self.alerted_low_battery.remove(&dev.device_id);
            } else if pct <= threshold && self.alerted_low_battery.insert(dev.device_id.clone()) {
                self.alert_seq = self.alert_seq.saturating_add(1);
                alerts.push(IslandAlertBanner {
                    id: format!("wireless:lowbat:{}:{}", dev.device_id, self.alert_seq),
                    kind: IslandAlertKind::Info,
                    title: format!("{} 电量不足", dev.name),
                    body: format!("当前电量 {pct}%，请及时充电"),
                    action_label: None,
                    action_payload: None,
                    ttl_secs: 8,
                });
            }
        }
    }
}

#[inline]
const fn is_low_battery(connected: bool, battery_percent: Option<u8>, threshold: u8) -> bool {
    match battery_percent {
        Some(pct) => connected && pct <= threshold,
        None => false,
    }
}

/// Built-in pluggable compatibility rules for common Bluetooth & 2.4GHz peripherals.
///
/// Explicit device-type rules (`keyboard`, `mouse`, `gamepad`, `speaker`, `headset`) are ordered
/// before generic transport/receiver keywords (`lightspeed`, `slipstream`, `2.4g`, etc.) so a
/// multi-mode or 2.4GHz keyboard (e.g. `"G915 Lightspeed"`, `"2.4G Mechanical Keyboard"`) is
/// never misclassified as a mouse or headset.
pub fn default_compat_rules() -> Vec<DeviceCompatRule> {
    vec![
        // Keyboards (checked before generic 2.4GHz receiver rules)
        DeviceCompatRule::new("keyboard", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("keychron", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("nuphy", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("hhkb", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("mx keys", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("mx mechanical", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("magic keyboard", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("k380", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("k580", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("k860", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("g915", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("g715", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("pro x tkl", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("blackwidow", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("huntsman", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("deathstalker", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("royal kludge", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("akko", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("lofree", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("iqunix", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("melgeek", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("filco", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("leopold", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("varmilo", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("realforce", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("wooting", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("anne pro", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("rainy75", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("aula", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("kbd", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("键盘", "keyboard", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("鍵盤", "keyboard", WirelessTransport::Bluetooth),
        // Mice & trackpads
        DeviceCompatRule::new("mouse", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("trackpad", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("mx master", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("mx anywhere", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("deathadder", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("basilisk", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("superlight", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("鼠标", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("滑鼠", "mouse", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("触控板", "mouse", WirelessTransport::Bluetooth),
        // Gamepads
        DeviceCompatRule::new("xbox", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("dualsense", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("dualshock", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("pro controller", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("gamepad", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("controller", "gamepad", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("手柄", "gamepad", WirelessTransport::Bluetooth),
        // Speakers
        DeviceCompatRule::new("speaker", "speaker", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("marshall", "speaker", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("soundlink", "speaker", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("homepod", "speaker", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("音箱", "speaker", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("扬声器", "speaker", WirelessTransport::Bluetooth),
        // Bluetooth headsets & earbuds
        DeviceCompatRule::new("airpods", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("freebuds", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("wh-1000", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("wf-1000", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("buds", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("headphone", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("headset", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("earbud", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("earphone", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("beats", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("bose", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("耳机", "headset", WirelessTransport::Bluetooth),
        DeviceCompatRule::new("耳機", "headset", WirelessTransport::Bluetooth),
        // Generic 2.4GHz USB receivers & proprietary low-latency wireless dongles (fallback)
        DeviceCompatRule::new("lightspeed", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("logi bolt", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("unifying", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("hyperspeed", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("slipstream", "headset", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("2.4g", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("wireless receiver", "mouse", WirelessTransport::Receiver24Ghz),
        DeviceCompatRule::new("dongle", "peripheral", WirelessTransport::Receiver24Ghz),
    ]
}

fn looks_like_24ghz_transport(low: &str) -> bool {
    low.contains("2.4g")
        || low.contains("lightspeed")
        || low.contains("logi bolt")
        || low.contains("unifying")
        || low.contains("hyperspeed")
        || low.contains("slipstream")
        || low.contains("receiver")
        || low.contains("dongle")
}

fn classify_cod_category(class_of_device: u32) -> Option<&'static str> {
    if class_of_device == 0 {
        return None;
    }
    let major = (class_of_device >> 8) & 0x1F;
    let minor = (class_of_device >> 2) & 0x3F;
    match major {
        0x04 => Some(if minor == 0x05 || minor == 0x08 {
            "speaker"
        } else {
            "headset"
        }),
        0x05 => {
            // Check keyboard bit (0x10) before pointing bit (0x20) so combo keyboard+trackpad
            // peripherals (minor 0x30) classify as keyboard unless explicitly named otherwise.
            if (minor & 0x10) != 0 {
                Some("keyboard")
            } else if (minor & 0x20) != 0 {
                Some("mouse")
            } else if (minor & 0x03) == 0x01 || (minor & 0x03) == 0x02 {
                Some("gamepad")
            } else {
                Some("peripheral")
            }
        }
        _ => None,
    }
}

/// Classifies a peripheral into `(category, transport)` using the pluggable rule table first,
/// falling back to Bluetooth Class of Device (CoD) major/minor fields.
pub fn classify_wireless_device(
    name: &str,
    class_of_device: u32,
    rules: &[DeviceCompatRule],
) -> (String, WirelessTransport) {
    let low = name.trim().to_ascii_lowercase();
    let is_24g_name = looks_like_24ghz_transport(&low);
    for rule in rules {
        let trimmed = rule.name_pattern.trim();
        if trimmed.is_empty() {
            continue;
        }
        let matched = if trimmed.bytes().all(|b| !b.is_ascii_uppercase()) {
            low.contains(trimmed)
        } else {
            low.contains(&trimmed.to_ascii_lowercase())
        };
        if matched {
            let transport = if rule.transport == WirelessTransport::Receiver24Ghz || is_24g_name {
                WirelessTransport::Receiver24Ghz
            } else {
                rule.transport
            };
            return (rule.category.clone(), transport);
        }
    }

    let category = classify_cod_category(class_of_device).unwrap_or("peripheral");
    let transport = if is_24g_name {
        WirelessTransport::Receiver24Ghz
    } else {
        WirelessTransport::Bluetooth
    };
    (category.to_owned(), transport)
}

fn clean_device_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "无线设备".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn extract_bt_mac_hex(device_id: &str) -> Option<String> {
    let candidate = device_id
        .rsplit_once('-')
        .map(|(_, tail)| tail)
        .or_else(|| device_id.strip_prefix("bt:"))?;
    let hex: String = candidate
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

struct BtFindGuard(HBLUETOOTH_DEVICE_FIND);

impl Drop for BtFindGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = BluetoothFindDeviceClose(self.0);
            }
        }
    }
}

/// Enumerates paired/connected Bluetooth devices via Win32 `BluetoothFindFirstDevice` /
/// `BluetoothFindNextDevice` without issuing a blocking radio inquiry.
pub fn discover_win32_bluetooth_devices() -> Vec<RawWirelessDevice> {
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnUnknown: false.into(),
        fReturnConnected: true.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 0,
        hRadio: HANDLE::default(),
    };

    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };

    let Ok(hfind) = (unsafe { BluetoothFindFirstDevice(&params, &mut info) }) else {
        return Vec::new();
    };
    let _guard = BtFindGuard(hfind);

    let mut out = Vec::new();
    loop {
        if let Some(dev) = raw_device_from_bt_info(&info) {
            out.push(dev);
        }
        info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if unsafe { BluetoothFindNextDevice(hfind, &mut info) }.is_err() {
            break;
        }
    }
    out
}

fn raw_device_from_bt_info(info: &BLUETOOTH_DEVICE_INFO) -> Option<RawWirelessDevice> {
    let bytes = unsafe { info.Address.Anonymous.rgBytes };
    let device_id = format!(
        "bt:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[5], bytes[4], bytes[3], bytes[2], bytes[1], bytes[0]
    );
    let end = info
        .szName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szName.len());
    let name = String::from_utf16_lossy(&info.szName[..end])
        .trim()
        .to_owned();
    if name.is_empty() && bytes.iter().all(|&b| b == 0) {
        return None;
    }
    Some(RawWirelessDevice {
        device_id,
        name,
        class_of_device: info.ulClassofDevice,
        connected: info.fConnected.as_bool(),
        battery_percent: None,
        transport_hint: None,
    })
}
