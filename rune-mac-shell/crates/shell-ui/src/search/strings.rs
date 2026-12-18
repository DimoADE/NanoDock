//! Built-in localized UI copy for NanoSearch (`zh-CN`, `zh-TW`, `zh-HK`, `en-US`).

use crate::i18n::UiLocale;

use super::model::{NanoSearchCategory, NanoSearchTier};

/// Localized static copy bundle for all NanoSearch UI surfaces.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SearchStrings {
    pub app_title: &'static str,
    pub search_placeholder: &'static str,
    pub clear_query: &'static str,
    pub opt_match_case: &'static str,
    pub opt_match_path: &'static str,
    pub opt_match_path_short: &'static str,
    pub opt_regex: &'static str,
    pub toggle_inspector: &'static str,
    pub syntax_help: &'static str,
    pub syntax_button_short: &'static str,
    pub open_settings: &'static str,

    pub cat_all: &'static str,
    pub cat_folder: &'static str,
    pub cat_document: &'static str,
    pub cat_picture: &'static str,
    pub cat_video: &'static str,
    pub cat_audio: &'static str,
    pub cat_archive: &'static str,
    pub cat_application: &'static str,

    pub col_name: &'static str,
    pub col_path: &'static str,
    pub col_size: &'static str,
    pub col_modified: &'static str,

    pub empty_no_results: &'static str,
    pub empty_no_results_hint: &'static str,
    pub empty_start_hint: &'static str,
    pub scanning_badge: &'static str,

    pub tier_ntfs_service: &'static str,
    pub tier_direct_usn: &'static str,
    pub tier_portable: &'static str,
    pub upgrade_ntfs_cta: &'static str,
    pub volumes_unit: &'static str,
    pub items_unit: &'static str,
    pub matched_prefix: &'static str,

    pub inspector_title: &'static str,
    pub inspector_empty: &'static str,
    pub action_open: &'static str,
    pub action_reveal: &'static str,
    pub action_copy_path: &'static str,
    pub action_terminal: &'static str,
    pub action_quicklook: &'static str,
    pub action_trash: &'static str,
    pub meta_path: &'static str,
    pub meta_size: &'static str,
    pub meta_modified: &'static str,
    pub meta_kind: &'static str,
    pub meta_runs: &'static str,
    pub kind_folder: &'static str,
    pub kind_file: &'static str,

    pub syntax_title: &'static str,
    pub syntax_subtitle: &'static str,
    pub syntax_desc_ext: &'static str,
    pub syntax_desc_size: &'static str,
    pub syntax_desc_dm: &'static str,
    pub syntax_desc_path: &'static str,
    pub syntax_desc_not: &'static str,
    pub syntax_desc_or: &'static str,
    pub syntax_desc_regex: &'static str,
    pub syntax_desc_pinyin: &'static str,

    pub ql_close_hint: &'static str,
    pub ql_preview_header: &'static str,
}

impl SearchStrings {
    #[inline]
    pub fn category_label(&self, cat: NanoSearchCategory) -> &'static str {
        match cat {
            NanoSearchCategory::All => self.cat_all,
            NanoSearchCategory::Folder => self.cat_folder,
            NanoSearchCategory::Document => self.cat_document,
            NanoSearchCategory::Picture => self.cat_picture,
            NanoSearchCategory::Video => self.cat_video,
            NanoSearchCategory::Audio => self.cat_audio,
            NanoSearchCategory::Archive => self.cat_archive,
            NanoSearchCategory::Application => self.cat_application,
        }
    }

    #[inline]
    pub fn tier_label(&self, tier: NanoSearchTier) -> &'static str {
        match tier {
            NanoSearchTier::NtfsService => self.tier_ntfs_service,
            NanoSearchTier::DirectUsn => self.tier_direct_usn,
            NanoSearchTier::PortableFallback => self.tier_portable,
        }
    }
}

/// Resolves localized NanoSearch copy for `locale`.
pub(crate) fn search_strings(locale: UiLocale) -> SearchStrings {
    match locale {
        UiLocale::EnUs => EN_US,
        UiLocale::ZhTw | UiLocale::ZhHk => ZH_TW,
        UiLocale::ZhCn => ZH_CN,
    }
}

