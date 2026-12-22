"use client";

import Link from "next/link";
import { useCallback, useEffect, useRef, useState } from "react";
import { ArchiveDemo } from "@/components/hero-demos/ArchiveDemo";
import { ControlNotificationDemo } from "@/components/hero-demos/ControlNotificationDemo";
import { DockLaunchpadDemo } from "@/components/hero-demos/DockLaunchpadDemo";
import { FilesDemo } from "@/components/hero-demos/FilesDemo";
import { MonitorDemo } from "@/components/hero-demos/MonitorDemo";
import { SearchDemo } from "@/components/hero-demos/SearchDemo";
import { ShotDemo } from "@/components/hero-demos/ShotDemo";
import { WidgetsDemo } from "@/components/hero-demos/WidgetsDemo";
import type { Locale } from "@/lib/locale";

type DemoTabId =
  | "dock"
  | "control"
  | "widgets"
  | "files"
  | "monitor"
  | "archive"
  | "shot"
  | "search";

type DemoTab = {
  id: DemoTabId;
  labelZh: string;
  labelEn: string;
  captionZh: string;
  captionEn: string;
  crate: string;
};

const DEMO_TABS: readonly DemoTab[] = [
  {
    id: "dock",
    labelZh: "Dock栏与启动台",
    labelEn: "Dock & Launchpad",
    captionZh:
      "真实 Liquid Glass 光学折射菜单栏与悬浮程序坞，高斯鱼眼放大、Window Fan 多窗口扇形预览，以及全屏 / 悬浮双形态启动台与拼音秒搜。",
    captionEn:
      "Refractive Liquid Glass menu bar & floating Dock with Gaussian fisheye zoom, Window Fan previews, and dual Launchpad modes.",
    crate: "macos-optical · shell-compositor",
  },
  {
    id: "control",
    labelZh: "控制中心与通知",
    labelEn: "Control & Notifications",
    captionZh:
      "托盘 Liquid Glass Bento 控制中心与 WPN 通知中心：台前调度即时联动、放大镜胶囊亮度滑块、GSMTC 媒体播控、四语言热切换与悬浮 Toast 堆叠卡片。",
    captionEn:
      "Tray Liquid Glass Bento Control Center & WPN Notification Center with Stage Manager sync, refractive lens sliders, GSMTC media controls, live 4-locale switching, and stacked toasts.",
    crate: "shell-ui · shell-app",
  },
  {
    id: "widgets",
    labelZh: "小组件库",
    labelEn: "Widget Gallery",
    captionZh:
      "纯 Rust rune-script 沙盒驱动 11 款内置 .rn 桌面小组件与创意工坊，支持多光学外观切换、权限白名单预审与 100ms 保存热重载。",
    captionEn:
      "Pure-Rust rune-script sandbox with 11 built-in .rn widgets, appearance switching, permission review, and 100ms hot-reload.",
    crate: "shell-widgets · shell-widget-ir",
  },
  {
    id: "files",
    labelZh: "文件管理器",
    labelEn: "File Manager",
    captionZh:
      "NanoFiles 多标签异步文件管理器：面包屑导航、列表/网格/分栏视图、左侧跨目录拖拽暂存架（Drop Shelf）与外部文件夹无缝接管。",
    captionEn:
      "NanoFiles multi-tab async file manager with breadcrumbs, cross-folder Drop Shelf, and seamless external folder handoff.",
    crate: "shell-files",
  },
  {
    id: "monitor",
    labelZh: "任务管理器",
    labelEn: "Task Monitor",
    captionZh:
      "NanoMonitor 硬件级遥测与诊断：实时滚动 P-Core / E-Core 单核瓶颈、DXGI GPU 曲线、监听端口一键释放与系统关键进程防误杀护栏。",
    captionEn:
      "NanoMonitor kernel telemetry with live P/E-Core spikes, DXGI GPU graphs, one-click port release, and safety guards.",
    crate: "shell-sysmon",
  },
  {
    id: "archive",
    labelZh: "压缩工具",
    labelEn: "Archive Manager",
    captionZh:
      "NanoArchive 100% 纯 Rust 多格式归档：自动防乱码编码识别、智能防炸目录解压、单文件压缩率可视化与四重 Zip Slip 校验。",
    captionEn:
      "NanoArchive pure-Rust archive manager with anti-mojibake detection, Smart Extract, compression bars, and Zip Slip checks.",
    crate: "shell-archive",
  },
  {
    id: "shot",
    labelZh: "截图工具",
    labelEn: "Screenshot & OCR",
    captionZh:
      "NanoShot 多屏 DXGI/WGC 瞬时冻结抓屏：像素放大镜取色（HEX/RGB）、15 种 tiny-skia 非破坏矢量标注、离线 WinRT OCR 与置顶贴图。",
    captionEn:
      "NanoShot DXGI/WGC capture with live pixel loupe picker, 15 vector annotation tools, offline WinRT OCR, and Pin-on-Top.",
    crate: "shell-capture",
  },
  {
    id: "search",
    labelZh: "全局文件搜索",
    labelEn: "Global Search",
    captionZh:
      "NanoSearch NTFS/ReFS MFT 枚举与 USN 增量日志引擎：类 Everything 高级查询 DSL、拼音首字母匹配与 Quick Look 快速预览。",
    captionEn:
      "NanoSearch NTFS/ReFS MFT & USN live engine with Everything-style query DSL, pinyin initials, and Quick Look preview.",
    crate: "shell-search · nanosearch-svc",
  },
];

