use std::path::{Path, PathBuf};

/// Category of a Spotlight search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightItemKind {
    Application,
    OpenWindow,
    Command,
    Calculator,
    File,
    Folder,
}

/// Deterministic application category used by the Dock Apps Launcher (`rune:apps`), classified
/// once during [`super::spotlight_indexer::SpotlightIndexer`] scanning from Start Menu subfolders
/// and app keywords with zero additional disk traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppCategory {
    #[default]
    All,
    Productivity,
    Utilities,
    Developer,
    Media,
    Social,
    Games,
    System,
}

impl AppCategory {
    /// Ordered list of all filter categories (wildcard `All` followed by 7 concrete categories).
    pub const ALL_CATEGORIES: &'static [Self] = &[
        Self::All,
        Self::Productivity,
        Self::Utilities,
        Self::Developer,
        Self::Media,
        Self::Social,
        Self::Games,
        Self::System,
    ];
}

const DEVELOPER_KEYWORDS: &[&str] = &[
    "visual studio",
    "vscode",
    "code.exe",
    "cursor",
    "antigravity",
    "windsurf",
    "intellij",
    "pycharm",
    "webstorm",
    "clion",
    "goland",
    "rider",
    "datagrip",
    "jetbrains",
    "android studio",
    "github",
    "git bash",
    "git gui",
    "git ",
    "docker",
    "postman",
    "insomnia",
    "wireshark",
    "fiddler",
    "putty",
    "mobaxterm",
    "xshell",
    "navicat",
    "dbeaver",
    "sublime",
    "neovim",
    "python",
    "node.js",
    "cmake",
    "mingw",
    "cygwin",
    "wsl",
    "terminal",
    "powershell",
    "pwsh",
    "cmd.exe",
    "developer",
    "development",
    "sdk",
    "开发",
    "開發",
];

const GAMES_KEYWORDS: &[&str] = &[
    "steam",
    "epic games",
    "ubisoft",
    "ea app",
    "origin",
    "battle.net",
    "blizzard",
    "gog galaxy",
    "riot",
    "league of legends",
    "valorant",
    "genshin",
    "honkai",
    "minecraft",
    "xbox",
    "wegame",
    "hoyoverse",
    "razer",
    "gaming",
    "games",
    "game",
    "游戏",
    "遊戲",
];

const SOCIAL_KEYWORDS: &[&str] = &[
    "wechat",
    "weixin",
    "微信",
    "qq.exe",
    "qq ",
    " qq",
    "tim.exe",
    "discord",
    "slack",
    "telegram",
    "whatsapp",
    "signal",
    "teams",
    "zoom",
    "feishu",
    "lark",
    "飞书",
    "dingtalk",
    "钉钉",
    "skype",
    "thunderbird",
    "outlook",
    "mail",
    "邮件",
    "郵件",
    "飞书",
    "飛書",
    "钉钉",
    "釘釘",
    "社交",
    "聊天",
    "通訊",
];

const MEDIA_KEYWORDS: &[&str] = &[
    "spotify",
    "vlc",
    "potplayer",
    "mpv",
    "foobar",
    "itunes",
    "apple music",
    "netease",
    "cloudmusic",
    "网易云",
    "網易雲",
    "qq音乐",
    "qqmusic",
    "sodamusic",
    "汽水音乐",
    "bilibili",
    "哔哩哔哩",
    "嗶哩嗶哩",
    "obs",
    "premiere",
    "after effects",
    "photoshop",
    "illustrator",
    "lightroom",
    "davinci",
    "blender",
    "figma",
    "audacity",
    "gimp",
    "krita",
    "paint",
    "photos",
    "movies",
    "video",
    "music",
    "audio",
    "media",
    "camera",
    "剪映",
    "capcut",
    "影音",
    "视频",
    "影片",
    "音乐",
    "音樂",
    "媒体",
    "媒體",
];

const PRODUCTIVITY_KEYWORDS: &[&str] = &[
    "word",
    "excel",
    "powerpoint",
    "onenote",
    "office",
    "wps",
    "libreoffice",
    "notion",
    "obsidian",
    "typora",
    "logseq",
    "evernote",
    "todo",
    "calendar",
    "acrobat",
    "foxit",
    "pdf",
    "chrome",
    "msedge",
    "edge",
    "firefox",
    "brave",
    "arc.exe",
    "opera",
    "vivaldi",
    "browser",
    "浏览器",
    "瀏覽器",
    "文档",
    "文件",
    "办公",
    "辦公",
    "笔记",
    "筆記",
    "日历",
    "行事曆",
];

