"use client";

import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  Download,
  Eye,
  FileText,
  Folder,
  Globe,
  Home,
  KeyRound,
  PanelLeft,
  Plus,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Trash2,
  X,
  Zap,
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

const TOTAL_MS = 16000;

/**
 * 16s choreographed timeline matching NanoArchive-2.png (Hub) -> NanoArchive.png (Explorer):
 * - Act 1 (0–3.5s): Authentic Hub workbench -> click gemini-cookie-copy.zip -> open Explorer tab
 * - Act 2 (3.5–7.0s): Click encoding pill 自动(UTF-8) -> open popover -> select auto-detect
 * - Act 3 (7.0–10.5s): Click search -> auto-type "popup" -> live filter 3 matches -> clear filter
 * - Act 4 (10.5–16.0s): Click shield verify (Zip Slip + CRC32 pass) -> click Smart Extract -> subfolder extraction completes
 */
const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1: Hub workbench -> click gemini-cookie-copy.zip card
  { at: 0, fallbackX: 56, fallbackY: 36 },
  { at: 950, target: "arc-recent-card", clickAt: 2000 },
  // Act 2: Encoding selector dropdown -> select Auto-Detect
  { at: 3500, target: "arc-enc-btn", clickAt: 4200 },
  { at: 5050, target: "arc-enc-auto", clickAt: 6050 },
  // Act 3: Search box -> type "popup" -> click clear button
  { at: 7000, target: "arc-search", clickAt: 7500 },
  { at: 9250, target: "arc-search-clear", clickAt: 9850 },
  // Act 4: Integrity shield verify -> blue Smart Extract split pill
  { at: 10500, target: "arc-verify-btn", clickAt: 11150 },
  { at: 12350, target: "arc-extract-btn", clickAt: 13000 },
  { at: 14750, fallbackX: 66, fallbackY: 74 },
];

type ArchiveEntry = {
  readonly name: string;
  readonly orig: string;
  readonly packed: string;
  readonly ratio: number;
  readonly date: string;
  readonly kind: "code" | "doc";
};

const ENTRIES: readonly ArchiveEntry[] = [
  { name: "cookie-selection.js", orig: "1.2 KB", packed: "529 B", ratio: 59, date: "2026/11/25", kind: "code" },
  { name: "manifest.json", orig: "579 B", packed: "372 B", ratio: 36, date: "2026/11/28", kind: "code" },
  { name: "popup.css", orig: "4.9 KB", packed: "1.6 KB", ratio: 67, date: "2026/11/28", kind: "code" },
  { name: "popup.html", orig: "2.6 KB", packed: "1.2 KB", ratio: 55, date: "2026/11/28", kind: "code" },
  { name: "popup.js", orig: "7.2 KB", packed: "2.7 KB", ratio: 63, date: "2026/11/28", kind: "code" },
  { name: "README.md", orig: "2.3 KB", packed: "1.3 KB", ratio: 42, date: "2026/11/28", kind: "doc" },
];

const CODEPAGE_OPTIONS = [
  { id: "utf8", label: "UTF-8" },
  { id: "gbk", label: "GBK (简体中文)" },
  { id: "big5", label: "Big5 (繁體中文)" },
  { id: "sjis", label: "Shift-JIS (日本語)" },
  { id: "euckr", label: "EUC-KR (한국어)" },
  { id: "win1252", label: "Windows-1252" },
] as const;

/** Exact MacIcon::ARCHIVE_BOX outline glyph matching NanoArchive.png & NanoArchive-2.png */
function ArchiveBoxGlyph({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 18 18"
      fill="none"
      className={className}
      aria-hidden
    >
      <rect
        x="2"
        y="2.75"
        width="14"
        height="3.2"
        rx="1.1"
        stroke="currentColor"
        strokeWidth="1.45"
      />
      <path
        d="M3.2 6V13.75C3.2 14.58 3.87 15.25 4.7 15.25H13.3C14.13 15.25 14.8 14.58 14.8 13.75V6"
        stroke="currentColor"
        strokeWidth="1.45"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M7.2 9.4H10.8"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
      />
    </svg>
  );
}

/** Exact MacIcon::TERMINAL (`>_` inside rounded square) matching NanoArchive.png */
function CodeTerminalGlyph({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 18 18"
      fill="none"
      className={className}
      aria-hidden
    >
      <rect
        x="2"
        y="2.75"
        width="14"
        height="12.5"
        rx="2.6"
        stroke="currentColor"
        strokeWidth="1.45"
      />
      <path
        d="M5.4 6.9L7.9 9.1L5.4 11.3"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M9.6 11.3H12.6"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
      />
    </svg>
  );
}

/** Exact MacIcon::ARCHIVE_COMPRESS glyph for Hub secondary CTA matching NanoArchive-2.png */
function CompressDocGlyph({ className = "h-3.5 w-3.5" }: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="none" className={className} aria-hidden>
      <rect
        x="2.2"
        y="2.2"
        width="11.6"
        height="11.6"
        rx="2.2"
        stroke="currentColor"
        strokeWidth="1.35"
      />
      <path
        d="M5.2 6H10.8M5.2 8.6H10.8M5.2 11.1H8.4"
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinecap="round"
      />
    </svg>
  );
}

