//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for NanoIsland.

use super::UiLocale;
use super::settings::Label;

#[rustfmt::skip]
static ISLAND_TRANSLATIONS: [[&str; 4]; 52] = [
    ["灵动岛", "靈動島", "靈動島", "NanoIsland"],
    ["常规与外观", "一般與外觀", "常規與外觀", "General & Appearance"],
    ["模块与插件", "模組與外掛", "模組與插件", "Modules & Plugins"],
    ["外观与停靠", "外觀與停靠", "外觀與停靠", "Appearance & Docking"],
    ["启用 NanoIsland 灵动岛", "啟用 NanoIsland 靈動島", "啟用 NanoIsland 靈動島", "Enable NanoIsland"],
    ["岛体材质风格", "島體材質風格", "島體材質風格", "Island Surface Style"],
    ["液态玻璃", "液態玻璃", "液態玻璃", "Liquid Glass"],
    ["经典", "經典", "經典", "Classic"],
    ["停靠位置", "停靠位置", "停靠位置", "Docking Position"],
    ["融合顶部菜单栏", "融合頂部選單列", "融合頂部選單列", "Fuse with Menu Bar"],
    ["顶部独立悬浮", "頂部獨立懸浮", "頂部獨立懸浮", "Top Floating Pill"],
    ["左侧竖排贴边", "左側直排貼邊", "左側豎排貼邊", "Left Vertical Rail"],
    ["右侧竖排贴边", "右側直排貼邊", "右側豎排貼邊", "Right Vertical Rail"],
    ["底部贴边悬浮", "底部貼邊懸浮", "底部貼邊懸浮", "Bottom Edge Floating"],
    ["水平对齐方式", "水平對齊方式", "水平對齊方式", "Horizontal Alignment"],
    ["居中", "置中", "置中", "Center"],
    ["靠左", "靠左", "靠左", "Left"],
    ["靠右", "靠右", "靠右", "Right"],
    ["灵动岛缩放比例", "靈動島縮放比例", "靈動島縮放比例", "Island Scale"],
    ["显示屏幕策略", "顯示螢幕原則", "顯示螢幕策略", "Display Monitor Policy"],
    ["仅主显示器", "僅主顯示器", "僅主顯示器", "Primary Display Only"],
    ["跟随鼠标所在屏幕", "跟隨游標所在螢幕", "跟隨游標所在螢幕", "Follow Cursor Display"],
    ["交互与隐藏", "互動與隱藏", "互動與隱藏", "Interaction & Auto-Hide"],
    ["展开触发方式", "展開觸發方式", "展開觸發方式", "Expand Trigger"],
    ["鼠标悬停自动展开", "游標懸停自動展開", "游標懸停自動展開", "Expand on Hover"],
    ["仅点击展开", "僅點按展開", "僅點擊展開", "Expand on Click Only"],
    ["悬停展开延迟（毫秒）", "懸停展開延遲（毫秒）", "懸停展開延遲（毫秒）", "Hover Expand Delay (ms)"],
    ["无活动时自动隐藏", "無活動時自動隱藏", "無活動時自動隱藏", "Auto-Hide When Idle"],
    ["自动隐藏延迟（秒）", "自動隱藏延遲（秒）", "自動隱藏延遲（秒）", "Auto-Hide Delay (seconds)"],
    ["全屏应用或游戏时隐藏", "全螢幕應用程式或遊戲時隱藏", "全螢幕應用程式或遊戲時隱藏", "Hide in Fullscreen Apps & Games"],
    ["前台窗口最大化时自动避让", "前景視窗最大化時自動避讓", "前景視窗最大化時自動避讓", "Hide When Foreground Window Maximized"],
    ["启用流体吸附与分裂动画", "啟用流體吸附與分裂動畫", "啟用流體吸附與分裂動畫", "Enable Liquid Bridge Animations"],
    ["内置实况模块", "內建即時模組", "內置即時模組", "Built-in Live Modules"],
    ["媒体播放与桌面歌词", "媒體播放與桌面歌詞", "媒體播放與桌面歌詞", "Media Controls & Live Lyrics"],
    ["实时网速胶囊", "即時網速膠囊", "即時網速膠囊", "Live Network Speed Pill"],
    ["接管音量与亮度提示", "接管音量與亮度提示", "接管音量與亮度提示", "System Volume & Brightness HUD"],
    ["已挂载小组件插件", "已掛載小工具外掛", "已掛載小工具插件", "Mounted Widget Plugins"],
    ["媒体与音频中枢", "媒體與音訊中樞", "媒體與音訊中樞", "Media & Audio Hub"],
    ["番茄钟专注计时", "番茄鐘專注計時", "番茄鐘專注計時", "Pomodoro Focus Timer"],
    ["实时天气胶囊", "即時天氣膠囊", "即時天氣膠囊", "Live Weather Capsule"],
    ["系统性能脉搏", "系統效能脈動", "系統效能脈搏", "System Pulse Monitor"],
    ["重置所有已拖出浮窗位置", "重設所有已拖出浮動視窗位置", "重設所有已拖出浮窗位置", "Reset Detached Mini-Card Positions"],
    ["前往小组件创意工坊…", "前往小工具創意工坊…", "前往小工具創意工坊…", "Open Widget Workshop…"],
    ["显示 / 隐藏 NanoIsland", "顯示 / 隱藏 NanoIsland", "顯示 / 隱藏 NanoIsland", "Toggle NanoIsland"],
    ["岛体形态", "島體形態", "島體形態", "Island Shape"],
    ["悬浮胶囊", "懸浮膠囊", "懸浮膠囊", "Floating Capsule"],
    ["贴边刘海", "貼邊瀏海", "貼邊瀏海", "Edge Notch"],
    ["毛玻璃", "毛玻璃", "毛玻璃", "Frosted Glass"],
    ["明暗外观", "明暗外觀", "明暗外觀", "Appearance"],
    ["跟随系统", "跟隨系統", "跟隨系統", "Auto"],
    ["亮色", "亮色", "亮色", "Light"],
    ["暗色", "暗色", "暗色", "Dark"],
];

