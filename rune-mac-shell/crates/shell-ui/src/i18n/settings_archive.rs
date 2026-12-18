//! 4-locale settings labels (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) for NanoArchive.

use super::{Label, UiLocale};

#[rustfmt::skip]
static ARCHIVE_TRANSLATIONS: [[&str; 4]; 43] = [
    ["NanoArchive", "NanoArchive", "NanoArchive", "NanoArchive"],
    ["常规与预设", "一般與預設", "常規與預設", "General & Presets"],
    ["格式关联与系统集成", "格式關聯與系統整合", "格式關聯與系統整合", "Associations & Integration"],
    ["启用内置 NanoArchive", "啟用內建 NanoArchive", "啟用內置 NanoArchive", "Enable built-in NanoArchive"],
    ["默认使用智能解压（防炸目录 / 防套娃）", "預設使用智慧解壓縮（防散落 / 防巢狀目錄）", "預設使用智能解壓（防散落 / 防多層目錄）", "Use Smart Extract by default"],
    ["解压完成后自动打开目标文件夹", "解壓縮完成後自動開啟目標資料夾", "解壓完成後自動開啟目標資料夾", "Open destination folder after extraction"],
    ["优先在 NanoFiles 中打开目标文件夹", "優先在 NanoFiles 中開啟目標資料夾", "優先在 NanoFiles 中開啟目標資料夾", "Prefer opening destination in NanoFiles"],
    ["同名文件冲突策略", "同名檔案衝突原則", "同名檔案衝突策略", "File conflict policy"],
    ["每次询问", "每次詢問", "每次詢問", "Ask every time"],
    ["自动重命名", "自動重新命名", "自動重新命名", "Auto rename"],
    ["覆盖已有文件", "覆寫現有檔案", "覆蓋現有檔案", "Overwrite existing"],
    ["跳过已有文件", "略過現有檔案", "略過現有檔案", "Skip existing"],
    ["仅覆盖更旧文件", "僅覆寫較舊檔案", "僅覆蓋較舊檔案", "Overwrite older only"],
    ["默认文件名编码", "預設檔名編碼", "預設檔名編碼", "Default filename encoding"],
    ["解压可执行文件继承 MOTW 安全标记", "解壓縮可執行檔繼承 MOTW 安全標記", "解壓可執行檔繼承 MOTW 安全標記", "Inherit Mark of the Web (MOTW) zone"],
    ["启用压缩炸弹与异常压缩比防护", "啟用壓縮炸彈與異常壓縮比防護", "啟用壓縮炸彈與異常壓縮比防護", "Enable zip bomb guard"],
    ["默认新建压缩格式", "預設新增壓縮格式", "預設新建壓縮格式", "Default archive format"],
    ["默认压缩等级", "預設壓縮等級", "預設壓縮等級", "Default compression level"],
    ["ZIP 加密优先使用 AES-256", "ZIP 加密優先使用 AES-256", "ZIP 加密優先使用 AES-256", "Prefer AES-256 encryption for ZIP"],
    ["7z 加密时同时加密文件名", "7z 加密時同時加密檔案名稱", "7z 加密時同時加密檔案名稱", "Encrypt filenames in 7z archives"],
    ["打包自动排除系统冗余文件", "封裝自動排除系統冗餘檔案", "打包自動排除系統冗餘檔案", "Exclude OS junk files (.DS_Store, Thumbs.db)"],
    ["打包排除开发构建目录", "封裝排除開發建置目錄", "打包排除開發建置目錄", "Exclude developer build folders (target, node_modules)"],
    ["解压加密包自动尝试本地密码本", "解壓縮加密檔自動嘗試本機密碼庫", "解壓加密檔自動嘗試本機密碼本", "Auto-try saved passwords (DPAPI vault)"],
    ["清空本地密码本", "清除本機密碼庫", "清除本機密碼本", "Clear saved password vault"],
    ["默认显示左侧包内目录树", "預設顯示左側壓縮檔目錄樹", "預設顯示左側壓縮檔目錄樹", "Show archive folder tree sidebar"],
    ["NanoFiles 中双击压缩包行为", "在 NanoFiles 中按兩下壓縮檔行為", "在 NanoFiles 中雙擊壓縮檔行為", "Double-click archive in NanoFiles"],
    ["在 NanoFiles 中虚拟浏览", "在 NanoFiles 中虛擬瀏覽", "在 NanoFiles 中虛擬瀏覽", "Browse virtually in NanoFiles"],
    ["用 NanoArchive 独立窗口打开", "以 NanoArchive 獨立視窗開啟", "用 NanoArchive 獨立視窗開啟", "Open in NanoArchive window"],
    ["批量任务最大并发数", "批次工作最大並行數", "批量任務最大並行數", "Maximum parallel batch tasks"],
    ["注册当前用户压缩格式关联", "註冊目前使用者壓縮格式關聯", "註冊目前用戶壓縮格式關聯", "Register per-user archive file associations"],
    ["系统格式关联状态", "系統格式關聯狀態", "系統格式關聯狀態", "File association status"],
    ["打开 Windows 默认应用设置", "開啟 Windows 預設應用程式設定", "開啟 Windows 預設應用程式設定", "Open Windows Default Apps"],
    ["注册资源管理器级联右键菜单", "註冊檔案總管階層式右鍵選單", "註冊檔案總管級聯右鍵選單", "Register File Explorer context menu"],
    ["外部 7-Zip 增强后端状态", "外部 7-Zip 增強後端狀態", "外部 7-Zip 增強後端狀態", "External 7-Zip backend status"],
    ["取消关联并恢复原系统设置", "取消關聯並還原原始系統設定", "取消關聯並還原原有系統設定", "Unregister and restore associations"],
    ["打开 NanoArchive", "開啟 NanoArchive", "開啟 NanoArchive", "Open NanoArchive"],
    ["NanoArchive 压缩工具", "NanoArchive 壓縮工具", "NanoArchive 壓縮工具", "NanoArchive"],
    ["导入任务栏固定应用", "匯入工作列釘選 App", "匯入工作列釘選 App", "Import taskbar pinned apps"],
    ["任务栏固定应用与常用应用", "工作列釘選與常用 App", "工作列釘選與常用 App", "Taskbar pinned & frequent apps"],
    ["仅手动管理", "僅手動管理", "僅手動管理", "Manual only"],
    ["开始菜单与商店应用", "開始功能表與商店 App", "開始功能表與商店 App", "Start Menu & Store apps"],
    ["按 Win 键打开开始菜单", "按 Win 鍵開啟開始功能表", "按 Win 鍵開啟開始功能表", "Open Start Menu with Win key"],
    ["重新打开首次使用引导", "重新開啟首次使用引導", "重新開啟首次使用引導", "Reopen First-Launch Guide"],
];

