"use client";

import {
  Archive,
  ArrowUpDown,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CircleArrowDown,
  CircleEllipsis,
  Columns3,
  Copy,
  FileCode2,
  FileText,
  Film,
  FolderInput,
  Home,
  Image as ImageIcon,
  LayoutGrid,
  List,
  Monitor,
  MoreVertical,
  Music,
  Package,
  PencilLine,
  Plus,
  RefreshCw,
  Scissors,
  Search,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useId, useRef } from "react";
import {
  DemoCursor,
  DesktopStageShell,
  useAnchoredCursor,
  useDemoTimeline,
  type AnchoredCursorStep,
  type DemoProps,
} from "@/components/hero-demos/NanoDemoShell";
import { RealAppIcon, type RealIconId } from "@/components/hero-demos/RealAppIcons";

const TOTAL_MS = 16500;

const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1 (0–3.5s): Hover & select NanoDock folder in 18190 -> double-click to open
  { at: 0, target: "file-row-NanoDock", offsetX: -48, clickAt: 1050 },
  { at: 1550, target: "file-row-NanoDock", offsetX: -44, clickAt: 1850 },
  // Act 2 (3.5–7.5s): Grab CHANGELOG.md -> smooth drag into left Drop Shelf
  { at: 3400, target: "file-row-CHANGELOG.md", offsetX: -42, clickAt: 4100 },
  { at: 4450, target: "drop-shelf-zone", offsetY: 6, clickAt: 5950 },
  // Act 3 (7.5–11.5s): Click Grid View toggle -> inspect macOS icon grid -> switch back to List View
  { at: 7400, target: "files-view-grid", clickAt: 8100 },
  { at: 10250, target: "files-view-list", clickAt: 10950 },
  // Act 4 (11.5–16.5s): Click images tab -> Drop Shelf persists -> trigger pack to NanoArchive
  { at: 11600, target: "files-tab-images", clickAt: 12300 },
  { at: 13200, target: "shelf-pack-btn", clickAt: 14150 },
  { at: 15400, target: "shelf-pack-btn", offsetX: 16, offsetY: -6 },
];

type FileKind = "folder" | "code" | "image" | "doc" | "app";
type DirKey = "18190" | "NanoDock" | "images";

type FileEntry = {
  name: string;
  date: string;
  size: string;
  kind: FileKind;
  kindZh: string;
  kindEn: string;
  thumbTint?: string;
};

