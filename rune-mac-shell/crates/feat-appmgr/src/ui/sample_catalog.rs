//! Sample installed/portable application catalog backing offline `--snap` previews and tests.

use super::model::{
    AppBrandTone, AppDataPath, AppEntry, AppPermissionRecord, AppProcessEntry, DataPathKind,
    PermissionKind, StartupEntry, StartupImpact, StartupSource,
};

fn dp(label: &str, path: &str, size_mb: u64, kind: DataPathKind, migrated: bool) -> AppDataPath {
    AppDataPath { label: label.into(), path: path.into(), size_mb, kind, migrated }
}

fn perm(
    kind: PermissionKind, label: &str, status_label: &str, last_used: &str,
    live: bool, toggleable: bool, allowed: bool,
) -> AppPermissionRecord {
    AppPermissionRecord {
        kind, label: label.into(), status_label: status_label.into(),
        last_used: last_used.into(), live, toggleable, allowed,
    }
}

fn st(
    id: &str, name: &str, source: StartupSource, cmd: &str,
    impact: StartupImpact, enabled: bool, stealth: bool,
) -> StartupEntry {
    StartupEntry {
        id: id.into(), name: name.into(), source, command_path: cmd.into(),
        impact, enabled, stealth,
    }
}

fn proc_item(pid: u32, name: &str, cpu_pct: f32, mem_mb: u64, eco_mode: bool) -> AppProcessEntry {
    AppProcessEntry { pid, name: name.into(), cpu_pct, mem_mb, eco_mode, frozen: false }
}

/// Returns the deterministic 9-app catalog matching the finalized prototype.
pub fn sample_apps() -> Vec<AppEntry> {
    vec![
        sample_wechat(),
        sample_vscode(),
        sample_discord(),
        sample_acrobat(),
        sample_cyberpunk(),
        sample_obsidian(),
        sample_terminal(),
        sample_everything(),
        sample_broken_app(),
    ]
}

fn sample_wechat() -> AppEntry {
    AppEntry {
        id: "wechat".into(),
        name: "微信 WeChat".into(),
        search_keywords: "wx weixin wechat".into(),
        publisher: "Tencent".into(),
        version: "3.9.12".into(),
        kind_label: "桌面应用".into(),
        installer_label: "标准安装".into(),
        install_dir: r"C:\Program Files\Tencent\WeChat".into(),
        executable: "WeChat.exe".into(),
        brand_tone: AppBrandTone::Green,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 385,
        data_mb: 14_920,
        cache_mb: 3_320,
        migrated_to: None,
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Program Files\Tencent\WeChat", 385, DataPathKind::App, false),
            dp("聊天记录与文件", r"C:\Users\Alex\Documents\WeChat Files", 14_920, DataPathKind::Data, false),
            dp("小程序与媒体缓存", r"C:\Users\Alex\AppData\Roaming\Tencent\WeChat\XPlugin", 3_320, DataPathKind::Cache, false),
        ],
        permissions: vec![
            perm(PermissionKind::Microphone, "麦克风", "允许", "10 分钟前", false, false, true),
            perm(PermissionKind::Camera, "摄像头", "允许", "3 天前", false, false, true),
        ],
        startup_items: vec![
            st("st-wx-1", "微信开机自启", StartupSource::LoginItem, "WeChat.exe", StartupImpact::High, true, false),
        ],
        processes: vec![
            proc_item(8420, "WeChat.exe (主窗口)", 1.6, 426, false),
            proc_item(8792, "WeChatAppEx.exe (小程序)", 0.9, 318, true),
        ],
    }
}

fn sample_vscode() -> AppEntry {
    AppEntry {
        id: "vscode".into(),
        name: "Visual Studio Code".into(),
        search_keywords: "vsc vscode code".into(),
        publisher: "Microsoft".into(),
        version: "1.96.4".into(),
        kind_label: "开发工具".into(),
        installer_label: "用户安装".into(),
        install_dir: r"C:\Users\Alex\AppData\Local\Programs\Microsoft VS Code".into(),
        executable: "Code.exe".into(),
        brand_tone: AppBrandTone::Blue,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 412,
        data_mb: 790,
        cache_mb: 220,
        migrated_to: None,
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Users\Alex\AppData\Local\Programs\Microsoft VS Code", 412, DataPathKind::App, false),
            dp("扩展与用户配置", r"C:\Users\Alex\AppData\Roaming\Code\User", 790, DataPathKind::Data, false),
            dp("运行与界面缓存", r"C:\Users\Alex\AppData\Roaming\Code\Cache", 220, DataPathKind::Cache, false),
        ],
        permissions: vec![
            perm(PermissionKind::Microphone, "麦克风", "允许", "昨天 16:40", false, false, true),
        ],
        startup_items: vec![
            st("st-vsc-1", "VS Code 后台助手", StartupSource::LoginItem, "Code.exe --background", StartupImpact::Low, false, false),
        ],
        processes: vec![
            proc_item(14820, "Code.exe (主窗口)", 2.1, 342, false),
            proc_item(15104, "Code.exe (界面渲染)", 1.4, 198, false),
            proc_item(15320, "Code.exe (扩展宿主)", 3.2, 465, false),
        ],
    }
}