/** Native Windows 11 caption controls (`− □ ×`) matching NanoArchive.png & NanoArchive-2.png */
function WinCaptionControls() {
  return (
    <div className="ml-1 flex h-full shrink-0 items-center text-zinc-700/85 dark:text-zinc-300/85">
      <span className="inline-flex h-full w-[34px] items-center justify-center sm:w-[38px]">
        <svg viewBox="0 0 10 10" className="h-[10px] w-[10px]" aria-hidden>
          <path d="M1 5H9" stroke="currentColor" strokeWidth="1.05" />
        </svg>
      </span>
      <span className="inline-flex h-full w-[34px] items-center justify-center sm:w-[38px]">
        <svg viewBox="0 0 10 10" className="h-[9.5px] w-[9.5px]" fill="none" aria-hidden>
          <rect x="1.25" y="1.25" width="7.5" height="7.5" rx="1.1" stroke="currentColor" strokeWidth="1.05" />
        </svg>
      </span>
      <span className="inline-flex h-full w-[34px] items-center justify-center sm:w-[38px]">
        <svg viewBox="0 0 10 10" className="h-[10px] w-[10px]" aria-hidden>
          <path d="M1.6 1.6L8.4 8.4M8.4 1.6L1.6 8.4" stroke="currentColor" strokeWidth="1.08" strokeLinecap="round" />
        </svg>
      </span>
    </div>
  );
}

function HighlightedEntryName({ name, query }: { name: string; query: string }) {
  const needle = query.trim().toLowerCase();
  if (!needle) return <>{name}</>;
  const idx = name.toLowerCase().indexOf(needle);
  if (idx < 0) return <>{name}</>;
  const before = name.slice(0, idx);
  const match = name.slice(idx, idx + needle.length);
  const after = name.slice(idx + needle.length);
  return (
    <>
      {before}
      <span className="rounded-[3px] bg-[#007AFF]/[0.15] px-[2px] font-semibold text-[#007AFF] dark:bg-[#0A84FF]/25 dark:text-sky-300">
        {match}
      </span>
      {after}
    </>
  );
}

