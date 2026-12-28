export const SITE = {
  name: "NanoDock",
  fallbackVersion: "v0.3.3",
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
  category: "microkernel" | "shell" | "features" | "suite" | "widgets" | "island";
};

export const WORKSPACE_CRATES: readonly CrateItem[] = [
  // Tier 0 & Tier 2: Pure Microkernel Foundation & Extension Contracts
  {
    name: "nano-core",
    roleZh: "Tier 0 纯 Rust 共享契约、运行时信号、格式化与拼音工具（零 Win32/GPU 依赖）",
    roleEn: "Tier 0 pure-Rust shared contracts, runtime signals, formatting & pinyin utilities (zero Win32/GPU deps)",
    category: "microkernel",
  },
  {
    name: "nano-config",
    roleZh: "Tier 0 纯数据配置 Schema 单一真相源（SSOT），统一全壳与功能箱持久化设置",
    roleEn: "Tier 0 pure-data configuration schema single source of truth (SSOT) across shell and features",
    category: "microkernel",
  },
  {
    name: "nano-i18n",
    roleZh: "Tier 0 四语国际化内核（简/台/港/EN）与结构化用户错误翻译（零 Win32/GPU 依赖）",
    roleEn: "Tier 0 four-locale i18n kernel and structured user-error translation (zero Win32/GPU deps)",
    category: "microkernel",
  },
  {
    name: "nano-shell-api",
    roleZh: "Tier 2 微内核扩展 Trait 契约、AppCommand 强类型指令与 FeatureRegistry 插件注册表",
    roleEn: "Tier 2 microkernel extension traits, typed AppCommand bus, and FeatureRegistry contracts",
    category: "microkernel",
  },
  {
    name: "nano-shell-core",
    roleZh: "Tier 2 纯 Rust 微内核运行时核心（有界 AppCommandBus、ShellBuildProfile 与 ShellKernel 生命周期编排）",
    roleEn: "Tier 2 pure-Rust microkernel runtime core (bounded AppCommandBus, ShellBuildProfile & ShellKernel)",
    category: "microkernel",
  },
  // Tier 1 & Tier 4: Core Liquid Glass Shell, Optical Engine & Platform Layer
  {
    name: "nanodock-app",
    roleZh: "Tier 4 极薄可执行入口（<300 行），原生支持 NanoDock Lite（--no-default-features）与 Full 双形态一键构建",
    roleEn: "Tier 4 ultra-thin executable entrypoint (<300 lines) supporting NanoDock Lite and Full profiles",
    category: "shell",
  },
  {
    name: "shell-app",
    roleZh: "Tier 4 桌面壳核心宿主库与兼容二进制（shell-app.exe），装配多窗口事件循环与 9 个可选垂直功能箱",
    roleEn: "Tier 4 desktop shell host library and binary (shell-app.exe) wiring event loops and 9 optional features",
    category: "shell",
  },
  {
    name: "shell-ui",
    roleZh: "Tier 1 纯声明式 Rune UI 视图层（#![forbid(unsafe_code)]，零 windows*/wgpu 依赖）与物理弹簧",
    roleEn: "Tier 1 pure declarative Rune UI views (#![forbid(unsafe_code)], zero windows*/wgpu deps) & springs",
    category: "shell",
  },
  {
    name: "shell-gpu-preview",
    roleZh: "Tier 1 离屏 wgpu 光学实验室双通道预览渲染器，彻底解耦纯 UI 层与 GPU 管线",
    roleEn: "Tier 1 offscreen wgpu preview renderer for the Optical Lab 2-Pass pipeline decoupled from shell-ui",
    category: "shell",
  },
  {
    name: "macos-kit",
    roleZh: "Tier 1 设计系统 Token、SF 风格矢量图标与可复用 Liquid Glass Rune UI 控件库",
    roleEn: "Tier 1 design tokens, SF-style vector icons, and reusable Liquid Glass Rune UI components",
    category: "shell",
  },
  {
    name: "macos-optical",
    roleZh: "Tier 1 Liquid Glass、渐进模糊、圆锥色轮、Squircle 图标与解析圆点着色器（WGSL + DXBC）",
    roleEn: "Tier 1 precompiled WGSL + DXBC shaders for Liquid Glass refraction, progressive blur & squircle SDF",
    category: "shell",
  },
  {
    name: "shell-compositor",
    roleZh: "Tier 1 DirectComposition HostBackdrop 玻璃表面、WM_NCHITTEST 命中测试与浮层窗口样式",
    roleEn: "Tier 1 DirectComposition HostBackdrop glass surfaces, WM_NCHITTEST & floating window framing",
    category: "shell",
  },
  {
    name: "shell-win32",
    roleZh: "Tier 1 ExplorerGuard、AppBar 工作区预留、窗口追踪、托盘状态融合与 RNICON01 磁盘缓存",
    roleEn: "Tier 1 ExplorerGuard, AppBar workspace reservation, tray state fusion & RNICON01 icon cache",
    category: "shell",
  },
  {
    name: "tray-tap-dll",
    roleZh: "Tier 4 极简单线程严格只读 Shell_TrayWnd 托盘监听 DLL（可选 --no-tray-tap 完全禁用）",
    roleEn: "Tier 4 minimal read-only Shell_TrayWnd listener DLL (fully optional via --no-tray-tap)",
    category: "shell",
  },
  {
    name: "macos-kit-studio",
    roleZh: "Tier 4 交互式组件工作台与光学着色器实验室（独立开发预览工具）",
    roleEn: "Tier 4 interactive component workbench and optical shader laboratory",
    category: "shell",
  },
  // Tier 3: 9 Vertical Feature Crates (Zero Horizontal Coupling, Optional via Cargo Features)
  {
    name: "feat-files",
    roleZh: "Tier 3 NanoFiles 垂直功能箱（多标签 UI、宿主控制器、分层操作与 L2 压缩/搜索联动）",
    roleEn: "Tier 3 NanoFiles vertical feature crate (UI, host controller, hierarchical actions & L2 command bridge)",
    category: "features",
  },
  {
    name: "feat-search",
    roleZh: "Tier 3 NanoSearch 垂直功能箱（搜索工作台 UI、索引宿主、SpotlightProvider 与目录检索）",
    roleEn: "Tier 3 NanoSearch vertical feature crate (search UI, indexer host, SpotlightProvider & directory search)",
    category: "features",
  },
  {
    name: "feat-sysmon",
    roleZh: "Tier 3 NanoMonitor 垂直功能箱（遥测 UI、菜单栏遥测胶囊提供者与快照发布器）",
    roleEn: "Tier 3 NanoMonitor vertical feature crate (telemetry UI, MenuBar pill provider & snapshot publisher)",
    category: "features",
  },
  {
    name: "feat-capture",
    roleZh: "Tier 3 NanoShot 垂直功能箱（截图/录屏/长图/OCR/贴图 UI、宿主控制器与 L2 避让协议）",
    roleEn: "Tier 3 NanoShot vertical feature crate (capture/OCR/pin UI, host controllers & L2 yield events)",
    category: "features",
  },
  {
    name: "feat-archive",
    roleZh: "Tier 3 NanoArchive 垂直功能箱（归档工作台 UI、IPC 与纯 Rust 编解码门面）",
    roleEn: "Tier 3 NanoArchive vertical feature crate (archive UI, IPC, settings contributor & codec facade)",
    category: "features",
  },
  {
    name: "feat-appmgr",
    roleZh: "Tier 3 NanoAppManager 垂直功能箱（应用管理 UI、宿主控制器与提权清理工门面）",
    roleEn: "Tier 3 NanoAppManager vertical feature crate (app manager UI, host controller & elevated worker facade)",
    category: "features",
  },
  {
    name: "feat-widgets",
    roleZh: "Tier 3 桌面小组件垂直功能箱（沙盒宿主、桌面画布 UI、智能叠放与创意工坊）",
    roleEn: "Tier 3 Desktop Widgets vertical feature crate (sandbox host, desktop canvas UI, Smart Stack & Workshop)",
    category: "features",
  },
  {
    name: "feat-stage-manager",
    roleZh: "Tier 3 台前调度垂直功能箱（3D 透视状态机、WGC 捕获、DComp 浮层宿主与最小化仲裁）",
    roleEn: "Tier 3 Stage Manager vertical feature crate (3D FSM, WGC capture, DComp overlay & MinimizeArbitrator)",
    category: "features",
  },
  {
    name: "feat-island",
    roleZh: "Tier 3 NanoIsland 灵动岛垂直功能箱（数据驱动卡片插件注册表、差分快照缓存与服务适配）",
    roleEn: "Tier 3 NanoIsland vertical feature crate (IslandCardPlugin registry, revision-diff cache & adapters)",
    category: "features",
  },
  // Tier 1: Sandboxed Desktop Widgets Runtime
  {
    name: "shell-widget-ir",
    roleZh: "Tier 1 纯声明式桌面小组件 IR 模型、布局网格类型、五种外观模式与边界消毒",
    roleEn: "Tier 1 declarative desktop widget IR schema, grid layout, five visual styles & sanitization",
    category: "widgets",
  },
  {
    name: "shell-widgets",
    roleZh: "Tier 1 rune-script 沙盒小组件运行时、11 款内置 .rn 脚本、原子 KV 存储与 Open-Meteo 客户端",
    roleEn: "Tier 1 sandboxed rune-script runtime, 11 built-in .rn widgets, atomic KV store & Open-Meteo client",
    category: "widgets",
  },
  // Tier 1 & Tier 4: NanoIsland Modular Services & CLI Bridge
  {
    name: "shell-island-core",
    roleZh: "Tier 1 NanoIsland v2 纯零 Win32 领域契约、事件总线、快照与卡片提供者 Trait",
    roleEn: "Tier 1 pure zero-Win32 domain contracts, event bus, snapshots & provider traits for NanoIsland v2",
    category: "island",
  },
  {
    name: "shell-island-shelf",
    roleZh: "Tier 1 灵动岛拖拽暂存架与富剪贴板历史持久化服务",
    roleEn: "Tier 1 decoupled File Drop Shelf & rich clipboard history service for NanoIsland",
    category: "island",
  },
  {
    name: "shell-island-mail",
    roleZh: "Tier 1 多账号 IMAPS IDLE 邮件监听、中英文验证码自动提取与系统凭据保管库",
    roleEn: "Tier 1 multi-account IMAPS IDLE mail monitor, OTP extractor & Windows Credential Vault",
    category: "island",
  },
  {
    name: "shell-island-daily",
    roleZh: "Tier 1 日程（飞书/钉钉/企微/CalDAV/EAS/ICS）、重复待办与健康节律提醒服务",
    roleEn: "Tier 1 calendar (Feishu/DingTalk/WeCom/CalDAV/EAS/ICS), recurring todos & health rhythm service",
    category: "island",
  },
  {
    name: "shell-island-ai",
    roleZh: "Tier 1 14 平台 AI 额度监控与本地 AI 编程 Agent（Claude Code/Codex）实时状态感知",
    roleEn: "Tier 1 14-provider AI quota monitor & local AI coding agent watcher for NanoIsland",
    category: "island",
  },
  {
    name: "shell-island-sense",
    roleZh: "Tier 1 IM 微提醒、麦克风/摄像头隐私指示器、外设电量、输入法 HUD 与在线歌词服务",
    roleEn: "Tier 1 IM micro-alerts, privacy indicator, wireless battery, input HUD & online lyrics service",
    category: "island",
  },
  {
    name: "nanodock-bridge",
    roleZh: "Tier 4 轻量 CLI 桥接工具，将 Claude Code/Codex/OpenCode 钩子与长命令实时推送至灵动岛",
    roleEn: "Tier 4 lightweight CLI bridge streaming AI agent hooks & shell live activities to NanoIsland",
    category: "island",
  },
  // Tier 1 & Tier 4: Nano Productivity Suite Domain Engines
  {
    name: "shell-files",
    roleZh: "Tier 1 NanoFiles 异步文件系统引擎、左侧拖拽暂存架、文件操作队列与外部文件夹无缝接管",
    roleEn: "Tier 1 NanoFiles async file engine, Drop Shelf, operation queue & seamless folder handoff",
    category: "suite",
  },
  {
    name: "shell-search",
    roleZh: "Tier 1 NanoSearch NTFS/ReFS MFT 与 USN 增量索引、查询 DSL、拼音首字母与 NSIDX01 快照",
    roleEn: "Tier 1 NanoSearch NTFS/ReFS MFT & USN incremental index, query DSL, pinyin & NSIDX01 snapshot",
    category: "suite",
  },
  {
    name: "nanosearch-svc",
    roleZh: "Tier 4 可选极简只读提权 Windows 服务，通过带严格 ACL 的本地 Named Pipe 流式推送 USN 变更",
    roleEn: "Tier 4 optional minimal read-only Windows service streaming USN updates over ACL-protected Named Pipe",
    category: "suite",
  },
  {
    name: "shell-sysmon",
    roleZh: "Tier 1 NanoMonitor 内核级进程/硬件遥测、DXGI GPU 与监听端口查询、防误杀护栏与用户态调度器",
    roleEn: "Tier 1 NanoMonitor kernel telemetry, DXGI GPU & port lookup, safe termination guard & scheduler",
    category: "suite",
  },
  {
    name: "shell-capture",
    roleZh: "Tier 1 NanoShot 多屏 DXGI/WGC 冻结抓屏、tiny-skia 矢量标注、置顶贴图与 WinRT 离线 OCR",
    roleEn: "Tier 1 NanoShot multi-monitor DXGI/WGC capture, tiny-skia vector annotations, pin-on-top & offline OCR",
    category: "suite",
  },
  {
    name: "shell-archive",
    roleZh: "Tier 1 NanoArchive 纯 Rust 多格式归档内核、智能防炸目录、多编码防乱码与 AES-256 密码本",
    roleEn: "Tier 1 NanoArchive pure-Rust multi-format archive engine, smart extract, encoding detection & AES-256",
    category: "suite",
  },
  {
    name: "shell-appmgr",
    roleZh: "Tier 1 NanoAppManager 多源应用图谱、深度卸载残余扫描、隔离区回滚、数据搬家与隐私治理",
    roleEn: "Tier 1 NanoAppManager unified app graph, residual scan, quarantine rollback, NTFS Junction move & privacy",
    category: "suite",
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
