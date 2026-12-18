//! State model and sector hit-testing geometry for the 4-way radial quick menu.

use rune::Pixels;

use crate::UiLocale;

/// Outer radius of the radial menu glass disk in logical DIP.
pub const RADIAL_OUTER_RADIUS_DIP: f32 = 128.0;
/// Diameter of the radial menu glass disk in logical DIP.
pub const RADIAL_DIAMETER_DIP: f32 = RADIAL_OUTER_RADIUS_DIP * 2.0;
/// Inner cancel dead-zone radius in logical DIP.
pub const RADIAL_INNER_RADIUS_DIP: f32 = 38.0;
/// Transparent shadow headroom around the disk so soft drop shadows never clip.
pub const RADIAL_SHADOW_MARGIN_DIP: f32 = 24.0;
/// Full logical window canvas size `(W, H)` including shadow headroom.
pub const RADIAL_CANVAS_SIZE_DIP: f32 = RADIAL_DIAMETER_DIP + RADIAL_SHADOW_MARGIN_DIP * 2.0;

/// Built-in action kinds rendered with tailored vector glyphs in the radial menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialBuiltinKind {
    Explorer,
    TaskManager,
    ControlPanel,
    SystemSettings,
    Terminal,
    Search,
    AppManager,
}

impl RadialBuiltinKind {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "builtin:explorer" => Some(Self::Explorer),
            "builtin:taskmgr" => Some(Self::TaskManager),
            "builtin:control" => Some(Self::ControlPanel),
            "builtin:settings" => Some(Self::SystemSettings),
            "builtin:terminal" => Some(Self::Terminal),
            "builtin:search" => Some(Self::Search),
            "builtin:appmgr" => Some(Self::AppManager),
            _ => None,
        }
    }
}

/// Visual payload for one of the 4 sectors (`0=Top, 1=Right, 2=Bottom, 3=Left`).
#[derive(Clone, Default)]
pub struct RadialSectorSlot {
    pub id: String,
    pub title: String,
    pub builtin: Option<RadialBuiltinKind>,
    pub icon_pixels: Option<Pixels>,
}

/// Declarative state rendered by [`super::radial_menu_view`].
#[derive(Clone)]
pub struct RadialMenuState {
    pub visible: bool,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub locale: UiLocale,
    pub active_sector: Option<usize>,
    pub slots: [Option<RadialSectorSlot>; 4],
}

impl Default for RadialMenuState {
    fn default() -> Self {
        Self {
            visible: false,
            dark: true,
            reduce_transparency: false,
            locale: UiLocale::ZhCn,
            active_sector: None,
            slots: [None, None, None, None],
        }
    }
}

impl RadialMenuState {
    /// Builds a deterministic populated sample state for headless `--snap` snapshots.
    pub fn demo_snapshot(dark: bool, reduce_transparency: bool, active_sector: Option<usize>) -> Self {
        let locale = UiLocale::ZhCn;
        Self {
            visible: true,
            dark,
            reduce_transparency,
            locale,
            active_sector,
            slots: [
                Some(RadialSectorSlot {
                    id: "builtin:explorer".into(),
                    title: "文件资源管理器".into(),
                    builtin: Some(RadialBuiltinKind::Explorer),
                    icon_pixels: None,
                }),
                Some(RadialSectorSlot {
                    id: "builtin:taskmgr".into(),
                    title: "任务管理器".into(),
                    builtin: Some(RadialBuiltinKind::TaskManager),
                    icon_pixels: None,
                }),
                Some(RadialSectorSlot {
                    id: "builtin:control".into(),
                    title: "控制面板".into(),
                    builtin: Some(RadialBuiltinKind::ControlPanel),
                    icon_pixels: None,
                }),
                Some(RadialSectorSlot {
                    id: "builtin:settings".into(),
                    title: "系统设置".into(),
                    builtin: Some(RadialBuiltinKind::SystemSettings),
                    icon_pixels: None,
                }),
            ],
        }
    }
}

/// Maps a cursor offset `(dx_dip, dy_dip)` relative to the radial disk center to a sector index:
/// - `None` inside the inner cancel dead-zone (`r < RADIAL_INNER_RADIUS_DIP`)
/// - `Some(0)` Top, `Some(1)` Right, `Some(2)` Bottom, `Some(3)` Left.
#[inline]
pub fn hit_test_radial_sector(dx_dip: f32, dy_dip: f32) -> Option<usize> {
    let dist_sq = dx_dip * dx_dip + dy_dip * dy_dip;
    if dist_sq < RADIAL_INNER_RADIUS_DIP * RADIAL_INNER_RADIUS_DIP {
        return None;
    }
    if dy_dip.abs() >= dx_dip.abs() {
        Some(if dy_dip < 0.0 { 0 } else { 2 })
    } else {
        Some(if dx_dip > 0.0 { 1 } else { 3 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_respects_deadzone_and_four_cardinal_sectors() {
        assert_eq!(hit_test_radial_sector(0.0, 0.0), None);
        assert_eq!(hit_test_radial_sector(20.0, -20.0), None);
        assert_eq!(hit_test_radial_sector(0.0, -60.0), Some(0));
        assert_eq!(hit_test_radial_sector(60.0, 5.0), Some(1));
        assert_eq!(hit_test_radial_sector(-10.0, 80.0), Some(2));
        assert_eq!(hit_test_radial_sector(-90.0, -15.0), Some(3));
        // Extending outside outer radius still keeps directional selection for flick gestures.
        assert_eq!(hit_test_radial_sector(0.0, -240.0), Some(0));
    }

    #[test]
    fn builtin_appmgr_id_resolves_to_app_badge_icon() {
        let kind = RadialBuiltinKind::from_id("builtin:appmgr");
        assert_eq!(kind, Some(RadialBuiltinKind::AppManager));
        let icon = super::super::radial_builtin_icon(kind);
        assert_eq!(icon.name, macos_kit::icons::MacIcon::APP_BADGE.name);
    }
}
