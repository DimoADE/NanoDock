use std::fmt;
use std::sync::Arc;

use crate::i18n::UiLocale;
use crate::tokens::{
    POPOVER_CORNER_RADIUS_DIP, POPOVER_MENU_CORNER_RADIUS_DIP, POPOVER_TOOLTIP_CORNER_RADIUS_DIP,
    VOLUME_HUD_CORNER_RADIUS_DIP, WINDOW_FAN_CORNER_RADIUS_DIP,
};

use super::super::battery::BatteryPopoverState;
use super::super::ime::ImePopoverState;
use super::super::notification::NotificationCenterState;
use super::super::safely_remove::SafelyRemoveState;
use super::super::stack_editor::{StackEditorAction, StackEditorState};
use super::super::tray_overflow::{TRAY_OVERFLOW_CORNER_RADIUS_DIP, TrayOverflowItem};
use super::super::widget_gallery::WidgetGalleryState;
use super::super::widget_inspector::WidgetDevInspectorState;
use super::super::widget_settings::{WidgetSettingsAction, WidgetSettingsState};
use super::super::window_fan::WindowFanCard;
use super::control_center::{ControlCenterSheetKind, ControlCenterState, ControlTile, NetworkMenuState};
use super::menu_items::PopoverMenuItem;

/// Hardware & OS summary rendered inside the About This PC popover card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutPcState {
    pub os_name: String,
    pub os_build: String,
    pub cpu_name: String,
    pub ram_summary: String,
    pub gpu_name: String,
    pub locale: UiLocale,
}

impl Default for AboutPcState {
    fn default() -> Self {
        Self {
            os_name: "Windows 11 Pro".to_string(),
            os_build: "Build 26100".to_string(),
            cpu_name: "Unknown Processor".to_string(),
            ram_summary: "32 GB".to_string(),
            gpu_name: "DirectX 12 GPU".to_string(),
            locale: UiLocale::default(),
        }
    }
}

/// Canonical action ID prefix emitted when a file or folder inside [`PopoverContent::DownloadsStack`] is clicked.
pub const DOWNLOADS_STACK_OPEN_ITEM_PREFIX: &str = "downloads_stack:open:";
/// Canonical action ID prefix emitted when the "Open in Explorer" footer inside [`PopoverContent::DownloadsStack`] is clicked.
pub const DOWNLOADS_STACK_OPEN_FOLDER_PREFIX: &str = "downloads_stack:open_folder:";

/// Parsed action emitted by clicking a row or footer in [`PopoverContent::DownloadsStack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadsStackAction {
    OpenItem(String),
    OpenFolder(String),
}

/// Parses a canonical Downloads Stack popover action ID into a typed [`DownloadsStackAction`].
pub fn parse_downloads_stack_action(action_id: &str) -> Option<DownloadsStackAction> {
    if let Some(path) = action_id.strip_prefix(DOWNLOADS_STACK_OPEN_ITEM_PREFIX) {
        Some(DownloadsStackAction::OpenItem(path.to_string()))
    } else {
        action_id
            .strip_prefix(DOWNLOADS_STACK_OPEN_FOLDER_PREFIX)
            .map(|path| DownloadsStackAction::OpenFolder(path.to_string()))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderPresentation {
    #[default]
    List,
    Grid,
    Fan,
}

/// Single recent file or folder row rendered inside [`PopoverContent::DownloadsStack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadsStackItem {
    pub icon: Option<RgbaImage>,
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub relative_time: String,
}

impl DownloadsStackItem {
    /// Creates a new [`DownloadsStackItem`].
    pub fn new(
        name: impl Into<String>,
        full_path: impl Into<String>,
        is_dir: bool,
        relative_time: impl Into<String>,
    ) -> Self {
        Self {
            icon: None,
            name: name.into(),
            full_path: full_path.into(),
            is_dir,
            relative_time: relative_time.into(),
        }
    }
}

/// Self-contained straight-alpha sRGB RGBA8 bitmap image (used for Window Fan downscaled
/// thumbnails and fallback application icons without introducing extra crate dependencies).
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RgbaImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

impl RgbaImage {
    /// Creates a validated straight-alpha RGBA8 image (`width > 0`, `height > 0`,
    /// `rgba.len() == width * height * 4`).
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    /// Returns `true` when dimensions are positive and `rgba.len() == width * height * 4`.
    #[inline]
    pub fn is_valid(&self) -> bool {
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|px| px.checked_mul(4));
        self.width > 0 && self.height > 0 && expected == Some(self.rgba.len())
    }
}