const ZH_CN: SearchStrings = SearchStrings {
    app_title: "NanoSearch",
    search_placeholder: "输入文件名、拼音首字母或语法 (ext:rs size:>1mb)...",
    clear_query: "清除搜索",
    opt_match_case: "区分大小写",
    opt_match_path: "匹配完整路径",
    opt_match_path_short: "路径",
    opt_regex: "正则表达式",
    toggle_inspector: "切换右侧详情栏",
    syntax_help: "搜索语法速查",
    syntax_button_short: "语法",
    open_settings: "NanoSearch 偏好设置",

    cat_all: "全部",
    cat_folder: "文件夹",
    cat_document: "文档",
    cat_picture: "图片",
    cat_video: "视频",
    cat_audio: "音频",
    cat_archive: "压缩包",
    cat_application: "应用",

    col_name: "名称",
    col_path: "路径",
    col_size: "大小",
    col_modified: "修改日期",

    empty_no_results: "未找到匹配的文件或文件夹",
    empty_no_results_hint: "试试缩短关键词、切换分类，或点击右下角查看搜索语法",
    empty_start_hint: "输入关键词开始全盘毫秒级检索",
    scanning_badge: "索引更新中…",

    tier_ntfs_service: "NTFS USN 实时索引",
    tier_direct_usn: "NTFS USN 直连索引",
    tier_portable: "便携索引模式",
    upgrade_ntfs_cta: "启用 NTFS 秒级全盘索引",
    volumes_unit: "卷",
    items_unit: "项",
    matched_prefix: "命中",

    inspector_title: "项目详情",
    inspector_empty: "选择任意结果以查看详情与快捷操作",
    action_open: "打开",
    action_reveal: "在文件管理器中打开",
    action_copy_path: "复制路径",
    action_terminal: "终端打开",
    action_quicklook: "快速预览",
    action_trash: "移到回收站",
    meta_path: "完整路径",
    meta_size: "文件大小",
    meta_modified: "修改日期",
    meta_kind: "项目类型",
    meta_runs: "打开次数",
    kind_folder: "文件夹",
    kind_file: "文件",

    syntax_title: "搜索语法速查",
    syntax_subtitle: "点击任意示例即可填入搜索框",
    syntax_desc_ext: "按扩展名极速过滤（分号分隔）",
    syntax_desc_size: "按文件大小范围筛选",
    syntax_desc_dm: "按修改日期筛选（today / last7d）",
    syntax_desc_path: "按完整目录路径匹配",
    syntax_desc_not: "排除包含指定词元的条目",
    syntax_desc_or: "逻辑或：匹配任一条件",
    syntax_desc_regex: "使用正则表达式精确匹配",
    syntax_desc_pinyin: "中文拼音首字母直接检索（如 项目计划）",

    ql_close_hint: "按 Space 或 Esc 关闭预览",
    ql_preview_header: "快速预览",
};

