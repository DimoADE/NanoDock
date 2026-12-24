//! Strongly typed, 4-locale (`zh-CN` / `zh-TW` / `zh-HK` / `en-US`) user-facing messages
//! and structured error codes shared across NanoDock OS services, Widget Gallery / Workshop,
//! and NanoIsland ecosystem bridges.

use std::fmt;

use super::UiLocale;

/// Structured user-facing message and error catalog with complete four-locale rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppUserError {
    // ── Bluetooth (os_services/bluetooth.rs) ────────────────────────────────
    BluetoothNoAdapter,
    BluetoothRadioAccessDenied(String),
    BluetoothToggleFailed(String),
    BluetoothPaired,
    BluetoothAlreadyPaired,
    BluetoothPairingRejected,
    BluetoothPinRequiredOpenSettings,
    BluetoothPairingFailedCode(i32),
    BluetoothPinCodeCheck(String),
    BluetoothPairingStartFailed(String),
    BluetoothDeviceFindFailed(String),
    BluetoothUnpairFailed(String),
    BluetoothUnpairStatusFailed(i32),
    BluetoothAudioConnectUnsupported,
    BluetoothAudioDisconnectUnsupported,

    // ── Widget Gallery & Island Account Studio (widgets/gallery.rs) ─────────
    WidgetDesktopLayoutChanged,
    WidgetMonitorDisconnected,
    WidgetNotificationLayoutChanged,
    WidgetAlreadyRemoved,
    WidgetDesktopSpaceInsufficient,
    IslandMailAccountSaved,
    IslandMailAccountRemoved,
    IslandMailSyncTriggered,
    IslandCalendarAccountSaved,
    IslandCalendarAccountRemoved,
    IslandCalendarSyncTriggered,
    IslandAiAccountSaved,
    IslandAiAccountRemoved,
    IslandAiSyncTriggered,

    // ── Widget Workshop (widgets/workshop_host.rs) ──────────────────────────
    WorkshopCompileError {
        line: u32,
        col: u32,
        message: String,
    },
    WorkshopPreflightFailed,
    WorkshopPreflightFailedAt {
        line: u32,
        col: u32,
        message: String,
    },
    WorkshopRemoteCompileFailed,
    WorkshopRemoteCompileFailedAt {
        line: u32,
        col: u32,
        message: String,
    },
    WorkshopCatalogItemNotFound(String),
    WorkshopCatalogMissingScriptUrl(String),
    WorkshopRuntimeClosed,
    WorkshopControllerUninitialized,
    WorkshopStarterCreated(String),
    WorkshopInstalled(String),
    WorkshopDeleted(String),
    WorkshopScriptNotFound(String),
    WorkshopOpenedForEdit(String),
    WorkshopScriptsFolderOpened,
    WorkshopCatalogSynced,
    WorkshopLocalScriptsRefreshed,
    WorkshopDevModeEnabled,
    WorkshopDevModeDisabled,

    // ── Island Ecosystem Bridge (island_window/ecosystem_bridge.rs) ─────────
    IslandFilePathEmpty,
    IslandFileOpened,
    IslandFileOpenFailed(String),
    IslandRevealedInNanoFiles,
    IslandRevealedInExplorer,
    IslandFileRevealFailed(String),
    IslandShelfFilesMissingForArchive,
    IslandArchivePreparing {
        count: usize,
        format_badge: String,
    },
    IslandArchiveProgressItems {
        completed: usize,
        total: usize,
    },
    IslandArchiveStartThreadFailed(String),
    IslandArchivePackingBackground(String),
    IslandShelfEmptyNothingToSync,
    IslandShelfSyncedWithClipboard(usize),
    IslandShelfOpenedNanoFiles(usize),
    IslandShelfCopiedToClipboard(usize),
    IslandShelfSyncFailed,
    IslandOcrNoTextFound,
    IslandOcrExtractedChars(usize),
    IslandOcrUnavailable(String),
    IslandPinImagePrepFailed(String),
    IslandPinImageSuccess,
    IslandPinImageCopiedFallback,
    IslandImagePathEmpty,
    IslandImageReadFailed(String),
    IslandNetworkOffline,
    IslandNetworkDirect,
    IslandNetworkSystemProxy,
}

