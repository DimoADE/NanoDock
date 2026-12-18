//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for NanoAppManager.

use super::{Label, UiLocale};

#[rustfmt::skip]
static APPMGR_TRANSLATIONS: [[&str; 4]; 21] = [
    ["NanoAppManager", "NanoAppManager", "NanoAppManager", "NanoAppManager"],
    ["应用管理与卸载", "應用程式管理與解除安裝", "應用程式管理與移除", "App Manager & Uninstall"],
    ["启用内置 NanoAppManager", "啟用內建 NanoAppManager", "啟用內置 NanoAppManager", "Enable built-in NanoAppManager"],
    ["默认应用排序", "預設應用程式排序", "預設應用程式排序", "Default app sort order"],
    ["占用空间", "佔用空間", "佔用空間", "Disk space"],
    ["可清理缓存", "可清理快取", "可清理快取", "Cleanable cache"],
    ["应用名称", "應用程式名稱", "應用程式名稱", "Application name"],
    ["安装日期", "安裝日期", "安裝日期", "Install date"],
    ["卸载后自动扫描残留文件与注册表", "解除安裝後自動掃描殘留檔案與登錄檔", "移除後自動掃描殘留檔案與登錄檔", "Scan leftover files & registry after uninstall"],
    ["清理残留前先移入可还原隔离区", "清理殘留前先移入可還原隔離區", "清理殘留前先移入可還原隔離區", "Quarantine leftovers before deleting"],
    ["隔离区自动保留天数", "隔離區自動保留天數", "隔離區自動保留日數", "Quarantine retention (days)"],
    ["保护关键 Windows 系统路径（始终启用）", "保護關鍵 Windows 系統路徑（一律啟用）", "保護關鍵 Windows 系統路徑（永遠啟用）", "Protect critical Windows system paths (always on)"],
    ["默认应用数据迁移目录", "預設應用程式資料移轉目錄", "預設應用程式資料遷移目錄", "Default app data migration folder"],
    ["显示隐藏的系统组件", "顯示隱藏的系統元件", "顯示隱藏的系統組件", "Show hidden system components"],
    ["启动台与 Dock 卸载操作交由 NanoAppManager", "啟動台與 Dock 解除安裝交由 NanoAppManager", "啟動台與 Dock 移除操作交由 NanoAppManager", "Handle Launchpad & Dock uninstalls in NanoAppManager"],
    ["向 Spotlight 提供应用列表与快捷操作", "向 Spotlight 提供應用程式清單與快速動作", "向 Spotlight 提供應用程式清單與快捷操作", "Index installed apps & actions for Spotlight"],
    ["强制卸载前弹出二次确认", "強制解除安裝前顯示再次確認", "強制移除前顯示再次確認", "Confirm before force uninstall"],
    ["立即打开 NanoAppManager", "立即開啟 NanoAppManager", "立即開啟 NanoAppManager", "Open NanoAppManager Now"],
    ["清空隔离区历史文件", "清空隔離區歷史檔案", "清空隔離區歷史檔案", "Empty Quarantine History"],
    ["打开 NanoAppManager", "開啟 NanoAppManager", "開啟 NanoAppManager", "Open NanoAppManager"],
    ["NanoAppManager 应用管理", "NanoAppManager 應用程式管理", "NanoAppManager 應用程式管理", "NanoAppManager"],
];

const fn appmgr_label_index(label: Label) -> Option<usize> {
    let idx = match label {
        Label::NanoAppManager => 0,
        Label::AppMgrGeneral => 1,
        Label::AppMgrEnabled => 2,
        Label::AppMgrDefaultSort => 3,
        Label::AppMgrSortSize => 4,
        Label::AppMgrSortCache => 5,
        Label::AppMgrSortName => 6,
        Label::AppMgrSortDate => 7,
        Label::AppMgrScanLeftovers => 8,
        Label::AppMgrAutoQuarantine => 9,
        Label::AppMgrRetentionDays => 10,
        Label::AppMgrProtectSystemPaths => 11,
        Label::AppMgrMigrationRoot => 12,
        Label::AppMgrShowSystemComponents => 13,
        Label::AppMgrInterceptLaunchpad => 14,
        Label::AppMgrIndexSpotlight => 15,
        Label::AppMgrConfirmForceUninstall => 16,
        Label::AppMgrOpenWindow => 17,
        Label::AppMgrEmptyQuarantine => 18,
        Label::ShortcutOpenAppManager => 19,
        Label::RadialBuiltinAppManager => 20,
        _ => return None,
    };
    Some(idx)
}

pub(super) fn appmgr_label_text(label: Label, locale: UiLocale) -> Option<&'static str> {
    let idx = appmgr_label_index(label)?;
    Some(APPMGR_TRANSLATIONS[idx][locale.to_u8() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_appmgr_settings_labels_cover_four_locales_cleanly() {
        let labels = [
            Label::NanoAppManager,
            Label::AppMgrGeneral,
            Label::AppMgrEnabled,
            Label::AppMgrDefaultSort,
            Label::AppMgrSortSize,
            Label::AppMgrSortCache,
            Label::AppMgrSortName,
            Label::AppMgrSortDate,
            Label::AppMgrScanLeftovers,
            Label::AppMgrAutoQuarantine,
            Label::AppMgrRetentionDays,
            Label::AppMgrProtectSystemPaths,
            Label::AppMgrMigrationRoot,
            Label::AppMgrShowSystemComponents,
            Label::AppMgrInterceptLaunchpad,
            Label::AppMgrIndexSpotlight,
            Label::AppMgrConfirmForceUninstall,
            Label::AppMgrOpenWindow,
            Label::AppMgrEmptyQuarantine,
            Label::ShortcutOpenAppManager,
            Label::RadialBuiltinAppManager,
        ];
        assert_eq!(labels.len(), APPMGR_TRANSLATIONS.len());
        for lbl in labels {
            for &locale in UiLocale::ALL {
                let text = lbl.text(locale);
                assert!(!text.trim().is_empty(), "empty label {lbl:?} in {locale:?}");
                assert!(!text.contains("DIP"), "layout unit DIP in `{text}`");
                assert!(!text.contains("px"), "layout unit px in `{text}`");
                assert!(!text.contains("::"), "Rust path in `{text}`");
            }
            if lbl != Label::NanoAppManager {
                assert_ne!(
                    lbl.text(UiLocale::ZhCn),
                    lbl.text(UiLocale::EnUs),
                    "zh-CN and en-US must differ for {lbl:?}"
                );
            }
        }
        assert!(Label::AppMgrGeneral.text(UiLocale::ZhCn).contains("应用管理"));
        assert!(Label::AppMgrGeneral.text(UiLocale::ZhCn).contains("卸载"));
        assert!(Label::AppMgrGeneral.text(UiLocale::EnUs).contains("App Manager"));
        assert!(Label::AppMgrScanLeftovers.text(UiLocale::ZhCn).contains("残留"));
        assert_eq!(
            Label::ShortcutOpenAppManager.text(UiLocale::EnUs),
            "Open NanoAppManager"
        );
    }
}