const ZH_TW: SearchStrings = SearchStrings {
    app_title: "NanoSearch",
    search_placeholder: "輸入檔名、拼音首字母或語法 (ext:rs size:>1mb)...",
    clear_query: "清除搜尋",
    opt_match_case: "區分大小寫",
    opt_match_path: "比對完整路徑",
    opt_match_path_short: "路徑",
    opt_regex: "正規表示式",
    toggle_inspector: "切換右側詳情欄",
    syntax_help: "搜尋語法速查",
    syntax_button_short: "語法",
    open_settings: "NanoSearch 偏好設定",

    cat_all: "全部",
    cat_folder: "資料夾",
    cat_document: "文件",
    cat_picture: "圖片",
    cat_video: "影片",
    cat_audio: "音訊",
    cat_archive: "壓縮檔",
    cat_application: "應用",

    col_name: "名稱",
    col_path: "路徑",
    col_size: "大小",
    col_modified: "修改日期",

    empty_no_results: "找不到符合的檔案或資料夾",
    empty_no_results_hint: "試著縮短關鍵字、切換分類，或點擊右下角檢視搜尋語法",
    empty_start_hint: "輸入關鍵字開始全碟毫秒級檢索",
    scanning_badge: "索引更新中…",

    tier_ntfs_service: "NTFS USN 即時索引",
    tier_direct_usn: "NTFS USN 直連索引",
    tier_portable: "可攜索引模式",
    upgrade_ntfs_cta: "啟用 NTFS 秒級全碟索引",
    volumes_unit: "磁碟區",
    items_unit: "項",
    matched_prefix: "符合",

    inspector_title: "項目詳情",
    inspector_empty: "選擇任一結果以檢視詳情與快捷操作",
    action_open: "開啟",
    action_reveal: "在檔案管理員中開啟",
    action_copy_path: "複製路徑",
    action_terminal: "終端機開啟",
    action_quicklook: "快速預覽",
    action_trash: "移至資源回收筒",
    meta_path: "完整路徑",
    meta_size: "檔案大小",
    meta_modified: "修改日期",
    meta_kind: "項目類型",
    meta_runs: "開啟次數",
    kind_folder: "資料夾",
    kind_file: "檔案",

    syntax_title: "搜尋語法速查",
    syntax_subtitle: "點擊任一範例即可填入搜尋框",
    syntax_desc_ext: "依副檔名極速過濾（分號分隔）",
    syntax_desc_size: "依檔案大小範圍篩選",
    syntax_desc_dm: "依修改日期篩選（today / last7d）",
    syntax_desc_path: "依完整目錄路徑比對",
    syntax_desc_not: "排除包含指定詞元的項目",
    syntax_desc_or: "邏輯或：符合任一條件",
    syntax_desc_regex: "使用正規表示式精確比對",
    syntax_desc_pinyin: "中文拼音首字母直接檢索",

    ql_close_hint: "按 Space 或 Esc 關閉預覽",
    ql_preview_header: "快速預覽",
};

const EN_US: SearchStrings = SearchStrings {
    app_title: "NanoSearch",
    search_placeholder: "Search files, pinyin initials, or syntax (ext:rs size:>1mb)...",
    clear_query: "Clear Search",
    opt_match_case: "Match Case",
    opt_match_path: "Match Full Path",
    opt_match_path_short: "Path",
    opt_regex: "Regular Expression",
    toggle_inspector: "Toggle Inspector Pane",
    syntax_help: "Search Syntax Guide",
    syntax_button_short: "Syntax",
    open_settings: "NanoSearch Settings",

    cat_all: "All",
    cat_folder: "Folders",
    cat_document: "Docs",
    cat_picture: "Images",
    cat_video: "Video",
    cat_audio: "Audio",
    cat_archive: "Archives",
    cat_application: "Apps",

    col_name: "Name",
    col_path: "Path",
    col_size: "Size",
    col_modified: "Date Modified",

    empty_no_results: "No matching files or folders",
    empty_no_results_hint: "Try a shorter term, switch category, or check Syntax Help",
    empty_start_hint: "Type to search across all indexed files instantly",
    scanning_badge: "Updating index…",

    tier_ntfs_service: "NTFS USN Live Index",
    tier_direct_usn: "NTFS USN Direct Index",
    tier_portable: "Portable Index Mode",
    upgrade_ntfs_cta: "Enable Instant NTFS Indexing",
    volumes_unit: "vols",
    items_unit: "items",
    matched_prefix: "Matched",

    inspector_title: "Details",
    inspector_empty: "Select an item to inspect metadata and quick actions",
    action_open: "Open",
    action_reveal: "Open in File Manager",
    action_copy_path: "Copy Path",
    action_terminal: "Open Terminal",
    action_quicklook: "Quick Look",
    action_trash: "Move to Recycle Bin",
    meta_path: "Full Path",
    meta_size: "Size",
    meta_modified: "Modified",
    meta_kind: "Kind",
    meta_runs: "Open Count",
    kind_folder: "Folder",
    kind_file: "File",

    syntax_title: "Search Syntax Reference",
    syntax_subtitle: "Click any example to insert into the search bar",
    syntax_desc_ext: "Filter by file extensions (semicolon separated)",
    syntax_desc_size: "Filter by file size threshold or range",
    syntax_desc_dm: "Filter by date modified (today / last7d)",
    syntax_desc_path: "Match against full folder path",
    syntax_desc_not: "Exclude results matching term",
    syntax_desc_or: "Logical OR between alternatives",
    syntax_desc_regex: "Match using regular expression",
    syntax_desc_pinyin: "Match Chinese filenames by pinyin initials",

    ql_close_hint: "Press Space or Esc to close",
    ql_preview_header: "Quick Look",
};