const fn island_label_index(label: Label) -> Option<usize> {
    let idx = match label {
        Label::NanoIslandGroup => 0,
        Label::IslandGeneral => 1,
        Label::IslandModules => 2,
        Label::IslandSectionGeneral => 3,
        Label::IslandEnable => 4,
        Label::IslandStyleMode => 5,
        Label::IslandStyleGlass => 6,
        Label::IslandStyleObsidian => 7,
        Label::IslandDockMode => 8,
        Label::IslandDockMenubarFusion => 9,
        Label::IslandDockTopFloating => 10,
        Label::IslandDockLeftVertical => 11,
        Label::IslandDockRightVertical => 12,
        Label::IslandDockBottomEdge => 13,
        Label::IslandHorizontalAlign => 14,
        Label::IslandAlignCenter => 15,
        Label::IslandAlignLeft => 16,
        Label::IslandAlignRight => 17,
        Label::IslandScalePercent => 18,
        Label::IslandMonitorPolicy => 19,
        Label::IslandMonitorPrimary => 20,
        Label::IslandMonitorFollowCursor => 21,
        Label::IslandSectionInteraction => 22,
        Label::IslandExpandTrigger => 23,
        Label::IslandExpandHover => 24,
        Label::IslandExpandClick => 25,
        Label::IslandHoverExpandDelayMs => 26,
        Label::IslandAutoHide => 27,
        Label::IslandAutoHideDelaySecs => 28,
        Label::IslandHideInFullscreen => 29,
        Label::IslandHideWhenMaximized => 30,
        Label::IslandEnableLiquidBridge => 31,
        Label::IslandSectionBuiltin => 32,
        Label::IslandShowMediaLyrics => 33,
        Label::IslandShowNetworkSpeed => 34,
        Label::IslandShowSystemHud => 35,
        Label::IslandSectionPlugins => 36,
        Label::IslandMountedDeskHub => 37,
        Label::IslandMountedPomodoro => 38,
        Label::IslandMountedWeather => 39,
        Label::IslandMountedSystemPulse => 40,
        Label::IslandResetDetached => 41,
        Label::IslandOpenWorkshop => 42,
        Label::ShortcutToggleIsland => 43,
        Label::IslandShapeStyle => 44,
        Label::IslandShapeCapsule => 45,
        Label::IslandShapeEdgeNotch => 46,
        Label::IslandStyleFrosted => 47,
        Label::IslandColorScheme => 48,
        Label::IslandColorSystem => 49,
        Label::IslandColorLight => 50,
        Label::IslandColorDark => 51,
        _ => return None,
    };
    Some(idx)
}