impl AppUserError {
    /// Renders this user message or error in the requested [`UiLocale`] with full
    /// four-locale coverage (`ZhCn`, `ZhTw`, `ZhHk`, `EnUs`).
    pub fn localize(&self, locale: UiLocale) -> String {
        match self {
            Self::BluetoothNoAdapter
            | Self::BluetoothRadioAccessDenied(_)
            | Self::BluetoothToggleFailed(_)
            | Self::BluetoothPaired
            | Self::BluetoothAlreadyPaired
            | Self::BluetoothPairingRejected
            | Self::BluetoothPinRequiredOpenSettings
            | Self::BluetoothPairingFailedCode(_)
            | Self::BluetoothPinCodeCheck(_)
            | Self::BluetoothPairingStartFailed(_)
            | Self::BluetoothDeviceFindFailed(_)
            | Self::BluetoothUnpairFailed(_)
            | Self::BluetoothUnpairStatusFailed(_)
            | Self::BluetoothAudioConnectUnsupported
            | Self::BluetoothAudioDisconnectUnsupported => self.localize_bluetooth(locale),

            Self::WidgetDesktopLayoutChanged
            | Self::WidgetMonitorDisconnected
            | Self::WidgetNotificationLayoutChanged
            | Self::WidgetAlreadyRemoved
            | Self::WidgetDesktopSpaceInsufficient
            | Self::IslandMailAccountSaved
            | Self::IslandMailAccountRemoved
            | Self::IslandMailSyncTriggered
            | Self::IslandCalendarAccountSaved
            | Self::IslandCalendarAccountRemoved
            | Self::IslandCalendarSyncTriggered
            | Self::IslandAiAccountSaved
            | Self::IslandAiAccountRemoved
            | Self::IslandAiSyncTriggered => self.localize_gallery(locale),

            Self::WorkshopCompileError { .. }
            | Self::WorkshopPreflightFailed
            | Self::WorkshopPreflightFailedAt { .. }
            | Self::WorkshopRemoteCompileFailed
            | Self::WorkshopRemoteCompileFailedAt { .. }
            | Self::WorkshopCatalogItemNotFound(_)
            | Self::WorkshopCatalogMissingScriptUrl(_)
            | Self::WorkshopRuntimeClosed
            | Self::WorkshopControllerUninitialized
            | Self::WorkshopStarterCreated(_)
            | Self::WorkshopInstalled(_)
            | Self::WorkshopDeleted(_)
            | Self::WorkshopScriptNotFound(_)
            | Self::WorkshopOpenedForEdit(_)
            | Self::WorkshopScriptsFolderOpened
            | Self::WorkshopCatalogSynced
            | Self::WorkshopLocalScriptsRefreshed
            | Self::WorkshopDevModeEnabled
            | Self::WorkshopDevModeDisabled => self.localize_workshop(locale),

            Self::IslandFilePathEmpty
            | Self::IslandFileOpened
            | Self::IslandFileOpenFailed(_)
            | Self::IslandRevealedInNanoFiles
            | Self::IslandRevealedInExplorer
            | Self::IslandFileRevealFailed(_)
            | Self::IslandShelfFilesMissingForArchive
            | Self::IslandArchivePreparing { .. }
            | Self::IslandArchiveProgressItems { .. }
            | Self::IslandArchiveStartThreadFailed(_)
            | Self::IslandArchivePackingBackground(_)
            | Self::IslandShelfEmptyNothingToSync
            | Self::IslandShelfSyncedWithClipboard(_)
            | Self::IslandShelfOpenedNanoFiles(_)
            | Self::IslandShelfCopiedToClipboard(_)
            | Self::IslandShelfSyncFailed => self.localize_island_files(locale),

            Self::IslandOcrNoTextFound
            | Self::IslandOcrExtractedChars(_)
            | Self::IslandOcrUnavailable(_)
            | Self::IslandPinImagePrepFailed(_)
            | Self::IslandPinImageSuccess
            | Self::IslandPinImageCopiedFallback
            | Self::IslandImagePathEmpty
            | Self::IslandImageReadFailed(_)
            | Self::IslandNetworkOffline
            | Self::IslandNetworkDirect
            | Self::IslandNetworkSystemProxy => self.localize_island_media_and_net(locale),
        }
    }