const DIR_ENTRIES: Record<DirKey, readonly FileEntry[]> = {
  "18190": [
    { name: ".cargo", date: "2026/12/18 09:10", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "Desktop", date: "2026/12/18 07:19", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: ".codex", date: "2026/12/18 06:56", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "Downloads", date: "2026/12/17 16:40", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "NanoDock", date: "2026/12/17 15:20", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "Pictures", date: "2026/12/16 18:18", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: ".claude", date: "2026/12/16 03:16", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: ".idlerc", date: "2026/12/15 10:15", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: ".cursor", date: "2026/12/09 07:10", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "orca", date: "2026/12/08 14:42", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
  ],
  NanoDock: [
    { name: "rune-mac-shell", date: "2026/12/21 20:30", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "website", date: "2026/12/22 08:50", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "src", date: "2026/12/21 19:14", size: "--", kind: "folder", kindZh: "文件夹", kindEn: "Folder" },
    { name: "CHANGELOG.md", date: "2026/12/21 18:05", size: "48 KB", kind: "code", kindZh: "Markdown", kindEn: "Markdown" },
    { name: "README.zh-CN.md", date: "2026/12/21 18:02", size: "28 KB", kind: "doc", kindZh: "Markdown", kindEn: "Markdown" },
    { name: "Cargo.toml", date: "2026/12/20 22:15", size: "4.2 KB", kind: "code", kindZh: "TOML 配置", kindEn: "TOML File" },
    { name: "vendor-rune-perf.patch", date: "2026/12/19 14:22", size: "55 KB", kind: "code", kindZh: "补丁文件", kindEn: "Patch File" },
    { name: "NanoDock-v0.2.6.exe", date: "2026/12/21 20:10", size: "16.8 MB", kind: "app", kindZh: "应用程序", kindEn: "Application" },
  ],
  images: [
    {
      name: "NanoShot_20261218_171332.png",
      date: "2026/12/18 17:13",
      size: "210 KB",
      kind: "image",
      kindZh: "PNG 图像",
      kindEn: "PNG Image",
      thumbTint: "from-sky-400 via-blue-500 to-indigo-500",
    },
    {
      name: "all.png",
      date: "2026/12/18 17:23",
      size: "1.84 MB",
      kind: "image",
      kindZh: "PNG 图像",
      kindEn: "PNG Image",
      thumbTint: "from-cyan-400 via-sky-500 to-blue-600",
    },
    {
      name: "wallpaper-light.jpg",
      date: "2026/12/17 11:08",
      size: "940 KB",
      kind: "image",
      kindZh: "JPEG 图像",
      kindEn: "JPEG Image",
      thumbTint: "from-sky-300 via-blue-400 to-cyan-500",
    },
    {
      name: "wallpaper-dark.jpg",
      date: "2026/12/17 11:09",
      size: "860 KB",
      kind: "image",
      kindZh: "JPEG 图像",
      kindEn: "JPEG Image",
      thumbTint: "from-slate-700 via-blue-900 to-indigo-950",
    },
    {
      name: "dock-liquid-glass.png",
      date: "2026/12/16 14:32",
      size: "412 KB",
      kind: "image",
      kindZh: "PNG 图像",
      kindEn: "PNG Image",
      thumbTint: "from-teal-300 via-sky-400 to-indigo-500",
    },
    {
      name: "nanofiles-shelf.png",
      date: "2026/12/15 16:20",
      size: "276 KB",
      kind: "image",
      kindZh: "PNG 图像",
      kindEn: "PNG Image",
      thumbTint: "from-rose-400 via-fuchsia-500 to-indigo-500",
    },
    {
      name: "nanoarchive-ui.png",
      date: "2026/12/15 19:45",
      size: "328 KB",
      kind: "image",
      kindZh: "PNG 图像",
      kindEn: "PNG Image",
      thumbTint: "from-amber-400 via-orange-500 to-rose-500",
    },
  ],
};

const QUICK_ACCESS = ["Downloads", "dist", "release", "NanoDock", "Desktop"] as const;

const DOCK_STRIP_ICONS: readonly { id: RealIconId; running?: boolean }[] = [
  { id: "launchpad" },
  { id: "nanofiles", running: true },
  { id: "edge", running: true },
  { id: "vscode", running: true },
  { id: "terminal" },
  { id: "nanosearch" },
  { id: "nanomonitor" },
  { id: "nanoshot" },
  { id: "nanoarchive" },
  { id: "settings" },
];

/** Crisp SF-Symbol-inspired sky-blue outline folder matching NanoShot_20261218_171332.png */
function SkyFolderIcon({
  size = 15,
  selected = false,
  muted = false,
}: {
  size?: number;
  selected?: boolean;
  muted?: boolean;
}) {
  const stroke = selected ? "#FFFFFF" : muted ? "#71717A" : "#1C92F4";
  const fill = selected
    ? "rgba(255,255,255,0.22)"
    : muted
      ? "rgba(113,113,122,0.08)"
      : "rgba(28,146,244,0.16)";
  return (
    <svg width={size} height={size} viewBox="0 0 18 18" fill="none" aria-hidden className="shrink-0">
      <path
        d="M2.2 4.8C2.2 3.9 2.9 3.2 3.8 3.2H7.0L8.4 4.7H14.2C15.1 4.7 15.8 5.4 15.8 6.3V13.2C15.8 14.1 15.1 14.8 14.2 14.8H3.8C2.9 14.8 2.2 14.1 2.2 13.2V4.8Z"
        fill={fill}
        stroke={stroke}
        strokeWidth="1.45"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** Rich macOS-style shaded folder tile for Grid View */
function GridFolderArtwork() {
  const uid = useId().replace(/:/g, "");
  return (
    <svg width="52" height="44" viewBox="0 0 64 54" fill="none" aria-hidden className="drop-shadow-[0_4px_8px_rgba(0,122,255,0.22)]">
      <defs>
        <linearGradient id={`nf-gf-b-${uid}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#60C5FF" />
          <stop offset="100%" stopColor="#1C92F4" />
        </linearGradient>
        <linearGradient id={`nf-gf-f-${uid}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#7AD3FF" />
          <stop offset="45%" stopColor="#2DA5FA" />
          <stop offset="100%" stopColor="#0C7CE8" />
        </linearGradient>
      </defs>
      <path
        d="M4 11C4 7.7 6.7 5 10 5H23.5L28.5 10.5H54C57.3 10.5 60 13.2 60 16.5V43C60 46.3 57.3 49 54 49H10C6.7 49 4 46.3 4 43V11Z"
        fill={`url(#nf-gf-b-${uid})`}
      />
      <rect x="4" y="14.5" width="56" height="35" rx="6.5" fill={`url(#nf-gf-f-${uid})`} />
      <rect x="5" y="15.5" width="54" height="1.2" rx="0.6" fill="rgba(255,255,255,0.52)" />
    </svg>
  );
}

/** Crisp Paste clipboard icon matching command_bar.rs ICON_PASTE */
function PasteIcon({ className }: { className?: string }) {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden className={className}>
      <rect x="3.2" y="3.6" width="9.6" height="10.2" rx="1.6" stroke="currentColor" strokeWidth="1.35" />
      <rect x="5.6" y="2.0" width="4.8" height="2.6" rx="1.0" stroke="currentColor" strokeWidth="1.3" />
      <path d="M5.6 8.2h4.8M5.6 10.8h3.4" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
    </svg>
  );
}

function EntryIcon({
  kind,
  selected = false,
  size = 15,
}: {
  kind: FileKind;
  selected?: boolean;
  size?: number;
}) {
  if (kind === "folder") {
    return <SkyFolderIcon size={size} selected={selected} />;
  }
  if (kind === "image") {
    return (
      <ImageIcon
        style={{ width: size, height: size }}
        className={`shrink-0 ${selected ? "text-white" : "text-[#E11D48]"}`}
      />
    );
  }
  if (kind === "code") {
    return (
      <FileCode2
        style={{ width: size, height: size }}
        className={`shrink-0 ${selected ? "text-white" : "text-[#0D9488]"}`}
      />
    );
  }
  if (kind === "app") {
    return (
      <Package
        style={{ width: size, height: size }}
        className={`shrink-0 ${selected ? "text-white" : "text-[#2563EB]"}`}
      />
    );
  }
  return (
    <FileText
      style={{ width: size, height: size }}
      className={`shrink-0 ${selected ? "text-white" : "text-[#475569] dark:text-slate-300"}`}
    />
  );
}

export function FilesDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // State machine aligned 1:1 with the 16.5s 4-act choreography
  const activeTab: "images" | "primary" = elapsed >= 12300 ? "images" : "primary";
  const primaryDir: "18190" | "NanoDock" = elapsed >= 2150 ? "NanoDock" : "18190";
  const activeDir: DirKey = activeTab === "images" ? "images" : primaryDir;

  const viewMode: "list" | "grid" =
    elapsed >= 8100 && elapsed < 10950 ? "grid" : "list";

  const isDragging = elapsed >= 4350 && elapsed < 5950;
  const shelfDragHover = elapsed >= 4850 && elapsed < 5950;
  const shelfHasChangelog = elapsed >= 5950;

  const packTriggered = elapsed >= 14150;
  const packDone = elapsed >= 14850;

  const selectedName: string | null =
    activeDir === "18190"
      ? elapsed >= 1050
        ? "NanoDock"
        : null
      : activeDir === "NanoDock"
        ? elapsed >= 4100
          ? "CHANGELOG.md"
          : "rune-mac-shell"
        : "NanoShot_20261218_171332.png";

  const hasSelection = selectedName !== null;
  const entries = DIR_ENTRIES[activeDir];
  const totalCount = activeDir === "18190" ? 179 : activeDir === "NanoDock" ? 24 : 14;

  const shelfItems: readonly { name: string; shortName: string; kind: FileKind }[] =
    shelfHasChangelog
      ? [
          {
            name: "NanoShot_20261218_171332.png",
            shortName: "NanoShot_20261218_...",
            kind: "image",
          },
          {
            name: "CHANGELOG.md",
            shortName: "CHANGELOG.md",
            kind: "code",
          },
        ]
      : [
          {
            name: "NanoShot_20261218_171332.png",
            shortName: "NanoShot_20261218_...",
            kind: "image",
          },
        ];

  const breadcrumbs: readonly string[] =
    activeDir === "18190"
      ? ["C:", "Users", "18190"]
      : activeDir === "NanoDock"
        ? ["C:", "Users", "18190", "NanoDock"]
        : ["C:", "NanoDock", "src", "images"];

  const bookmarks = [
    { id: "desktop", label: isZh ? "桌面" : "Desktop", Icon: Monitor },
    { id: "downloads", label: isZh ? "下载" : "Downloads", Icon: CircleArrowDown },
    { id: "docs", label: isZh ? "文稿" : "Documents", Icon: FileText },
    { id: "pics", label: isZh ? "图片" : "Pictures", Icon: ImageIcon },
    { id: "music", label: isZh ? "音乐" : "Music", Icon: Music },
    { id: "videos", label: isZh ? "视频" : "Videos", Icon: Film },
    { id: "home", label: isZh ? "个人主目录" : "Home Folder", Icon: Home },
  ] as const;

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoFiles"
      fpsText={isDragging ? "120 fps" : packTriggered && !packDone ? "60 fps" : "静止 0 fps"}
      cpuText={isDragging ? "CPU 2.4%" : "CPU 1.2%"}
      locale={locale}
    >
      {/* Floating NanoFiles Window over 16:10 Windows 11 desktop */}
      <div className="flex min-h-0 flex-1 items-center justify-center px-3 pt-2.5 pb-1.5 sm:px-5 sm:pt-3.5">
        <div className="relative flex h-full max-h-[552px] w-full max-w-[1030px] overflow-hidden rounded-[18px] border border-black/[0.12] bg-[#f2f4f8] text-zinc-900 shadow-[0_28px_68px_-14px_rgba(6,24,58,0.42),0_2px_8px_rgba(6,24,58,0.14)] dark:border-white/15 dark:bg-[#1c1d24] dark:text-zinc-100">
          {/* LEFT FLOATING INSET SIDEBAR CARD (matching NanoShot_20261218_171332.png 1:1) */}
          <aside className="m-2 mr-1.5 flex w-[176px] shrink-0 flex-col rounded-[16px] bg-white px-2 py-1.5 shadow-[0_4px_16px_rgba(15,23,42,0.06),0_1px_2px_rgba(15,23,42,0.04)] ring-1 ring-black/[0.06] dark:bg-[#23252f] dark:ring-white/10 sm:w-[196px]">
            {/* Top Recessed Drop Shelf Card */}
            <div
              data-demo-id="drop-shelf-zone"
              className={`relative rounded-[12px] border p-1.5 transition-all duration-200 ${
                shelfDragHover
                  ? "border-[#007AFF] bg-[#007AFF]/12 ring-2 ring-[#007AFF]/25"
                  : packDone
                    ? "border-emerald-500/45 bg-emerald-500/[0.06]"
                    : "border-black/[0.09] bg-[#f8f9fc]/85 dark:border-white/11 dark:bg-white/[0.05]"
              }`}
            >
              <div className="mb-0.5 flex items-center justify-between px-0.5">
                <span
                  className={`text-[10px] font-medium tracking-tight ${
                    shelfDragHover
                      ? "text-[#007AFF]"
                      : "text-zinc-400 dark:text-zinc-500"
                  }`}
                >
                  {shelfDragHover
                    ? isZh
                      ? "松开以放入暂存架"
                      : "Drop to stage"
                    : isZh
                      ? "暂存架"
                      : "Drop Shelf"}
                </span>
                <span
                  className={`inline-flex h-[15px] min-w-[17px] items-center justify-center rounded-full px-1.5 font-micro text-[9.5px] font-semibold tabular-nums transition-all ${
                    shelfHasChangelog
                      ? "bg-[#007AFF] text-white shadow-sm"
                      : "bg-[#007AFF]/12 text-[#007AFF]"
                  }`}
                >
                  {shelfItems.length}
                </span>
              </div>

              <div className="space-y-0.5">
                {shelfItems.map((item) => (
                  <div
                    key={item.name}
                    className="nano-pop-in flex items-center gap-1.5 rounded-[7px] px-1.5 py-[3px] text-[11px] font-medium text-zinc-800 transition-colors hover:bg-black/[0.05] dark:text-zinc-100"
                  >
                    <EntryIcon kind={item.kind} size={13} />
                    <span className="min-w-0 flex-1 truncate">{item.shortName}</span>
                  </div>
                ))}
              </div>

              {/* Ecosystem Quick Action Pill: One-Click Pack to NanoArchive */}
              {shelfHasChangelog ? (
                <button
                  type="button"
                  data-demo-id="shelf-pack-btn"
                  className={`nano-pop-in mt-1 flex w-full items-center justify-center gap-1 rounded-[7px] px-2 py-[3.5px] text-[10px] font-semibold transition-all ${
                    packDone
                      ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300"
                      : packTriggered
                        ? "bg-[#007AFF] text-white shadow-sm"
                        : cursor.hoveredId === "shelf-pack-btn"
                          ? "bg-[#007AFF] text-white shadow-sm"
                          : "bg-[#007AFF]/12 text-[#007AFF] dark:bg-[#0A84FF]/22 dark:text-sky-300"
                  }`}
                >
                  {packDone ? (
                    <>
                      <Check className="h-3 w-3 shrink-0" />
                      <span className="truncate">
                        {isZh ? "已打包至 NanoArchive" : "Packed to NanoArchive"}
                      </span>
                    </>
                  ) : (
                    <>
                      <Archive className="h-3 w-3 shrink-0" />
                      <span className="truncate">
                        {isZh ? "一键打包至 NanoArchive" : "Pack to NanoArchive"}
                      </span>
                    </>
                  )}
                </button>
              ) : (
                <div className="h-[16px]" aria-hidden />
              )}
            </div>

            {/* Sidebar Navigation List */}
            <div className="mt-1.5 flex min-h-0 flex-1 flex-col overflow-hidden text-[11.5px] leading-tight">
              {/* Home Folder */}
              <div className="flex items-center gap-2 rounded-[7px] px-2 py-[3px] font-medium text-zinc-800 dark:text-zinc-200">
                <Home className="h-3.5 w-3.5 shrink-0 text-[#1C92F4]" />
                <span className="truncate">{isZh ? "主文件夹" : "Home"}</span>
              </div>

              {/* Quick Access */}
              <p className="mt-1.5 px-2 pb-0.5 text-[10px] font-medium text-zinc-400 dark:text-zinc-500">
                {isZh ? "快速访问" : "Quick Access"}
              </p>
              <div className="space-y-[1px]">
                {QUICK_ACCESS.map((item) => {
                  const active = activeDir === "NanoDock" && item === "NanoDock";
                  return (
                    <div
                      key={item}
                      className={`flex items-center gap-2 rounded-[7px] px-2 py-[2.5px] font-medium transition-colors ${
                        active
                          ? "bg-black/[0.065] text-zinc-950 dark:bg-white/12 dark:text-white"
                          : "text-zinc-700 dark:text-zinc-300"
                      }`}
                    >
                      <SkyFolderIcon size={13.5} />
                      <span className="truncate">{item}</span>
                    </div>
                  );
                })}
              </div>

              {/* Bookmarks */}
              <p className="mt-1.5 px-2 pb-0.5 text-[10px] font-medium text-zinc-400 dark:text-zinc-500">
                {isZh ? "书签" : "Bookmarks"}
              </p>
              <div className="space-y-[1px]">
                {bookmarks.map(({ id, label, Icon }) => {
                  const isHomeActive = id === "home" && activeDir === "18190";
                  const isPicsActive = id === "pics" && activeDir === "images";
                  const active = isHomeActive || isPicsActive;
                  return (
                    <div
                      key={id}
                      className={`flex items-center gap-2 rounded-[7px] px-2 py-[2.5px] font-medium transition-colors ${
                        active
                          ? "bg-black/[0.065] text-zinc-950 shadow-[inset_0_0.5px_0_rgba(255,255,255,0.7)] dark:bg-white/12 dark:text-white"
                          : "text-zinc-700 dark:text-zinc-300"
                      }`}
                    >
                      <Icon className="h-3.5 w-3.5 shrink-0 text-[#1C92F4]" />
                      <span className="truncate">{label}</span>
                    </div>
                  );
                })}
              </div>
            </div>

            {/* Bottom Collapse & More Footer (matching sidebar.rs build_sidebar_footer) */}
            <div className="mt-1 flex items-center justify-between border-t border-black/[0.07] px-1 pt-1 text-zinc-500 dark:border-white/10 dark:text-zinc-400">
              <span className="flex h-5 w-5 items-center justify-center rounded-[6px]">
                <ChevronLeft className="h-3.5 w-3.5" />
              </span>
              <span className="flex h-5 w-5 items-center justify-center rounded-[6px]">
                <CircleEllipsis className="h-3.5 w-3.5" />
              </span>
            </div>
          </aside>

          {/* RIGHT MAIN WORKSPACE COLUMN */}
          <div className="flex min-w-0 flex-1 flex-col bg-white dark:bg-[#1c1d22]">
            {/* ROW 1: Top Tab Bar + Native Windows 11 Controls Capsule (tab_bar.rs + win_controls.rs) */}
            <div className="flex h-[36px] shrink-0 items-center justify-between border-b border-black/[0.07] bg-[#f2f4f8] px-2.5 dark:border-white/10 dark:bg-[#1e1f26]">
              <div className="flex min-w-0 items-center gap-1">
                {/* Tab 1: images */}
                <div
                  data-demo-id="files-tab-images"
                  className={`flex h-[26px] w-[142px] items-center gap-1.5 rounded-[7px] px-2.5 text-[12px] transition-all sm:w-[168px] ${
                    activeTab === "images"
                      ? "bg-white font-semibold text-zinc-900 shadow-[0_1px_2px_rgba(15,23,42,0.08)] dark:bg-white/12 dark:text-white"
                      : cursor.hoveredId === "files-tab-images"
                        ? "bg-black/[0.05] text-zinc-700 dark:bg-white/[0.06] dark:text-zinc-200"
                        : "font-normal text-zinc-500 dark:text-zinc-400"
                  }`}
                >
                  <SkyFolderIcon size={13} muted={activeTab !== "images"} />
                  <span className="min-w-0 flex-1 truncate">images</span>
                  <X className="h-3 w-3 shrink-0 opacity-45" />
                </div>

                {/* Tab 2: 18190 -> updates live to NanoDock in Act 1 */}
                <div
                  data-demo-id="files-tab-primary"
                  className={`flex h-[26px] w-[148px] items-center gap-1.5 rounded-[7px] px-2.5 text-[12px] transition-all sm:w-[178px] ${
                    activeTab === "primary"
                      ? "bg-white font-semibold text-zinc-900 shadow-[0_1px_2px_rgba(15,23,42,0.08)] dark:bg-white/12 dark:text-white"
                      : "font-normal text-zinc-500 dark:text-zinc-400"
                  }`}
                >
                  <SkyFolderIcon size={13} muted={activeTab !== "primary"} />
                  <span className="min-w-0 flex-1 truncate">{primaryDir}</span>
                  <X className="h-3 w-3 shrink-0 opacity-45" />
                </div>

                {/* New Tab "+" Button */}
                <span className="ml-0.5 flex h-6 w-6 items-center justify-center rounded-[6px] text-zinc-500 dark:text-zinc-400">
                  <Plus className="h-3.5 w-3.5" />
                </span>
              </div>

              {/* Native Windows 11 Controls in Soft Rounded Pill Capsule (win_controls.rs) */}
              <div className="flex h-[26px] items-center rounded-full border border-black/[0.13] bg-white px-1 text-zinc-700 shadow-[0_1px_2px_rgba(0,0,0,0.04)] dark:border-white/[0.16] dark:bg-white/[0.08] dark:text-zinc-200">
                <span className="flex h-5 w-6 items-center justify-center">
                  <svg width="9.5" height="9.5" viewBox="0 0 10 10" fill="none" aria-hidden>
                    <path d="M1 5h8" stroke="currentColor" strokeWidth="1.05" strokeLinecap="round" />
                  </svg>
                </span>
                <span className="h-3 w-px bg-black/[0.09] dark:bg-white/15" />
                <span className="flex h-5 w-6 items-center justify-center">
                  <svg width="9" height="9" viewBox="0 0 10 10" fill="none" aria-hidden>
                    <rect x="1.2" y="1.2" width="7.6" height="7.6" rx="1.1" stroke="currentColor" strokeWidth="1.05" />
                  </svg>
                </span>
                <span className="h-3 w-px bg-black/[0.09] dark:bg-white/15" />
                <span className="flex h-5 w-6 items-center justify-center">
                  <svg width="9" height="9" viewBox="0 0 10 10" fill="none" aria-hidden>
                    <path d="M1.5 1.5L8.5 8.5M8.5 1.5L1.5 8.5" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round" />
                  </svg>
                </span>
              </div>
            </div>

            {/* ROW 2: Path Navigation Bar + View Switcher Capsule (toolbar.rs) */}
            <div className="flex h-[42px] shrink-0 items-center gap-2 border-b border-black/[0.07] px-3 dark:border-white/10">
              {/* Back / Forward / Up Pill */}
              <div className="flex h-[28px] shrink-0 items-center rounded-full border border-black/[0.13] bg-white px-1 text-zinc-700 shadow-[0_1px_2px_rgba(0,0,0,0.03)] dark:border-white/[0.16] dark:bg-white/[0.08] dark:text-zinc-200">
                <span
                  className={`flex h-6 w-6 items-center justify-center rounded-full ${
                    activeDir === "18190" ? "text-zinc-700 dark:text-zinc-200" : "text-zinc-900 dark:text-white"
                  }`}
                >
                  <ChevronLeft className="h-3.5 w-3.5" />
                </span>
                <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/15" />
                <span className="flex h-6 w-6 items-center justify-center rounded-full opacity-35">
                  <ChevronRight className="h-3.5 w-3.5" />
                </span>
                <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/15" />
                <span className="flex h-6 w-6 items-center justify-center rounded-full">
                  <ChevronUp className="h-3.5 w-3.5" />
                </span>
              </div>

              {/* Rounded Breadcrumb Path Bar */}
              <div className="flex h-[29px] min-w-0 flex-1 items-center gap-1 rounded-[8px] border border-black/[0.08] bg-black/[0.042] px-2.5 text-[12px] dark:border-white/[0.11] dark:bg-white/[0.07]">
                <SkyFolderIcon size={14} />
                <div className="ml-0.5 flex min-w-0 items-center gap-1 overflow-hidden">
                  {breadcrumbs.map((segment, idx) => {
                    const isLast = idx === breadcrumbs.length - 1;
                    return (
                      <span key={`${segment}-${idx}`} className="flex min-w-0 items-center gap-1">
                        {idx > 0 ? (
                          <ChevronRight className="h-3 w-3 shrink-0 text-zinc-400" />
                        ) : null}
                        <span
                          className={`truncate ${
                            isLast
                              ? "font-semibold text-zinc-900 dark:text-white"
                              : "text-zinc-500 dark:text-zinc-400"
                          }`}
                        >
                          {segment}
                        </span>
                      </span>
                    );
                  })}
                </div>
              </div>

              {/* Right View Switcher Pill + Overflow ⋮ */}
              <div className="flex shrink-0 items-center gap-1.5">
                <div className="flex h-[28px] items-center gap-0.5 rounded-full border border-black/[0.13] bg-white p-[2px] shadow-[0_1px_2px_rgba(0,0,0,0.03)] dark:border-white/[0.16] dark:bg-white/[0.08]">
                  <span
                    data-demo-id="files-view-grid"
                    className={`flex h-[22px] w-[24px] items-center justify-center rounded-full transition-colors ${
                      viewMode === "grid"
                        ? "bg-[#007AFF]/14 text-[#007AFF] dark:bg-[#0A84FF]/25 dark:text-sky-300"
                        : cursor.hoveredId === "files-view-grid"
                          ? "bg-black/[0.06] text-zinc-800 dark:bg-white/10 dark:text-zinc-100"
                          : "text-zinc-600 dark:text-zinc-300"
                    }`}
                  >
                    <LayoutGrid className="h-3.5 w-3.5" />
                  </span>
                  <span
                    data-demo-id="files-view-list"
                    className={`flex h-[22px] w-[24px] items-center justify-center rounded-full transition-colors ${
                      viewMode === "list"
                        ? "bg-[#007AFF]/14 text-[#007AFF] dark:bg-[#0A84FF]/25 dark:text-sky-300"
                        : cursor.hoveredId === "files-view-list"
                          ? "bg-black/[0.06] text-zinc-800 dark:bg-white/10 dark:text-zinc-100"
                          : "text-zinc-600 dark:text-zinc-300"
                    }`}
                  >
                    <List className="h-3.5 w-3.5" />
                  </span>
                  <span className="flex h-[22px] w-[24px] items-center justify-center rounded-full text-zinc-600 dark:text-zinc-300">
                    <Columns3 className="h-3.5 w-3.5" />
                  </span>
                </div>

                <span className="flex h-[28px] w-[28px] items-center justify-center rounded-full border border-black/[0.13] bg-white text-zinc-600 shadow-[0_1px_2px_rgba(0,0,0,0.03)] dark:border-white/[0.16] dark:bg-white/[0.08] dark:text-zinc-300">
                  <MoreVertical className="h-3.5 w-3.5" />
                </span>
              </div>
            </div>

            {/* ROW 3: Second-Row Action Command Bar (command_bar.rs + all.png) */}
            <div className="flex h-[36px] shrink-0 items-center justify-between gap-2 border-b border-black/[0.07] bg-[#fafbfd] px-3 text-[11.5px] dark:border-white/10 dark:bg-[#1e1f26]">
              <div className="flex min-w-0 items-center gap-1 overflow-hidden">
                {/* Light-blue primary "+ 新建 ▾" pill */}
                <span className="inline-flex h-[24px] shrink-0 items-center gap-1 rounded-[7px] bg-[#007AFF]/12 px-2.5 font-semibold text-[#007AFF] dark:bg-[#0A84FF]/22 dark:text-sky-300">
                  <Plus className="h-3 w-3" />
                  <span>{isZh ? "新建" : "New"}</span>
                  <ChevronDown className="h-2.5 w-2.5 opacity-80" />
                </span>

                <span className="mx-1 h-3.5 w-px shrink-0 bg-black/[0.09] dark:bg-white/12" />

                {/* Cut / Copy / Paste */}
                <span
                  className={`inline-flex shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 transition-opacity ${
                    hasSelection ? "text-zinc-800 dark:text-zinc-200" : "text-zinc-500 opacity-[0.38]"
                  }`}
                >
                  <Scissors className="h-3 w-3" />
                  <span className="hidden md:inline">{isZh ? "剪切" : "Cut"}</span>
                </span>
                <span
                  className={`inline-flex shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 transition-opacity ${
                    hasSelection ? "text-zinc-800 dark:text-zinc-200" : "text-zinc-500 opacity-[0.38]"
                  }`}
                >
                  <Copy className="h-3 w-3" />
                  <span className="hidden md:inline">{isZh ? "复制" : "Copy"}</span>
                </span>
                <span className="inline-flex shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 font-medium text-zinc-800 dark:text-zinc-200">
                  <PasteIcon />
                  <span className="hidden md:inline">{isZh ? "粘贴" : "Paste"}</span>
                </span>

                <span className="mx-1 hidden h-3.5 w-px shrink-0 bg-black/[0.09] dark:bg-white/12 sm:inline-block" />

                {/* Rename / Move / Delete */}
                <span
                  className={`hidden shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 transition-opacity sm:inline-flex ${
                    hasSelection ? "text-zinc-800 dark:text-zinc-200" : "text-zinc-500 opacity-[0.38]"
                  }`}
                >
                  <PencilLine className="h-3 w-3" />
                  <span className="hidden lg:inline">{isZh ? "重命名" : "Rename"}</span>
                </span>
                <span
                  className={`hidden shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 transition-opacity lg:inline-flex ${
                    hasSelection ? "text-zinc-800 dark:text-zinc-200" : "text-zinc-500 opacity-[0.38]"
                  }`}
                >
                  <FolderInput className="h-3 w-3" />
                  <span>{isZh ? "移动" : "Move"}</span>
                </span>
                <span
                  className={`hidden shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 transition-opacity sm:inline-flex ${
                    hasSelection ? "text-zinc-800 dark:text-zinc-200" : "text-zinc-500 opacity-[0.38]"
                  }`}
                >
                  <Trash2 className="h-3 w-3" />
                  <span className="hidden lg:inline">{isZh ? "删除" : "Delete"}</span>
                </span>

                <span className="mx-1 h-3.5 w-px shrink-0 bg-black/[0.09] dark:bg-white/12" />

                {/* Sort Dropdown */}
                <span className="inline-flex shrink-0 items-center gap-1 rounded-[6px] px-1.5 py-1 font-medium text-zinc-800 dark:text-zinc-200">
                  <ArrowUpDown className="h-3 w-3" />
                  <span>{isZh ? "排序" : "Sort"}</span>
                  <ChevronDown className="h-2.5 w-2.5 opacity-70" />
                </span>
              </div>

              {/* Right Cluster: 179 项 + 文件传输 pill + Search icon */}
              <div className="flex shrink-0 items-center gap-2 text-[11px] tabular-nums">
                <span className="text-zinc-400 dark:text-zinc-500">
                  {totalCount} {isZh ? "项" : "items"}
                </span>
                <span className="hidden h-[21px] items-center gap-1 rounded-full bg-[#007AFF]/12 px-2 font-semibold text-[#007AFF] dark:bg-[#0A84FF]/22 dark:text-sky-300 sm:inline-flex">
                  <RefreshCw className={`h-2.5 w-2.5 ${packTriggered && !packDone ? "animate-spin" : ""}`} />
                  <span>{isZh ? "文件传输" : "Transfers"}</span>
                </span>
                <span className="flex h-6 w-6 items-center justify-center rounded-[6px] text-zinc-500 dark:text-zinc-400">
                  <Search className="h-3.5 w-3.5" />
                </span>
              </div>
            </div>

            {/* MAIN FILE CONTENT: List View vs macOS Icon Grid View */}
            {viewMode === "list" ? (
              <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
                {/* Sticky 26px Column Header matching list_header.rs & NanoShot_20261218_171332.png */}
                <div className="flex h-[27px] shrink-0 items-center border-b border-black/[0.07] bg-[#fafbfd] px-2.5 text-[11px] text-zinc-500 dark:border-white/10 dark:bg-[#202128] dark:text-zinc-400">
                  <div className="min-w-0 flex-1 px-2 font-medium">
                    {isZh ? "名称" : "Name"}
                  </div>
                  <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/10" />
                  <div className="flex w-[124px] shrink-0 items-center justify-between px-2.5 font-semibold text-zinc-900 dark:text-zinc-100 sm:w-[138px]">
                    <span>{isZh ? "修改日期" : "Date Modified"}</span>
                    <ChevronDown className="h-3 w-3 text-zinc-500" />
                  </div>
                  <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/10" />
                  <div className="w-[62px] shrink-0 px-2 text-right font-medium sm:w-[70px]">
                    {isZh ? "大小" : "Size"}
                  </div>
                  <span className="hidden h-3.5 w-px bg-black/[0.09] dark:bg-white/10 sm:inline-block" />
                  <div className="hidden w-[78px] shrink-0 px-2.5 font-medium sm:block">
                    {isZh ? "种类" : "Kind"}
                  </div>
                </div>

                {/* Alternating-row File Table with r=8px zebra pills & disclosure chevrons */}
                <div className="flex-1 overflow-hidden px-2 py-1">
                  {entries.map((entry, idx) => {
                    const isSelected = entry.name === selectedName;
                    const isEvenZebra = idx % 2 === 1;
                    const isDragSource = isDragging && entry.name === "CHANGELOG.md";
                    const isHovered = cursor.hoveredId === `file-row-${entry.name}`;

                    return (
                      <div
                        key={entry.name}
                        data-demo-id={`file-row-${entry.name}`}
                        className={`flex h-[27px] items-center rounded-[8px] px-1.5 text-[12px] transition-colors ${
                          isDragSource ? "opacity-50" : "opacity-100"
                        } ${
                          isSelected
                            ? "bg-[#007AFF] text-white shadow-[0_1px_3px_rgba(0,122,255,0.28)]"
                            : isHovered
                              ? "bg-black/[0.06] text-zinc-900 dark:bg-white/[0.08] dark:text-zinc-100"
                              : isEvenZebra
                                ? "bg-black/[0.032] text-zinc-900 dark:bg-white/[0.04] dark:text-zinc-100"
                                : "text-zinc-900 dark:text-zinc-100"
                        }`}
                      >
                        {/* Name Column with disclosure chevron '>' + icon */}
                        <div className="flex min-w-0 flex-1 items-center gap-1.5 pr-2">
                          <span className="flex w-3.5 shrink-0 items-center justify-center">
                            {entry.kind === "folder" ? (
                              <ChevronRight
                                className={`h-3 w-3 ${
                                  isSelected ? "text-white/85" : "text-zinc-400"
                                }`}
                              />
                            ) : null}
                          </span>
                          <EntryIcon kind={entry.kind} selected={isSelected} size={15} />
                          <span
                            className={`truncate ${
                              entry.kind === "folder" ? "font-medium" : "font-normal"
                            }`}
                          >
                            {entry.name}
                          </span>
                        </div>

                        {/* Date Modified */}
                        <div
                          className={`w-[124px] shrink-0 px-2.5 text-[11.5px] tabular-nums sm:w-[138px] ${
                            isSelected ? "text-white/88" : "text-zinc-500 dark:text-zinc-400"
                          }`}
                        >
                          {entry.date}
                        </div>

                        {/* Size */}
                        <div
                          className={`w-[62px] shrink-0 px-2 text-right text-[11.5px] tabular-nums sm:w-[70px] ${
                            isSelected ? "text-white/88" : "text-zinc-500 dark:text-zinc-400"
                          }`}
                        >
                          {entry.size}
                        </div>

                        {/* Kind */}
                        <div
                          className={`hidden w-[78px] shrink-0 truncate px-2.5 text-[11.5px] sm:block ${
                            isSelected ? "text-white/88" : "text-zinc-500 dark:text-zinc-400"
                          }`}
                        >
                          {isZh ? entry.kindZh : entry.kindEn}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            ) : (
              /* macOS Finder Icon Grid View (Act 3, matching content_grid.rs) */
              <div className="nano-pop-in grid flex-1 grid-cols-3 content-start gap-2.5 overflow-hidden p-3.5 sm:grid-cols-4">
                {entries.map((entry) => {
                  const isSelected = entry.name === selectedName;
                  return (
                    <div
                      key={entry.name}
                      className="flex flex-col items-center gap-1.5 rounded-[12px] p-2 transition-all"
                    >
                      {/* 60x60 Rounded Thumbnail Well */}
                      <div
                        className={`flex h-[60px] w-[60px] items-center justify-center rounded-[12px] transition-all ${
                          isSelected
                            ? "bg-[#007AFF]/12 ring-2 ring-[#007AFF]"
                            : entry.kind !== "folder"
                              ? "bg-black/[0.03] dark:bg-white/[0.05]"
                              : ""
                        }`}
                      >
                        {entry.kind === "folder" ? (
                          <GridFolderArtwork />
                        ) : entry.kind === "image" ? (
                          <div
                            className={`flex h-[48px] w-[48px] items-end justify-end rounded-[8px] bg-gradient-to-br p-1 shadow-sm ${
                              entry.thumbTint ?? "from-sky-400 to-blue-600"
                            }`}
                          >
                            <span className="rounded bg-black/45 px-1 text-[8px] font-semibold text-white">
                              PNG
                            </span>
                          </div>
                        ) : entry.kind === "app" ? (
                          <RealAppIcon id="nanodock" size={44} />
                        ) : (
                          <div className="flex h-[50px] w-[40px] flex-col justify-between rounded-[7px] border border-black/[0.1] bg-white p-1.5 shadow-sm dark:border-white/15 dark:bg-zinc-800">
                            <div className="space-y-1">
                              <span className="block h-1 w-4/5 rounded-full bg-teal-500/70" />
                              <span className="block h-1 w-full rounded-full bg-zinc-300 dark:bg-zinc-600" />
                              <span className="block h-1 w-3/4 rounded-full bg-zinc-300 dark:bg-zinc-600" />
                              <span className="block h-1 w-5/6 rounded-full bg-zinc-200 dark:bg-zinc-700" />
                            </div>
                            <span className="font-micro text-[7.5px] font-bold uppercase text-teal-600 dark:text-teal-400">
                              {entry.name.split(".").pop()?.slice(0, 4) ?? "TXT"}
                            </span>
                          </div>
                        )}
                      </div>

                      {/* Centered Label Pill (solid #007AFF on selected) */}
                      <span
                        className={`max-w-full truncate rounded-[5px] px-1.5 py-[1.5px] text-[11px] font-medium ${
                          isSelected
                            ? "bg-[#007AFF] text-white"
                            : "text-zinc-800 dark:text-zinc-200"
                        }`}
                      >
                        {entry.name}
                      </span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* Floating NanoArchive Ecosystem Integration HUD Pill (Act 4) */}
          {packTriggered ? (
            <div className="nano-pop-in absolute bottom-3.5 left-[212px] z-30 flex items-center gap-2.5 rounded-[14px] border border-black/[0.12] bg-white px-3 py-2 shadow-[0_16px_40px_-8px_rgba(8,28,68,0.34)] dark:border-white/15 dark:bg-[#252730]">
              <RealAppIcon id="nanoarchive" size={28} />
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-zinc-900 dark:text-white">
                  <span>
                    {packDone
                      ? isZh
                        ? "已由 NanoArchive 完成打包"
                        : "Packed with NanoArchive"
                      : isZh
                        ? "正在打包暂存架 2 项…"
                        : "Packing 2 Drop Shelf items…"}
                  </span>
                  {packDone ? (
                    <span className="inline-flex h-4 w-4 items-center justify-center rounded-full bg-emerald-500 text-white">
                      <Check className="h-2.5 w-2.5" />
                    </span>
                  ) : (
                    <Sparkles className="h-3 w-3 text-[#007AFF]" />
                  )}
                </div>
                <p className="font-micro text-[10.5px] text-zinc-500 dark:text-zinc-300">
                  {packDone
                    ? "NanoShelf_20261222.zip · 258 KB → 114 KB (-56%)"
                    : "NanoShot_20261218_171332.png + CHANGELOG.md"}
                </p>
              </div>
            </div>
          ) : null}
        </div>
      </div>

      {/* Subtle Bottom Liquid Glass Dock (real Windows 11 desktop framing) */}
      <div className="relative z-20 flex shrink-0 justify-center px-3 pb-2">
        <div className="nano-glass-dock flex h-[44px] items-center gap-1.5 rounded-[16px] px-2.5">
          {DOCK_STRIP_ICONS.map((item) => (
            <div key={item.id} className="relative flex flex-col items-center">
              <div className="drop-shadow-[0_4px_8px_rgba(8,24,54,0.28)]">
                <RealAppIcon id={item.id} size={28} />
              </div>
              {item.running ? (
                <span className="mt-[2px] h-[3px] w-[3px] rounded-full bg-zinc-900/80 dark:bg-white/90" />
              ) : (
                <span className="mt-[2px] h-[3px] w-[3px] opacity-0" />
              )}
            </div>
          ))}
          <span className="mx-0.5 h-5 w-px bg-black/15 dark:bg-white/25" />
          <div className="hidden items-center gap-1.5 sm:flex">
            <RealAppIcon id="downloads" size={26} />
            <RealAppIcon id="trash" size={26} />
          </div>
        </div>
      </div>

      {/* Choreographed Desktop Pointer with Translucent Drag-Ghost Pill (drag.rs) */}
      <DemoCursor
        x={cursor.x}
        y={cursor.y}
        xPx={cursor.xPx}
        yPx={cursor.yPx}
        visible={cursor.visible}
        clicking={cursor.clicking}
        clickKey={cursor.clickKey}
        dragGhost={
          isDragging ? (
            <div className="inline-flex h-[30px] items-center gap-1.5 rounded-full border border-[#007AFF]/45 bg-white/88 px-2.5 text-[11.5px] font-medium text-zinc-900 shadow-[0_10px_24px_rgba(0,122,255,0.24)] backdrop-blur-md dark:border-[#409CFF]/55 dark:bg-[#24262e]/90 dark:text-white">
              <FileCode2 className="h-3.5 w-3.5 text-[#0D9488]" />
              <span>CHANGELOG.md</span>
              <span className="inline-flex h-[16px] min-w-[16px] items-center justify-center rounded-full bg-[#007AFF] px-1 font-micro text-[9.5px] font-bold text-white">
                1
              </span>
            </div>
          ) : null
        }
      />
    </DesktopStageShell>
  );
}