pub(super) fn text(label: Label, locale: UiLocale) -> Option<&'static str> {
    island_label_index(label).map(|idx| ISLAND_TRANSLATIONS[idx][locale.to_u8() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_island_settings_labels_cover_four_locales_cleanly() {
        let labels = [
            Label::NanoIslandGroup,
            Label::IslandGeneral,
            Label::IslandModules,
            Label::IslandSectionGeneral,
            Label::IslandEnable,
            Label::IslandStyleMode,
            Label::IslandStyleGlass,
            Label::IslandStyleObsidian,
            Label::IslandDockMode,
            Label::IslandDockMenubarFusion,
            Label::IslandDockTopFloating,
            Label::IslandDockLeftVertical,
            Label::IslandDockRightVertical,
            Label::IslandDockBottomEdge,
            Label::IslandHorizontalAlign,
            Label::IslandAlignCenter,
            Label::IslandAlignLeft,
            Label::IslandAlignRight,
            Label::IslandScalePercent,
            Label::IslandMonitorPolicy,
            Label::IslandMonitorPrimary,
            Label::IslandMonitorFollowCursor,
            Label::IslandSectionInteraction,
            Label::IslandExpandTrigger,
            Label::IslandExpandHover,
            Label::IslandExpandClick,
            Label::IslandHoverExpandDelayMs,
            Label::IslandAutoHide,
            Label::IslandAutoHideDelaySecs,
            Label::IslandHideInFullscreen,
            Label::IslandHideWhenMaximized,
            Label::IslandEnableLiquidBridge,
            Label::IslandSectionBuiltin,
            Label::IslandShowMediaLyrics,
            Label::IslandShowNetworkSpeed,
            Label::IslandShowSystemHud,
            Label::IslandSectionPlugins,
            Label::IslandMountedDeskHub,
            Label::IslandMountedPomodoro,
            Label::IslandMountedWeather,
            Label::IslandMountedSystemPulse,
            Label::IslandResetDetached,
            Label::IslandOpenWorkshop,
            Label::ShortcutToggleIsland,
            Label::IslandShapeStyle,
            Label::IslandShapeCapsule,
            Label::IslandShapeEdgeNotch,
            Label::IslandStyleFrosted,
            Label::IslandColorScheme,
            Label::IslandColorSystem,
            Label::IslandColorLight,
            Label::IslandColorDark,
        ];
        assert_eq!(labels.len(), ISLAND_TRANSLATIONS.len());
        for lbl in labels {
            for &locale in UiLocale::ALL {
                let txt = lbl.text(locale);
                assert!(!txt.trim().is_empty(), "empty label {lbl:?} in {locale:?}");
                assert!(!txt.contains("DIP"), "layout unit DIP in `{txt}`");
                assert!(!txt.contains("::"), "Rust path `::` in `{txt}`");
                assert!(
                    !txt.match_indices("px").any(|(i, _)| {
                        txt[..i].trim_end().ends_with(|c: char| c.is_ascii_digit())
                    }),
                    "px unit in `{txt}`"
                );
            }
            assert_ne!(
                lbl.text(UiLocale::ZhCn),
                lbl.text(UiLocale::EnUs),
                "zh-CN and en-US must differ for {lbl:?}"
            );
        }
        assert_eq!(Label::NanoIslandGroup.text(UiLocale::EnUs), "NanoIsland");
        assert_eq!(Label::NanoIslandGroup.text(UiLocale::ZhCn), "灵动岛");
    }
}