    fn localize_bluetooth(&self, locale: UiLocale) -> String {
        match self {
            Self::BluetoothNoAdapter => pick(
                locale,
                "未找到蓝牙硬件适配器",
                "找不到藍牙硬體介面卡",
                "找不到藍牙硬件適配器",
                "No Bluetooth hardware adapter found",
            ),
            Self::BluetoothRadioAccessDenied(detail) => match locale {
                UiLocale::ZhCn => format!("蓝牙无线电返回异常状态：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("藍牙無線電傳回異常狀態：{detail}"),
                UiLocale::EnUs => format!("Bluetooth radio returned unexpected status: {detail}"),
            },
            Self::BluetoothToggleFailed(detail) => match locale {
                UiLocale::ZhCn => format!("切换蓝牙状态失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("切換藍牙狀態失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to toggle Bluetooth state: {detail}"),
            },
            Self::BluetoothPaired => pick(
                locale,
                "蓝牙设备已配对",
                "藍牙裝置已配對",
                "藍牙裝置已配對",
                "Bluetooth device paired",
            ),
            Self::BluetoothAlreadyPaired => pick(
                locale,
                "该设备已完成配对",
                "此裝置已完成配對",
                "此裝置已完成配對",
                "Device is already paired",
            ),
            Self::BluetoothPairingRejected => pick(
                locale,
                "设备拒绝了配对请求",
                "裝置拒絕了配對要求",
                "裝置拒絕了配對請求",
                "Pairing request was rejected by the device",
            ),
            Self::BluetoothPinRequiredOpenSettings => pick(
                locale,
                "此设备需要输入 PIN 码，正在打开系统蓝牙设置…",
                "此裝置需要輸入 PIN 碼，正在開啟系統藍牙設定…",
                "此裝置需要輸入 PIN 碼，正在開啟系統藍牙設定…",
                "This device requires a PIN code. Opening Windows Bluetooth Settings…",
            ),
            Self::BluetoothPairingFailedCode(code) => match locale {
                UiLocale::ZhCn => format!("配对未成功（状态码 {code}）"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("配對未成功（狀態碼 {code}）"),
                UiLocale::EnUs => format!("Pairing failed (status code {code})"),
            },
            Self::BluetoothPinCodeCheck(pin) => match locale {
                UiLocale::ZhCn => format!("配对 PIN 码：{pin}（请与设备核对）"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("配對 PIN 碼：{pin}（請與裝置核對）"),
                UiLocale::EnUs => format!("Pairing PIN: {pin} (verify on your device)"),
            },
            Self::BluetoothPairingStartFailed(detail) => match locale {
                UiLocale::ZhCn => format!("无法发起配对：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("無法發起配對：{detail}"),
                UiLocale::EnUs => format!("Could not start pairing: {detail}"),
            },
            Self::BluetoothDeviceFindFailed(detail) => match locale {
                UiLocale::ZhCn => format!("查找设备失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("尋找裝置失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to locate device: {detail}"),
            },
            Self::BluetoothUnpairFailed(detail) => match locale {
                UiLocale::ZhCn => format!("移除配对失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("移除配對失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to unpair device: {detail}"),
            },
            Self::BluetoothUnpairStatusFailed(code) => match locale {
                UiLocale::ZhCn => format!("未能移除设备（状态码 {code}）"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("未能移除裝置（狀態碼 {code}）"),
                UiLocale::EnUs => format!("Could not remove device (status code {code})"),
            },
            Self::BluetoothAudioConnectUnsupported => pick(
                locale,
                "该设备未暴露蓝牙音频连接接口，请直接在设备上发起连接或前往蓝牙设置",
                "此裝置未提供藍牙音訊連線介面，請直接在裝置上連線或前往藍牙設定",
                "此裝置未提供藍牙音訊連接介面，請直接在裝置上連接或前往藍牙設定",
                "This device does not expose a quick Bluetooth audio connect interface. Connect from the device or open Bluetooth Settings.",
            ),
            Self::BluetoothAudioDisconnectUnsupported => pick(
                locale,
                "该设备不支持快速断开音频接口，请在系统蓝牙设置中断开",
                "此裝置不支援快速中斷音訊連線，請在系統藍牙設定中中斷連線",
                "此裝置不支援快速中斷音訊連接，請在系統藍牙設定中中斷連接",
                "This device does not support quick Bluetooth audio disconnect. Disconnect in Windows Bluetooth Settings.",
            ),
            _ => unreachable!(),
        }
    }

    fn localize_gallery(&self, locale: UiLocale) -> String {
        match self {
            Self::WidgetDesktopLayoutChanged => pick(
                locale,
                "桌面布局已改变，请重新打开小组件库",
                "桌面版面配置已變更，請重新開啟小工具庫",
                "桌面佈局已變更，請重新開啟小工具庫",
                "Desktop layout changed. Please reopen the Widget Gallery.",
            ),
            Self::WidgetMonitorDisconnected => pick(
                locale,
                "显示器已断开",
                "顯示器已中斷連線",
                "顯示器已中斷連接",
                "Display disconnected",
            ),
            Self::WidgetNotificationLayoutChanged => pick(
                locale,
                "通知中心布局已改变，请重新打开小组件库",
                "通知中心版面配置已變更，請重新開啟小工具庫",
                "通知中心佈局已變更，請重新開啟小工具庫",
                "Notification Center layout changed. Please reopen the Widget Gallery.",
            ),
            Self::WidgetAlreadyRemoved => pick(
                locale,
                "小组件已移除",
                "小工具已移除",
                "小工具已移除",
                "Widget has already been removed",
            ),
            Self::WidgetDesktopSpaceInsufficient => pick(
                locale,
                "桌面空间不足，请移除小组件或选择较小尺寸",
                "桌面空間不足，請移除小工具或選擇較小尺寸",
                "桌面空間不足，請移除小工具或選擇較小尺寸",
                "Not enough space on desktop. Remove a widget or choose a smaller size.",
            ),
            Self::IslandMailAccountSaved => pick(
                locale,
                "邮箱账号已保存并开始同步",
                "電子郵件帳號已儲存並開始同步",
                "電郵帳戶已儲存並開始同步",
                "Mail account saved and syncing",
            ),
            Self::IslandMailAccountRemoved => pick(
                locale,
                "已移除邮箱账号",
                "已移除電子郵件帳號",
                "已移除電郵帳戶",
                "Mail account removed",
            ),
            Self::IslandMailSyncTriggered => pick(
                locale,
                "已触发邮箱同步",
                "已觸發電子郵件同步",
                "已觸發電郵同步",
                "Mail sync triggered",
            ),
            Self::IslandCalendarAccountSaved => pick(
                locale,
                "日历源已保存并开始同步",
                "行事曆來源已儲存並開始同步",
                "日曆來源已儲存並開始同步",
                "Calendar source saved and syncing",
            ),
            Self::IslandCalendarAccountRemoved => pick(
                locale,
                "已移除日历源",
                "已移除行事曆來源",
                "已移除日曆來源",
                "Calendar source removed",
            ),
            Self::IslandCalendarSyncTriggered => pick(
                locale,
                "已触发日历同步",
                "已觸發行事曆同步",
                "已觸發日曆同步",
                "Calendar sync triggered",
            ),
            Self::IslandAiAccountSaved => pick(
                locale,
                "AI 账号已保存并刷新额度",
                "AI 帳號已儲存並重新整理額度",
                "AI 帳戶已儲存並重新整理額度",
                "AI account saved and refreshing quota",
            ),
            Self::IslandAiAccountRemoved => pick(
                locale,
                "已移除 AI 账号",
                "已移除 AI 帳號",
                "已移除 AI 帳戶",
                "AI account removed",
            ),
            Self::IslandAiSyncTriggered => pick(
                locale,
                "已触发 AI 额度刷新",
                "已觸發 AI 額度重新整理",
                "已觸發 AI 額度重新整理",
                "AI quota refresh triggered",
            ),
            _ => unreachable!(),
        }
    }

    fn localize_workshop(&self, locale: UiLocale) -> String {
        match self {
            Self::WorkshopCompileError { line, col, message } => match locale {
                UiLocale::ZhCn => format!("编译错误 L{line}:{col}: {message}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("編譯錯誤 L{line}:{col}: {message}"),
                UiLocale::EnUs => format!("Compile error L{line}:{col}: {message}"),
            },
            Self::WorkshopPreflightFailed => pick(
                locale,
                "脚本预检失败",
                "指令碼預檢失敗",
                "腳本預檢失敗",
                "Script preflight check failed",
            ),
            Self::WorkshopPreflightFailedAt { line, col, message } => match locale {
                UiLocale::ZhCn => format!("脚本预检失败 (L{line}:{col}): {message}"),
                UiLocale::ZhTw => format!("指令碼預檢失敗 (L{line}:{col}): {message}"),
                UiLocale::ZhHk => format!("腳本預檢失敗 (L{line}:{col}): {message}"),
                UiLocale::EnUs => format!("Script preflight check failed (L{line}:{col}): {message}"),
            },
            Self::WorkshopRemoteCompileFailed => pick(
                locale,
                "远端脚本编译失败",
                "遠端指令碼編譯失敗",
                "遠端腳本編譯失敗",
                "Remote script compilation failed",
            ),
            Self::WorkshopRemoteCompileFailedAt { line, col, message } => match locale {
                UiLocale::ZhCn => format!("远端脚本编译失败 (L{line}:{col}): {message}"),
                UiLocale::ZhTw => format!("遠端指令碼編譯失敗 (L{line}:{col}): {message}"),
                UiLocale::ZhHk => format!("遠端腳本編譯失敗 (L{line}:{col}): {message}"),
                UiLocale::EnUs => format!("Remote script compilation failed (L{line}:{col}): {message}"),
            },
            Self::WorkshopCatalogItemNotFound(id) => match locale {
                UiLocale::ZhCn => format!("工坊中未找到 `{id}`"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("工坊中找不到 `{id}`"),
                UiLocale::EnUs => format!("Workshop item `{id}` not found"),
            },
            Self::WorkshopCatalogMissingScriptUrl(id) => match locale {
                UiLocale::ZhCn => format!("工坊条目 `{id}` 缺少脚本地址"),
                UiLocale::ZhTw => format!("工坊項目 `{id}` 缺少指令碼網址"),
                UiLocale::ZhHk => format!("工坊項目 `{id}` 缺少腳本網址"),
                UiLocale::EnUs => format!("Workshop item `{id}` is missing a script URL"),
            },
            Self::WorkshopRuntimeClosed => pick(
                locale,
                "NanoDock 运行时已关闭",
                "NanoDock 執行階段已關閉",
                "NanoDock 執行階段已關閉",
                "NanoDock runtime is closed",
            ),
            Self::WorkshopControllerUninitialized => pick(
                locale,
                "小组件控制器未初始化",
                "小工具控制器尚未初始化",
                "小工具控制器尚未初始化",
                "Widget controller is not initialized",
            ),
            Self::WorkshopStarterCreated(id) => match locale {
                UiLocale::ZhCn => {
                    format!("已创建 `{id}.rn` 并打开编辑器，保存即 100ms 热重载生效！")
                }
                UiLocale::ZhTw | UiLocale::ZhHk => {
                    format!("已建立 `{id}.rn` 並開啟編輯器，儲存後 100ms 內熱重載生效！")
                }
                UiLocale::EnUs => {
                    format!("Created `{id}.rn` and opened editor. Changes hot-reload within 100ms on save!")
                }
            },
            Self::WorkshopInstalled(id) => match locale {
                UiLocale::ZhCn => {
                    format!("已安全安装 `{id}.rn`！点击「+ 添加」并保存即可放上桌面。")
                }
                UiLocale::ZhTw => {
                    format!("已安全安裝 `{id}.rn`！點按「+ 新增」並儲存即可放到桌面。")
                }
                UiLocale::ZhHk => {
                    format!("已安全安裝 `{id}.rn`！按「+ 新增」並儲存即可放到桌面。")
                }
                UiLocale::EnUs => {
                    format!("Safely installed `{id}.rn`! Click '+ Add' and save to place it on your desktop.")
                }
            },
            Self::WorkshopDeleted(id) => match locale {
                UiLocale::ZhCn => format!("已卸载并删除自定义小组件 `{id}.rn`"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("已解除安裝並刪除自訂小工具 `{id}.rn`"),
                UiLocale::EnUs => format!("Uninstalled and removed custom widget `{id}.rn`"),
            },
            Self::WorkshopScriptNotFound(path) => match locale {
                UiLocale::ZhCn => format!("找不到脚本 `{path}`"),
                UiLocale::ZhTw => format!("找不到指令碼 `{path}`"),
                UiLocale::ZhHk => format!("找不到腳本 `{path}`"),
                UiLocale::EnUs => format!("Script not found: `{path}`"),
            },
            Self::WorkshopOpenedForEdit(id) => match locale {
                UiLocale::ZhCn => format!("已打开 `{id}.rn`，修改保存后自动热重载"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("已開啟 `{id}.rn`，修改並儲存後自動熱重載"),
                UiLocale::EnUs => {
                    format!("Opened `{id}.rn`. Changes will hot-reload automatically on save.")
                }
            },
            Self::WorkshopScriptsFolderOpened => pick(
                locale,
                "已打开本地小组件脚本目录",
                "已開啟本機小工具指令碼目錄",
                "已開啟本機小工具腳本目錄",
                "Opened local widget scripts folder",
            ),
            Self::WorkshopCatalogSynced => pick(
                locale,
                "已同步社区创意工坊与本地自定义脚本",
                "已同步社群創意工坊與本機自訂指令碼",
                "已同步社群創意工坊與本機自訂腳本",
                "Synced community Workshop catalog and local custom scripts",
            ),
            Self::WorkshopLocalScriptsRefreshed => pick(
                locale,
                "已刷新本地自定义脚本列表",
                "已重新整理本機自訂指令碼清單",
                "已重新整理本機自訂腳本清單",
                "Refreshed local custom scripts list",
            ),
            Self::WorkshopDevModeEnabled => pick(
                locale,
                "已开启小组件 Dev Mode（右键卡片可打开诊断检查器）",
                "已開啟小工具 Dev Mode（右鍵點按卡片可開啟診斷檢查器）",
                "已開啟小工具 Dev Mode（右鍵按卡片可開啟診斷檢查器）",
                "Enabled Widget Dev Mode (right-click a card to open the diagnostics inspector)",
            ),
            Self::WorkshopDevModeDisabled => pick(
                locale,
                "已关闭小组件 Dev Mode",
                "已關閉小工具 Dev Mode",
                "已關閉小工具 Dev Mode",
                "Disabled Widget Dev Mode",
            ),
            _ => unreachable!(),
        }
    }

    fn localize_island_files(&self, locale: UiLocale) -> String {
        match self {
            Self::IslandFilePathEmpty => pick(
                locale,
                "文件路径为空",
                "檔案路徑為空",
                "檔案路徑為空",
                "File path is empty",
            ),
            Self::IslandFileOpened => pick(
                locale,
                "已打开文件",
                "已開啟檔案",
                "已開啟檔案",
                "File opened",
            ),
            Self::IslandFileOpenFailed(detail) => match locale {
                UiLocale::ZhCn => format!("打开文件失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("開啟檔案失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to open file: {detail}"),
            },
            Self::IslandRevealedInNanoFiles => pick(
                locale,
                "已在 NanoFiles 中定位",
                "已在 NanoFiles 中定位",
                "已在 NanoFiles 中定位",
                "Revealed in NanoFiles",
            ),
            Self::IslandRevealedInExplorer => pick(
                locale,
                "已在文件资源管理器中定位",
                "已在檔案總管中顯示",
                "已在檔案總管中顯示",
                "Revealed in File Explorer",
            ),
            Self::IslandFileRevealFailed(detail) => match locale {
                UiLocale::ZhCn => format!("定位文件失败：{detail}"),
                UiLocale::ZhTw => format!("顯示檔案位置失敗：{detail}"),
                UiLocale::ZhHk => format!("定位檔案失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to reveal file: {detail}"),
            },
            Self::IslandShelfFilesMissingForArchive => pick(
                locale,
                "暂存文件不存在，无法打包",
                "暫存檔案不存在，無法壓縮打包",
                "暫存檔案不存在，無法壓縮打包",
                "Staged files no longer exist and cannot be archived",
            ),
            Self::IslandArchivePreparing { count, format_badge } => match locale {
                UiLocale::ZhCn => format!("准备打包 {count} 项 ({format_badge})"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("準備打包 {count} 個項目 ({format_badge})"),
                UiLocale::EnUs => {
                    format!("Preparing archive for {count} item(s) ({format_badge})")
                }
            },
            Self::IslandArchiveProgressItems { completed, total } => match locale {
                UiLocale::ZhCn => format!("{completed}/{total} 项"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("{completed}/{total} 個項目"),
                UiLocale::EnUs => format!("{completed}/{total} items"),
            },
            Self::IslandArchiveStartThreadFailed(detail) => match locale {
                UiLocale::ZhCn => format!("启动打包线程失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("啟動打包執行緒失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to start archive worker thread: {detail}"),
            },
            Self::IslandArchivePackingBackground(title) => match locale {
                UiLocale::ZhCn => format!("正在后台打包为 {title}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("正在背景打包為 {title}"),
                UiLocale::EnUs => format!("Archiving in background as {title}"),
            },
            Self::IslandShelfEmptyNothingToSync => pick(
                locale,
                "暂存架为空，无需同步",
                "暫存架為空，無需同步",
                "暫存架為空，無需同步",
                "Drop shelf is empty; nothing to sync",
            ),
            Self::IslandShelfSyncedWithClipboard(count) => match locale {
                UiLocale::ZhCn => format!("已同步 {count} 项到 NanoFiles（并写入剪贴板暂存）"),
                UiLocale::ZhTw | UiLocale::ZhHk => {
                    format!("已同步 {count} 個項目到 NanoFiles（並寫入剪貼簿暫存）")
                }
                UiLocale::EnUs => {
                    format!("Synced {count} item(s) to NanoFiles and copied to clipboard")
                }
            },
            Self::IslandShelfOpenedNanoFiles(count) => match locale {
                UiLocale::ZhCn => format!("已打开 NanoFiles（共 {count} 项暂存文件）"),
                UiLocale::ZhTw | UiLocale::ZhHk => {
                    format!("已開啟 NanoFiles（共 {count} 個暫存檔案）")
                }
                UiLocale::EnUs => format!("Opened NanoFiles ({count} staged file(s))"),
            },
            Self::IslandShelfCopiedToClipboard(count) => match locale {
                UiLocale::ZhCn => format!("已复制 {count} 项文件到剪贴板以同步至 NanoFiles"),
                UiLocale::ZhTw | UiLocale::ZhHk => {
                    format!("已複製 {count} 個檔案到剪貼簿以同步至 NanoFiles")
                }
                UiLocale::EnUs => format!("Copied {count} file(s) to clipboard for NanoFiles sync"),
            },
            Self::IslandShelfSyncFailed => pick(
                locale,
                "同步 NanoFiles 暂存架失败",
                "同步 NanoFiles 暫存架失敗",
                "同步 NanoFiles 暫存架失敗",
                "Failed to sync with NanoFiles shelf",
            ),
            _ => unreachable!(),
        }
    }

    fn localize_island_media_and_net(&self, locale: UiLocale) -> String {
        match self {
            Self::IslandOcrNoTextFound => pick(
                locale,
                "离线 OCR 完成：未识别到文字",
                "離線 OCR 完成：未辨識到文字",
                "離線 OCR 完成：未辨識到文字",
                "Offline OCR finished: no text detected",
            ),
            Self::IslandOcrExtractedChars(count) => match locale {
                UiLocale::ZhCn => format!("OCR 已提取并复制 {count} 字"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("OCR 已擷取並複製 {count} 字"),
                UiLocale::EnUs => format!("OCR extracted and copied {count} characters"),
            },
            Self::IslandOcrUnavailable(detail) => match locale {
                UiLocale::ZhCn => format!("离线 OCR 不可用：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("離線 OCR 無法使用：{detail}"),
                UiLocale::EnUs => format!("Offline OCR unavailable: {detail}"),
            },
            Self::IslandPinImagePrepFailed(detail) => match locale {
                UiLocale::ZhCn => format!("准备贴图失败：{detail}"),
                UiLocale::ZhTw => format!("準備釘選圖片失敗：{detail}"),
                UiLocale::ZhHk => format!("準備貼圖失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to prepare pinned image: {detail}"),
            },
            Self::IslandPinImageSuccess => pick(
                locale,
                "已通过 NanoShot 贴图到桌面",
                "已透過 NanoShot 釘選到桌面",
                "已透過 NanoShot 貼圖到桌面",
                "Pinned image to desktop via NanoShot",
            ),
            Self::IslandPinImageCopiedFallback => pick(
                locale,
                "图片已复制到剪贴板，可按 NanoShot 贴图快捷键置顶",
                "圖片已複製到剪貼簿，可按 NanoShot 釘選快速鍵置頂",
                "圖片已複製到剪貼簿，可按 NanoShot 貼圖快速鍵置頂",
                "Image copied to clipboard. Use the NanoShot pin shortcut to keep it on top.",
            ),
            Self::IslandImagePathEmpty => pick(
                locale,
                "图片路径为空",
                "圖片路徑為空",
                "圖片路徑為空",
                "Image path is empty",
            ),
            Self::IslandImageReadFailed(detail) => match locale {
                UiLocale::ZhCn => format!("读取图片失败：{detail}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("讀取圖片失敗：{detail}"),
                UiLocale::EnUs => format!("Failed to read image: {detail}"),
            },
            Self::IslandNetworkOffline => pick(locale, "离线", "離線", "離線", "Offline"),
            Self::IslandNetworkDirect => pick(locale, "直连", "直連", "直連", "Direct"),
            Self::IslandNetworkSystemProxy => {
                pick(locale, "系统代理", "系統代理", "系統代理", "System Proxy")
            }
            _ => unreachable!(),
        }
    }
}

impl fmt::Display for AppUserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.localize(UiLocale::EnUs))
    }
}

impl std::error::Error for AppUserError {}

#[inline]
fn pick(locale: UiLocale, zh_cn: &str, zh_tw: &str, zh_hk: &str, en_us: &str) -> String {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw => zh_tw,
        UiLocale::ZhHk => zh_hk,
        UiLocale::EnUs => en_us,
    }
    .to_owned()
}
