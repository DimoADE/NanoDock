import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";

type BentoItem = {
  id: string;
  tag: string;
  titleZh: string;
  titleEn: string;
  bodyZh: string;
  bodyEn: string;
};

const BENTO_ITEMS: readonly BentoItem[] = [
  {
    id: "rust",
    tag: "Rust + DX12",
    titleZh: "100% 原生 Rust，零 WebView 开销",
    titleEn: "100% native Rust, zero WebView",
    bodyZh:
      "桌面壳与六大内置效率套件共享同一套 Rune + wgpu（DirectX 12）+ DirectComposition HostBackdrop 渲染管线，彻底告别 Electron 内存占用与割裂体验。",
    bodyEn:
      "The shell and all six Nano apps run on a single Rune + wgpu (DX12) + DirectComposition HostBackdrop pipeline—no Electron bloat or split runtimes.",
  },
  {
    id: "optical",
    tag: "macos-optical",
    titleZh: "类型化 Liquid Glass 光学材质引擎",
    titleEn: "Typed Liquid Glass optical engine",
    bodyZh:
      "预编译 WGSL + DXBC 着色器，精确分层 Clear、Regular、Spotlight 三级玻璃与连续圆角 Squircle，原生联动 Windows「降低透明度」设置。",
    bodyEn:
      "Precompiled WGSL + DXBC shaders power Clear, Regular, and Spotlight tiers with continuous squircles and native Windows Reduce Transparency support.",
  },
  {
    id: "idle",
    tag: "0 fps Idle",
    titleZh: "临界阻尼物理弹簧与零功耗休眠",
    titleEn: "Spring physics with 0 fps idle sleep",
    bodyZh:
      "Dock 鱼眼缩放、神奇灯最小化、窗口扇形预览与启动台汇聚全部由真实物理弹簧驱动；动画静息后自动挂起渲染循环，不抢占游戏与创作帧率。",
    bodyEn:
      "Fisheye zoom, Genie minimize, Window Fan, and Launchpad run on critically damped springs and automatically drop to 0 fps when stationary.",
  },
  {
    id: "guard",
    tag: "ExplorerGuard",
    titleZh: "无损守护，永不结束 explorer.exe",
    titleEn: "Lossless safety, never kills explorer.exe",
    bodyZh:
      "绝不修改 Winlogon 注册表键；支持 --keep-taskbar 保留原任务栏安全体验，以及 --no-tray-tap 纯零 DLL 模式，随时 Ctrl + Alt + Shift + Q 秒还原。",
    bodyEn:
      "Never touches Winlogon registry keys. Try side-by-side with --keep-taskbar or zero-DLL --no-tray-tap, and restore Windows anytime with Ctrl + Alt + Shift + Q.",
  },
  {
    id: "widgets",
    tag: "rune-script",
    titleZh: "沙盒桌面小组件与 100ms 热重载工坊",
    titleEn: "Sandboxed widgets & 100ms hot-reload",
    bodyZh:
      "内置 11 款纯 Rust 沙盒 .rn 小组件与 5 种视觉外观，支持 3 套 DIY 脚手架 100ms 保存热重载，安装第三方作品前强制执行权限与域名白名单审阅。",
    bodyEn:
      "11 built-in .rn widgets in 5 styles, 100ms hot-reload DIY studio, and mandatory sandboxed permission & HTTPS domain review before installation.",
  },
  {
    id: "multimon",
    tag: "Multi-Monitor",
    titleZh: "多屏高 DPI 与零闪烁跨屏迁移",
    titleEn: "Mixed DPI & flicker-free migration",
    bodyZh:
      "原生支持 Per-Monitor DPI v2、负坐标副屏与多显示器独立顶部菜单栏，通过 DWMWA_CLOAK 原子隐藏彻底消除跨不同 DPI 屏幕迁移时的旧帧闪烁。",
    bodyEn:
      "Per-Monitor DPI v2, negative-coordinate monitors, per-display menu bars, and atomic DWMWA_CLOAK migration eliminate cross-DPI flicker.",
  },
];

export function BentoCapabilities({ locale }: { locale: Locale }) {
  const isZh = locale === "zh";
  const copy = t(locale);

  return (
    <section
      id="features"
      className="border-t border-[color:var(--line)] px-4 py-20 md:py-28"
    >
      <div className="mx-auto max-w-6xl">
        <div className="mx-auto flex max-w-3xl flex-col items-center text-center">
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl md:text-[2.75rem] md:leading-[1.12]">
            {copy.bento.title}
          </h2>
          <p className="mt-4 max-w-2xl text-base leading-relaxed text-ink-muted md:text-lg">
            {copy.bento.subtitle}
          </p>
        </div>

        <div className="mt-14 grid gap-4 md:grid-cols-2 lg:grid-cols-3">
          {BENTO_ITEMS.map((item) => (
            <div
              key={item.id}
              className="flex flex-col rounded-2xl border border-[color:var(--line)] bg-surface p-5 text-left transition-colors hover:border-ink/25"
            >
              <span className="w-fit rounded-md bg-raised px-2 py-0.5 font-micro text-[11px] text-ink-muted">
                {item.tag}
              </span>
              <h3 className="mt-3 text-base font-semibold tracking-tight text-ink">
                {isZh ? item.titleZh : item.titleEn}
              </h3>
              <p className="mt-2 text-sm leading-relaxed text-ink-muted">
                {isZh ? item.bodyZh : item.bodyEn}
              </p>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}
