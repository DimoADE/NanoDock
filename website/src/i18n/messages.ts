import type { Locale } from "@/lib/locale";

export const MESSAGES = {
  zh: {
    meta: {
      title: "NanoDock — 面向 Windows 11 的原生 Liquid Glass 液态玻璃桌面壳与效率工作台",
      description:
        "100% 原生 Rust 编写，基于 Rune、DirectComposition HostBackdrop 与 wgpu（DirectX 12）构建。零 WebView 开销、静止 0 fps 休眠，内置 NanoFiles、NanoSearch、NanoMonitor、NanoShot、NanoArchive 与 NanoAppManager 六大原生效率套件，绝不结束 explorer.exe。",
    },
    notice:
      "100% 原生 Rust · GPL-3.0 开源 · 绝不结束 explorer.exe，随时按 Ctrl + Alt + Shift + Q 秒还原原生任务栏",
    nav: {
      shell: "桌面壳",
      suite: "Nano 套件",
      docs: "文档",
      changelog: "更新日志",
      workshop: "小组件工坊",
      download: "下载",
    },
    hero: {
      pillNew: "全新发布",
      pillBody: "台前调度防假死修复、NanoFiles 外部文件夹无缝接管与 2x2 超采样 Squircle 图标",
      pillShort: "台前调度升级与 NanoFiles 无缝接管",
      title: "让Windows极致美化与高效",
      subtitle:
        "纯Rust原生构建，真实液态玻璃，系统功能90%全覆盖，极致UI美学，极致性能，极低占用",
      downloadPrimary: "下载 Windows 11 安装版",
      downloadAlso: "同时提供 绿色便携包 · 保留原任务栏安全模式",
      viewGithub: "查看 GitHub",
    },
    tour: {
      title: "所有高频效率工具，一站原生聚齐",
      subtitle:
        "不再拼凑六个风格割裂的 Electron 工具。六大原生 Nano 套件共享同一套 Liquid Glass 控件库、二进制图标缓存与单一 settings.json 配置。",
    },
    bento: {
      title: "原生为 Windows 11 而生",
      subtitle:
        "不是叠加在桌面上的沉重 WebView 套壳。40 个纯 Rust Crate 组成 Tier 0..4 微内核与 9 个可插拔垂直功能箱，构成完整的硬件光学合成、临界阻尼物理弹簧、沙盒小组件与无损桌面守护体系。",
    },
    compare: {
      title: "NanoDock 与传统桌面美化方案对比",
      subtitle:
        "相比零散的美化插件与独立的 Electron 工具组合，NanoDock 在图形功耗、系统可逆性与生态协同上从底层重新工程化。",
      fullDocs: "阅读架构与安全说明 →",
    },
    community: {
      title: "完全开源，面向主力机长期打磨",
      subtitle:
        "所有光学着色器、Win32 守护逻辑、沙盒小组件运行时与六大效率套件全部基于 GPL-3.0 公开在 GitHub，代码可审计、配置全本地。",
    },
    faqTitle: "常见问题",
    faq: [
      {
        q: "NanoDock 会不会弄坏我的 Windows 11 任务栏或注册表？",
        a: "不会。ExplorerGuard 绝不结束 explorer.exe，也不会修改 Winlogon 注册表键。首次体验可选择开始菜单中的「NanoDock (保留原任务栏安全模式)」或执行 NanoDock.exe --keep-taskbar；任意时刻按下 Ctrl + Alt + Shift + Q 即可瞬间完整恢复原生 Windows 任务栏、桌面图标与通知状态。",
      },
      {
        q: "玩全屏游戏或进行渲染创作时，液态玻璃会吃掉显卡性能吗？",
        a: "不会。NanoDock 由事件驱动与临界阻尼物理弹簧驱动，画面静止后渲染循环自动挂起进入 0 fps 零功耗休眠；同时台前调度（Stage Manager）与悬浮 Dock 会自动识别独占全屏游戏并完全隐藏、暂停画面捕获。",
      },
      {
        q: "首次运行出现 Windows SmartScreen 提示或担心 tray_tap.dll 怎么办？",
        a: "开源项目未购买商业代码签名证书，SmartScreen 弹出时选择「更多信息 → 仍要运行」即可。tray_tap.dll 是极简单线程只读托盘监听模块；如果安全软件误报或你希望 100% 零 DLL 运行，传入 --no-tray-tap 即可完全不释放、不加载任何 DLL。",
      },
      {
        q: "支持多显示器、不同缩放比例（DPI）以及「降低透明度」无障碍模式吗？",
        a: "完整支持。NanoDock 支持 Per-Monitor DPI v2、负坐标副屏、多显示器独立顶部菜单栏，并通过 DWMWA_CLOAK 原子隐藏机制消除跨不同 DPI 屏幕迁移时的旧帧闪烁；同时原生遵循 Windows「降低透明度」与「减弱动态效果」系统设置。",
      },
      {
        q: "小组件创意工坊导入第三方 .rn 脚本安全吗？",
        a: "所有小组件运行在纯 Rust 的 rune-script 沙盒中，每次渲染严格限制在 25 万指令与 4 MiB 堆内存预算内，无法访问磁盘或执行命令。安装任何工坊或 HTTPS 链接作品前，系统都会预编译校验并弹窗展示其声明的权限与精确 HTTPS 域名白名单，由你确认后才会安装。",
      },
    ],
    closing: {
      title: "立即开始体验 NanoDock",
      subtitle:
        "支持 Windows 11 x64（22H2–25H2 · DirectX 12）。提供免管理员安装程序与绿色便携包，内置 SHA-256 校验与静默自动更新，GPL-3.0 完全开源。",
      allDownloads: "查看全部安装方式、安全模式参数与 Rust 源码构建指南 →",
    },
    footer: {
      tagline: "面向 Windows 11 的原生 Liquid Glass 液态玻璃桌面壳与全生态效率套件。",
      product: "产品",
      docs: "文档与资源",
      community: "开源社区",
      disclaimer:
        "NanoDock 为独立开源项目（GPL-3.0），与 Apple Inc. 或 Microsoft Corporation 无任何关联、授权或背书关系。",
    },
  },
  en: {
    meta: {
      title: "NanoDock — Native Liquid Glass Desktop Shell & Efficiency Suite for Windows 11",
      description:
        "100% native Rust desktop shell built with Rune, DirectComposition HostBackdrop, and wgpu (DirectX 12). Zero WebView, 0 fps idle sleep, 6 built-in Nano apps, and lossless ExplorerGuard.",
    },
    notice:
      "100% Native Rust · GPL-3.0 Open Source · Never kills explorer.exe · Restore native taskbar anytime with Ctrl + Alt + Shift + Q",
    nav: {
      shell: "Desktop Shell",
      suite: "Nano Suite",
      docs: "Docs",
      changelog: "Changelog",
      workshop: "Workshop",
      download: "Download",
    },
    hero: {
      pillNew: "New",
      pillBody:
        "Stage Manager DComp freeze fix, seamless NanoFiles folder handoff & 2x2 supersampled Squircle icons",
      pillShort: "Stage Manager upgrade & NanoFiles handoff",
      title: "Ultimate Beauty & Efficiency for Windows",
      subtitle:
        "Pure native Rust, real Liquid Glass, 90% system coverage, refined UI craft, peak performance, and ultra-low footprint.",
      downloadPrimary: "Download for Windows 11",
      downloadAlso: "Also portable .zip · Safe side-by-side taskbar mode",
      viewGithub: "View on GitHub",
    },
    tour: {
      title: "All your daily tools, in one native pipeline.",
      subtitle:
        "Stop juggling six mismatched Electron apps. Six built-in Nano utilities share one Liquid Glass UI kit, binary icon cache, and single settings.json.",
    },
    bento: {
      title: "Engineered natively for Windows 11.",
      subtitle:
        "Not another heavy WebView overlay. 40 modular Rust crates organized as a Tier 0..4 microkernel with 9 optional vertical feature crates power hardware optical shaders, critically damped spring physics, sandboxed widgets, and reversible shell integration.",
    },
    compare: {
      title: "NanoDock vs. Traditional Shell Mods",
      subtitle:
        "Re-engineered from the compositor up for zero idle GPU cost, reversible Windows safety, and unified native tooling.",
      fullDocs: "Architecture & safety docs →",
    },
    community: {
      title: "Open source, built for daily drivers.",
      subtitle:
        "Every optical shader, Win32 safety guard, sandboxed widget runtime, and Nano suite crate is openly auditable on GitHub under GPL-3.0.",
    },
    faqTitle: "Frequently Asked Questions",
    faq: [
      {
        q: "Will NanoDock break my Windows 11 taskbar or modify the registry?",
        a: "No. ExplorerGuard never terminates explorer.exe and never touches Winlogon registry keys. You can try it side-by-side with --keep-taskbar, and pressing Ctrl + Alt + Shift + Q at any time immediately restores the native Windows taskbar, desktop icons, and notification state.",
      },
      {
        q: "Does Liquid Glass consume GPU performance during fullscreen games?",
        a: "No. All motion is driven by event-based critically damped springs that suspend rendering to 0 fps when idle. Stage Manager and the Dock automatically detect fullscreen games, hide cleanly, and pause capture.",
      },
      {
        q: "What about SmartScreen warnings or tray_tap.dll?",
        a: "As an open-source project without a commercial EV code-signing certificate, Windows SmartScreen may prompt on first run—click More info → Run anyway. tray_tap.dll is a minimal read-only listener, and passing --no-tray-tap runs a 100% zero-DLL pipeline.",
      },
      {
        q: "Does it support multi-monitor mixed DPI and Reduce Transparency?",
        a: "Yes. NanoDock supports Per-Monitor DPI v2, negative-coordinate displays, per-monitor menu bars, flicker-free DWMWA_CLOAK migration across DPI boundaries, and honors Windows Reduce Transparency and Reduced Motion settings.",
      },
      {
        q: "Are third-party .rn widgets from the Workshop safe?",
        a: "Yes. Every .rn script runs inside a pure-Rust rune-script sandbox capped at 250,000 instructions and 4 MiB heap per render, with zero filesystem or shell access. Before installation, NanoDock pre-compiles the script and displays its declared permissions and exact HTTPS allowlist for your review.",
      },
    ],
    closing: {
      title: "Get started with NanoDock",
      subtitle:
        "For Windows 11 x64 (22H2–25H2 · DirectX 12). Per-user installer or portable zip with SHA-256 verification, silent auto-updates, and full GPL-3.0 source.",
      allDownloads: "All downloads, safe-mode CLI flags & build from source →",
    },
    footer: {
      tagline:
        "Native Liquid Glass desktop shell and integrated Rust efficiency suite for Windows 11.",
      product: "Product",
      docs: "Documentation",
      community: "Community",
      disclaimer:
        "NanoDock is an independent GPL-3.0 open-source project and is not affiliated with or endorsed by Apple Inc. or Microsoft Corporation.",
    },
  },
} as const;

export function t(locale: Locale) {
  return MESSAGES[locale];
}