/// Payload variants rendered inside the shared frosted-glass [`super::super::render::popover_view`].
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum PopoverContent {
    Menu {
        title: Option<String>,
        items: Vec<PopoverMenuItem>,
    },
    ControlCenter(ControlCenterState),
    /// The MenuBar network button opens the same network detail as Control Center.
    NetworkMenu(NetworkMenuState),
    /// MenuBar Clock Notification Center panel (toast list, DND toggle, single/all dismiss).
    NotificationCenter(NotificationCenterState),
    /// MenuBar Battery power flow & hardware telemetry popover card.
    Battery(BatteryPopoverState),
    /// MenuBar Input Method (IME) switcher & CJK mode control floating sheet.
    Ime(ImePopoverState),
    /// NanoDock-styled Safely Remove Hardware & Eject Media tray popover.
    SafelyRemove(SafelyRemoveState),
    AboutPc(AboutPcState),
    /// Lightweight macOS-style floating tooltip bubble (e.g. MenuBar system tray hover tooltip).
    Tooltip(String),
    /// Hover-expanded row of overflow tray icons collected inside the MenuBar `[ ⊞ ]` Icon
    /// Collection button when avoiding a visible top-edge NanoIsland.
    TrayOverflow {
        items: Vec<TrayOverflowItem>,
        color_icons: bool,
        locale: UiLocale,
    },
    /// Tahoe top-right mini Volume HUD capsule rendered directly beneath Control Center anchor.
    VolumeHud {
        level: u8,
        muted: bool,
        locale: UiLocale,
    },
    /// Frosted-glass Downloads folder stack listing up to 15 recent files/folders plus Explorer handoff.
    DownloadsStack {
        presentation: FolderPresentation,
        folder_title: String,
        folder_path: String,
        items: Vec<DownloadsStackItem>,
        error_or_empty_hint: Option<String>,
        locale: UiLocale,
    },
    /// Hover-dwell multi-window preview card flyout (`<= 8` horizontal cards) anchored above
    /// multi-window Dock icons without stealing foreground focus.
    WindowFan {
        app_id: String,
        app_name: String,
        windows: Vec<WindowFanCard>,
        locale: UiLocale,
    },
    /// macOS Sequoia Widget Gallery (`660 x 460 DIP`).
    WidgetGallery(WidgetGalleryState),
    /// Apple `insetGrouped` Smart Stack Editor + `2x5` Add Widget picker (`360 x 440 DIP`).
    StackEditor(StackEditorState),
    /// 4-tab live Widget Dev Inspector (`440 x 520 DIP`).
    WidgetInspector(WidgetDevInspectorState),
    /// Per-widget independent settings sheet (`380 x 500 DIP`).
    WidgetSettings(WidgetSettingsState),
    /// Compact card-anchored inline quick-editor (`324 x 122..162 DIP`) for direct CRUD on cards.
    WidgetInlineEditor(super::super::widget_inline_editor::WidgetInlineEditorState),
}

impl Default for PopoverContent {
    fn default() -> Self {
        Self::Menu {
            title: None,
            items: Vec::new(),
        }
    }
}

/// Returns the corner radius (in DIPs) for `content`:
/// `20.0` for Control Center & About This PC, `16.0` for Window Fan, `12.0` for dropdown menus &
/// Downloads Stack (concentric `12/8`), `7.0` for tooltips, `14.0` for Tahoe mini Volume HUD.
#[inline]
pub fn popover_corner_radius_dip(content: &PopoverContent) -> f32 {
    match content {
        PopoverContent::Menu { .. } | PopoverContent::DownloadsStack { .. } => {
            POPOVER_MENU_CORNER_RADIUS_DIP
        }
        PopoverContent::Tooltip(_) => POPOVER_TOOLTIP_CORNER_RADIUS_DIP,
        PopoverContent::TrayOverflow { .. } => TRAY_OVERFLOW_CORNER_RADIUS_DIP,
        PopoverContent::VolumeHud { .. } => VOLUME_HUD_CORNER_RADIUS_DIP,
        PopoverContent::WindowFan { .. } => WINDOW_FAN_CORNER_RADIUS_DIP,
        PopoverContent::ControlCenter(_)
        | PopoverContent::NetworkMenu(_)
        | PopoverContent::Ime(_) => crate::tokens::CC_PANEL_RADIUS_DIP,
        PopoverContent::NotificationCenter(_)
        | PopoverContent::Battery(_)
        | PopoverContent::SafelyRemove(_)
        | PopoverContent::AboutPc(_)
        | PopoverContent::WidgetGallery(_)
        | PopoverContent::StackEditor(_)
        | PopoverContent::WidgetInspector(_)
        | PopoverContent::WidgetSettings(_)
        | PopoverContent::WidgetInlineEditor(_) => POPOVER_CORNER_RADIUS_DIP,
    }
}

