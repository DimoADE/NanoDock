//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for MenuBar tray
//! Dynamic Island avoidance mode.

use super::{Label, UiLocale};

#[rustfmt::skip]
static TRAY_ISLAND_TRANSLATIONS: [[&str; 4]; 3] = [
    ["避让灵动岛方式", "避讓靈動島方式", "避讓靈動島方式", "Dynamic Island avoidance"],
    ["跳过灵动岛区域", "跳過靈動島區域", "跳過靈動島區域", "Skip Island area"],
    ["收纳到图标集", "收納到圖示集", "收納到圖示集", "Group into icon collection"],
];

const fn tray_island_label_index(label: Label) -> Option<usize> {
    let idx = match label {
        Label::TrayIslandAvoidance => 0,
        Label::TrayAvoidSkipIsland => 1,
        Label::TrayAvoidIconCollection => 2,
        _ => return None,
    };
    Some(idx)
}

pub(super) fn tray_island_label_text(label: Label, locale: UiLocale) -> Option<&'static str> {
    tray_island_label_index(label)
        .map(|idx| TRAY_ISLAND_TRANSLATIONS[idx][locale.to_u8() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_island_avoidance_labels_cover_four_locales_cleanly() {
        let labels = [
            Label::TrayIslandAvoidance,
            Label::TrayAvoidSkipIsland,
            Label::TrayAvoidIconCollection,
        ];
        assert_eq!(labels.len(), TRAY_ISLAND_TRANSLATIONS.len());
        for lbl in labels {
            for &locale in UiLocale::ALL {
                let text = lbl.text(locale);
                assert!(!text.trim().is_empty(), "empty label {lbl:?} in {locale:?}");
                assert!(!text.contains("DIP"), "layout unit DIP in `{text}`");
                assert!(!text.contains("::"), "Rust path `::` in `{text}`");
            }
            assert_ne!(
                lbl.text(UiLocale::ZhCn),
                lbl.text(UiLocale::EnUs),
                "zh-CN and en-US must differ for {lbl:?}"
            );
        }
    }
}