fn sample_discord() -> AppEntry {
    AppEntry {
        id: "discord".into(),
        name: "Discord".into(),
        search_keywords: "dc discord voice".into(),
        publisher: "Discord Inc.".into(),
        version: "1.0.9175".into(),
        kind_label: "桌面应用".into(),
        installer_label: "用户安装".into(),
        install_dir: r"C:\Users\Alex\AppData\Local\Discord".into(),
        executable: "Discord.exe".into(),
        brand_tone: AppBrandTone::Indigo,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 280,
        data_mb: 460,
        cache_mb: 1_120,
        migrated_to: None,
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Users\Alex\AppData\Local\Discord", 280, DataPathKind::App, false),
            dp("用户配置数据", r"C:\Users\Alex\AppData\Roaming\discord", 460, DataPathKind::Data, false),
            dp("媒体与聊天缓存", r"C:\Users\Alex\AppData\Roaming\discord\Cache", 1_120, DataPathKind::Cache, false),
        ],
        permissions: vec![
            perm(PermissionKind::Camera, "摄像头", "正在使用", "实时活跃", true, false, true),
            perm(PermissionKind::Microphone, "麦克风", "正在使用", "实时活跃", true, false, true),
        ],
        startup_items: vec![
            st("st-dc-1", "Discord 自动启动", StartupSource::LoginItem, "Update.exe --processStart Discord.exe", StartupImpact::High, true, false),
        ],
        processes: vec![
            proc_item(11240, "Discord.exe (主窗口)", 4.5, 382, false),
            proc_item(11412, "Discord.exe (音视频)", 6.8, 294, false),
        ],
    }
}

fn sample_acrobat() -> AppEntry {
    AppEntry {
        id: "acrobat".into(),
        name: "Adobe Acrobat DC".into(),
        search_keywords: "adb adobe pdf acrobat".into(),
        publisher: "Adobe Inc.".into(),
        version: "24.005".into(),
        kind_label: "桌面应用".into(),
        installer_label: "标准安装".into(),
        install_dir: r"C:\Program Files\Adobe\Acrobat DC".into(),
        executable: "Acrobat.exe".into(),
        brand_tone: AppBrandTone::Red,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 1_180,
        data_mb: 640,
        cache_mb: 330,
        migrated_to: None,
        firewall_blocked: true,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Program Files\Adobe\Acrobat DC", 1_180, DataPathKind::App, false),
            dp("签名与预设", r"C:\Users\Alex\AppData\Roaming\Adobe\Acrobat", 640, DataPathKind::Data, false),
            dp("文档缩略图缓存", r"C:\Users\Alex\AppData\Local\Adobe\Acrobat\Cache", 330, DataPathKind::Cache, false),
        ],
        permissions: Vec::new(),
        startup_items: vec![
            st("st-adb-1", "Adobe 自动更新任务", StartupSource::ScheduledTask, r"\Adobe Acrobat Update Task", StartupImpact::Medium, true, true),
            st("st-adb-2", "Adobe 后台服务", StartupSource::BackgroundService, "AdobeARMservice", StartupImpact::Medium, false, false),
        ],
        processes: Vec::new(),
    }
}

fn sample_cyberpunk() -> AppEntry {
    AppEntry {
        id: "cyberpunk".into(),
        name: "Cyberpunk 2077".into(),
        search_keywords: "cp 2077 cyberpunk game".into(),
        publisher: "CD PROJEKT RED".into(),
        version: "2.2.0".into(),
        kind_label: "Steam 游戏".into(),
        installer_label: "Steam".into(),
        install_dir: r"D:\SteamLibrary\steamapps\common\Cyberpunk 2077".into(),
        executable: "Cyberpunk2077.exe".into(),
        brand_tone: AppBrandTone::Yellow,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 65_740,
        data_mb: 1_840,
        cache_mb: 420,
        migrated_to: None,
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("游戏本体", r"D:\SteamLibrary\steamapps\common\Cyberpunk 2077", 65_740, DataPathKind::App, false),
            dp("本地存档", r"C:\Users\Alex\Saved Games\CD Projekt Red", 1_840, DataPathKind::Data, false),
            dp("着色器缓存", r"C:\Users\Alex\AppData\Local\CD Projekt Red\Cache", 420, DataPathKind::Cache, false),
        ],
        permissions: Vec::new(),
        startup_items: Vec::new(),
        processes: Vec::new(),
    }
}