/// Callback receiving a string identifier (retained for MenuBar tray launcher, Settings window,
/// and dedicated Downloads Stack hooks).
pub type PopoverMenuActionCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// Origin panel initiating a cross-window drag-out onto the desktop canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopoverWidgetDragSource {
    Gallery,
    StackEditor { card_id: u64, instance_id: u64 },
}

/// Pointer drag handoff events emitted while dragging a widget out of Gallery or Edit Stack.
#[derive(Clone, Debug, PartialEq)]
pub enum PopoverWidgetDragEvent {
    Move {
        source: PopoverWidgetDragSource,
        widget_id: String,
        display_name: String,
        size: shell_widget_ir::WidgetSize,
        tree: Option<Box<shell_widget_ir::WidgetTree>>,
        screen_px: (i32, i32),
    },
    Drop {
        source: PopoverWidgetDragSource,
        widget_id: String,
        size: shell_widget_ir::WidgetSize,
        screen_px: (i32, i32),
    },
    Cancel,
}

/// Strongly-typed unified action emitted by all popover UI surfaces via
/// [`PopoverCallbacks::on_action`].
#[derive(Clone, Debug, PartialEq)]
pub enum PopoverAction {
    /// Dismiss the active popover surface.
    Dismiss,
    /// Open NanoDock or system settings, optionally targeting a specific settings page ID.
    OpenSettings { page: Option<String> },
    /// Open Windows System Settings (`ms-settings:`).
    OpenSystemSettings,
    /// Open Windows Ethernet Settings (`ms-settings:network-ethernet`).
    OpenEthernetSettings,
    /// Open Windows Wi-Fi Settings (`ms-settings:network-wifi`).
    OpenWifiSettings,
    /// Open Windows Bluetooth Settings (`ms-settings:bluetooth`).
    OpenBluetoothSettings,
    /// Open Windows Sound Settings (`ms-settings:sound`).
    OpenSoundSettings,
    /// Persist Control Center tile order and/or toggle tile editing mode.
    UpdateControlLayout {
        tiles: Option<Vec<ControlTile>>,
        editing: bool,
    },
    /// Toggle global light/dark theme.
    ToggleTheme,
    /// Toggle Do Not Disturb / Focus mode.
    ToggleDoNotDisturb,
    /// Toggle Windows Night Light.
    ToggleNightLight,
    /// Toggle Windows Energy Saver.
    ToggleEnergySaver,
    /// Toggle Dock auto-hide.
    ToggleAutoHide,
    /// Toggle Windows desktop icons visibility.
    ToggleDesktopIcons,
    /// Toggle Reduce Motion override.
    ToggleReduceMotion,
    /// Toggle Bluetooth radio state.
    ToggleBluetooth,
    /// Toggle Wi-Fi radio state.
    ToggleWifi,
    /// Enable or disable a Wired Ethernet adapter by interface index.
    ToggleWired { interface_index: u32, enable: bool },
    /// Copy an IP address string to the system clipboard.
    CopyIp(String),
    /// Notify the host whenever the active Control Center floating sheet changes.
    ControlCenterSheetChanged(Option<ControlCenterSheetKind>),
    /// Connect to a saved Wi-Fi profile on the specified adapter GUID.
    WifiConnectSaved {
        ssid: String,
        interface_guid_u128: u128,
    },
    /// Connect to a secured or open Wi-Fi network with inline credentials.
    WifiConnectPassword {
        ssid: String,
        password_bytes: Vec<u8>,
        security_tag: String,
        cipher_tag: String,
        interface_guid_u128: u128,
    },
    /// Disconnect the active Wi-Fi session.
    WifiDisconnect,
    /// Notify the host whether the inline Wi-Fi password field needs keyboard focus.
    WifiPasswordFocusChanged(bool),
    /// Connect or disconnect a paired Bluetooth device.
    BluetoothToggleDevice {
        device_id: String,
        container_id: Option<String>,
        currently_connected: bool,
    },
    /// Pair a nearby Bluetooth device by device ID.
    BluetoothPairDevice(String),
    /// Set master output volume percentage (`0..=100`).
    SetVolume(u8),
    /// Toggle master audio mute.
    ToggleMute,
    /// Refresh available audio output devices when expanding the Sound sheet.
    ToggleSoundOutputs,
    /// Select the default audio output device by endpoint ID.
    SelectAudioOutput(String),
    /// Set primary display brightness percentage (`0..=100`).
    SetBrightness(u8),
    /// Execute a named dropdown menu / IME / Safely Remove / accessory action identifier.
    MenuAction(String),
    /// Media transport: skip to previous track.
    MediaPrev,
    /// Media transport: toggle play/pause.
    MediaPlayPause,
    /// Media transport: skip to next track.
    MediaNext,
    /// Legacy full-screen screenshot trigger.
    FullscreenCapture,
    /// NanoShot region/interactive capture trigger.
    ShotRegion,
    /// Pin the current clipboard image as a floating screenshot.
    ShotPinClipboard,
    /// Toggle visibility of pinned screenshots.
    ShotTogglePins,
    /// Open NanoShot capture history.
    ShotOpenHistory,
    /// Open NanoShot settings page.
    ShotOpenSettings,
    /// Toggle Stage Manager enabled state.
    ToggleStageManager,
    /// Toggle Stage Manager recent apps sidebar visibility.
    ToggleStageSidebar,
    /// Toggle Stage Manager click-wallpaper-to-reveal-desktop option.
    ToggleStageWallpaperReveal,
    /// Toggle Stage Manager group-same-app-windows option.
    ToggleStageGroupSameApp,
    /// Toggle Stage Manager force-left-on-all-monitors option.
    ToggleStageForceLeftAll,
    /// Set Stage Manager sidebar animation mode.
    SetStageAnimMode(crate::StageAnimMode),
    /// Set Stage Manager spring physics preset.
    SetStageSpringPreset(crate::StageSpringPreset),
    /// Activate (focus/open) a Windows notification by ID.
    ActivateNotification(u32),
    /// Dismiss a single Windows notification by ID.
    DismissNotification(u32),
    /// Dismiss all notifications belonging to a group key.
    DismissNotificationGroup(String),
    /// Expand or collapse a notification group by key.
    ToggleNotificationGroup(String),
    /// Clear all active notifications.
    ClearAllNotifications,
    /// Open the Widget Gallery / Edit Widgets flow from Notification Center.
    EditWidgets,
    /// Mount a widget template from the Widget Gallery.
    WidgetGalleryAdd {
        widget_id: String,
        size: shell_widget_ir::WidgetSize,
    },
    /// Filter categories in the Widget Gallery sidebar.
    WidgetGallerySelectCategory(Option<shell_widget_ir::WidgetCategory>),
    /// Select a widget preview size in the Widget Gallery.
    WidgetGallerySelectSize {
        widget_id: String,
        size: shell_widget_ir::WidgetSize,
    },
    /// Request background evaluation of visible Widget Gallery preview cards.
    WidgetGalleryRequestPreviews(Vec<(String, shell_widget_ir::WidgetSize)>),
    /// Report a cross-window widget drag handoff event out of Gallery or Stack Editor.
    WidgetDragEvent(Box<PopoverWidgetDragEvent>),
    /// Mutate Smart Stack slots or Smart Rotate inside [`StackEditorState`].
    StackEditorAction(StackEditorAction),
    /// Dispatch a live Widget Dev Inspector diagnostic/stress/reload action.
    WidgetDevAction(shell_widget_ir::WidgetDevAction),
    /// Dispatch an interactive control token inside Notification Center Accessory widgets.
    WidgetNodeAction(shell_widget_ir::CallbackToken),
    /// Mutate per-widget independent settings inside [`WidgetSettingsState`].
    WidgetSettingsAction(WidgetSettingsAction),
    /// Notify the host whether a Widget Settings text input needs keyboard focus.
    WidgetSettingsFocusChanged(bool),
    /// Select and focus a window card inside the Dock Window Fan flyout.
    WindowFanSelect { hwnd: isize },
    /// Close a window card inside the Dock Window Fan flyout.
    WindowFanClose { hwnd: isize },
    /// Open a file or subfolder row from the Downloads Stack popover.
    DownloadsStackOpenItem { path: String },
    /// Open the backing folder of the Downloads Stack popover.
    DownloadsStackOpenFolder { path: String },
    /// Switch the active display locale.
    SetLocale(UiLocale),
    /// Click or right-click a tray icon inside the expanded MenuBar `[ ⊞ ]` Tray Overflow row.
    TrayOverflowClick {
        tray_id: String,
        event: crate::state::TrayClickEvent,
        slot_rect_dip: [f32; 4],
    },
}

