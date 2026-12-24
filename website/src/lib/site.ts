export const SITE = {
  name: "NanoDock",
  fallbackVersion: "v0.3.0",
  repoOwner: "DimoADE",
  repoName: "NanoDock",
  github: "https://github.com/DimoADE/NanoDock",
  releasesUrl: "https://github.com/DimoADE/NanoDock/releases",
  latestSetupUrl:
    "https://github.com/DimoADE/NanoDock/releases/latest/download/NanoDock-x64-Setup.exe",
  latestPortableUrl:
    "https://github.com/DimoADE/NanoDock/releases/latest/download/NanoDock-x64-portable.zip",
  licenseUrl: "https://github.com/DimoADE/NanoDock/blob/main/LICENSE",
  noticesUrl: "https://github.com/DimoADE/NanoDock/blob/main/THIRD_PARTY_NOTICES.md",
  issuesUrl: "https://github.com/DimoADE/NanoDock/issues",
  emergencyHotkey: "Ctrl + Alt + Shift + Q",
  spotlightHotkey: "Alt + Space",
  settingsPath: "%APPDATA%\\rune-mac-shell\\settings.json",
  widgetsPath: "%APPDATA%\\rune-mac-shell\\widgets\\",
} as const;

export type CrateItem = {
  name: string;
  roleZh: string;
  roleEn: string;
  category: "shell" | "suite" | "widgets";
};

export const WORKSPACE_CRATES: readonly CrateItem[] = [
  {
    name: "shell-app",
    roleZh: "主程序（shell-app.exe）、多窗口事件循环、系统服务总线、图标缓存与命令行入口",
    roleEn: "Main binary (shell-app.exe), multi-window event loop, service bus, icon cache & CLI",
    category: "shell",
  },
  {
    name: "shell-ui",
    roleZh: "纯声明式 Rune UI 视图层（#![forbid(unsafe_code)]，零 windows* 依赖）、物理弹簧与四语国际化",
    roleEn: "Pure declarative Rune UI views (#![forbid(unsafe_code)], zero windows* deps), spring physics & i18n",
    category: "shell",
  },
  {
    name: "macos-kit",
    roleZh: "设计系统 Token、SF 风格矢量图标与可复用 Liquid Glass Rune UI 控件库",
    roleEn: "Design tokens, SF-style vector icons, and reusable Liquid Glass Rune UI components",
    category: "shell",
  },
  {
    name: "macos-optical",
    roleZh: "Liquid Glass、渐进模糊、圆锥色轮、Squircle 图标与解析圆点着色器（WGSL + DXBC）",
    roleEn: "Precompiled WGSL + DXBC shaders for Liquid Glass refraction, progressive blur & squircle SDF",
    category: "shell",
  },
  {
    name: "shell-compositor",
    roleZh: "DirectComposition HostBackdrop 玻璃表面、WM_NCHITTEST 命中测试与浮层窗口样式",
    roleEn: "DirectComposition HostBackdrop glass surfaces, WM_NCHITTEST & floating window framing",
    category: "shell",
  },
  {
    name: "shell-win32",
    roleZh: "ExplorerGuard、AppBar 工作区预留、窗口追踪、托盘状态融合与 RNICON01 磁盘缓存",
    roleEn: "ExplorerGuard, AppBar workspace reservation, tray state fusion & RNICON01 icon cache",
    category: "shell",
  },
  {
    name: "tray-tap-dll",
    roleZh: "极简单线程严格只读 Shell_TrayWnd 托盘监听 DLL（可选 --no-tray-tap 完全禁用）",
    roleEn: "Minimal read-only Shell_TrayWnd listener DLL (fully optional via --no-tray-tap)",
    category: "shell",
  },
  {
    name: "shell-widget-ir",
    roleZh: "纯声明式桌面小组件 IR 模型、布局网格类型、五种外观模式与边界消毒",
    roleEn: "Declarative desktop widget IR schema, grid layout, five visual styles & sanitization",
    category: "widgets",
  },
  {
    name: "shell-widgets",
    roleZh: "rune-script 沙盒小组件运行时、11 款内置 .rn 脚本、原子 KV 存储与 Open-Meteo 客户端",
    roleEn: "Sandboxed rune-script runtime, 11 built-in .rn widgets, atomic KV store & Open-Meteo client",
    category: "widgets",
  },
  {
    name: "shell-files",
    roleZh: "NanoFiles 异步文件系统引擎、左侧拖拽暂存架、文件操作队列与外部文件夹无缝接管",
    roleEn: "NanoFiles async file engine, Drop Shelf, operation queue & seamless folder handoff",
    category: "suite",
  },
  {
    name: "shell-search",
    roleZh: "NanoSearch NTFS/ReFS MFT 与 USN 增量索引、查询 DSL、拼音首字母与 NSIDX01 快照",
    roleEn: "NanoSearch NTFS/ReFS MFT & USN incremental index, query DSL, pinyin & NSIDX01 snapshot",
    category: "suite",
  },
  {
    name: "nanosearch-svc",
    roleZh: "可选极简只读提权 Windows 服务，通过带严格 ACL 的本地 Named Pipe 流式推送 USN 变更",
    roleEn: "Optional minimal read-only Windows service streaming USN updates over ACL-protected Named Pipe",
    category: "suite",
  },
  {
    name: "shell-sysmon",
    roleZh: "NanoMonitor 内核级进程/硬件遥测、DXGI GPU 与监听端口查询、防误杀护栏与用户态调度器",
    roleEn: "NanoMonitor kernel telemetry, DXGI GPU & port lookup, safe termination guard & scheduler",
    category: "suite",
  },
  {
    name: "shell-capture",
    roleZh: "NanoShot 多屏 DXGI/WGC 冻结抓屏、tiny-skia 矢量标注、置顶贴图与 WinRT 离线 OCR",
    roleEn: "NanoShot multi-monitor DXGI/WGC capture, tiny-skia vector annotations, pin-on-top & offline OCR",
    category: "suite",
  },
  {
    name: "shell-archive",
    roleZh: "NanoArchive 纯 Rust 多格式归档内核、智能防炸目录、多编码防乱码与 AES-256 密码本",
    roleEn: "NanoArchive pure-Rust multi-format archive engine, smart extract, encoding detection & AES-256",
    category: "suite",
  },
  {
    name: "shell-appmgr",
    roleZh: "NanoAppManager 多源应用图谱、深度卸载残余扫描、隔离区回滚、数据搬家与隐私治理",
    roleEn: "NanoAppManager unified app graph, residual scan, quarantine rollback, NTFS Junction move & privacy",
    category: "suite",
  },
  {
    name: "macos-kit-studio",
    roleZh: "交互式组件工作台与光学着色器实验室（独立开发预览工具）",
    roleEn: "Interactive component workbench and optical shader laboratory",
    category: "shell",
  },
];

