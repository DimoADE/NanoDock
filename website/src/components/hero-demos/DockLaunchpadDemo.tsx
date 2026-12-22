"use client";

import {
  ChevronLeft,
  ChevronRight,
  FileArchive,
  FileCode2,
  FileImage,
  FileText,
  Folder,
  HardDrive,
  LayoutGrid,
  MoreHorizontal,
  Package,
  Plus,
  Power,
  Search,
  Settings,
} from "lucide-react";
import { useRef } from "react";
import {
  DemoCursor,
  DesktopStageShell,
  sliceTyped,
  useAnchoredCursor,
  useDemoTimeline,
  type AnchoredCursorStep,
  type DemoProps,
} from "@/components/hero-demos/NanoDemoShell";
import { RealAppIcon, type RealIconId } from "@/components/hero-demos/RealAppIcons";

const TOTAL_MS = 18000;

/* Dock metrics aligned with shell-ui/src/dock_sections/fisheye.rs & layout_metrics.rs */
const BASE_ICON_PX = 42;
const ICON_GAP_PX = 6;
const SLOT_PITCH_PX = BASE_ICON_PX + ICON_GAP_PX;
const DIVIDER_EXTRA_SPAN_PX = 16;
const GAUSSIAN_SIGMA_PX = 68;
const FISHEYE_MAX_SCALE = 1.46;

type DockEntry = {
  id: RealIconId;
  labelZh: string;
  labelEn: string;
  running?: boolean;
};

const DOCK_MAIN: readonly DockEntry[] = [
  { id: "launchpad", labelZh: "启动台", labelEn: "Launchpad" },
  { id: "nanofiles", labelZh: "NanoFiles", labelEn: "NanoFiles", running: true },
  { id: "edge", labelZh: "Microsoft Edge", labelEn: "Microsoft Edge", running: true },
  { id: "vscode", labelZh: "Visual Studio Code", labelEn: "VS Code", running: true },
  { id: "terminal", labelZh: "Windows Terminal", labelEn: "Terminal" },
  { id: "nanosearch", labelZh: "NanoSearch", labelEn: "NanoSearch", running: true },
  { id: "nanomonitor", labelZh: "NanoMonitor", labelEn: "NanoMonitor", running: true },
  { id: "nanoshot", labelZh: "NanoShot", labelEn: "NanoShot" },
  { id: "nanoarchive", labelZh: "NanoArchive", labelEn: "NanoArchive" },
  { id: "nanoappmgr", labelZh: "NanoAppManager", labelEn: "NanoAppManager" },
  { id: "wechat", labelZh: "微信", labelEn: "WeChat", running: true },
  { id: "settings", labelZh: "NanoDock 设置", labelEn: "Settings" },
];

const DOCK_TRAILING: readonly DockEntry[] = [
  { id: "downloads", labelZh: "下载", labelEn: "Downloads" },
  { id: "trash", labelZh: "废纸篓", labelEn: "Recycle Bin" },
];

const DOCK_MAIN_COUNT = DOCK_MAIN.length;

type LauncherCategoryId =
  | "all"
  | "nano"
  | "productivity"
  | "developer"
  | "media"
  | "social"
  | "system";

const LAUNCHER_CATEGORIES: readonly {
  id: LauncherCategoryId;
  zh: string;
  en: string;
}[] = [
  { id: "all", zh: "全部", en: "All" },
  { id: "nano", zh: "Nano 套件", en: "Nano Suite" },
  { id: "productivity", zh: "效率工具", en: "Productivity" },
  { id: "developer", zh: "开发工具", en: "Developer" },
  { id: "media", zh: "媒体", en: "Media" },
  { id: "social", zh: "社交", en: "Social" },
  { id: "system", zh: "系统", en: "System" },
];

type LauncherAppEntry = {
  id: RealIconId;
  nameZh: string;
  nameEn: string;
  pinyin: string;
  category: LauncherCategoryId;
  isNano?: boolean;
};

const LAUNCHPAD_APPS: readonly LauncherAppEntry[] = [
  { id: "nanofiles", nameZh: "NanoFiles", nameEn: "NanoFiles", pinyin: "nf wjgl files", category: "nano", isNano: true },
  { id: "nanosearch", nameZh: "NanoSearch", nameEn: "NanoSearch", pinyin: "ns ss search", category: "nano", isNano: true },
  { id: "nanomonitor", nameZh: "NanoMonitor", nameEn: "NanoMonitor", pinyin: "nm rwgl monitor", category: "nano", isNano: true },
  { id: "nanoshot", nameZh: "NanoShot", nameEn: "NanoShot", pinyin: "ns jt shot", category: "nano", isNano: true },
  { id: "nanoarchive", nameZh: "NanoArchive", nameEn: "NanoArchive", pinyin: "na ys archive", category: "nano", isNano: true },
  { id: "nanoappmgr", nameZh: "NanoAppManager", nameEn: "NanoAppManager", pinyin: "nam yygl app", category: "nano", isNano: true },
  { id: "edge", nameZh: "Microsoft Edge", nameEn: "Microsoft Edge", pinyin: "edge llq browser", category: "productivity" },
  { id: "vscode", nameZh: "VS Code", nameEn: "VS Code", pinyin: "vsc code dev", category: "developer" },
  { id: "terminal", nameZh: "Terminal", nameEn: "Terminal", pinyin: "wt zd term", category: "developer" },
  { id: "widgets", nameZh: "小组件库", nameEn: "Widgets", pinyin: "xzj widgets", category: "productivity" },
  { id: "wechat", nameZh: "微信", nameEn: "WeChat", pinyin: "wx wechat", category: "social" },
  { id: "settings", nameZh: "偏好设置", nameEn: "Settings", pinyin: "sz settings", category: "system" },
  { id: "downloads", nameZh: "下载", nameEn: "Downloads", pinyin: "xz downloads", category: "system" },
  { id: "nanodock", nameZh: "NanoDock", nameEn: "NanoDock", pinyin: "nd dock", category: "system" },
];

const FOLDER_PREVIEW_MEMBERS: readonly RealIconId[] = [
  "nanofiles",
  "nanosearch",
  "nanomonitor",
  "nanoshot",
  "nanoarchive",
  "nanoappmgr",
  "widgets",
  "nanodock",
  "settings",
];