/// Unified strongly-typed action callback emitted by [`super::super::render::popover_view`].
pub type PopoverActionCallback = Arc<dyn Fn(PopoverAction) + Send + Sync>;

/// Unified action dispatcher emitted by [`super::super::render::popover_view`].
#[derive(Clone, Default)]
pub struct PopoverCallbacks {
    /// Unified strongly-typed action dispatcher for all popover surfaces.
    pub on_action: Option<PopoverActionCallback>,
}

impl PopoverCallbacks {
    /// Constructs a [`PopoverCallbacks`] wired to a single strongly-typed action handler.
    pub fn from_action(cb: impl Fn(PopoverAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(cb)),
        }
    }

    /// Emits a strongly-typed [`PopoverAction`] via [`Self::on_action`] when wired.
    ///
    /// Returns `true` if `on_action` was present and invoked, or `false` otherwise.
    #[inline]
    pub fn emit_action(&self, action: PopoverAction) -> bool {
        if let Some(cb) = &self.on_action {
            cb(action);
            true
        } else {
            false
        }
    }
}

impl fmt::Debug for PopoverCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PopoverCallbacks")
            .field("has_on_action", &self.on_action.is_some())
            .finish()
    }
}

#[cfg(test)]
mod action_tests {
    use std::sync::{Arc, Mutex};