export type CliFlag = {
  flag: string;
  descZh: string;
  descEn: string;
  safeDefault?: boolean;
};

export const CLI_FLAGS: readonly CliFlag[] = [
  {
    flag: "--keep-taskbar",
    descZh: "保留原生 Windows 任务栏（安全并排试用模式）",
    descEn: "Keep native Windows taskbar visible (safe side-by-side trial mode)",
    safeDefault: true,
  },
  {
    flag: "--no-tray-tap",
    descZh: "禁用只读 tray_tap.dll，使用 100% 零 DLL 注入托盘管线",
    descEn: "Disable read-only tray_tap.dll and run 100% zero-DLL tray pipeline",
  },
  {
    flag: "--no-appbar",
    descZh: "不注册顶部 AppBar，不修改主屏工作区",
    descEn: "Skip registering top AppBar and leave primary monitor work area untouched",
  },
  {
    flag: "--no-wpn-takeover",
    descZh: "禁用 WPN 通知接管并清理残留抑制标记",
    descEn: "Disable WPN notification takeover and clear suppression markers",
  },
  {
    flag: "--hide-desktop-icons",
    descZh: "运行期间隐藏桌面图标（退出时自动还原）",
    descEn: "Hide desktop icons while running (restored automatically on exit)",
  },
  {
    flag: "--startup-metrics",
    descZh: "输出冷启动各阶段耗时指标",
    descEn: "Print cold-start phase timing breakdown",
  },
];