const DOWNLOADS_STACK_ITEMS = [
  {
    name: "NanoDock-0.2.6-x64.exe",
    timeZh: "刚刚",
    timeEn: "Just now",
    kind: "pkg" as const,
  },
  {
    name: "gemini-cookie-copy.zip",
    timeZh: "12 分钟前",
    timeEn: "12m ago",
    kind: "zip" as const,
  },
  {
    name: "alpine-pine-5k.jpg",
    timeZh: "1 小时前",
    timeEn: "1h ago",
    kind: "img" as const,
  },
  {
    name: "liquid-glass-spec.pdf",
    timeZh: "昨天",
    timeEn: "Yesterday",
    kind: "doc" as const,
  },
] as const;

const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1 (0–4.5s): Continuous sweep across Liquid Glass Dock + Downloads Stack fan-out
  { at: 0, target: "dock-nanofiles" },
  { at: 650, target: "dock-vscode" },
  { at: 1250, target: "dock-nanosearch" },
  { at: 1850, target: "dock-nanoshot" },
  { at: 2450, target: "dock-wechat" },
  { at: 3050, target: "dock-downloads", clickAt: 3400 },
  // Act 2 (4.5–8s): Return to NanoFiles -> click -> Window Fan opens, hover top-right Maximize pill
  { at: 4450, target: "dock-nanofiles", clickAt: 5000 },
  { at: 5950, target: "fan-card-0-max" },
  // Act 3 (8–13s): Click 3x3 colorful Launchpad -> Fullscreen Frosted Launchpad -> auto-type "ns"
  { at: 7350, target: "dock-launchpad", clickAt: 8050 },
  { at: 9050, target: "lp-search-box", clickAt: 9500 },
  // Act 4 (13–18s): Switch to Floating Categorized Launchpad -> filter Nano Suite -> hover NanoSearch -> idle
  { at: 12350, target: "lp-mode-floating", clickAt: 13050 },
  { at: 13950, target: "float-cat-nano", clickAt: 14500 },
  { at: 15400, target: "float-nanosearch" },
];

function clamp01(v: number) {
  return Math.max(0, Math.min(1, v));
}