const SYSTEM_KEYWORDS: &[&str] = &[
    "settings",
    "control panel",
    "task manager",
    "taskmgr",
    "regedit",
    "registry",
    "services",
    "event viewer",
    "device manager",
    "disk management",
    "resource monitor",
    "performance monitor",
    "windows security",
    "defender",
    "administrative tools",
    "windows tools",
    "system tools",
    "系统",
    "系統",
    "控制面板",
    "控制台",
    "任务管理器",
    "工作管理員",
    "设置",
    "設定",
    "管理工具",
    "系統管理工具",
    "裝置管理員",
    "磁碟管理",
    "事件檢視器",
    "windows 安全性",
];

const CATEGORY_RULES: &[(AppCategory, &[&str])] = &[
    (AppCategory::Developer, DEVELOPER_KEYWORDS),
    (AppCategory::Games, GAMES_KEYWORDS),
    (AppCategory::Social, SOCIAL_KEYWORDS),
    (AppCategory::Media, MEDIA_KEYWORDS),
    (AppCategory::Productivity, PRODUCTIVITY_KEYWORDS),
    (AppCategory::System, SYSTEM_KEYWORDS),
];

fn build_category_tokens(
    shortcut_path: Option<&Path>,
    title: &str,
    target_exe: Option<&Path>,
) -> String {
    let mut tokens = String::with_capacity(128);
    if !title.is_empty() {
        tokens.push_str(&title.to_lowercase());
        tokens.push(' ');
    }
    if let Some(exe) = target_exe {
        if let Some(fname) = exe.file_name().and_then(|n| n.to_str()) {
            tokens.push_str(&fname.to_ascii_lowercase());
            tokens.push(' ');
        }
        if let Some(parent) = exe.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
            let p_low = parent.to_ascii_lowercase();
            if !matches!(
                p_low.as_str(),
                "bin" | "app" | "application" | "system32" | "syswow64" | "windows" | "programs"
            ) {
                tokens.push_str(&p_low);
                tokens.push(' ');
            }
        }
    }
    if let Some(sp) = shortcut_path {
        for anc in sp.ancestors().skip(1).take(3) {
            let Some(seg) = anc.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let s_low = seg.to_lowercase();
            if matches!(
                s_low.as_str(),
                "programs"
                    | "start menu"
                    | "desktop"
                    | "windows"
                    | "microsoft"
                    | "appdata"
                    | "roaming"
                    | "programdata"
                    | "public"
            ) {
                break;
            }
            tokens.push_str(&s_low);
            tokens.push(' ');
        }
    }
    tokens
}

/// Classifies an application deterministically from its optional Start Menu shortcut path
/// subfolder segments, display title, and target executable path into one of the 7 concrete
/// [`AppCategory`] variants (never returns [`AppCategory::All`]).
pub fn classify_app_category(
    shortcut_path: Option<&Path>,
    title: &str,
    target_exe: Option<&Path>,
) -> AppCategory {
    let tokens = build_category_tokens(shortcut_path, title, target_exe);
    for &(category, needles) in CATEGORY_RULES {
        if needles.iter().any(|n| tokens.contains(n)) {
            return category;
        }
    }
    AppCategory::Utilities
}

const WINDOWS_UTILITY_FOLDERS: &[&str] = &[
    "administrative tools",
    "windows administrative tools",
    "system tools",
    "windows system",
    "accessories",
    "windows accessories",
    "windows tools",
    "windows powershell",
    "maintenance",
    "系统工具",
    "系統工具",
    "管理工具",
    "系統管理工具",
    "windows 工具",
    "windows 系统",
    "windows 系統",
    "windows 附件",
    "windows 附屬應用程式",
    "windows 管理工具",
    "附件",
    "附屬應用程式",
    "维护",
    "維護",
];