const fn archive_label_index(label: Label) -> Option<usize> {
    let idx = match label {
        Label::NanoArchive => 0,
        Label::ArchiveGeneral => 1,
        Label::ArchiveAssociation => 2,
        Label::ArchiveEnabled => 3,
        Label::ArchiveSmartExtract => 4,
        Label::ArchiveOpenDest => 5,
        Label::ArchiveOpenInNanoFiles => 6,
        Label::ArchiveConflictPolicy => 7,
        Label::ArchiveConflictAsk => 8,
        Label::ArchiveConflictRename => 9,
        Label::ArchiveConflictOverwrite => 10,
        Label::ArchiveConflictSkip => 11,
        Label::ArchiveConflictOlder => 12,
        Label::ArchiveDefaultCodepage => 13,
        Label::ArchiveInheritMotw => 14,
        Label::ArchiveZipBombGuard => 15,
        Label::ArchiveDefaultFormat => 16,
        Label::ArchiveCompressLevel => 17,
        Label::ArchiveZipAes256 => 18,
        Label::ArchiveSevenzEncryptNames => 19,
        Label::ArchiveExcludeOsJunk => 20,
        Label::ArchiveExcludeDevDirs => 21,
        Label::ArchiveAutoTryVault => 22,
        Label::ArchiveClearVault => 23,
        Label::ArchiveShowTreeSidebar => 24,
        Label::ArchiveDoubleClickMode => 25,
        Label::ArchiveBrowseVirtual => 26,
        Label::ArchiveOpenStandalone => 27,
        Label::ArchiveMaxParallelTasks => 28,
        Label::ArchiveRegisterAssoc => 29,
        Label::ArchiveAssocStatus => 30,
        Label::ArchiveOpenDefaultApps => 31,
        Label::ArchiveRegisterExplorerMenu => 32,
        Label::ArchiveExternal7zStatus => 33,
        Label::ArchiveRestoreAssoc => 34,
        Label::ShortcutOpenArchive => 35,
        Label::RadialBuiltinArchive => 36,
        Label::ImportTaskbar => 37,
        Label::TaskbarFrequent => 38,
        Label::DockManualOnly => 39,
        Label::LauncherStartStore => 40,
        Label::StartMenuWinKey => 41,
        Label::ReopenOnboarding => 42,
        _ => return None,
    };
    Some(idx)
}

