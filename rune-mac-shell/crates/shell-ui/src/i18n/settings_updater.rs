//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for Software Update.

use super::{Label, UiLocale};

#[rustfmt::skip]
static UPDATER_TRANSLATIONS: [[&str; 4]; 8] = [
    ["软件更新", "軟體更新", "軟件更新", "Software Update"],
    ["自动检查并提醒更新", "自動檢查並提醒更新", "自動檢查並提醒更新", "Automatically check and notify for updates"],
    ["发现新版本时自动更新，不再提醒", "發現新版本時自動更新，不再提醒", "發現新版本時自動更新，不再提醒", "Automatically update without asking"],
    ["更新状态", "更新狀態", "更新狀態", "Update status"],
    ["立即检查更新", "立即檢查更新", "立即檢查更新", "Check for Updates"],
    ["下载并安装更新", "下載並安裝更新", "下載並安裝更新", "Download & Install Update"],
    ["跳过此版本", "略過此版本", "跳過此版本", "Skip This Version"],
    ["前往 GitHub 发布页", "前往 GitHub 發佈頁", "前往 GitHub 發佈頁", "Open GitHub Releases"],
];

const fn updater_label_index(label: Label) -> Option<usize> {
    let idx = match label {
        Label::UpdateSection => 0,
        Label::AutoCheckUpdates => 1,
        Label::AutoInstallUpdates => 2,
        Label::UpdateStatus => 3,
        Label::CheckForUpdates => 4,
        Label::DownloadAndInstallUpdate => 5,
        Label::SkipThisVersion => 6,
        Label::OpenReleasePage => 7,
        _ => return None,
    };
    Some(idx)
}

pub(super) fn updater_label_text(label: Label, locale: UiLocale) -> Option<&'static str> {
    updater_label_index(label).map(|idx| UPDATER_TRANSLATIONS[idx][locale.to_u8() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_updater_settings_labels_cover_four_locales_cleanly() {
        let labels = [
            Label::UpdateSection,
            Label::AutoCheckUpdates,
            Label::AutoInstallUpdates,
            Label::UpdateStatus,
            Label::CheckForUpdates,
            Label::DownloadAndInstallUpdate,
            Label::SkipThisVersion,
            Label::OpenReleasePage,
        ];
        assert_eq!(labels.len(), UPDATER_TRANSLATIONS.len());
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