export function ArchiveDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Act 1 -> Act 2..4 window mode transition
  const mode: "hub" | "explorer" = elapsed < 2220 ? "hub" : "explorer";

  // Act 2: Codepage popover menu state
  const codepageOpen = elapsed >= 4250 && elapsed < 6320;
  const codepageConfirmed = elapsed >= 6320 && elapsed < 7100;

  // Act 3: Search filter typing & clear
  const searchFocused = elapsed >= 7520 && elapsed < 10020;
  const query =
    elapsed >= 7650 && elapsed < 10020
      ? sliceTyped("popup", 7650, 7, elapsed)
      : "";

  // Act 4: Integrity verification + Smart Extract progress
  const verified = elapsed >= 11200 && elapsed < 13050;
  const extracting = elapsed >= 13050;
  const rawExtractT = extracting ? Math.min(1, (elapsed - 13050) / 1450) : 0;
  // Smooth ease-out curve for crisp extraction progress
  const easedExtractT = 1 - Math.pow(1 - rawExtractT, 2.2);
  const extractPct = extracting ? Math.min(100, Math.round(easedExtractT * 100)) : 0;
  const extractDone = extracting && extractPct >= 100;
  const activeExtractIdx = Math.min(
    ENTRIES.length - 1,
    Math.floor(easedExtractT * ENTRIES.length),
  );
  const currentExtractFile = ENTRIES[activeExtractIdx].name;

  const filtered = ENTRIES.filter((entry) =>
    entry.name.toLowerCase().includes(query.trim().toLowerCase()),
  );

  const hubNavItems = [
    { id: "workspace", label: isZh ? "工作台" : "Workspace", icon: Home, active: true, badge: null },
    { id: "recents", label: isZh ? "最近打开" : "Recents", icon: Clock, active: false, badge: null },
    { id: "queue", label: isZh ? "任务队列" : "Task Queue", icon: Zap, active: false, badge: null },
    { id: "convert", label: isZh ? "格式转换" : "Convert", icon: RefreshCw, active: false, badge: null },
    { id: "vault", label: isZh ? "密码本" : "Password Vault", icon: KeyRound, active: false, badge: null },
    { id: "assoc", label: isZh ? "系统格式关联" : "Associations", icon: ShieldCheck, active: false, badge: "12" },
  ] as const;

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoArchive"
      fpsText={extracting && !extractDone ? "120 fps" : "静止 0 fps"}
      cpuText={extracting && !extractDone ? "CPU 3.4%" : "CPU 0.8%"}
      locale={locale}
    >
      <div className="flex flex-1 items-center justify-center p-3.5 sm:p-5">
        {/* 1:1 Floating NanoArchive Window */}
        <div className="relative flex h-full max-h-[548px] w-full max-w-[928px] overflow-hidden rounded-[16px] border border-black/[0.12] bg-white text-zinc-900 shadow-[0_28px_72px_-14px_rgba(8,24,56,0.4),0_2px_10px_rgba(8,24,56,0.12)] dark:border-white/[0.14] dark:bg-[#16181f] dark:text-zinc-100">
          {mode === "hub" ? (
            /* ==================== ACT 1: HUB WORKBENCH (NanoArchive-2.png) ==================== */
            <div className="flex h-full w-full">
              {/* Full-height Floating Glass Left Sidebar (symmetrical margins) */}
              <aside className="hidden w-[192px] shrink-0 p-2 sm:flex">
                <div className="flex h-full w-full flex-col gap-0.5 rounded-[13px] border border-black/[0.06] bg-[#f8f9fc] px-2 py-2.5 shadow-[0_4px_14px_-6px_rgba(15,23,42,0.12),0_1px_2px_rgba(15,23,42,0.05)] dark:border-white/[0.08] dark:bg-[#1e212b]">
                  {hubNavItems.map((item) => {
                    const IconComp = item.icon;
                    return (
                      <div
                        key={item.id}
                        className={`flex h-[32px] items-center gap-2.5 rounded-[8px] px-2.5 text-[12.5px] ${
                          item.active
                            ? "bg-black/[0.065] font-semibold text-zinc-900 dark:bg-white/[0.10] dark:text-zinc-50"
                            : item.id === "recents"
                              ? "bg-black/[0.025] font-medium text-zinc-700 dark:bg-white/[0.03] dark:text-zinc-300"
                              : "font-medium text-zinc-700 dark:text-zinc-300"
                        }`}
                      >
                        <IconComp className="h-[14px] w-[14px] shrink-0 text-[#007AFF] dark:text-[#0A84FF]" />
                        <span className="truncate">{item.label}</span>
                        {item.badge ? (
                          <span className="ml-auto text-[11px] font-medium text-zinc-400 tabular-nums dark:text-zinc-500">
                            {item.badge}
                          </span>
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              </aside>

              {/* Hub Right Pane */}
              <div className="flex min-w-0 flex-1 flex-col bg-white dark:bg-[#16181f]">
                {/* 36pt Minimal Hub Titlebar */}
                <div className="flex h-[36px] shrink-0 items-center justify-end gap-1.5 pl-3">
                  <div className="inline-flex h-[24px] items-center gap-1.5 rounded-full bg-black/[0.055] px-2.5 text-[11.5px] font-medium text-zinc-800 dark:bg-white/[0.09] dark:text-zinc-200">
                    <Plus className="h-3 w-3 text-zinc-500 dark:text-zinc-400" />
                    <span>{isZh ? "新建压缩包" : "New Archive"}</span>
                  </div>
                  <div className="inline-flex h-[24px] items-center gap-1.5 rounded-full bg-black/[0.055] px-2.5 text-[11.5px] font-medium text-zinc-800 tabular-nums dark:bg-white/[0.09] dark:text-zinc-200">
                    <Zap className="h-3 w-3 text-zinc-500 dark:text-zinc-400" />
                    <span>{isZh ? "任务 (0)" : "Tasks (0)"}</span>
                  </div>
                  <span className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px] text-zinc-500 dark:text-zinc-400">
                    <Settings className="h-[14px] w-[14px]" />
                  </span>
                  <WinCaptionControls />
                </div>

                {/* Hub Scrollable Workspace Content */}
                <div className="flex flex-1 flex-col gap-5 px-5 pt-2.5 pb-5">
                  {/* Drop Zone Hero Card matching NanoArchive-2.png */}
                  <div className="flex flex-col items-center justify-center gap-2 rounded-[14px] border border-black/[0.08] bg-white px-5 py-7 text-center dark:border-white/[0.09] dark:bg-white/[0.025]">
                    <div className="mb-0.5 flex h-[42px] w-[42px] items-center justify-center rounded-[11px] bg-[#007AFF]/[0.12] text-[#007AFF] dark:bg-[#0A84FF]/[0.20] dark:text-[#409CFF]">
                      <ArchiveBoxGlyph className="h-[20px] w-[20px]" />
                    </div>
                    <div className="text-[14.5px] font-semibold tracking-tight text-zinc-900 dark:text-zinc-50">
                      {isZh
                        ? "拖放文件到此处打包，或拖放压缩包打开"
                        : "Drop files to compress, or drop archives to inspect"}
                    </div>
                    <div className="text-[11.5px] text-zinc-500 dark:text-zinc-400">
                      {isZh
                        ? "支持 ZIP · 7z · RAR · TAR.ZST · TAR.XZ · TAR.GZ · 分卷自动识别"
                        : "ZIP · 7z · RAR · TAR.ZST · TAR.XZ · TAR.GZ · Auto Multi-Volume"}
                    </div>
                    <div className="mt-2 flex items-center gap-2.5">
                      <span className="inline-flex h-[29px] items-center gap-1.5 rounded-[7px] bg-[#007AFF] px-3.5 text-[12px] font-medium text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.22)]">
                        <Folder className="h-3.5 w-3.5" />
                        <span>{isZh ? "打开压缩包" : "Open Archive"}</span>
                      </span>
                      <span className="inline-flex h-[29px] items-center gap-1.5 rounded-[7px] bg-black/[0.075] px-3.5 text-[12px] font-medium text-zinc-800 dark:bg-white/[0.10] dark:text-zinc-100">
                        <CompressDocGlyph className="h-3.5 w-3.5 text-zinc-600 dark:text-zinc-300" />
                        <span>{isZh ? "新建压缩包" : "New Archive"}</span>
                      </span>
                    </div>
                  </div>

                  {/* Recent Archives Section matching NanoArchive-2.png */}
                  <div className="flex flex-col gap-2.5">
                    <div className="flex items-center justify-between">
                      <span className="text-[13.5px] font-semibold text-zinc-900 dark:text-zinc-100">
                        {isZh ? "最近打开" : "Recent Archives"}
                      </span>
                      <span className="text-[12px] font-medium text-[#007AFF] dark:text-[#409CFF]">
                        {isZh ? "清除历史" : "Clear History"}
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                      <div
                        data-demo-id="arc-recent-card"
                        className={`flex items-center gap-2.5 rounded-[12px] border px-3 py-2.5 transition-all duration-150 ${
                          cursor.hoveredId === "arc-recent-card"
                            ? "border-[#007AFF]/40 bg-[#007AFF]/[0.05] shadow-sm dark:border-[#0A84FF]/45 dark:bg-[#0A84FF]/[0.10]"
                            : "border-black/[0.08] bg-white dark:border-white/[0.09] dark:bg-white/[0.025]"
                        } ${
                          cursor.clicking && cursor.hoveredId === "arc-recent-card"
                            ? "scale-[0.985]"
                            : ""
                        }`}
                      >
                        <div className="flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded-[9px] bg-[#007AFF]/[0.12] text-[#007AFF] dark:bg-[#0A84FF]/[0.20] dark:text-[#409CFF]">
                          <ArchiveBoxGlyph className="h-[17px] w-[17px]" />
                        </div>
                        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-[12.5px] font-semibold text-zinc-900 dark:text-zinc-100">
                              gemini-cookie-copy.zip
                            </span>
                            <span className="inline-flex h-[16px] shrink-0 items-center rounded-full bg-[#007AFF]/[0.13] px-1.5 text-[10px] font-semibold text-[#007AFF] dark:bg-[#0A84FF]/[0.24] dark:text-sky-300">
                              ZIP
                            </span>
                          </div>
                          <span className="truncate text-[11px] text-zinc-500 tabular-nums dark:text-zinc-400">
                            8.3 KB · 59.1% · UTF-8
                          </span>
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          ) : (
            /* ==================== ACTS 2–4: EXPLORER TAB VIEW (NanoArchive.png) ==================== */
            <div className="flex h-full w-full flex-col bg-white dark:bg-[#16181f]">
              {/* 36pt Multi-Tab Top Bar matching NanoArchive.png */}
              <div className="flex h-[36px] shrink-0 items-center justify-between border-b border-black/[0.08] bg-white pl-3 dark:border-white/[0.09] dark:bg-[#16181f]">
                {/* Left: Home button + Active Tab Pill */}
                <div className="flex min-w-0 items-center gap-1">
                  <span className="inline-flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-[7px] text-zinc-500 dark:text-zinc-400">
                    <Home className="h-[13.5px] w-[13.5px]" />
                  </span>
                  <div className="inline-flex h-[26px] max-w-[232px] items-center gap-1.5 rounded-[7px] bg-white px-2 text-[12px] font-semibold text-zinc-900 dark:bg-[#222530] dark:text-zinc-50">
                    <ArchiveBoxGlyph className="h-[13px] w-[13px] shrink-0 text-[#007AFF] dark:text-[#409CFF]" />
                    <span className="truncate">gemini-cookie-copy.zip</span>
                    <span className="inline-flex h-[17px] shrink-0 items-center rounded-full bg-[#007AFF]/[0.13] px-1.5 text-[10px] font-semibold text-[#007AFF] dark:bg-[#0A84FF]/[0.24] dark:text-sky-300">
                      ZIP
                    </span>
                    <span className="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full text-zinc-400">
                      <X className="h-2.5 w-2.5" />
                    </span>
                  </div>
                </div>

                {/* Right: + | ⚡ | Sidebar Toggle | ⚙ | Windows 11 Controls */}
                <div className="flex h-full shrink-0 items-center">
                  <div className="flex items-center gap-1 pr-1 text-zinc-500 dark:text-zinc-400">
                    <span className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px]">
                      <Plus className="h-[14px] w-[14px]" />
                    </span>
                    <span className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px]">
                      <Zap className="h-[13.5px] w-[13.5px]" />
                    </span>
                    <span className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px]">
                      <PanelLeft className="h-[13.5px] w-[13.5px]" />
                    </span>
                    <span className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px]">
                      <Settings className="h-[13.5px] w-[13.5px]" />
                    </span>
                  </div>
                  <WinCaptionControls />
                </div>
              </div>

              {/* 46pt Primary Explorer Action Toolbar matching NanoArchive.png */}
              <div className="relative z-20 flex h-[46px] shrink-0 items-center justify-between gap-2 border-b border-black/[0.08] bg-[#fafbfd]/90 px-3 dark:border-white/[0.09] dark:bg-[#1a1d26]/90">
                {/* Left Actions: Vibrant Blue Split-Pill + 4-Button Pill Group */}
                <div className="flex items-center gap-2">
                  {/* Split-Pill Button: 智能解压 | ▾ */}
                  <div
                    className={`inline-flex h-[30px] items-center overflow-hidden rounded-full bg-[#007AFF] text-white shadow-[0_1px_2px_rgba(0,122,255,0.28)] transition-transform duration-150 ${
                      cursor.clicking && cursor.hoveredId === "arc-extract-btn"
                        ? "scale-[0.96]"
                        : ""
                    }`}
                  >
                    <span
                      data-demo-id="arc-extract-btn"
                      className={`inline-flex h-full items-center gap-1.5 pl-3 pr-2.5 text-[12px] font-semibold transition-colors ${
                        cursor.hoveredId === "arc-extract-btn" ? "bg-white/15" : ""
                      }`}
                    >
                      <Download className="h-[13px] w-[13px]" />
                      <span>{isZh ? "智能解压" : "Smart Extract"}</span>
                    </span>
                    <span className="h-4 w-px bg-white/30" />
                    <span className="inline-flex h-full w-[25px] items-center justify-center">
                      <ChevronDown className="h-3 w-3" />
                    </span>
                  </div>

                  {/* Pill Button Group: + | 🗑 | 🛡 | 👁 */}
                  <div className="inline-flex h-[28px] items-center divide-x divide-black/[0.09] overflow-hidden rounded-full border border-black/[0.13] bg-white text-zinc-700 dark:divide-white/[0.12] dark:border-white/[0.16] dark:bg-white/[0.08] dark:text-zinc-200">
                    <span className="inline-flex h-full w-[34px] items-center justify-center">
                      <Plus className="h-[13.5px] w-[13.5px]" />
                    </span>
                    <span className="inline-flex h-full w-[34px] items-center justify-center opacity-30">
                      <Trash2 className="h-[13px] w-[13px]" />
                    </span>
                    <span
                      data-demo-id="arc-verify-btn"
                      className={`inline-flex h-full w-[34px] items-center justify-center transition-colors ${
                        verified
                          ? "bg-emerald-500/[0.14] text-emerald-600 dark:bg-emerald-500/25 dark:text-emerald-400"
                          : cursor.hoveredId === "arc-verify-btn"
                            ? "bg-black/[0.05] dark:bg-white/[0.10]"
                            : ""
                      }`}
                    >
                      <ShieldCheck className="h-[13.5px] w-[13.5px]" />
                    </span>
                    <span className="inline-flex h-full w-[34px] items-center justify-center opacity-30">
                      <Eye className="h-[13.5px] w-[13.5px]" />
                    </span>
                  </div>
                </div>

                {/* Right Controls: Encoding Selector Pill + Rounded Search Input */}
                <div className="flex items-center gap-2">
                  {/* Encoding Selector Pill + Popover */}
                  <div className="relative">
                    <span
                      data-demo-id="arc-enc-btn"
                      className={`inline-flex h-[28px] items-center gap-1.5 rounded-full border px-2.5 text-[12px] font-medium transition-colors ${
                        codepageOpen
                          ? "border-[#007AFF]/50 bg-[#007AFF]/[0.12] text-zinc-900 dark:text-white"
                          : codepageConfirmed
                            ? "border-emerald-500/40 bg-emerald-500/[0.08] text-zinc-900 dark:text-zinc-50"
                            : cursor.hoveredId === "arc-enc-btn"
                              ? "border-black/[0.12] bg-black/[0.07] text-zinc-900 dark:border-white/[0.16] dark:bg-white/[0.12] dark:text-white"
                              : "border-black/[0.08] bg-black/[0.045] text-zinc-800 dark:border-white/[0.12] dark:bg-white/[0.07] dark:text-zinc-100"
                      }`}
                    >
                      <Globe className="h-[13px] w-[13px] text-[#007AFF] dark:text-[#409CFF]" />
                      <span>{isZh ? "自动(UTF-8)" : "Auto(UTF-8)"}</span>
                      <ChevronDown className="h-[10px] w-[10px] text-zinc-400" />
                    </span>

                    {/* Act 2 Realistic Codepage Popover Menu */}
                    {codepageOpen ? (
                      <div className="nano-pop-in absolute right-0 top-[34px] z-40 w-[256px] rounded-[12px] border border-black/[0.12] bg-white p-1.5 text-[12px] shadow-[0_18px_42px_-10px_rgba(15,23,42,0.32),0_2px_8px_rgba(15,23,42,0.08)] dark:border-white/[0.14] dark:bg-[#222531]">
                        <div
                          data-demo-id="arc-enc-auto"
                          className={`flex items-center gap-2 rounded-[7px] px-2 py-1.5 font-medium transition-colors ${
                            cursor.hoveredId === "arc-enc-auto"
                              ? "bg-[#007AFF] text-white"
                              : "bg-[#007AFF]/[0.09] text-zinc-900 dark:bg-[#0A84FF]/[0.18] dark:text-zinc-50"
                          }`}
                        >
                          <Check
                            className={`h-3.5 w-3.5 shrink-0 ${
                              cursor.hoveredId === "arc-enc-auto"
                                ? "text-white"
                                : "text-[#007AFF] dark:text-[#409CFF]"
                            }`}
                          />
                          <span className="truncate">
                            {isZh
                              ? "自动侦测 (UTF-8 / GBK / Shift-JIS)"
                              : "Auto-Detect (UTF-8 / GBK / Shift-JIS)"}
                          </span>
                        </div>
                        <div className="my-1 h-px bg-black/[0.07] dark:bg-white/[0.09]" />
                        {CODEPAGE_OPTIONS.map((opt) => (
                          <div
                            key={opt.id}
                            className="flex items-center gap-2 rounded-[6px] px-2 py-1 text-zinc-600 dark:text-zinc-300"
                          >
                            <span className="h-3.5 w-3.5 shrink-0" />
                            <span>{opt.label}</span>
                          </div>
                        ))}
                        <div className="mt-1 flex items-center gap-1.5 rounded-[7px] bg-black/[0.035] px-2 py-1 text-[10.5px] text-zinc-500 dark:bg-white/[0.05] dark:text-zinc-400">
                          <ShieldCheck className="h-3 w-3 shrink-0 text-emerald-500" />
                          <span>
                            {isZh
                              ? "智能识别编码，杜绝跨平台中文乱码"
                              : "Auto-detects CJK encodings to prevent mojibake"}
                          </span>
                        </div>
                      </div>
                    ) : null}
                  </div>

                  {/* Rounded Search Input */}
                  <div
                    data-demo-id="arc-search"
                    className={`flex h-[28px] w-[162px] items-center gap-1.5 rounded-full border px-2.5 text-[12px] transition-colors sm:w-[196px] ${
                      searchFocused
                        ? "border-[#007AFF]/55 bg-white ring-2 ring-[#007AFF]/15 dark:border-[#0A84FF]/60 dark:bg-[#1f222d]"
                        : "border-black/[0.08] bg-black/[0.055] dark:border-white/[0.10] dark:bg-white/[0.07]"
                    }`}
                  >
                    <Search className="h-[12.5px] w-[12.5px] shrink-0 text-zinc-400" />
                    <span className="min-w-0 flex-1 truncate">
                      {query ? (
                        <span className="text-zinc-900 dark:text-zinc-50">
                          {query}
                          <span className="ml-[1px] inline-block h-[13px] w-[1.5px] animate-pulse bg-[#007AFF] align-middle" />
                        </span>
                      ) : (
                        <span className="text-zinc-400">
                          {isZh ? "搜索包内文件..." : "Filter archive entries..."}
                        </span>
                      )}
                    </span>
                    {query ? (
                      <span
                        data-demo-id="arc-search-clear"
                        className={`inline-flex h-[15px] w-[15px] shrink-0 items-center justify-center rounded-full text-white transition-colors ${
                          cursor.hoveredId === "arc-search-clear"
                            ? "bg-zinc-600 dark:bg-zinc-300 dark:text-zinc-900"
                            : "bg-zinc-400/80 dark:bg-zinc-500"
                        }`}
                      >
                        <X className="h-2.5 w-2.5" />
                      </span>
                    ) : null}
                  </div>
                </div>
              </div>

              {/* Explorer Table Region */}
              <div className="flex min-h-0 flex-1 flex-col bg-white dark:bg-[#16181f]">
                {/* 28pt Sticky Sortable Header matching NanoArchive.png */}
                <div className="flex h-[28px] shrink-0 items-center border-b border-black/[0.08] bg-[#fafbfd]/92 px-[10px] text-[11.5px] dark:border-white/[0.08] dark:bg-[#1c1f28]/90">
                  <div className="flex min-w-[140px] flex-1 items-center justify-between px-2 font-semibold text-zinc-900 dark:text-zinc-100">
                    <span>{isZh ? "名称" : "Name"}</span>
                    <ChevronUp className="h-3 w-3 text-zinc-400" />
                  </div>
                  <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/[0.10]" />
                  <div className="w-[78px] shrink-0 px-2 text-right font-medium text-zinc-500 sm:w-[88px] dark:text-zinc-400">
                    {isZh ? "原始大小" : "Original"}
                  </div>
                  <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/[0.10]" />
                  <div className="w-[72px] shrink-0 px-2 text-right font-medium text-zinc-500 sm:w-[84px] dark:text-zinc-400">
                    {isZh ? "压缩后" : "Packed"}
                  </div>
                  <span className="h-3.5 w-px bg-black/[0.09] dark:bg-white/[0.10]" />
                  <div className="w-[88px] shrink-0 px-2 text-left font-medium text-zinc-500 sm:w-[96px] dark:text-zinc-400">
                    {isZh ? "压缩率" : "Ratio"}
                  </div>
                  <span className="hidden h-3.5 w-px bg-black/[0.09] sm:block dark:bg-white/[0.10]" />
                  <div className="hidden w-[112px] shrink-0 px-2 text-left font-medium text-zinc-500 sm:block dark:text-zinc-400">
                    {isZh ? "修改日期" : "Modified"}
                  </div>
                </div>

                {/* Virtualized Rows + Status Feedback Space */}
                <div className="flex flex-1 flex-col overflow-hidden px-[10px] py-1.5">
                  <div className="flex flex-col gap-[1px]">
                    {filtered.map((entry, idx) => {
                      const isFilteredMatch = query.trim().length > 0;
                      return (
                        <div
                          key={entry.name}
                          className={`flex h-[30px] items-center rounded-[8px] text-[12px] transition-colors duration-200 ${
                            isFilteredMatch
                              ? "bg-[#007AFF]/[0.055] dark:bg-[#0A84FF]/[0.11]"
                              : idx % 2 === 1
                                ? "bg-black/[0.032] dark:bg-white/[0.035]"
                                : ""
                          }`}
                        >
                          {/* Name + Semantic Icon */}
                          <div className="flex min-w-[140px] flex-1 items-center gap-2 px-2">
                            {entry.kind === "code" ? (
                              <CodeTerminalGlyph className="h-[15px] w-[15px] shrink-0 text-[#0D9488] dark:text-teal-400" />
                            ) : (
                              <FileText className="h-[14.5px] w-[14.5px] shrink-0 text-[#475569] dark:text-slate-400" />
                            )}
                            <span className="truncate font-normal text-zinc-900 dark:text-zinc-100">
                              <HighlightedEntryName name={entry.name} query={query} />
                            </span>
                          </div>

                          {/* Original Size */}
                          <div className="w-[78px] shrink-0 px-2 text-right text-zinc-500 tabular-nums sm:w-[88px] dark:text-zinc-400">
                            {entry.orig}
                          </div>

                          {/* Packed Size */}
                          <div className="w-[72px] shrink-0 px-2 text-right text-zinc-500 tabular-nums sm:w-[84px] dark:text-zinc-400">
                            {entry.packed}
                          </div>

                          {/* Compression Ratio: 28×4px micro-pill (<60% blue, >=60% green) */}
                          <div className="flex w-[88px] shrink-0 items-center gap-2 px-2 tabular-nums sm:w-[96px]">
                            <div className="h-[4px] w-[28px] shrink-0 overflow-hidden rounded-full bg-black/[0.09] dark:bg-white/[0.12]">
                              <div
                                className={`h-full rounded-full ${
                                  entry.ratio >= 60 ? "bg-[#34C759]" : "bg-[#007AFF]"
                                }`}
                                style={{ width: `${entry.ratio}%` }}
                              />
                            </div>
                            <span className="text-[11.5px] text-zinc-500 dark:text-zinc-400">
                              {entry.ratio}%
                            </span>
                          </div>

                          {/* Modified Date (left-aligned, matching NanoArchive.png) */}
                          <div className="hidden w-[112px] shrink-0 px-2 text-left text-zinc-500 tabular-nums sm:block dark:text-zinc-400">
                            {entry.date}
                          </div>
                        </div>
                      );
                    })}
                  </div>

                  {/* Act 4A: 4-Layer Zip Slip & CRC32 Integrity Pass Pill */}
                  {verified ? (
                    <div className="nano-pop-in mx-2 mt-auto mb-2.5 flex items-center justify-between gap-3 rounded-[11px] border border-emerald-500/30 bg-emerald-500/[0.08] px-3.5 py-2.5 text-[12px] text-emerald-800 dark:border-emerald-400/30 dark:bg-emerald-500/[0.14] dark:text-emerald-200">
                      <div className="flex items-center gap-2 font-medium">
                        <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                        <span>
                          {isZh
                            ? "完整性测试通过 · 四重 Zip Slip 路径遍历防护 & CRC32 校验 100% 安全"
                            : "Integrity Verified · 4-Layer Zip Slip Guard & CRC32 Check Passed"}
                        </span>
                      </div>
                      <span className="hidden shrink-0 text-[11px] font-medium text-emerald-700/80 tabular-nums sm:inline dark:text-emerald-300/80">
                        {isZh ? "6 项 · 18.9 KB · 2 ms" : "6 items · 18.9 KB · 2 ms"}
                      </span>
                    </div>
                  ) : null}

                  {/* Act 4B: Smart Extract Liquid Glass Progress Card (inspired by progress_hud.rs) */}
                  {extracting ? (
                    <div className="nano-pop-in mx-2 mt-auto mb-2.5 rounded-[14px] border border-black/[0.09] bg-[#f8fafd] p-3 shadow-[0_12px_28px_-10px_rgba(15,23,42,0.18)] dark:border-white/[0.12] dark:bg-[#1e222e]">
                      <div className="flex items-center gap-2.5">
                        <div
                          className={`flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded-[10px] border ${
                            extractDone
                              ? "border-emerald-500/30 bg-emerald-500/[0.14] text-emerald-600 dark:text-emerald-400"
                              : "border-[#007AFF]/25 bg-[#007AFF]/[0.13] text-[#007AFF] dark:text-[#409CFF]"
                          }`}
                        >
                          {extractDone ? (
                            <CheckCircle2 className="h-[17px] w-[17px]" />
                          ) : (
                            <Download className="h-[16px] w-[16px]" />
                          )}
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="truncate text-[12.5px] font-semibold text-zinc-900 dark:text-zinc-50">
                              {extractDone
                                ? isZh
                                  ? "智能解压完成 · 自动创建独立子目录（防炸目录）"
                                  : "Smart Extract Complete · Auto-Created Subfolder"
                                : isZh
                                  ? "智能解压中…（自动创建子目录防炸目录）"
                                  : "Smart Extracting… (Anti-Clutter Subfolder)"}
                            </span>
                            <span className="shrink-0 text-[11.5px] font-semibold text-[#007AFF] tabular-nums dark:text-[#409CFF]">
                              {extractPct}%
                            </span>
                          </div>
                          <div className="mt-0.5 flex items-center justify-between text-[11px] text-zinc-500 tabular-nums dark:text-zinc-400">
                            <span className="inline-flex items-center gap-1 truncate">
                              <Folder className="h-3 w-3 shrink-0 text-[#007AFF]" />
                              <span>
                                {extractDone
                                  ? "gemini-cookie-copy/ · 6 项 (18.9 KB)"
                                  : `gemini-cookie-copy/${currentExtractFile}`}
                              </span>
                            </span>
                            {extractDone ? (
                              <span className="inline-flex h-[20px] shrink-0 items-center rounded-full bg-[#007AFF] px-2.5 text-[10.5px] font-semibold text-white">
                                {isZh ? "打开目标文件夹" : "Reveal Folder"}
                              </span>
                            ) : (
                              <span className="shrink-0">
                                {activeExtractIdx + 1} / {ENTRIES.length} {isZh ? "项" : "items"}
                              </span>
                            )}
                          </div>
                        </div>
                      </div>

                      {/* Smooth 5px Progress Track */}
                      <div className="mt-2.5 h-[5px] w-full overflow-hidden rounded-full bg-black/[0.08] dark:bg-white/[0.12]">
                        <div
                          className={`h-full rounded-full transition-[width,background-color] duration-100 ${
                            extractDone ? "bg-[#34C759]" : "bg-[#007AFF]"
                          }`}
                          style={{ width: `${extractPct}%` }}
                        />
                      </div>
                    </div>
                  ) : null}
                </div>
              </div>

              {/* 28pt Bottom Status Bar matching NanoArchive.png */}
              <div className="flex h-[28px] shrink-0 items-center justify-between border-t border-black/[0.08] bg-[#f8f9fc]/92 px-3 text-[11.5px] tabular-nums dark:border-white/[0.09] dark:bg-[#13151c]/95">
                <div className="flex min-w-0 items-center gap-1.5">
                  <ArchiveBoxGlyph className="h-[12.5px] w-[12.5px] shrink-0 text-[#D97706] dark:text-amber-400" />
                  <span className="truncate font-semibold text-zinc-800 dark:text-zinc-200">
                    gemini-cookie-copy.zip
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-2 text-zinc-500 dark:text-zinc-400">
                  {query.trim().length > 0 ? (
                    <span className="rounded-full bg-[#007AFF]/[0.12] px-2 py-[1px] text-[10.5px] font-semibold text-[#007AFF] dark:bg-[#0A84FF]/20 dark:text-sky-300">
                      {isZh
                        ? `匹配 ${filtered.length} / ${ENTRIES.length} 项`
                        : `${filtered.length} / ${ENTRIES.length} matched`}
                    </span>
                  ) : null}
                  <span>
                    {isZh
                      ? "6 项 · 18.9 KB → 8.3 KB · 节省 56.0%"
                      : "6 items · 18.9 KB → 8.3 KB · saved 56.0%"}
                  </span>
                </div>
              </div>
            </div>
          )}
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