function smoothstep(edge0: number, edge1: number, x: number) {
  const t = clamp01((x - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
}

/** Matches DemoCursor's cubic-bezier(0.22, 1, 0.36, 1) ease-out curve. */
function easeOutCubic(t: number) {
  const u = clamp01(t);
  return 1 - Math.pow(1 - u, 3);
}

/** Resting horizontal center X in px along the Dock axis for slot index `idx` (0..13). */
function slotRestCenterX(idx: number) {
  const base = idx * SLOT_PITCH_PX + BASE_ICON_PX * 0.5;
  return idx >= DOCK_MAIN_COUNT ? base + DIVIDER_EXTRA_SPAN_PX : base;
}

/** Piecewise-linear map from continuous slot float `s` to continuous resting axis X in px. */
function continuousSlotToX(slot: number) {
  const clamped = Math.max(0, Math.min(DOCK_MAIN_COUNT + DOCK_TRAILING.length - 1, slot));
  const lo = Math.floor(clamped);
  const hi = Math.min(DOCK_MAIN_COUNT + DOCK_TRAILING.length - 1, lo + 1);
  const frac = clamped - lo;
  return slotRestCenterX(lo) * (1 - frac) + slotRestCenterX(hi) * frac;
}

/**
 * Evaluates continuous floating-point cursor slot position and smooth enter/exit envelope
 * locked to the exact CURSOR_STEPS waypoints so the Gaussian fisheye wave moves seamlessly
 * frame-by-frame underneath the pointer.
 */
function evaluateDockPointer(elapsed: number): { slot: number | null; envelope: number } {
  type Segment = { start: number; dur: number; from: number; to: number };
  const segments: readonly Segment[] = [
    { start: 0, dur: 1, from: 1, to: 1 },
    { start: 650, dur: 580, from: 1, to: 3 },
    { start: 1250, dur: 580, from: 3, to: 5 },
    { start: 1850, dur: 580, from: 5, to: 7 },
    { start: 2450, dur: 580, from: 7, to: 10 },
    { start: 3050, dur: 580, from: 10, to: 12 },
    { start: 4450, dur: 580, from: 12, to: 1 },
    { start: 7350, dur: 580, from: 1, to: 0 },
  ];

  // Determine active envelope (smoothly rises on Dock entry, smoothly settles when pointer leaves Dock)
  let envelope = 0;
  if (elapsed < 5950) {
    envelope = smoothstep(0, 260, elapsed);
    // Slight softening while Downloads Stack popover is open
    if (elapsed >= 3400 && elapsed < 4450) {
      envelope *= 0.88;
    }
  } else if (elapsed < 6400) {
    // Pointer lifts up into Window Fan card -> Dock smoothly relaxes
    envelope = 1 - smoothstep(5950, 6400, elapsed);
  } else if (elapsed < 7350) {
    envelope = 0;
  } else if (elapsed < 8150) {
    // Pointer returns to Launchpad icon
    envelope = smoothstep(7350, 7750, elapsed);
  } else if (elapsed < 8650) {
    // Fullscreen Launchpad opened -> Dock relaxes cleanly
    envelope = 1 - smoothstep(8150, 8650, elapsed);
  } else {
    envelope = 0;
  }

  if (envelope <= 0.005) {
    return { slot: null, envelope: 0 };
  }

  let slot = 1;
  for (let i = 0; i < segments.length; i += 1) {
    const seg = segments[i];
    if (elapsed >= seg.start) {
      const t = (elapsed - seg.start) / seg.dur;
      slot = seg.from + (seg.to - seg.from) * easeOutCubic(t);
    } else {
      break;
    }
  }

  return { slot, envelope };
}

/** Miniature authentic NanoFiles UI rendered inside Window Fan preview cards (zero placeholder bars). */
function MiniNanoFilesPreview({
  variant,
  isZh,
}: {
  variant: "home" | "workspace";
  isZh: boolean;
}) {
  const isHome = variant === "home";
  const rows = isHome
    ? [
        { name: ".cargo", date: "12/18 09:10", kind: isZh ? "文件夹" : "Folder", dir: true },
        { name: "Desktop", date: "12/18 07:19", kind: isZh ? "文件夹" : "Folder", dir: true },
        { name: "Downloads", date: "12/17 16:40", kind: isZh ? "文件夹" : "Folder", dir: true },
        { name: "Pictures", date: "12/16 18:18", kind: isZh ? "文件夹" : "Folder", dir: true },
        { name: "orca", date: "12/08 14:42", kind: isZh ? "文件夹" : "Folder", dir: true },
      ]
    : [
        { name: "crates/shell-ui", date: "12/22 08:40", kind: "Rust", dir: true },
        { name: "crates/shell-app", date: "12/22 08:12", kind: "Rust", dir: true },
        { name: "crates/macos-optical", date: "12/21 21:05", kind: "WGSL", dir: true },
        { name: "Cargo.toml", date: "12/20 15:32", kind: "4.2 KB", dir: false },
        { name: "AGENTS.md", date: "12/19 11:04", kind: "1.8 KB", dir: false },
      ];

  return (
    <div className="flex h-full w-full flex-col overflow-hidden bg-[#f7f9fc] text-[8px] leading-tight text-zinc-800 dark:bg-[#151a24] dark:text-zinc-100">
      {/* Window Tab Strip matching all.png */}
      <div className="flex h-[18px] shrink-0 items-center justify-between border-b border-black/[0.07] bg-white/85 px-2 dark:border-white/[0.08] dark:bg-zinc-900/80">
        <div className="flex items-center gap-1">
          <span className="inline-flex items-center gap-1 rounded bg-[#e8f1fd] px-1.5 py-[1px] font-semibold text-[#0b57d0] dark:bg-[#007AFF]/25 dark:text-sky-200">
            <Folder className="h-2 w-2 fill-current" />
            <span>{isHome ? "18190" : "rune-mac-shell"}</span>
          </span>
          <span className="inline-flex items-center gap-0.5 rounded px-1 py-[1px] text-zinc-500 dark:text-zinc-400">
            <span>{isHome ? "NanoShot" : "crates"}</span>
          </span>
          <Plus className="h-2 w-2 text-zinc-400" />
        </div>
        <span className="text-[7px] text-zinc-400">NanoFiles</span>
      </div>

      {/* Body: Left Sidebar (Drop Shelf + Bookmarks) + Right File Table */}
      <div className="flex min-h-0 flex-1">
        {/* Sidebar */}
        <div className="flex w-[64px] shrink-0 flex-col gap-1 border-r border-black/[0.06] bg-white/60 p-1.5 dark:border-white/[0.07] dark:bg-zinc-900/45">
          {/* Drop Shelf well */}
          <div className="flex h-[20px] items-center justify-center rounded border border-dashed border-zinc-300 bg-zinc-100/80 text-[7px] font-medium text-zinc-500 dark:border-white/15 dark:bg-white/[0.04] dark:text-zinc-400">
            {isZh ? "暂存架" : "Drop Shelf"}
          </div>
          <div className="mt-0.5 text-[6.5px] font-semibold uppercase tracking-wide text-zinc-400">
            {isZh ? "书签" : "Pinned"}
          </div>
          <div className="space-y-[2.5px] text-[7px] text-zinc-600 dark:text-zinc-300">
            <div className="flex items-center gap-1 truncate font-medium text-[#007AFF]">
              <Folder className="h-2 w-2 shrink-0" />
              <span className="truncate">{isHome ? (isZh ? "个人主目录" : "Home") : "NanoDock"}</span>
            </div>
            <div className="flex items-center gap-1 truncate">
              <Folder className="h-2 w-2 shrink-0 text-sky-500" />
              <span className="truncate">{isZh ? "桌面" : "Desktop"}</span>
            </div>
            <div className="flex items-center gap-1 truncate">
              <Folder className="h-2 w-2 shrink-0 text-emerald-500" />
              <span className="truncate">{isZh ? "下载" : "Downloads"}</span>
            </div>
            <div className="flex items-center gap-1 truncate">
              <HardDrive className="h-2 w-2 shrink-0 text-zinc-400" />
              <span className="truncate">Disk (C:)</span>
            </div>
          </div>
        </div>

        {/* Main Pane */}
        <div className="flex min-w-0 flex-1 flex-col bg-white/90 dark:bg-[#121721]/90">
          {/* Breadcrumb + Action Row */}
          <div className="flex items-center justify-between gap-1 border-b border-black/[0.05] px-2 py-1 dark:border-white/[0.06]">
            <div className="flex min-w-0 items-center gap-1 text-[7px] text-zinc-500 dark:text-zinc-400">
              <ChevronLeft className="h-2 w-2 shrink-0" />
              <ChevronRight className="h-2 w-2 shrink-0 opacity-40" />
              <span className="truncate rounded bg-zinc-100 px-1 py-[0.5px] font-medium text-zinc-700 dark:bg-white/[0.07] dark:text-zinc-200">
                {isHome ? "C: › Users › 18190" : "C: › NanoDock › rune-mac-shell"}
              </span>
            </div>
            <span className="shrink-0 rounded bg-[#007AFF] px-1.5 py-[1px] text-[6.5px] font-semibold text-white">
              + {isZh ? "新建" : "New"}
            </span>
          </div>

          {/* Column headers */}
          <div className="grid grid-cols-[1fr_44px_32px] border-b border-black/[0.04] px-2 py-[2.5px] text-[6.5px] font-medium text-zinc-400 dark:border-white/[0.05]">
            <span>{isZh ? "名称" : "Name"}</span>
            <span>{isZh ? "修改日期" : "Modified"}</span>
            <span className="text-right">{isZh ? "种类" : "Kind"}</span>
          </div>

          {/* Crisp real rows */}
          <div className="flex-1 divide-y divide-black/[0.03] px-1.5 dark:divide-white/[0.04]">
            {rows.map((r, rIdx) => (
              <div
                key={r.name}
                className={`grid grid-cols-[1fr_44px_32px] items-center rounded px-1 py-[3px] text-[7.2px] ${
                  rIdx === 0 && isHome
                    ? "bg-[#007AFF]/12 font-semibold text-[#0055cc] dark:bg-[#007AFF]/25 dark:text-sky-200"
                    : ""
                }`}
              >
                <span className="flex min-w-0 items-center gap-1">
                  {r.dir ? (
                    <Folder className="h-2.5 w-2.5 shrink-0 fill-[#38bdf8] text-[#0284c7]" />
                  ) : (
                    <FileCode2 className="h-2.5 w-2.5 shrink-0 text-amber-500" />
                  )}
                  <span className="truncate">{r.name}</span>
                </span>
                <span className="truncate tabular-nums text-[6.5px] text-zinc-400">{r.date}</span>
                <span className="truncate text-right text-[6.5px] text-zinc-400">{r.kind}</span>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

export function DockLaunchpadDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Continuous pointer position & envelope for physical Gaussian fisheye wave
  const { slot: continuousSlot, envelope: fisheyeEnvelope } = evaluateDockPointer(elapsed);
  const continuousCursorX = continuousSlot !== null ? continuousSlotToX(continuousSlot) : null;

  // Act choreography flags
  const showDownloadsStack = elapsed >= 3400 && elapsed < 4420;
  const showWindowFan = elapsed >= 5000 && elapsed < 7850;
  const fanCard0Hovered = showWindowFan && elapsed >= 6100 && elapsed < 7350;
  const fanMaxBtnHovered = showWindowFan && elapsed >= 6320 && elapsed < 7350;

  const launchpadMode: "none" | "fullscreen" | "floating" =
    elapsed >= 8050 && elapsed < 13050
      ? "fullscreen"
      : elapsed >= 13050 && elapsed < 17850
        ? "floating"
        : "none";

  const lpQuery =
    launchpadMode === "fullscreen" ? sliceTyped("ns", 9750, 4.2, elapsed) : "";
  const lpSearchFocused = launchpadMode === "fullscreen" && elapsed >= 9500 && elapsed < 12350;
  const lpSwitchHovered =
    launchpadMode === "fullscreen" &&
    (cursor.hoveredId === "lp-mode-floating" || (elapsed >= 12650 && elapsed < 13050));

  const floatingCategory: LauncherCategoryId =
    launchpadMode === "floating" && elapsed >= 14500 ? "nano" : "all";

  const filteredFullscreenApps = LAUNCHPAD_APPS.filter((a) => {
    const q = lpQuery.trim().toLowerCase();
    if (!q) return true;
    return (
      a.nameZh.toLowerCase().includes(q) ||
      a.nameEn.toLowerCase().includes(q) ||
      a.pinyin.includes(q)
    );
  });

  const floatingGridApps =
    floatingCategory === "nano"
      ? LAUNCHPAD_APPS.filter((a) => a.isNano)
      : LAUNCHPAD_APPS.slice(0, 12);

  // Active hovered slot index (nearest integer slot when Dock fisheye is engaged)
  const hoveredDockSlot =
    continuousSlot !== null && fisheyeEnvelope > 0.35 && launchpadMode === "none"
      ? Math.round(continuousSlot)
      : null;

  // Live telemetry transitions cleanly to 0 fps idle during final rest (16.6s–18s)
  const isAnimating = elapsed < 16600;
  const activeMenuApp =
    launchpadMode === "none"
      ? showDownloadsStack
        ? isZh
          ? "下载"
          : "Downloads"
        : "NanoFiles"
      : isZh
        ? "启动台"
        : "Launchpad";

  // Helper to compute exact Gaussian fisheye transform for any slot 0..13
  const getSlotFisheye = (slotIdx: number) => {
    if (continuousCursorX === null || fisheyeEnvelope <= 0.001) {
      return { scale: 1, lift: 0, extraMargin: 0 };
    }
    const d = slotRestCenterX(slotIdx) - continuousCursorX;
    const gaussian = Math.exp(-(d * d) / (2 * GAUSSIAN_SIGMA_PX * GAUSSIAN_SIGMA_PX));
    const scale = 1 + fisheyeEnvelope * (FISHEYE_MAX_SCALE - 1) * gaussian;
    const lift = (scale - 1) * 28;
    const extraMargin = (scale - 1) * (BASE_ICON_PX * 0.44);
    return { scale, lift, extraMargin };
  };

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp={activeMenuApp}
      fpsText={isAnimating ? "120 fps" : isZh ? "静止 0 fps" : "Idle 0 fps"}
      cpuText={isAnimating ? "CPU 2.4%" : "CPU 0.3%"}
      locale={locale}
    >
      {/* Ambient top-left glass weather widget matching src/images/all.png */}
      <div
        className={`pointer-events-none absolute left-5 top-4 z-10 hidden w-44 rounded-[18px] px-3.5 py-2.5 text-zinc-900 transition-opacity duration-300 dark:text-zinc-50 md:block nano-glass-panel ${
          launchpadMode === "fullscreen" ? "opacity-0" : "opacity-100"
        }`}
      >
        <div className="flex items-center justify-between text-[10.5px] font-semibold opacity-75">
          <span>{isZh ? "成都 · 晴" : "Chengdu · Clear"}</span>
          <span className="font-micro text-[9.5px] opacity-80">weather.rn</span>
        </div>
        <div className="mt-0.5 flex items-baseline gap-2">
          <span className="text-[28px] font-semibold leading-none tracking-tight tabular-nums">
            14°
          </span>
          <span className="text-[10.5px] opacity-75">{isZh ? "空气优 28" : "AQI 28"}</span>
        </div>
      </div>

      {/* Act 1 Climax: Animated Downloads Stack Fan-Out Preview above Downloads icon */}
      {showDownloadsStack ? (
        <div className="nano-pop-in absolute bottom-[98px] right-[12%] z-30 w-[264px] origin-bottom-right rounded-[18px] p-2.5 nano-glass-panel sm:right-[15%]">
          {/* Fan-out header matching popover/folder_stack.rs */}
          <div className="flex items-center justify-between px-1.5 pb-1.5">
            <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-zinc-900 dark:text-zinc-50">
              <Folder className="h-3.5 w-3.5 fill-[#007AFF]/20 text-[#007AFF]" />
              <span>{isZh ? "下载" : "Downloads"}</span>
            </span>
            <span className="rounded-full bg-black/[0.06] px-1.5 py-0.5 font-micro text-[10px] font-semibold tabular-nums text-zinc-600 dark:bg-white/10 dark:text-zinc-300">
              4
            </span>
          </div>

          <div className="mb-1.5 h-px w-full bg-black/10 dark:bg-white/10" />

          {/* Staggered fan-out file rows */}
          <div className="space-y-1">
            {DOWNLOADS_STACK_ITEMS.map((file, idx) => {
              const fanTilt = (3 - idx) * -0.55;
              return (
                <div
                  key={file.name}
                  style={{ transform: `rotate(${fanTilt.toFixed(2)}deg)` }}
                  className={`flex items-center gap-2 rounded-[10px] px-2 py-1.5 text-[11px] transition-colors ${
                    idx === 0
                      ? "bg-[#007AFF]/14 font-medium text-zinc-950 ring-1 ring-[#007AFF]/30 dark:bg-[#007AFF]/22 dark:text-white"
                      : "bg-white/40 text-zinc-800 dark:bg-white/[0.06] dark:text-zinc-100"
                  }`}
                >
                  {file.kind === "pkg" ? (
                    <Package className="h-3.5 w-3.5 shrink-0 text-[#007AFF]" />
                  ) : file.kind === "zip" ? (
                    <FileArchive className="h-3.5 w-3.5 shrink-0 text-sky-500" />
                  ) : file.kind === "img" ? (
                    <FileImage className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                  ) : (
                    <FileText className="h-3.5 w-3.5 shrink-0 text-rose-500" />
                  )}
                  <span className="min-w-0 flex-1 truncate">{file.name}</span>
                  <span className="shrink-0 text-[9.5px] tabular-nums opacity-60">
                    {isZh ? file.timeZh : file.timeEn}
                  </span>
                </div>
              );
            })}
          </div>

          <div className="my-1.5 h-px w-full bg-black/10 dark:bg-white/10" />

          <div className="flex items-center justify-between px-2 py-0.5 text-[10.5px] font-medium text-zinc-700 dark:text-zinc-200">
            <span>{isZh ? "在 NanoFiles 中打开" : "Open in NanoFiles"}</span>
            <ChevronRight className="h-3 w-3 opacity-60" />
          </div>
        </div>
      ) : null}

      {/* Act 2: Window Fan Multi-Window Preview Cards (1:1 popover/window_fan.rs & window_fan_layout.rs: 0° horizontal alignment, no outer chrome box) */}
      {showWindowFan ? (
        <div className="nano-pop-in absolute bottom-[92px] left-1/2 z-30 w-[92%] max-w-[560px] -translate-x-1/2">
          <div className="grid w-full grid-cols-2 gap-3.5">
            {(
              [
                {
                  id: "home",
                  title: "C:\\Users\\18190",
                  active: true,
                },
                {
                  id: "workspace",
                  title: "NanoDock\\rune-mac-shell",
                  active: false,
                },
              ] as const
            ).map((card, idx) => {
              const hovered = idx === 0 && fanCard0Hovered;
              const translateY = hovered ? -5 : 0;
              const scale = hovered ? 1.02 : 1;

              return (
                <div
                  key={card.id}
                  style={{
                    transform: `translateY(${translateY}px) scale(${scale})`,
                    transformOrigin: "50% 100%",
                  }}
                  className={`relative h-[164px] overflow-hidden rounded-[12px] bg-white transition-all duration-200 ease-out dark:bg-[#16181f] sm:h-[178px] ${
                    hovered
                      ? "z-20 ring-[1.6px] ring-[#007AFF] shadow-[0_18px_36px_-8px_rgba(0,0,0,0.42)]"
                      : card.active
                        ? "z-10 ring-[1.3px] ring-[#007AFF]/75 shadow-[0_12px_26px_-8px_rgba(0,0,0,0.32)]"
                        : "z-0 ring-1 ring-black/15 shadow-[0_10px_22px_-8px_rgba(0,0,0,0.26)] dark:ring-white/20"
                  }`}
                >
                  {/* Real miniature NanoFiles UI */}
                  <MiniNanoFilesPreview variant={card.id} isZh={isZh} />

                  {/* Top-left Active Pill Badge (window_fan.rs:256-272) */}
                  {card.active ? (
                    <span className="pointer-events-none absolute left-1.5 top-1.5 z-20 inline-flex h-[16px] items-center rounded-full bg-[#007AFF]/92 px-2 text-[9.5px] font-semibold text-white shadow-sm">
                      {isZh ? "当前" : "Active"}
                    </span>
                  ) : null}

                  {/* Top-right Maximize + Close Circular Hover Pills (window_fan.rs:280-349 v0.2.6) */}
                  <div
                    className={`absolute right-1.5 top-1.5 z-20 flex items-center gap-1 transition-opacity duration-200 ${
                      hovered ? "opacity-100" : "opacity-90"
                    }`}
                  >
                    <span
                      data-demo-id={idx === 0 ? "fan-card-0-max" : undefined}
                      className={`inline-flex h-[20px] w-[20px] items-center justify-center rounded-full border border-white/25 text-white transition-colors duration-200 ${
                        idx === 0 && fanMaxBtnHovered
                          ? "bg-[#007AFF] shadow-[0_0_0_2px_rgba(0,122,255,0.35)]"
                          : "bg-black/60 backdrop-blur-md"
                      }`}
                    >
                      <svg width="9" height="9" viewBox="0 0 10 10" aria-hidden>
                        <rect
                          x="1.5"
                          y="1.5"
                          width="7"
                          height="7"
                          rx="1.2"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="1.25"
                        />
                      </svg>
                    </span>
                    <span className="inline-flex h-[20px] w-[20px] items-center justify-center rounded-full border border-white/25 bg-black/60 text-white backdrop-blur-md">
                      <svg width="9" height="9" viewBox="0 0 10 10" aria-hidden>
                        <path
                          d="M1.8 1.8L8.2 8.2M8.2 1.8L1.8 8.2"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="1.25"
                          strokeLinecap="round"
                        />
                      </svg>
                    </span>
                  </div>

                  {/* Bottom Dark Gradient Scrim + Centered Title (window_fan.rs:234-254) */}
                  <div className="pointer-events-none absolute inset-x-0 bottom-0 z-10 flex h-[40px] items-end justify-center bg-gradient-to-t from-black/80 via-black/45 to-transparent px-3 pb-1.5">
                    <span className="truncate text-[11.5px] font-semibold text-white drop-shadow-sm">
                      {card.title}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      ) : null}

      {/* Act 3: Fullscreen Frosted Launchpad Overlay (apps_launcher_classic/view.rs) */}
      {launchpadMode === "fullscreen" ? (
        <div
          className="nano-pop-in absolute inset-0 z-20 flex flex-col items-center justify-between px-6 pb-[96px] pt-5 text-white backdrop-blur-[34px]"
          style={{
            background:
              "radial-gradient(ellipse 85% 75% at 50% 42%, rgba(15, 23, 42, 0.28) 0%, rgba(8, 13, 28, 0.54) 100%)",
          }}
        >
          {/* Top Centered Glass Search Capsule + Floating Mode Switch */}
          <div className="flex w-full max-w-[540px] items-center justify-center gap-2.5">
            <div
              data-demo-id="lp-search-box"
              className={`flex h-[36px] flex-1 max-w-[360px] items-center gap-2 rounded-full border px-3.5 shadow-[0_12px_28px_-8px_rgba(0,0,0,0.35)] backdrop-blur-2xl transition-all duration-200 ${
                lpSearchFocused
                  ? "border-white/70 bg-white/28 ring-2 ring-[#007AFF]/45"
                  : "border-white/40 bg-white/20"
              }`}
            >
              <Search className="h-3.5 w-3.5 shrink-0 text-white/90" />
              <span className="min-w-0 flex-1 truncate text-[13px] font-medium">
                {lpQuery ? (
                  <>
                    <span>{lpQuery}</span>
                    <span className="ml-0.5 inline-block h-3.5 w-[1.5px] animate-pulse bg-white align-middle" />
                  </>
                ) : (
                  <span className="text-white/75">
                    {isZh ? "搜索应用或拼音首字母…" : "Search apps or initials…"}
                  </span>
                )}
              </span>
              <span className="hidden rounded border border-white/25 bg-white/10 px-1.5 py-0.5 font-micro text-[9.5px] text-white/80 sm:inline">
                Ctrl+Shift+L
              </span>
              <MoreHorizontal className="h-3.5 w-3.5 shrink-0 text-white/80" />
            </div>

            <button
              type="button"
              data-demo-id="lp-mode-floating"
              className={`inline-flex h-[36px] shrink-0 items-center gap-1.5 rounded-full border px-3.5 text-[12px] font-medium text-white backdrop-blur-2xl transition-all duration-200 ${
                lpSwitchHovered
                  ? "border-white/80 bg-[#007AFF]/85 shadow-[0_8px_22px_rgba(0,122,255,0.45)]"
                  : "border-white/40 bg-white/18 shadow-md"
              }`}
            >
              <LayoutGrid className="h-3.5 w-3.5" />
              <span>{isZh ? "悬浮模式" : "Floating"}</span>
            </button>
          </div>

          {/* Search Match Indicator Pill */}
          {lpQuery ? (
            <div className="mt-2 inline-flex items-center gap-1.5 rounded-full border border-white/25 bg-white/15 px-3 py-0.5 text-[11px] font-medium text-white/90 backdrop-blur-xl">
              <span>
                {isZh
                  ? `拼音匹配 “${lpQuery}” · ${filteredFullscreenApps.length} 个应用`
                  : `Matched "${lpQuery}" · ${filteredFullscreenApps.length} apps`}
              </span>
            </div>
          ) : null}

          {/* Launchpad Grid: 14 real icons + 1 authentic 3x3 Liquid Glass Folder Tile */}
          <div className="my-auto grid w-full max-w-[700px] grid-cols-5 gap-x-3 gap-y-4 py-3">
            {/* Folder Preview Tile shown when unfiltered (apps_launcher_classic/view.rs:192-217) */}
            {!lpQuery ? (
              <div className="flex flex-col items-center gap-1.5 transition-all duration-300">
                <div className="grid h-[54px] w-[54px] grid-cols-3 place-items-center gap-[2px] rounded-[13px] border border-white/45 bg-white/24 p-[5px] shadow-[0_12px_24px_rgba(0,0,0,0.32),inset_0_1px_1px_rgba(255,255,255,0.65)] backdrop-blur-xl">
                  {FOLDER_PREVIEW_MEMBERS.map((memberId) => (
                    <RealAppIcon key={memberId} id={memberId} size={13} />
                  ))}
                </div>
                <span className="max-w-[92px] truncate text-[11.5px] font-medium text-white drop-shadow">
                  {isZh ? "Nano 套件" : "Nano Suite"}
                </span>
              </div>
            ) : null}

            {filteredFullscreenApps.map((app) => (
              <div
                key={app.id}
                className="flex flex-col items-center gap-1.5 transition-all duration-300"
              >
                <div
                  className={`drop-shadow-[0_10px_22px_rgba(0,0,0,0.38)] transition-transform duration-300 ${
                    lpQuery ? "scale-105" : "scale-100"
                  }`}
                >
                  <RealAppIcon id={app.id} size={54} />
                </div>
                <span
                  className={`max-w-[96px] truncate rounded-[6px] px-1.5 py-[1px] text-[11.5px] font-medium drop-shadow ${
                    lpQuery && app.id === "nanosearch"
                      ? "bg-[#007AFF] text-white"
                      : "text-white/95"
                  }`}
                >
                  {isZh ? app.nameZh : app.nameEn}
                </span>
              </div>
            ))}
          </div>

          {/* Pagination Dots (apps_launcher_classic/view.rs:330-366: active 18x7 pill, inactive 7x7 dots) */}
          <div
            className={`flex h-5 items-center gap-2 transition-opacity duration-200 ${
              lpQuery ? "opacity-25" : "opacity-100"
            }`}
          >
            <span className="h-[7px] w-[18px] rounded-full bg-white/95 shadow-sm" />
            <span className="h-[7px] w-[7px] rounded-full bg-white/38" />
            <span className="h-[7px] w-[7px] rounded-full bg-white/38" />
          </div>
        </div>
      ) : null}

      {/* Act 4: Floating Categorized Liquid Glass Launchpad (apps_launcher.rs & sections.rs & footer.rs) */}
      {launchpadMode === "floating" ? (
        <div className="nano-pop-in absolute bottom-[94px] left-1/2 z-20 flex w-[92%] max-w-[630px] -translate-x-1/2 flex-col rounded-[24px] p-4 text-zinc-900 dark:text-zinc-50 nano-glass-panel">
          {/* Top Liquid Glass Search Capsule (sections.rs:113-240) */}
          <div className="flex h-[34px] items-center gap-2 rounded-[14px] border border-white/65 bg-white/48 px-3 shadow-[inset_0_1px_1px_rgba(255,255,255,0.85)] backdrop-blur-xl dark:border-white/15 dark:bg-white/[0.08]">
            <Search className="h-3.5 w-3.5 shrink-0 text-zinc-500 dark:text-zinc-300" />
            <span className="min-w-0 flex-1 truncate text-[12px] text-zinc-500 dark:text-zinc-300/80">
              {isZh
                ? "搜索应用、文件、系统设置、命令或算式…"
                : "Search apps, files, settings, commands…"}
            </span>
            <span className="rounded border border-black/10 bg-black/[0.05] px-1.5 py-[1px] font-micro text-[9.5px] font-medium text-zinc-600 dark:border-white/15 dark:bg-white/10 dark:text-zinc-300">
              Win
            </span>
            <MoreHorizontal className="h-3.5 w-3.5 shrink-0 text-zinc-500 dark:text-zinc-300" />
          </div>

          {/* Category Filter Chips Row (sections.rs:242-294) */}
          <div className="mt-2.5 flex items-center gap-1.5 overflow-hidden">
            {LAUNCHER_CATEGORIES.map((cat) => {
              const active = floatingCategory === cat.id;
              return (
                <button
                  key={cat.id}
                  type="button"
                  data-demo-id={cat.id === "nano" ? "float-cat-nano" : undefined}
                  className={`h-[24px] shrink-0 rounded-full px-2.5 text-[11px] transition-all duration-200 ${
                    active
                      ? "bg-[#007AFF] font-semibold text-white shadow-[0_4px_12px_rgba(0,122,255,0.35)] ring-1 ring-white/25"
                      : "border border-black/[0.07] bg-black/[0.055] font-medium text-zinc-700 dark:border-white/10 dark:bg-white/[0.08] dark:text-zinc-200"
                  }`}
                >
                  {isZh ? cat.zh : cat.en}
                </button>
              );
            })}
          </div>

          {/* Recently Launched Strip (shown in All category, matching sections.rs:296-369) */}
          {floatingCategory === "all" ? (
            <div className="mt-2.5 border-b border-black/[0.08] pb-2.5 dark:border-white/10">
              <div className="mb-1.5 flex items-center justify-between px-0.5 text-[10.5px] font-semibold text-zinc-500 dark:text-zinc-400">
                <span>{isZh ? "最近使用" : "Recently Launched"}</span>
                <span className="font-micro text-[9.5px] opacity-75">RNICON01</span>
              </div>
              <div className="grid grid-cols-6 gap-2">
                {LAUNCHPAD_APPS.slice(0, 6).map((app) => (
                  <div
                    key={`recent-${app.id}`}
                    className="flex flex-col items-center gap-1 rounded-[12px] py-1.5"
                  >
                    <RealAppIcon id={app.id} size={34} />
                    <span className="max-w-[74px] truncate text-[10px] font-medium">
                      {isZh ? app.nameZh : app.nameEn}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          ) : null}

          {/* Main App Grid Section */}
          <div className="mt-2.5">
            <div className="mb-1.5 flex items-center justify-between px-0.5 text-[10.5px] font-semibold text-zinc-500 dark:text-zinc-400">
              <span>
                {floatingCategory === "nano"
                  ? isZh
                    ? "Nano 套件 · 6"
                    : "Nano Suite · 6"
                  : isZh
                    ? "所有应用 · 14"
                    : "All Apps · 14"}
              </span>
              <span className="rounded-full bg-[#007AFF]/12 px-2 py-[1px] font-micro text-[9.5px] font-medium text-[#007AFF] dark:bg-[#007AFF]/20 dark:text-sky-300">
                {isZh ? "RNICON01 秒开缓存" : "RNICON01 Instant Cache"}
              </span>
            </div>

            <div className="grid grid-cols-6 gap-2">
              {floatingGridApps.map((app) => {
                const isNanoSearchHover =
                  app.id === "nanosearch" &&
                  (cursor.hoveredId === "float-nanosearch" || elapsed >= 15800);
                return (
                  <div
                    key={app.id}
                    data-demo-id={app.id === "nanosearch" ? "float-nanosearch" : undefined}
                    className={`flex flex-col items-center gap-1.5 rounded-[14px] px-1.5 py-2 transition-all duration-200 ${
                      isNanoSearchHover
                        ? "bg-[#007AFF]/16 ring-1 ring-[#007AFF]/45 shadow-sm dark:bg-[#007AFF]/24"
                        : ""
                    }`}
                  >
                    <div className="drop-shadow-[0_6px_12px_rgba(8,24,54,0.24)]">
                      <RealAppIcon
                        id={app.id}
                        size={floatingCategory === "nano" ? 44 : 38}
                      />
                    </div>
                    <span className="max-w-[78px] truncate text-[10.5px] font-medium">
                      {isZh ? app.nameZh : app.nameEn}
                    </span>
                  </div>
                );
              })}
            </div>
          </div>

          {/* Persistent Bottom Start Menu Footer (apps_launcher_sections/footer.rs) */}
          <div className="mt-3 flex items-center justify-between border-t border-black/[0.08] pt-2.5 dark:border-white/10">
            <div className="flex items-center gap-2">
              <span className="flex h-6 w-6 items-center justify-center rounded-full bg-gradient-to-br from-[#38bdf8] to-[#2563eb] text-[10px] font-bold text-white shadow-sm">
                N
              </span>
              <span className="text-[11.5px] font-semibold">18190</span>
            </div>
            <div className="flex items-center gap-1 text-zinc-600 dark:text-zinc-300">
              <span className="flex h-7 w-7 items-center justify-center rounded-[10px] hover:bg-black/[0.06] dark:hover:bg-white/10">
                <Folder className="h-3.5 w-3.5" />
              </span>
              <span className="flex h-7 w-7 items-center justify-center rounded-[10px] hover:bg-black/[0.06] dark:hover:bg-white/10">
                <LayoutGrid className="h-3.5 w-3.5" />
              </span>
              <span className="flex h-7 w-7 items-center justify-center rounded-[10px] hover:bg-black/[0.06] dark:hover:bg-white/10">
                <Settings className="h-3.5 w-3.5" />
              </span>
              <span className="flex h-7 w-7 items-center justify-center rounded-[10px] hover:bg-black/[0.06] dark:hover:bg-white/10">
                <Power className="h-3.5 w-3.5" />
              </span>
            </div>
          </div>
        </div>
      ) : null}

      {/* Bottom Real Physical Liquid Glass Floating Dock */}
      <div className="relative z-30 mt-auto flex justify-center px-3 pb-3.5">
        <div className="nano-glass-dock relative flex h-[66px] origin-bottom scale-[0.82] items-end rounded-[22px] px-3 pb-[5px] sm:scale-100">
          {/* Main App Slots (Zone 1 & 2) */}
          <div className="flex items-end" style={{ gap: `${ICON_GAP_PX}px` }}>
            {DOCK_MAIN.map((item, idx) => {
              const { scale, lift, extraMargin } = getSlotFisheye(idx);
              const isFocused = hoveredDockSlot === idx;
              const label = isZh ? item.labelZh : item.labelEn;

              return (
                <div
                  key={item.id}
                  data-demo-id={`dock-${item.id}`}
                  style={{
                    marginLeft: `${extraMargin.toFixed(2)}px`,
                    marginRight: `${extraMargin.toFixed(2)}px`,
                  }}
                  className="relative flex flex-col items-center"
                >
                  {/* Floating Liquid Glass Tooltip Pill above focused icon */}
                  {isFocused ? (
                    <div
                      style={{
                        transform: `translateY(${(-lift - 42).toFixed(1)}px)`,
                      }}
                      className="nano-glass-panel pointer-events-none absolute left-1/2 top-0 z-40 -translate-x-1/2 whitespace-nowrap rounded-full px-2.5 py-[3px] text-[11px] font-semibold text-zinc-900 shadow-lg dark:text-zinc-50"
                    >
                      {label}
                    </div>
                  ) : null}

                  {/* Magnified & Lifted Icon Squircle (clean icon, no extra outer box) */}
                  <div
                    style={{
                      transform: `translateY(${(-lift).toFixed(2)}px) scale(${scale.toFixed(4)})`,
                    }}
                    className="relative z-10 origin-bottom drop-shadow-[0_6px_12px_rgba(8,24,54,0.28)]"
                  >
                    <RealAppIcon id={item.id} size={BASE_ICON_PX} />
                  </div>

                  {/* Analytic Running Dot fixed on flat pill baseline (fisheye.rs:341) */}
                  <span
                    className={`mt-[4px] h-[4px] w-[4px] rounded-full transition-opacity ${
                      item.running
                        ? "bg-zinc-900/82 opacity-100 dark:bg-white/92"
                        : "opacity-0"
                    }`}
                  />
                </div>
              );
            })}
          </div>

          {/* 1px Vertical Zone Divider (dock_sections/layout_metrics.rs:460) */}
          <span
            aria-hidden
            className="mx-[8px] mb-[13px] h-[32px] w-px shrink-0 bg-black/20 dark:bg-white/25"
          />

          {/* Trailing Utility Slots (Zone 3: Downloads Stack + Recycle Bin) */}
          <div className="flex items-end" style={{ gap: `${ICON_GAP_PX}px` }}>
            {DOCK_TRAILING.map((item, tIdx) => {
              const slotIdx = DOCK_MAIN_COUNT + tIdx;
              const { scale, lift, extraMargin } = getSlotFisheye(slotIdx);
              const isFocused = hoveredDockSlot === slotIdx;
              const label = isZh ? item.labelZh : item.labelEn;

              return (
                <div
                  key={item.id}
                  data-demo-id={`dock-${item.id}`}
                  style={{
                    marginLeft: `${extraMargin.toFixed(2)}px`,
                    marginRight: `${extraMargin.toFixed(2)}px`,
                  }}
                  className="relative flex flex-col items-center"
                >
                  {isFocused && !showDownloadsStack ? (
                    <div
                      style={{
                        transform: `translateY(${(-lift - 42).toFixed(1)}px)`,
                      }}
                      className="nano-glass-panel pointer-events-none absolute left-1/2 top-0 z-40 -translate-x-1/2 whitespace-nowrap rounded-full px-2.5 py-[3px] text-[11px] font-semibold text-zinc-900 shadow-lg dark:text-zinc-50"
                    >
                      {label}
                    </div>
                  ) : null}

                  <div
                    style={{
                      transform: `translateY(${(-lift).toFixed(2)}px) scale(${scale.toFixed(4)})`,
                    }}
                    className="relative z-10 origin-bottom drop-shadow-[0_6px_12px_rgba(8,24,54,0.26)]"
                  >
                    <RealAppIcon id={item.id} size={BASE_ICON_PX} />
                  </div>

                  {/* Baseline spacer matching app running dots */}
                  <span className="mt-[4px] h-[4px] w-[4px] opacity-0" />
                </div>
              );
            })}
          </div>
        </div>
      </div>

      <DemoCursor
        x={cursor.x}
        y={cursor.y}
        xPx={cursor.xPx}
        yPx={cursor.yPx}
        visible={cursor.visible}
        clicking={cursor.clicking}
        clickKey={cursor.clickKey}
      />
    </DesktopStageShell>
  );
}