const WINDOWS_UTILITY_STEMS: &[&str] = &[
    "regedit",
    "mmc",
    "taskmgr",
    "control",
    "mstsc",
    "cleanmgr",
    "dfrgui",
    "msconfig",
    "msinfo32",
    "perfmon",
    "resmon",
    "services",
    "eventvwr",
    "compmgmt",
    "taskschd",
    "wf",
    "odbcad32",
    "mdsched",
    "iscsicpl",
    "recoverydrive",
    "cmd",
    "powershell",
    "powershell_ise",
    "charmap",
    "psr",
    "quickassist",
    "run",
    "printmanagement",
    "component services",
    "computer management",
    "disk cleanup",
    "event viewer",
    "iscsi initiator",
    "memory diagnostics tool",
    "performance monitor",
    "print management",
    "registry editor",
    "remote desktop connection",
    "resource monitor",
    "security configuration management",
    "system configuration",
    "system information",
    "task scheduler",
    "command prompt",
    "control panel",
    "task manager",
];

const WINDOWS_UTILITY_AUMID_TOKENS: &[&str] = &[
    "windows.immersivecontrolpanel",
    "microsoft.windows.sechealthui",
    "microsoft.windowscalculator",
    "microsoft.windowsnotepad",
    "microsoft.screensketch",
    "microsoft.windowsterminal",
    "microsoft.gethelp",
    "microsoft.windowsfeedbackhub",
    "microsoft.quickassist",
    "microsoft.windows.devhome",
];

const WINDOWS_UTILITY_TITLES: &[&str] = &[
    "命令提示符",
    "命令提示字元",
    "运行",
    "執行",
    "远程桌面连接",
    "遠端桌面連線",
    "磁盘清理",
    "磁碟清理",
    "注册表编辑器",
    "登錄編輯程式",
    "系统配置",
    "系統設定",
    "系统信息",
    "系統資訊",
    "任务计划程序",
    "工作排程器",
    "计算机管理",
    "電腦管理",
    "组件服务",
    "元件服務",
    "服务",
    "服務",
    "性能监视器",
    "效能監視器",
    "资源监视器",
    "資源監視器",
    "事件查看器",
    "事件檢視器",
    "恢复驱动器",
    "復原磁碟機",
    "碎片整理和优化驱动器",
    "重組並最佳化磁碟機",
    "windows 内存诊断",
    "windows 記憶體診斷",
    "打印管理",
    "列印管理",
    "高级安全 windows defender 防火墙",
    "windows defender 具有進階安全性的防火牆",
    "iscsi 发起程序",
    "iscsi 啟動器",
    "计算器",
    "小算盤",
    "记事本",
    "記事本",
    "截图工具",
    "剪取工具",
    "快速助手",
    "快速協助",
    "字符映射表",
    "字元對應表",
    "步骤记录器",
    "步驟收錄程式",
];

/// Returns `true` when `entry` belongs in the Launchpad "Utilities & Tools" (`实用程序与工具`)
/// auto-group: Windows built-in Start Menu utility/administrative/system folders, `System`
/// category entries, and well-known Windows system/admin utilities. Ordinary third-party apps
/// that happen to fall back to `AppCategory::Utilities` are deliberately NOT matched.
pub fn is_windows_utility_or_system_tool(entry: &SpotlightEntry) -> bool {
    if entry.category == AppCategory::System {
        return true;
    }
    for path_opt in [entry.launch_path.as_deref(), entry.icon_path.as_deref()] {
        let Some(p) = path_opt else {
            continue;
        };
        for anc in p.ancestors().skip(1).take(3) {
            if let Some(seg) = anc.file_name().and_then(|n| n.to_str())
                && WINDOWS_UTILITY_FOLDERS.contains(&seg.trim().to_lowercase().as_str())
            {
                return true;
            }
        }
        if let Some(stem) = p.file_stem().and_then(|n| n.to_str())
            && WINDOWS_UTILITY_STEMS.contains(&stem.trim().to_ascii_lowercase().as_str())
        {
            return true;
        }
    }
    if let Some(ref aumid) = entry.aumid {
        let a_low = aumid.trim().to_ascii_lowercase();
        if WINDOWS_UTILITY_AUMID_TOKENS
            .iter()
            .any(|tok| a_low.contains(tok))
        {
            return true;
        }
    }
    WINDOWS_UTILITY_TITLES.contains(&entry.title.trim().to_lowercase().as_str())
}

/// Ranked Spotlight search entry returned to `shell-ui` / `shell-app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotlightEntry {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: SpotlightItemKind,
    pub category: AppCategory,
    pub launch_path: Option<PathBuf>,
    pub hwnd: Option<isize>,
    pub command_id: Option<String>,
    pub icon_path: Option<PathBuf>,
    pub aumid: Option<String>,
}