export function HeroShowcaseStage({ locale }: { locale: Locale }) {
  const isZh = locale === "zh";
  const [activeIndex, setActiveIndex] = useState(0);
  const [switchSeq, setSwitchSeq] = useState(0);
  const [inView, setInView] = useState(true);
  const stageWrapRef = useRef<HTMLDivElement | null>(null);
  const progressRef = useRef<HTMLSpanElement | null>(null);

  const active = DEMO_TABS[activeIndex] ?? DEMO_TABS[0];

  useEffect(() => {
    const el = stageWrapRef.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const obs = new IntersectionObserver(
      (entries) => {
        const entry = entries[0];
        if (entry) setInView(entry.isIntersecting);
      },
      { threshold: 0.1 },
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  const handleProgress = useCallback((ratio: number) => {
    if (progressRef.current) {
      progressRef.current.style.transform = `scaleX(${ratio})`;
    }
  }, []);

  const handleCycleComplete = useCallback(() => {
    setActiveIndex((idx) => (idx + 1) % DEMO_TABS.length);
    setSwitchSeq((s) => s + 1);
  }, []);

  const handleSelect = (idx: number) => {
    if (progressRef.current) {
      progressRef.current.style.transform = "scaleX(0)";
    }
    setActiveIndex(idx);
    setSwitchSeq((s) => s + 1);
  };

  const renderDemo = () => {
    const props = {
      locale,
      externalPaused: !inView,
      onProgress: handleProgress,
      onCycleComplete: handleCycleComplete,
    };
    const key = `${active.id}-${switchSeq}`;
    switch (active.id) {
      case "dock":
        return <DockLaunchpadDemo key={key} {...props} />;
      case "control":
        return <ControlNotificationDemo key={key} {...props} />;
      case "widgets":
        return <WidgetsDemo key={key} {...props} />;
      case "files":
        return <FilesDemo key={key} {...props} />;
      case "monitor":
        return <MonitorDemo key={key} {...props} />;
      case "archive":
        return <ArchiveDemo key={key} {...props} />;
      case "shot":
        return <ShotDemo key={key} {...props} />;
      case "search":
        return <SearchDemo key={key} {...props} />;
    }
  };

  return (
    <div
      id="hero-stage"
      ref={stageWrapRef}
      className="relative z-10 mx-auto mt-14 w-full md:mt-16"
      style={{ maxWidth: "min(1260px, calc(100vw - 1.5rem))" }}
    >
      {/* Centered Frosted 7-Tab Strip + 60fps Locked Progress Bar */}
      <div className="mb-4 flex justify-center px-1">
        <div className="inline-flex max-w-full flex-col">
          <div className="max-w-full overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
            <div
              role="tablist"
              aria-label={isZh ? "NanoDock 核心模块动态高保真演示" : "NanoDock live interactive demos"}
              className="relative inline-flex min-w-max items-center gap-0.5 rounded-lg border border-[color:var(--line)] bg-surface/75 p-1 backdrop-blur-md"
            >
              {DEMO_TABS.map((tab, idx) => {
                const on = idx === activeIndex;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    aria-selected={on}
                    onClick={() => handleSelect(idx)}
                    className={`relative inline-flex h-8 shrink-0 items-center rounded-md px-3.5 text-[13px] font-medium tracking-[-0.01em] transition-colors duration-200 select-none ${
                      on
                        ? "bg-raised text-ink shadow-btn"
                        : "text-ink-muted hover:bg-raised/50 hover:text-ink"
                    }`}
                  >
                    <span className="whitespace-nowrap">
                      {isZh ? tab.labelZh : tab.labelEn}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <div
            aria-hidden
            className="mt-2 h-[2px] w-full overflow-hidden rounded-full bg-[color:var(--line)]"
          >
            <span
              ref={progressRef}
              className="block h-full w-full origin-left rounded-full bg-[color:var(--ink)]/70 will-change-transform"
              style={{ transform: "scaleX(0)" }}
            />
          </div>
        </div>
      </div>

      {/* Double-Bezel Elevated 16:10 Monitor Stage */}
      <div className="relative rounded-2xl border border-[color:var(--line)] bg-surface/90 p-1.5 shadow-shot backdrop-blur-sm">
        {renderDemo()}
      </div>

      <div className="mt-4 flex flex-wrap items-center justify-between gap-3 px-2 text-sm text-ink-muted">
        <p className="max-w-3xl leading-relaxed">
          {isZh ? active.captionZh : active.captionEn}
        </p>
        <Link
          href="/docs#architecture"
          className="shrink-0 font-micro text-xs font-medium text-ink underline-offset-4 hover:underline"
        >
          {active.crate} →
        </Link>
      </div>
    </div>
  );
}
