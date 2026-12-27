use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use rune::{Live, Pixels, TextEdit};

use crate::motion::AnalyticSpring1D;

use super::content::PopoverContent;
use super::control_center::{CcRowGestureState, ControlCenterSheetKind, ControlCenterSliderKind};
use super::state::PopoverState;
use super::state_motion::{StackEditorSlotLive, WindowFanCardLive};
use super::state_textures::CachedTextureSig;

const POPOVER_PHOTO_CACHE_MAX: usize = 16;

/// Bounded LRU photo texture cache shared by photo-capable widget popovers
/// (`WidgetGallery`, `StackEditor`, and `WidgetSettings`).
#[derive(Default)]
pub(crate) struct PhotoCache {
    pub(crate) cache: HashMap<String, Pixels>,
    pub(crate) order: VecDeque<String>,
}

impl PhotoCache {
    pub(crate) fn set_rgba(&mut self, path: String, width: u32, height: u32, rgba: Vec<u8>) {
        if path.is_empty() || width == 0 || height == 0 {
            return;
        }
        self.order.retain(|k| k != &path);
        self.order.push_back(path.clone());
        let px = self.cache.entry(path).or_default();
        let _ = crate::state::load_straight_rgba(px, width, height, rgba);
        while self.order.len() > POPOVER_PHOTO_CACHE_MAX {
            if let Some(evicted) = self.order.pop_front() {
                self.cache.remove(&evicted);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.cache.clear();
        self.order.clear();
    }
}

/// Exclusive interactive runtime state owned while displaying
/// [`PopoverContent::ControlCenter`] or [`PopoverContent::NetworkMenu`].
pub(crate) struct ControlCenterRuntime {
    pub(crate) row_rects_dip: HashMap<ControlCenterSheetKind, [f32; 4]>,
    pub(crate) hovered_circle: Option<ControlCenterSheetKind>,
    pub(crate) hovered_outer: Option<ControlCenterSheetKind>,
    pub(crate) pressed_circle: Option<ControlCenterSheetKind>,
    pub(crate) row_gesture: Option<CcRowGestureState>,
    pub(crate) pull_preview: Option<(ControlCenterSheetKind, f32)>,
    pub(crate) copied_ip_flash: Option<(String, f64)>,
    pub(crate) wifi_password_target_ssid: Option<String>,
    pub(crate) wifi_password_target_security: String,
    pub(crate) wifi_password_target_cipher: String,
    pub(crate) wifi_password_target_guid: u128,
    pub(crate) wifi_password_edit: TextEdit,
    pub(crate) wifi_password_revealed: bool,
    pub(crate) wifi_password_error: Option<String>,
    pub(crate) active_slider_target: Option<ControlCenterSliderKind>,
}

impl Default for ControlCenterRuntime {
    fn default() -> Self {
        let mut wifi_password_edit = TextEdit::default();
        wifi_password_edit.set_single_line(true);
        wifi_password_edit.set_secure(true);
        Self {
            row_rects_dip: HashMap::new(),
            hovered_circle: None,
            hovered_outer: None,
            pressed_circle: None,
            row_gesture: None,
            pull_preview: None,
            copied_ip_flash: None,
            wifi_password_target_ssid: None,
            wifi_password_target_security: String::new(),
            wifi_password_target_cipher: String::new(),
            wifi_password_target_guid: 0,
            wifi_password_edit,
            wifi_password_revealed: false,
            wifi_password_error: None,
            active_slider_target: None,
        }
    }
}

impl ControlCenterRuntime {
    pub(crate) fn clear_wifi_password(&mut self) -> bool {
        let was_open = self.wifi_password_target_ssid.is_some();
        self.wifi_password_target_ssid = None;
        self.wifi_password_target_security.clear();
        self.wifi_password_target_cipher.clear();
        self.wifi_password_target_guid = 0;
        self.wifi_password_edit.clear();
        self.wifi_password_revealed = false;
        self.wifi_password_error = None;
        was_open
    }

    pub(crate) fn reset_sheet_interaction(&mut self) -> bool {
        self.hovered_circle = None;
        self.hovered_outer = None;
        self.pressed_circle = None;
        self.row_gesture = None;
        self.pull_preview = None;
        self.copied_ip_flash = None;
        self.clear_wifi_password()
    }
}

/// Exclusive 3D spring & GPU thumbnail cache state owned while displaying
/// [`PopoverContent::WindowFan`].
pub(crate) struct WindowFanRuntime {
    pub(crate) thumbs: HashMap<isize, Pixels>,
    pub(crate) thumb_sigs: HashMap<isize, CachedTextureSig>,
    pub(crate) icons: HashMap<isize, Pixels>,
    pub(crate) icon_sigs: HashMap<isize, CachedTextureSig>,
    pub(crate) open: AnalyticSpring1D,
    pub(crate) lifts: Vec<AnalyticSpring1D>,
    pub(crate) live: Vec<WindowFanCardLive>,
    pub(crate) hovered: Option<usize>,
    pub(crate) top: Option<usize>,
    pub(crate) last_step_now: f64,
}

impl Default for WindowFanRuntime {
    fn default() -> Self {
        Self {
            thumbs: HashMap::new(),
            thumb_sigs: HashMap::new(),
            icons: HashMap::new(),
            icon_sigs: HashMap::new(),
            open: AnalyticSpring1D::normalized(1.0),
            lifts: Vec::new(),
            live: Vec::new(),
            hovered: None,
            top: None,
            last_step_now: 0.0,
        }
    }
}

impl WindowFanRuntime {
    pub(crate) fn clear_textures(&mut self) {
        self.thumbs.clear();
        self.thumb_sigs.clear();
        self.icons.clear();
        self.icon_sigs.clear();
    }
}

/// Exclusive icon cache & virtualization scroll window owned while displaying
/// [`PopoverContent::NotificationCenter`].
pub(crate) struct NotificationCenterRuntime {
    pub(crate) icons: HashMap<String, Pixels>,
    pub(crate) scroll_y_bits: Arc<AtomicU32>,
    pub(crate) visible_range: (usize, usize),
}

impl Default for NotificationCenterRuntime {
    fn default() -> Self {
        Self {
            icons: HashMap::new(),
            scroll_y_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            visible_range: (0, 20),
        }
    }
}

/// Exclusive search, scroll, drag-handoff, and photo cache state owned while displaying
/// [`PopoverContent::WidgetGallery`].
pub(crate) struct WidgetGalleryRuntime {
    pub(crate) search_edit: TextEdit,
    pub(crate) scroll_bits: Arc<(AtomicU32, AtomicU32)>,
    pub(crate) drag_out_dimmed: bool,
    pub(crate) drag_offset: Live<[f32; 2]>,
    pub(crate) drag_tree: Option<Arc<shell_widget_ir::WidgetTree>>,
    pub(crate) photos: PhotoCache,
}

impl Default for WidgetGalleryRuntime {
    fn default() -> Self {
        Self::from_search_query("")
    }
}

impl WidgetGalleryRuntime {
    pub(crate) fn from_search_query(query: &str) -> Self {
        let mut search_edit = TextEdit::new(query);
        search_edit.set_single_line(true);
        Self {
            search_edit,
            scroll_bits: Arc::new((
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new(420.0_f32.to_bits()),
            )),
            drag_out_dimmed: false,
            drag_offset: Live::new([0.0, 0.0]),
            drag_tree: None,
            photos: PhotoCache::default(),
        }
    }
}

/// Exclusive carousel scroll spring, live animation slots, and photo cache owned while displaying
/// [`PopoverContent::StackEditor`].
pub(crate) struct StackEditorRuntime {
    pub(crate) scroll: AnalyticSpring1D,
    pub(crate) wheel_cooldown_until: f64,
    pub(crate) live: HashMap<u64, StackEditorSlotLive>,
    pub(crate) drag_out_dimmed: bool,
    pub(crate) photos: PhotoCache,
}

impl StackEditorRuntime {
    pub(crate) fn with_active_index(active_index: usize) -> Self {
        Self {
            scroll: AnalyticSpring1D::with_tolerance(active_index as f32, 0.005, 0.02),
            wheel_cooldown_until: 0.0,
            live: HashMap::new(),
            drag_out_dimmed: false,
            photos: PhotoCache::default(),
        }
    }
}

/// Exclusive text-input buffers and photo cache owned while displaying
/// [`PopoverContent::WidgetSettings`].
pub(crate) struct WidgetSettingsRuntime {
    pub(crate) edit: TextEdit,
    pub(crate) edit_alt: TextEdit,
    pub(crate) photos: PhotoCache,
}

impl Default for WidgetSettingsRuntime {
    fn default() -> Self {
        Self::from_settings("", "")
    }
}

impl WidgetSettingsRuntime {
    pub(crate) fn from_settings(caption: &str, photo_dir: &str) -> Self {
        let mut edit = TextEdit::new(caption);
        edit.set_single_line(true);
        let mut edit_alt = TextEdit::new(photo_dir);
        edit_alt.set_single_line(true);
        Self {
            edit,
            edit_alt,
            photos: PhotoCache::default(),
        }
    }
}

/// Exclusive file/folder icon texture cache owned while displaying
/// [`PopoverContent::DownloadsStack`].
#[derive(Default)]
pub(crate) struct DownloadsStackRuntime {
    pub(crate) icons: HashMap<String, Pixels>,
    pub(crate) icon_sigs: HashMap<String, CachedTextureSig>,
}

impl DownloadsStackRuntime {
    pub(crate) fn clear_textures(&mut self) {
        self.icons.clear();
        self.icon_sigs.clear();
    }
}

/// Mutually exclusive per-popover runtime compartment synchronized with [`PopoverContent`].
///
/// Switching between different popover categories or closing the popover replaces this enum with
/// the target variant (or [`Self::None`]), automatically dropping transient form buffers, drag
/// states, animation slots, and GPU texture caches from the previous popover.
#[derive(Default)]
pub(crate) enum PopoverActiveRuntime {
    #[default]
    None,
    ControlCenter(Box<ControlCenterRuntime>),
    WindowFan(Box<WindowFanRuntime>),
    NotificationCenter(Box<NotificationCenterRuntime>),
    WidgetGallery(Box<WidgetGalleryRuntime>),
    StackEditor(Box<StackEditorRuntime>),
    WidgetSettings(Box<WidgetSettingsRuntime>),
    DownloadsStack(Box<DownloadsStackRuntime>),
}

impl PopoverActiveRuntime {
    /// Constructs a clean runtime compartment matching `content`.
    pub(crate) fn for_content(content: &PopoverContent) -> Self {
        match content {
            PopoverContent::ControlCenter(_) | PopoverContent::NetworkMenu(_) => {
                Self::ControlCenter(Box::default())
            }
            PopoverContent::WindowFan { .. } => Self::WindowFan(Box::default()),
            PopoverContent::NotificationCenter(_) => Self::NotificationCenter(Box::default()),
            PopoverContent::WidgetGallery(gal) => Self::WidgetGallery(Box::new(
                WidgetGalleryRuntime::from_search_query(&gal.search_query),
            )),
            PopoverContent::StackEditor(ed) => {
                Self::StackEditor(Box::new(StackEditorRuntime::with_active_index(ed.active_index)))
            }
            PopoverContent::WidgetSettings(ws) => {
                let caption = ws.settings.get("caption").map(String::as_str).unwrap_or("");
                let photo_dir = ws
                    .settings
                    .get("photo_dir")
                    .map(String::as_str)
                    .unwrap_or("");
                Self::WidgetSettings(Box::new(WidgetSettingsRuntime::from_settings(
                    caption, photo_dir,
                )))
            }
            PopoverContent::WidgetInlineEditor(ed) => {
                Self::WidgetSettings(Box::new(WidgetSettingsRuntime::from_settings(
                    &ed.initial_primary,
                    &ed.initial_secondary,
                )))
            }
            PopoverContent::DownloadsStack { .. } => Self::DownloadsStack(Box::default()),
            PopoverContent::Menu { .. }
            | PopoverContent::Tooltip(_)
            | PopoverContent::Battery(_)
            | PopoverContent::Ime(_)
            | PopoverContent::SafelyRemove(_)
            | PopoverContent::AboutPc(_)
            | PopoverContent::VolumeHud { .. }
            | PopoverContent::WidgetInspector(_)
            | PopoverContent::TrayOverflow { .. } => Self::None,
        }
    }

    /// Returns `true` when `self`'s active variant matches `content`'s runtime compartment.
    pub(crate) fn matches_content(&self, content: &PopoverContent) -> bool {
        matches!(
            (self, content),
            (
                Self::ControlCenter(_),
                PopoverContent::ControlCenter(_) | PopoverContent::NetworkMenu(_)
            ) | (Self::WindowFan(_), PopoverContent::WindowFan { .. })
                | (
                    Self::NotificationCenter(_),
                    PopoverContent::NotificationCenter(_)
                )
                | (Self::WidgetGallery(_), PopoverContent::WidgetGallery(_))
                | (Self::StackEditor(_), PopoverContent::StackEditor(_))
                | (Self::WidgetSettings(_), PopoverContent::WidgetSettings(_))
                | (
                    Self::WidgetSettings(_),
                    PopoverContent::WidgetInlineEditor(_)
                )
                | (
                    Self::DownloadsStack(_),
                    PopoverContent::DownloadsStack { .. }
                )
                | (
                    Self::None,
                    PopoverContent::Menu { .. }
                        | PopoverContent::Tooltip(_)
                        | PopoverContent::Battery(_)
                        | PopoverContent::Ime(_)
                        | PopoverContent::SafelyRemove(_)
                        | PopoverContent::AboutPc(_)
                        | PopoverContent::VolumeHud { .. }
                        | PopoverContent::WidgetInspector(_)
                        | PopoverContent::TrayOverflow { .. }
                )
        )
    }

    #[inline]
    pub(crate) fn drag_out_dimmed(&self) -> bool {
        match self {
            Self::WidgetGallery(rt) => rt.drag_out_dimmed,
            Self::StackEditor(rt) => rt.drag_out_dimmed,
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn set_drag_out_dimmed(&mut self, dimmed: bool) -> bool {
        match self {
            Self::WidgetGallery(rt) => {
                let changed = rt.drag_out_dimmed != dimmed;
                rt.drag_out_dimmed = dimmed;
                changed
            }
            Self::StackEditor(rt) => {
                let changed = rt.drag_out_dimmed != dimmed;
                rt.drag_out_dimmed = dimmed;
                changed
            }
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn photo_cache(&self) -> Option<&HashMap<String, Pixels>> {
        match self {
            Self::WidgetGallery(rt) => Some(&rt.photos.cache),
            Self::StackEditor(rt) => Some(&rt.photos.cache),
            Self::WidgetSettings(rt) => Some(&rt.photos.cache),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn photo_cache_mut(&mut self) -> Option<&mut PhotoCache> {
        match self {
            Self::WidgetGallery(rt) => Some(&mut rt.photos),
            Self::StackEditor(rt) => Some(&mut rt.photos),
            Self::WidgetSettings(rt) => Some(&mut rt.photos),
            _ => None,
        }
    }

    pub(crate) fn clear_cached_textures(&mut self) {
        match self {
            Self::WindowFan(rt) => rt.clear_textures(),
            Self::DownloadsStack(rt) => rt.clear_textures(),
            Self::NotificationCenter(rt) => rt.icons.clear(),
            Self::WidgetGallery(rt) => {
                rt.photos.clear();
                rt.drag_tree = None;
            }
            Self::StackEditor(rt) => rt.photos.clear(),
            Self::WidgetSettings(rt) => rt.photos.clear(),
            Self::ControlCenter(_) | Self::None => {}
        }
    }
}

impl PopoverState {
    #[inline]
    pub(crate) fn cc_runtime(&self) -> Option<&ControlCenterRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::ControlCenter(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn cc_runtime_mut(&mut self) -> Option<&mut ControlCenterRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::ControlCenter(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn cc_runtime_mut_or_init(&mut self) -> &mut ControlCenterRuntime {
        if !matches!(self.active_runtime, PopoverActiveRuntime::ControlCenter(_)) {
            self.active_runtime = PopoverActiveRuntime::ControlCenter(Box::default());
        }
        match &mut self.active_runtime {
            PopoverActiveRuntime::ControlCenter(rt) => rt,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(crate) fn window_fan_runtime(&self) -> Option<&WindowFanRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::WindowFan(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn window_fan_runtime_mut(&mut self) -> Option<&mut WindowFanRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::WindowFan(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn notification_runtime(&self) -> Option<&NotificationCenterRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::NotificationCenter(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn notification_runtime_mut(&mut self) -> Option<&mut NotificationCenterRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::NotificationCenter(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_gallery_runtime(&self) -> Option<&WidgetGalleryRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::WidgetGallery(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_gallery_runtime_mut(&mut self) -> Option<&mut WidgetGalleryRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::WidgetGallery(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_gallery_runtime_mut_or_init(&mut self) -> &mut WidgetGalleryRuntime {
        if !matches!(self.active_runtime, PopoverActiveRuntime::WidgetGallery(_)) {
            self.active_runtime = PopoverActiveRuntime::WidgetGallery(Box::default());
        }
        match &mut self.active_runtime {
            PopoverActiveRuntime::WidgetGallery(rt) => rt,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(crate) fn stack_editor_runtime(&self) -> Option<&StackEditorRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::StackEditor(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn stack_editor_runtime_mut(&mut self) -> Option<&mut StackEditorRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::StackEditor(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_settings_runtime(&self) -> Option<&WidgetSettingsRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::WidgetSettings(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_settings_runtime_mut(&mut self) -> Option<&mut WidgetSettingsRuntime> {
        match &mut self.active_runtime {
            PopoverActiveRuntime::WidgetSettings(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn widget_settings_runtime_mut_or_init(&mut self) -> &mut WidgetSettingsRuntime {
        if !matches!(self.active_runtime, PopoverActiveRuntime::WidgetSettings(_)) {
            self.active_runtime = PopoverActiveRuntime::WidgetSettings(Box::default());
        }
        match &mut self.active_runtime {
            PopoverActiveRuntime::WidgetSettings(rt) => rt,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(crate) fn downloads_stack_runtime(&self) -> Option<&DownloadsStackRuntime> {
        match &self.active_runtime {
            PopoverActiveRuntime::DownloadsStack(rt) => Some(rt),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn photo_cache(&self) -> Option<&HashMap<String, Pixels>> {
        self.active_runtime.photo_cache()
    }

    #[inline]
    pub(crate) fn drag_out_dimmed(&self) -> bool {
        self.active_runtime.drag_out_dimmed()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::i18n::UiLocale;
    use crate::popover::{
        ControlCenterSheetKind, ControlCenterState, NetworkMenuState, NotificationCenterState,
        PopoverCallbacks, PopoverContent, PopoverState, RgbaImage, WidgetGalleryMode,
        WidgetGallerySizeFilter, WidgetGalleryState, WindowFanCard,
    };

    use super::PopoverActiveRuntime;

    fn sample_gallery_state(query: &str) -> WidgetGalleryState {
        WidgetGalleryState {
            templates: Vec::new(),
            selected_category: None,
            selected_widget_id: String::new(),
            selected_size: shell_widget_ir::WidgetSize::Small,
            preview_tree: None,
            mode: WidgetGalleryMode::BrowseGrid,
            size_filter: WidgetGallerySizeFilter::AllDesktop,
            search_query: query.to_string(),
            visible_row_range: (0, 3),
            preview_cache: BTreeMap::new(),
            active_drag: None,
            locale: UiLocale::EnUs,
        }
    }

    #[test]
    fn switching_control_center_to_notification_center_clears_wifi_password_and_error() {
        let mut st = PopoverState::new(
            PopoverContent::ControlCenter(ControlCenterState::default()),
            PopoverCallbacks::default(),
        );
        st.open(PopoverContent::ControlCenter(ControlCenterState::default()));
        st.snap_cc_floating_sheet_settled(ControlCenterSheetKind::Wifi);
        st.snap_wifi_password_drawer_open(
            "Office-5G",
            "WPA2",
            "AES",
            "secret-pass",
            Some("Invalid password".to_string()),
        );
        assert!(st.is_wifi_password_open());
        assert_eq!(
            st.cc_runtime().map(|rt| rt.wifi_password_edit.text.as_str()),
            Some("secret-pass")
        );
        assert_eq!(
            st.cc_runtime()
                .and_then(|rt| rt.wifi_password_error.as_deref()),
            Some("Invalid password")
        );

        st.switch_content(PopoverContent::NotificationCenter(
            NotificationCenterState::default(),
        ));
        assert!(matches!(
            st.active_runtime,
            PopoverActiveRuntime::NotificationCenter(_)
        ));
        assert!(st.cc_runtime().is_none());
        assert!(!st.is_wifi_password_open());
        assert!(st.active_floating_sheet.is_none());

        // Switching back to Control Center starts with a clean runtime and zero residual secret.
        st.open(PopoverContent::ControlCenter(ControlCenterState::default()));
        let cc_rt = st.cc_runtime().expect("control center runtime");
        assert!(cc_rt.wifi_password_target_ssid.is_none());
        assert!(cc_rt.wifi_password_edit.text.is_empty());
        assert!(cc_rt.wifi_password_error.is_none());
    }

    #[test]
    fn switching_window_fan_to_widget_gallery_releases_thumbnails_and_hover() {
        let mut card = WindowFanCard::new(404, "Editor", true, false);
        card.thumbnail = RgbaImage::new(2, 2, vec![255; 16]);
        let mut st = PopoverState::new(
            PopoverContent::WindowFan {
                app_id: "editor".into(),
                app_name: "Editor".into(),
                windows: vec![card],
                locale: UiLocale::EnUs,
            },
            PopoverCallbacks::default(),
        );
        st.snap_window_fan_hovered_for_scene(Some(0));
        let fan_rt = st.window_fan_runtime().expect("window fan runtime");
        assert!(fan_rt.thumbs.contains_key(&404));
        assert_eq!(fan_rt.hovered, Some(0));
        assert_eq!(fan_rt.top, Some(0));

        st.switch_content(PopoverContent::WidgetGallery(sample_gallery_state("clock")));
        assert!(matches!(
            st.active_runtime,
            PopoverActiveRuntime::WidgetGallery(_)
        ));
        assert!(st.window_fan_runtime().is_none());
        let gal_rt = st.widget_gallery_runtime().expect("widget gallery runtime");
        assert_eq!(gal_rt.search_edit.text, "clock");

        // Re-opening an empty WindowFan does not resurrect stale thumbnails or hover index.
        st.open(PopoverContent::WindowFan {
            app_id: "editor".into(),
            app_name: "Editor".into(),
            windows: Vec::new(),
            locale: UiLocale::EnUs,
        });
        let fan_rt = st.window_fan_runtime().expect("fresh window fan runtime");
        assert!(fan_rt.thumbs.is_empty());
        assert!(fan_rt.thumb_sigs.is_empty());
        assert_eq!(fan_rt.hovered, None);
        assert_eq!(fan_rt.top, None);
    }

    #[test]
    fn incremental_control_center_refresh_preserves_runtime_and_open_password_form() {
        let mut st = PopoverState::new(
            PopoverContent::ControlCenter(ControlCenterState {
                volume_percent: 35,
                ..Default::default()
            }),
            PopoverCallbacks::default(),
        );
        st.open(PopoverContent::ControlCenter(ControlCenterState {
            volume_percent: 35,
            ..Default::default()
        }));
        st.cc_runtime_mut()
            .expect("cc runtime")
            .row_rects_dip
            .insert(ControlCenterSheetKind::Wifi, [10.0, 20.0, 120.0, 44.0]);
        st.snap_cc_floating_sheet_settled(ControlCenterSheetKind::Wifi);
        st.snap_wifi_password_drawer_open("Studio-WiFi", "WPA3", "AES", "my-pass-123", None);

        // 1. In-place telemetry refresh via `update_control_center`.
        st.update_control_center(ControlCenterState {
            volume_percent: 72,
            ..Default::default()
        });
        assert_eq!(st.active_floating_sheet, Some(ControlCenterSheetKind::Wifi));
        assert!(st.is_wifi_password_open());
        let cc_rt = st.cc_runtime().expect("cc runtime preserved");
        assert_eq!(cc_rt.wifi_password_target_ssid.as_deref(), Some("Studio-WiFi"));
        assert_eq!(cc_rt.wifi_password_edit.text, "my-pass-123");
        assert_eq!(
            cc_rt.row_rects_dip.get(&ControlCenterSheetKind::Wifi),
            Some(&[10.0, 20.0, 120.0, 44.0])
        );

        // 2. Same-variant `switch_content(ControlCenter)` also retains active runtime & form.
        st.switch_content(PopoverContent::ControlCenter(ControlCenterState {
            volume_percent: 88,
            ..Default::default()
        }));
        assert_eq!(st.active_floating_sheet, Some(ControlCenterSheetKind::Wifi));
        assert!(st.is_wifi_password_open());
        let cc_rt = st.cc_runtime().expect("cc runtime preserved on switch_content");
        assert_eq!(cc_rt.wifi_password_edit.text, "my-pass-123");
        assert_eq!(
            cc_rt.row_rects_dip.get(&ControlCenterSheetKind::Wifi),
            Some(&[10.0, 20.0, 120.0, 44.0])
        );

        // 3. `NetworkMenu` incremental refresh preserves inline Wi-Fi password drawer too.
        st.open(PopoverContent::NetworkMenu(NetworkMenuState::default()));
        st.snap_wifi_password_drawer_open("Lobby-WiFi", "WPA2", "AES", "lobby9999", None);
        st.update_network_menu(ControlCenterState {
            wifi_scanning: true,
            ..Default::default()
        });
        assert!(st.is_wifi_password_open());
        assert_eq!(
            st.cc_runtime().map(|rt| rt.wifi_password_edit.text.as_str()),
            Some("lobby9999")
        );

        // 4. Closing the popover drops the active runtime compartment completely.
        st.close();
        assert!(matches!(st.active_runtime, PopoverActiveRuntime::None));
        assert!(!st.is_wifi_password_open());
    }
}