    use super::{
        ControlCenterSheetKind, ControlTile, PopoverAction, PopoverCallbacks,
        PopoverWidgetDragEvent, PopoverWidgetDragSource, StackEditorAction, UiLocale,
        WidgetSettingsAction,
    };

    #[test]
    fn popover_callbacks_from_action_emit_action_and_debug_format() {
        let empty = PopoverCallbacks::default();
        assert!(!empty.emit_action(PopoverAction::Dismiss));
        assert!(format!("{empty:?}").contains("has_on_action: false"));

        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        let callbacks = PopoverCallbacks::from_action(move |action| {
            sink.lock().unwrap().push(action);
        });

        let sample_actions = vec![
            PopoverAction::Dismiss,
            PopoverAction::SetVolume(65),
            PopoverAction::SetBrightness(80),
            PopoverAction::ToggleMute,
            PopoverAction::ToggleTheme,
            PopoverAction::ToggleDoNotDisturb,
            PopoverAction::ToggleWifi,
            PopoverAction::ToggleBluetooth,
            PopoverAction::ToggleWired {
                interface_index: 7,
                enable: false,
            },
            PopoverAction::ControlCenterSheetChanged(Some(ControlCenterSheetKind::Wifi)),
            PopoverAction::UpdateControlLayout {
                tiles: Some(vec![ControlTile::Connectivity, ControlTile::Sound]),
                editing: true,
            },
            PopoverAction::ShotRegion,
            PopoverAction::SetStageAnimMode(crate::StageAnimMode::Arc),
            PopoverAction::SetStageSpringPreset(crate::StageSpringPreset::Apple),
            PopoverAction::MenuAction("apple:about".to_string()),
            PopoverAction::ActivateNotification(42),
            PopoverAction::WidgetDragEvent(Box::new(PopoverWidgetDragEvent::Cancel)),
            PopoverAction::StackEditorAction(StackEditorAction::ToggleSmartRotate(1, true)),
            PopoverAction::WidgetSettingsAction(WidgetSettingsAction::Close),
            PopoverAction::WidgetGalleryAdd {
                widget_id: "clock".to_string(),
                size: shell_widget_ir::WidgetSize::Small,
            },
            PopoverAction::WindowFanSelect { hwnd: 42 },
            PopoverAction::DownloadsStackOpenFolder {
                path: "C:\\Users\\demo\\Downloads".to_string(),
            },
            PopoverAction::SetLocale(UiLocale::EnUs),
            PopoverAction::TrayOverflowClick {
                tray_id: "wechat".to_string(),
                event: crate::state::TrayClickEvent::LeftClick,
                slot_rect_dip: [8.0, 6.0, 28.0, 26.0],
            },
        ];

        for action in &sample_actions {
            assert!(callbacks.emit_action(action.clone()));
        }
        assert!(format!("{callbacks:?}").contains("has_on_action: true"));
        assert_eq!(*captured.lock().unwrap(), sample_actions);

        let _ = PopoverWidgetDragSource::Gallery;
    }
}