fn sample_obsidian() -> AppEntry {
    AppEntry {
        id: "obsidian".into(),
        name: "Obsidian".into(),
        search_keywords: "ob obsidian notes".into(),
        publisher: "Dynalist Inc.".into(),
        version: "1.7.7".into(),
        kind_label: "桌面应用".into(),
        installer_label: "便携".into(),
        install_dir: r"C:\Users\Alex\Apps\Obsidian".into(),
        executable: "Obsidian.exe".into(),
        brand_tone: AppBrandTone::Purple,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 215,
        data_mb: 310,
        cache_mb: 195,
        migrated_to: Some(r"D:\NanoAppData\Obsidian".into()),
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Users\Alex\Apps\Obsidian", 215, DataPathKind::App, false),
            dp("配置数据", r"D:\NanoAppData\Obsidian", 310, DataPathKind::Data, true),
            dp("界面缓存", r"D:\NanoAppData\Obsidian\Cache", 195, DataPathKind::Cache, false),
        ],
        permissions: vec![
            perm(PermissionKind::Microphone, "麦克风", "允许", "5 天前", false, false, true),
        ],
        startup_items: Vec::new(),
        processes: Vec::new(),
    }
}

fn sample_terminal() -> AppEntry {
    AppEntry {
        id: "terminal".into(),
        name: "Windows Terminal".into(),
        search_keywords: "wt terminal".into(),
        publisher: "Microsoft".into(),
        version: "1.21.3".into(),
        kind_label: "系统工具".into(),
        installer_label: "系统包".into(),
        install_dir: r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal".into(),
        executable: "WindowsTerminal.exe".into(),
        brand_tone: AppBrandTone::Slate,
        icon_pixels: None,
        is_packaged: true,
        run_as_admin: false,
        app_mb: 68,
        data_mb: 18,
        cache_mb: 6,
        migrated_to: None,
        firewall_blocked: false,
        broken: false,
        data_paths: vec![
            dp("应用本体", r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal", 68, DataPathKind::App, false),
            dp("终端配置", r"C:\Users\Alex\AppData\Local\Packages\Terminal\LocalState", 18, DataPathKind::Data, false),
        ],
        permissions: vec![
            perm(PermissionKind::FileSystem, "文件系统", "允许", "刚刚", false, true, true),
            perm(PermissionKind::Notifications, "通知", "允许", "刚刚", false, true, true),
        ],
        startup_items: vec![
            st("st-wt-1", "登录时启动终端", StartupSource::StoreStartup, "WindowsTerminal", StartupImpact::Low, false, false),
        ],
        processes: vec![proc_item(18210, "WindowsTerminal.exe", 0.4, 96, false)],
    }
}

fn sample_everything() -> AppEntry {
    AppEntry {
        id: "everything".into(),
        name: "Everything (便携版)".into(),
        search_keywords: "ev everything search".into(),
        publisher: "voidtools".into(),
        version: "1.5a".into(),
        kind_label: "便携应用".into(),
        installer_label: "便携".into(),
        install_dir: r"D:\Tools\Everything".into(),
        executable: "Everything64.exe".into(),
        brand_tone: AppBrandTone::Orange,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: true,
        app_mb: 8,
        data_mb: 42,
        cache_mb: 0,
        migrated_to: None,
        firewall_blocked: true,
        broken: false,
        data_paths: vec![
            dp("便携目录", r"D:\Tools\Everything", 8, DataPathKind::App, false),
            dp("索引数据库", r"D:\Tools\Everything\Everything.db", 42, DataPathKind::Data, false),
        ],
        permissions: Vec::new(),
        startup_items: vec![
            st("st-ev-1", "Everything 开机启动", StartupSource::StartupFolder, "Everything64.lnk", StartupImpact::Low, true, false),
        ],
        processes: vec![proc_item(4108, "Everything64.exe", 0.1, 54, true)],
    }
}

fn sample_broken_app() -> AppEntry {
    AppEntry {
        id: "broken_flash".into(),
        name: "OldMediaHelper 2021".into(),
        search_keywords: "old media helper broken".into(),
        publisher: "LegacySoft".into(),
        version: "2.1.0".into(),
        kind_label: "桌面应用".into(),
        installer_label: "已失效".into(),
        install_dir: r"C:\Program Files (x86)\LegacySoft\OldMediaHelper".into(),
        executable: "unins000.exe".into(),
        brand_tone: AppBrandTone::Amber,
        icon_pixels: None,
        is_packaged: false,
        run_as_admin: false,
        app_mb: 0,
        data_mb: 14,
        cache_mb: 4,
        migrated_to: None,
        firewall_blocked: false,
        broken: true,
        data_paths: vec![
            dp("残留配置目录", r"C:\Users\Alex\AppData\Roaming\LegacySoft", 14, DataPathKind::Data, false),
            dp("旧日志缓存", r"C:\Users\Alex\AppData\Local\Temp\OldMediaHelper", 4, DataPathKind::Cache, false),
        ],
        permissions: Vec::new(),
        startup_items: Vec::new(),
        processes: Vec::new(),
    }
}
