//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for Stage Manager.

use super::UiLocale;
use super::settings::Label;

#[rustfmt::skip]
static STAGE_TRANSLATIONS: [[&str; 4]; 18] = [
    ["缩略图", "縮圖", "縮略圖", "Thumbnails"],
    ["显示应用窗口缩略图", "顯示應用程式視窗縮圖", "顯示應用程式視窗縮略圖", "Show Window Thumbnails"],
    ["实时更新缩略图", "即時更新縮圖", "實時更新縮略圖", "Live Thumbnail Updates"],
    ["动画与过渡", "動畫與轉場", "動畫與過渡", "Animation & Transitions"],
    ["窗口组展开动画", "視窗群組展開動畫", "視窗組展開動畫", "Group Expansion Animation"],
    ["原版微动", "原版微動", "原版微動", "Native"],
    ["水平条状", "水平條狀", "水平條狀", "Strip"],
    ["3D 弧形扇面", "3D 弧形扇面", "3D 弧形扇面", "3D Arc"],
    ["弹性物理手感", "彈性物理手感", "彈性物理手感", "Spring Physics"],
    ["Apple 标准", "Apple 標準", "Apple 標準", "Apple"],
    ["活泼弹跳", "活潑彈跳", "活潑彈跳", "Bouncy"],
    ["柔和阻尼", "柔和阻尼", "柔和阻尼", "Smooth"],
    ["使用逻辑", "使用邏輯", "使用邏輯", "Behavior"],
    ["显示最近使用的应用程序", "顯示最近使用的應用程式", "顯示最近使用的應用程式", "Show Recent Apps Sidebar"],
    ["点击壁纸以显示桌面", "點按背景圖片以顯示桌面", "點擊牆紙以顯示桌面", "Click Wallpaper to Reveal Desktop"],
    ["显示来自应用程序的窗口", "顯示來自應用程式的視窗", "顯示來自應用程式的視窗", "Show Windows from an Application"],
    ["全部同时显示", "全部同時顯示", "全部同時顯示", "All at Once"],
    ["一次显示一个", "一次顯示一個", "一次顯示一個", "One at a Time"],
];

static STAGE_FORCE_LEFT_ROW: [&str; 4] = [
    "所有显示器强制靠左显示",
    "所有顯示器強制靠左顯示",
    "所有顯示器強制靠左顯示",
    "Force Sidebar on Left for All Displays",
];

pub(super) fn text(label: Label, locale: UiLocale) -> Option<&'static str> {
    let slot = locale.to_u8() as usize;
    if label == Label::StageForceLeftMonitors {
        return Some(STAGE_FORCE_LEFT_ROW[slot]);
    }
    let idx = match label {
        Label::StageSectionThumbnails => 0,
        Label::StageShowThumbnails => 1,
        Label::StageLiveThumbnails => 2,
        Label::StageSectionAnimation => 3,
        Label::StageAnimMode => 4,
        Label::StageAnimNative => 5,
        Label::StageAnimStrip => 6,
        Label::StageAnimArc => 7,
        Label::StageSpringPreset => 8,
        Label::StageSpringApple => 9,
        Label::StageSpringBouncy => 10,
        Label::StageSpringSmooth => 11,
        Label::StageSectionBehavior => 12,
        Label::StageShowRecentApps => 13,
        Label::StageClickWallpaperDesktop => 14,
        Label::StageWindowGrouping => 15,
        Label::StageGroupAllAtOnce => 16,
        Label::StageGroupOneAtATime => 17,
        _ => return None,
    };
    Some(STAGE_TRANSLATIONS[idx][slot])
}