pub(super) fn archive_label_text(label: Label, locale: UiLocale) -> &'static str {
    let idx = archive_label_index(label)
        .expect("all archive settings Label variants must be mapped in settings_archive.rs");
    ARCHIVE_TRANSLATIONS[idx][locale.to_u8() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_archive_settings_labels_cover_four_locales_cleanly() {
        let labels = [
            Label::NanoArchive,
            Label::ArchiveGeneral,
            Label::ArchiveAssociation,
            Label::ArchiveEnabled,
            Label::ArchiveSmartExtract,
            Label::ArchiveOpenDest,
            Label::ArchiveOpenInNanoFiles,
            Label::ArchiveConflictPolicy,
            Label::ArchiveConflictAsk,
            Label::ArchiveConflictRename,
            Label::ArchiveConflictOverwrite,
            Label::ArchiveConflictSkip,
            Label::ArchiveConflictOlder,
            Label::ArchiveDefaultCodepage,
            Label::ArchiveInheritMotw,
            Label::ArchiveZipBombGuard,
            Label::ArchiveDefaultFormat,
            Label::ArchiveCompressLevel,
            Label::ArchiveZipAes256,
            Label::ArchiveSevenzEncryptNames,
            Label::ArchiveExcludeOsJunk,
            Label::ArchiveExcludeDevDirs,
            Label::ArchiveAutoTryVault,
            Label::ArchiveClearVault,
            Label::ArchiveShowTreeSidebar,
            Label::ArchiveDoubleClickMode,
            Label::ArchiveBrowseVirtual,
            Label::ArchiveOpenStandalone,
            Label::ArchiveMaxParallelTasks,
            Label::ArchiveRegisterAssoc,
            Label::ArchiveAssocStatus,
            Label::ArchiveOpenDefaultApps,
            Label::ArchiveRegisterExplorerMenu,
            Label::ArchiveExternal7zStatus,
            Label::ArchiveRestoreAssoc,
            Label::ShortcutOpenArchive,
            Label::RadialBuiltinArchive,
            Label::ImportTaskbar,
            Label::TaskbarFrequent,
            Label::DockManualOnly,
            Label::LauncherStartStore,
            Label::StartMenuWinKey,
            Label::ReopenOnboarding,
        ];
        assert_eq!(labels.len(), ARCHIVE_TRANSLATIONS.len());
        for lbl in labels {
            for &locale in UiLocale::ALL {
                let text = lbl.text(locale);
                assert!(!text.trim().is_empty(), "empty label {lbl:?} in {locale:?}");
                assert!(!text.contains("DIP"), "layout unit DIP in `{text}`");
                assert!(!text.contains("::"), "Rust path `::` in `{text}`");
            }
            if lbl != Label::NanoArchive {
                assert_ne!(
                    lbl.text(UiLocale::ZhCn),
                    lbl.text(UiLocale::EnUs),
                    "zh-CN and en-US must differ for {lbl:?}"
                );
            }
        }
        assert_eq!(Label::ShortcutOpenArchive.text(UiLocale::EnUs), "Open NanoArchive");
        assert_eq!(Label::ArchiveGeneral.text(UiLocale::ZhCn), "常规与预设");
    }
}
