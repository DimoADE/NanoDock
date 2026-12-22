"use client";

import {
  Bell,
  Bluetooth,
  Camera,
  Check,
  ChevronDown,
  ChevronRight,
  CloudSun,
  LayoutPanelLeft,
  Moon,
  Music,
  Network,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  SlidersHorizontal,
  Sun,
  Volume2,
  Wifi,
  X,
} from "lucide-react";
import { useRef } from "react";
import {
  DemoCursor,
  DesktopStageShell,
  useAnchoredCursor,
  useDemoTimeline,
  type AnchoredCursorStep,
  type DemoProps,
} from "@/components/hero-demos/NanoDemoShell";
import { RealAppIcon, type RealIconId } from "@/components/hero-demos/RealAppIcons";

const TOTAL_MS = 17500;

type CcLangCode = "zh-CN" | "zh-TW" | "zh-HK" | "en";

const CC_LANG_OPTIONS: readonly { code: CcLangCode; label: string }[] = [
  { code: "zh-CN", label: "简" },
  { code: "zh-TW", label: "台" },
  { code: "zh-HK", label: "港" },
  { code: "en", label: "EN" },
];

const DOCK_AMBIENT_ICONS: readonly { id: RealIconId; running?: boolean }[] = [
  { id: "launchpad" },
  { id: "nanofiles", running: true },
  { id: "edge", running: true },
  { id: "vscode", running: true },
  { id: "terminal" },
  { id: "nanosearch", running: true },
  { id: "wechat", running: true },
  { id: "settings" },
];

/**
 * 17.5s 3-act choreography aligned with NanoDock's real Rust UI:
 * - Act 1 (0–8.5s):   Tray Control Center click -> Bento Liquid Glass Control Center springs open ->
 *                     Stage Manager toggle -> Brightness slider drag (82% -> 96% with Liquid Glass magnify lens
 *                     & live desktop brightness shift) -> 4-locale quick switcher (简 | 台 | 港 | EN).
 * - Act 2 (8.5–11s):  Floating WPN Liquid Glass Toast Banner slides in at top-right with diagonal specular shimmer.
 * - Act 3 (11–17.5s): Tray Clock click -> 336px Liquid Glass Notification Center column glides out ->
 *                     Calendar & Weather accessory widgets + App-grouped WPN stacks ->
 *                     Expand collapsed GitHub stack (2 cards) -> Clear Group cascade dismiss.
 */
const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1: Open Control Center from top-right tray trigger
  { at: 0, target: "tray-cc-trigger", clickAt: 620, fallbackX: 78, fallbackY: 4 },
  // Toggle Stage Manager ON
  { at: 1350, target: "cc-stage-toggle", clickAt: 1920, fallbackX: 88, fallbackY: 22 },
  // Grab Brightness slider at 82% and drag to 96%
  { at: 2550, target: "cc-brightness-start", clickAt: 3020, fallbackX: 89, fallbackY: 39 },
  { at: 3120, target: "cc-brightness-end", fallbackX: 93, fallbackY: 39 },
  // Switch 4-locale quick toggle (EN / 简) and restore
  { at: 4700, target: "cc-locale-alt", clickAt: 5350, fallbackX: 92, fallbackY: 71 },
  { at: 6750, target: "cc-locale-base", clickAt: 7350, fallbackX: 76, fallbackY: 71 },
  // Rest briefly while Control Center closes & Act 2 Toast arrives
  { at: 8050, fallbackX: 66, fallbackY: 22 },

  // Act 3: Click top-right Clock trigger to open Notification Center
  { at: 10150, target: "tray-clock-trigger", clickAt: 10950, fallbackX: 91, fallbackY: 4 },
  // Click collapsed GitHub stacked group to unfold both cards
  { at: 12050, target: "nc-github-header", clickAt: 12850, fallbackX: 78, fallbackY: 28 },
  // Click Clear Group pill to cascade-dismiss GitHub group
  { at: 14150, target: "nc-github-clear", clickAt: 14950, fallbackX: 93, fallbackY: 28 },
  // Drift off panel to show settled Notification Center cleanly
  { at: 15850, fallbackX: 64, fallbackY: 46 },
];

function clamp01(value: number) {
  return Math.max(0, Math.min(1, value));
}

function easeOutCubic(t: number) {
  const c = clamp01(t);
  return 1 - (1 - c) ** 3;
}

function GitHubAppBadge({ size = 36, radius = 8 }: { size?: number; radius?: number }) {
  return (
    <span
      className="inline-flex shrink-0 items-center justify-center border border-white/25 bg-gradient-to-b from-[#2b3137] to-[#161b22] text-white shadow-sm"
      style={{ width: size, height: size, borderRadius: radius }}
      aria-hidden
    >
      <svg
        width={Math.round(size * 0.62)}
        height={Math.round(size * 0.62)}
        viewBox="0 0 24 24"
        fill="currentColor"
      >
        <path d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.02 10.02 0 0 0 22 12.017C22 6.484 17.522 2 12 2Z" />
      </svg>
    </span>
  );
}

export function ControlNotificationDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Act state gates
  const ccOpen = elapsed >= 620 && elapsed < 8250;
  const stageManagerOn = elapsed >= 1920 && elapsed < 10950;
  const toastVisible = elapsed >= 8550 && elapsed < 10950;
  const ncOpen = elapsed >= 10950;

  // Brightness drag interpolation (82% -> 96%, live Liquid Glass lens while dragging)
  const brightnessDragging = elapsed >= 3020 && elapsed < 4250;
  const dragProgress =
    elapsed < 3120
      ? 0
      : elapsed >= 4020
        ? 1
        : easeOutCubic((elapsed - 3120) / 900);
  const brightnessPct = Math.round(82 + dragProgress * 14);
  const volumePct = 64;

  // Desktop brightness veil: dims subtly at 82% and brightens cleanly to 96% during slider drag
  const dimVeilOpacity = Math.max(0, (96 - brightnessPct) * 0.0115);
  const brightGlowOpacity = Math.max(0, (brightnessPct - 86) * 0.01);

  // 4-locale quick switcher inside Control Center (visibly switches language mid-Act 1)
  const baseLang: CcLangCode = isZh ? "zh-CN" : "en";
  const altLang: CcLangCode = isZh ? "en" : "zh-CN";
  const activeCcLang: CcLangCode =
    elapsed >= 5350 && elapsed < 7350 ? altLang : baseLang;
  const ccIsZh = activeCcLang !== "en";

  // Equalizer bar heights driven deterministically from elapsedMs (pauses cleanly when externalPaused)
  const eqPhase = elapsed / 170;
  const eqBars = [
    28 + Math.round(((Math.sin(eqPhase) + 1) * 0.5) * 68),
    36 + Math.round(((Math.sin(eqPhase * 1.45 + 1.3) + 1) * 0.5) * 60),
    24 + Math.round(((Math.sin(eqPhase * 0.95 + 2.7) + 1) * 0.5) * 72),
    32 + Math.round(((Math.sin(eqPhase * 1.7 + 0.6) + 1) * 0.5) * 62),
  ];

  // Live telemetry values (CPU gently ripples during interaction)
  const isAnimating =
    (elapsed >= 580 && elapsed < 1150) ||
    brightnessDragging ||
    (elapsed >= 8500 && elapsed < 9600) ||
    (elapsed >= 10900 && elapsed < 11550) ||
    (elapsed >= 12800 && elapsed < 13400) ||
    (elapsed >= 14900 && elapsed < 15700);
  const cpuPct = brightnessDragging ? 19 : isAnimating ? 16 : 12;
  const memPct = 46;

  // Act 2 Toast specular shimmer sweep (0 -> 1 across 8650ms..10050ms)
  const toastShimmerT = clamp01((elapsed - 8650) / 1350);

  // Act 3 Notification Center group expand & cascade dismiss states
  const githubExpanded = elapsed >= 12850;
  const githubDismissing = elapsed >= 14950;
  const githubCleared = elapsed >= 15520;
  const unreadCount = githubDismissing ? 2 : 4;

  // Live FPS / CPU header indicator matching NanoDock event-driven renderer
  const fpsText = isAnimating
    ? isZh
      ? "交互 120 fps"
      : "Active 120 fps"
    : isZh
      ? "静止 0 fps"
      : "Idle 0 fps";
  const cpuText = `CPU ${(1.6 + (isAnimating ? 1.4 : 0.3)).toFixed(1)}%`;

  // Cursor Y adjusted from outer DesktopStageShell frame to inner viewport (30px MenuBar)
  const adjustedCursorYPx = cursor.yPx !== null ? Math.max(4, cursor.yPx - 30) : null;

  // Shared inner Bento tile styling matching control_center.rs + floating_panels.rs
  const bentoTile =
    "rounded-[18px] border border-white/65 bg-white/55 shadow-[inset_0_1px_0.5px_rgba(255,255,255,0.85),0_2px_8px_rgba(12,28,58,0.06)] backdrop-blur-md transition-all duration-200 dark:border-white/[0.13] dark:bg-white/[0.085] dark:shadow-[inset_0_1px_0.5px_rgba(255,255,255,0.16),0_4px_12px_rgba(0,0,0,0.22)]";

  const ncCardTile =
    "rounded-[16px] border border-white/65 bg-white/62 shadow-[inset_0_1px_0.5px_rgba(255,255,255,0.88),0_4px_14px_rgba(10,24,52,0.08)] backdrop-blur-md transition-all duration-300 dark:border-white/[0.14] dark:bg-white/[0.095] dark:shadow-[inset_0_1px_0.5px_rgba(255,255,255,0.16),0_6px_16px_rgba(0,0,0,0.28)]";

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoDock"
      fpsText={fpsText}
      cpuText={cpuText}
      locale={locale}
    >
      {/* Dynamic Display Brightness Overlay (reacts live to Brightness slider 82% -> 96%) */}
      <div
        aria-hidden
        className="pointer-events-none absolute inset-0 z-0 transition-opacity duration-150"
        style={{
          backgroundColor: `rgba(6, 14, 28, ${dimVeilOpacity.toFixed(3)})`,
        }}
      />
      <div
        aria-hidden
        className="pointer-events-none absolute inset-0 z-0 transition-opacity duration-200"
        style={{
          background:
            "radial-gradient(circle at 65% 28%, rgba(255,255,255,0.45), transparent 68%)",
          opacity: brightGlowOpacity,
        }}
      />

      {/* Subtle right-side CenterMist veil (matches floating_panels.rs has_center_mist) */}
      <div
        aria-hidden
        className="pointer-events-none absolute inset-y-0 right-0 z-[5] w-[420px] transition-opacity duration-300"
        style={{
          opacity: ccOpen || ncOpen ? 1 : 0,
          background:
            "radial-gradient(ellipse 85% 95% at 88% 36%, rgba(12, 20, 36, 0.24) 0%, rgba(12, 20, 36, 0.08) 54%, transparent 100%)",
        }}
      />

      {/* Left-edge Stage Manager strip (glides smoothly into view when Stage Manager toggles ON) */}
      <div
        aria-hidden
        className="pointer-events-none absolute left-3 top-10 z-10 hidden flex-col gap-3 transition-all duration-500 sm:flex"
        style={{
          opacity: stageManagerOn ? 1 : 0,
          transform: stageManagerOn ? "translateX(0) scale(1)" : "translateX(-28px) scale(0.92)",
        }}
      >
        {[
          {
            id: "vscode" as const,
            title: "control_center.rs",
            accent: "from-sky-500/30 to-indigo-600/20",
            lines: ["w-3/4", "w-1/2", "w-5/6"],
          },
          {
            id: "nanofiles" as const,
            title: isZh ? "资源管理器" : "NanoFiles",
            accent: "from-cyan-400/25 to-blue-600/15",
            lines: ["w-2/3", "w-4/5", "w-1/2"],
          },
        ].map((win) => (
          <div
            key={win.title}
            className="nano-glass-panel w-[124px] rounded-[14px] p-2 shadow-xl"
            style={{
              transform: "perspective(560px) rotateY(15deg)",
              transformOrigin: "left center",
            }}
          >
            <div className="mb-1.5 flex items-center gap-1.5">
              <span className="h-1.5 w-1.5 rounded-full bg-[#FF5F57]" />
              <span className="h-1.5 w-1.5 rounded-full bg-[#FEBC2E]" />
              <span className="h-1.5 w-1.5 rounded-full bg-[#28C840]" />
              <span className="truncate text-[9px] font-medium text-zinc-800/80 dark:text-white/75">
                {win.title}
              </span>
            </div>
            <div className={`rounded-[8px] bg-gradient-to-br ${win.accent} p-2`}>
              <div className="space-y-1">
                {win.lines.map((w, idx) => (
                  <div
                    key={idx}
                    className={`h-1.5 rounded-full bg-zinc-900/20 dark:bg-white/25 ${w}`}
                  />
                ))}
              </div>
            </div>
            <div className="mt-1.5 flex items-center gap-1">
              <RealAppIcon id={win.id} size={14} />
              <span className="font-micro text-[8.5px] font-medium text-zinc-700/80 dark:text-white/65">
                Stage
              </span>
            </div>
          </div>
        ))}
      </div>

      {/* Subtle Ambient Workspace Card on Left Half (gives the 16:10 desktop authentic depth) */}
      <div
        aria-hidden
        className="pointer-events-none absolute left-[18%] top-[14%] hidden w-[36%] max-w-[330px] rounded-[18px] border border-white/55 bg-white/40 p-3.5 shadow-[0_18px_40px_-14px_rgba(8,26,58,0.22)] backdrop-blur-md transition-all duration-500 dark:border-white/15 dark:bg-slate-900/42 md:block"
        style={{
          transform: stageManagerOn ? "translateX(26px) scale(0.97)" : "translateX(0) scale(1)",
        }}
      >
        <div className="mb-2.5 flex items-center justify-between">
          <div className="flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-full bg-[#FF5F57]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#FEBC2E]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#28C840]" />
            <span className="ml-1.5 text-[11px] font-semibold text-zinc-800 dark:text-zinc-100">
              rune-mac-shell
            </span>
          </div>
          <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 font-micro text-[9px] font-semibold text-emerald-700 dark:text-emerald-300">
            WPN Live
          </span>
        </div>
        <div className="space-y-1.5 font-micro text-[10px] leading-relaxed text-zinc-700/90 dark:text-zinc-300/85">
          <div className="flex items-center justify-between rounded-lg bg-white/50 px-2.5 py-1.5 dark:bg-white/[0.06]">
            <span>HostBackdrop · LiquidGlass</span>
            <span className="font-semibold text-[#007AFF] dark:text-[#40a8ff]">
              {brightnessPct}%
            </span>
          </div>
          <div className="flex items-center justify-between rounded-lg bg-white/40 px-2.5 py-1.5 dark:bg-white/[0.04]">
            <span>{isZh ? "台前调度状态" : "Stage Manager"}</span>
            <span
              className={`font-semibold ${
                stageManagerOn
                  ? "text-[#007AFF] dark:text-[#40a8ff]"
                  : "text-zinc-500 dark:text-zinc-400"
              }`}
            >
              {stageManagerOn ? (isZh ? "已开启" : "Active") : isZh ? "待机" : "Off"}
            </span>
          </div>
          <div className="flex items-center justify-between rounded-lg bg-white/35 px-2.5 py-1.5 dark:bg-white/[0.03]">
            <span>{isZh ? "未读通知队列" : "WPN Queue"}</span>
            <span className="tabular-nums font-semibold text-zinc-900 dark:text-white">
              {unreadCount}
            </span>
          </div>
        </div>
      </div>

      {/* Top-Right Interactive Tray Anchor Strip directly beneath MenuBar Control Center & Clock */}
      <div className="absolute right-3 top-1 z-30 flex items-center gap-2">
        <button
          type="button"
          tabIndex={-1}
          data-demo-id="tray-cc-trigger"
          className={`inline-flex h-[22px] items-center gap-1.5 rounded-full border px-2 text-[10.5px] font-semibold transition-all duration-200 ${
            ccOpen || cursor.hoveredId === "tray-cc-trigger"
              ? "border-white/85 bg-white/75 text-[#007AFF] shadow-[0_2px_10px_rgba(0,122,255,0.22)] dark:border-white/35 dark:bg-white/20 dark:text-[#5AC8FA]"
              : "border-white/50 bg-white/35 text-zinc-800/90 backdrop-blur-md dark:border-white/15 dark:bg-white/10 dark:text-white/85"
          }`}
        >
          <SlidersHorizontal className="h-3 w-3" />
          <span className="hidden sm:inline">{isZh ? "控制中心" : "Controls"}</span>
        </button>

        <button
          type="button"
          tabIndex={-1}
          data-demo-id="tray-clock-trigger"
          className={`inline-flex h-[22px] items-center gap-1.5 rounded-full border px-2.5 text-[10.5px] font-semibold tabular-nums transition-all duration-200 ${
            ncOpen || cursor.hoveredId === "tray-clock-trigger"
              ? "border-white/85 bg-white/75 text-[#007AFF] shadow-[0_2px_10px_rgba(0,122,255,0.22)] dark:border-white/35 dark:bg-white/20 dark:text-[#5AC8FA]"
              : "border-white/50 bg-white/35 text-zinc-800/90 backdrop-blur-md dark:border-white/15 dark:bg-white/10 dark:text-white/85"
          }`}
        >
          <Bell className="h-3 w-3" />
          <span>{isZh ? "通知中心" : "Notifications"}</span>
          <span
            className={`inline-flex h-[15px] min-w-[15px] items-center justify-center rounded-full px-1 text-[9.5px] font-bold leading-none text-white transition-colors ${
              unreadCount > 2 ? "bg-[#FF3B30]" : "bg-[#0091FF]"
            }`}
          >
            {unreadCount}
          </span>
        </button>
      </div>

      {/* ========================================================================
          ACT 1 (0–8.5s): 324px Bento Liquid Glass Control Center Popover
          Matches shell-ui/src/popover/{control_center,cc_sections/*}.rs 1:1
          ======================================================================== */}
      <div
        className="nano-glass-panel absolute right-3 top-[30px] z-20 w-[324px] rounded-[24px] p-[10px] text-zinc-900 transition-all duration-300 dark:text-white"
        style={{
          opacity: ccOpen ? 1 : 0,
          transform: ccOpen
            ? "translateY(0px) scale(1)"
            : "translateY(-10px) scale(0.95)",
          transformOrigin: "top right",
          pointerEvents: ccOpen ? "auto" : "none",
        }}
      >
        <div className="flex flex-col gap-[8px]">
          {/* Row 1: Two-Column Bento Grid (Left Connectivity 3-Row Card | Right 3 Quick Cards) */}
          <div className="grid grid-cols-2 gap-[8px]">
            {/* Left Bento Card: Wi-Fi Studio-5G + Bluetooth + Wired/TUN Proxy */}
            <div className={`${bentoTile} flex flex-col justify-between gap-[4px] p-[5px]`}>
              {[
                {
                  key: "wifi",
                  icon: Wifi,
                  title: "Wi-Fi",
                  sub: "Studio-5G",
                  badge: null,
                },
                {
                  key: "bt",
                  icon: Bluetooth,
                  title: ccIsZh ? "蓝牙" : "Bluetooth",
                  sub: "AirPods Pro 2",
                  badge: null,
                },
                {
                  key: "wired",
                  icon: Network,
                  title: ccIsZh ? "有线 / 代理" : "Wired / TUN",
                  sub: "1 Gbps",
                  badge: "TUN",
                },
              ].map((item) => {
                const Icon = item.icon;
                return (
                  <div
                    key={item.key}
                    className="flex h-[38px] items-center gap-[8px] rounded-[13px] px-[5px] transition-colors hover:bg-black/[0.04] dark:hover:bg-white/[0.06]"
                  >
                    <span className="flex h-[28px] w-[28px] shrink-0 items-center justify-center rounded-full border border-white/25 bg-[#0091FF] text-white shadow-[0_2px_6px_rgba(0,145,255,0.38)]">
                      <Icon className="h-[14px] w-[14px]" strokeWidth={2.2} />
                    </span>
                    <div className="min-w-0 flex-1 leading-tight">
                      <div className="flex items-center gap-1">
                        <span className="truncate text-[11.5px] font-semibold">
                          {item.title}
                        </span>
                        {item.badge ? (
                          <span className="rounded bg-[#30D158]/20 px-1 py-[0.5px] font-micro text-[8px] font-bold text-[#168238] dark:text-[#6EEE90]">
                            {item.badge}
                          </span>
                        ) : null}
                      </div>
                      <div className="truncate text-[10px] text-zinc-600 dark:text-white/60">
                        {item.sub}
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Right Bento Stack: Do Not Disturb + Stage Manager + NanoShot Quick Capture */}
            <div className="flex flex-col justify-between gap-[6px]">
              {/* Do Not Disturb Moon Toggle */}
              <div
                data-demo-id="cc-dnd-toggle"
                className={`${bentoTile} flex h-[40px] items-center gap-[7px] px-[9px]`}
              >
                <span className="flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-full bg-black/[0.08] text-zinc-700 dark:bg-white/[0.14] dark:text-white/90">
                  <Moon className="h-[13px] w-[13px]" strokeWidth={2.2} />
                </span>
                <div className="min-w-0 flex-1 leading-tight">
                  <div className="truncate text-[11.5px] font-semibold">
                    {ccIsZh ? "勿扰模式" : "Focus"}
                  </div>
                  <div className="truncate text-[9.5px] text-zinc-600 dark:text-white/58">
                    {ccIsZh ? "已关闭" : "Off"}
                  </div>
                </div>
              </div>

              {/* Stage Manager Interactive Toggle */}
              <div
                data-demo-id="cc-stage-toggle"
                className={`${bentoTile} flex h-[40px] items-center gap-[7px] px-[9px] ${
                  stageManagerOn
                    ? "!border-[#0091FF]/45 !bg-white/80 dark:!border-[#0091FF]/40 dark:!bg-white/[0.15]"
                    : ""
                } ${
                  cursor.hoveredId === "cc-stage-toggle" && cursor.clicking
                    ? "scale-[0.97]"
                    : ""
                }`}
              >
                <span
                  className={`flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-full transition-colors duration-200 ${
                    stageManagerOn
                      ? "bg-[#0091FF] text-white shadow-[0_2px_6px_rgba(0,145,255,0.42)]"
                      : "bg-black/[0.08] text-zinc-700 dark:bg-white/[0.14] dark:text-white/90"
                  }`}
                >
                  <LayoutPanelLeft className="h-[13px] w-[13px]" strokeWidth={2.2} />
                </span>
                <div className="min-w-0 flex-1 leading-tight">
                  <div className="truncate text-[11.5px] font-semibold">
                    {ccIsZh ? "台前调度" : "Stage Mgr"}
                  </div>
                  <div
                    className={`truncate text-[9.5px] ${
                      stageManagerOn
                        ? "font-medium text-[#007AFF] dark:text-[#64D2FF]"
                        : "text-zinc-600 dark:text-white/58"
                    }`}
                  >
                    {stageManagerOn
                      ? ccIsZh
                        ? "已开启"
                        : "On"
                      : ccIsZh
                        ? "已关闭"
                        : "Off"}
                  </div>
                </div>
              </div>

              {/* NanoShot Quick Capture */}
              <div
                data-demo-id="cc-shot-btn"
                className={`${bentoTile} flex h-[40px] items-center gap-[7px] px-[9px]`}
              >
                <span className="flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-full bg-gradient-to-br from-[#FF9F0A] to-[#FF375F] text-white shadow-[0_2px_6px_rgba(255,95,60,0.34)]">
                  <Camera className="h-[13px] w-[13px]" strokeWidth={2.2} />
                </span>
                <div className="min-w-0 flex-1 leading-tight">
                  <div className="truncate text-[11.5px] font-semibold">
                    {ccIsZh ? "NanoShot" : "NanoShot"}
                  </div>
                  <div className="truncate text-[9.5px] text-zinc-600 dark:text-white/58">
                    {ccIsZh ? "快捷截图" : "Quick Capture"}
                  </div>
                </div>
                <ChevronDown className="h-3 w-3 shrink-0 text-zinc-500 dark:text-white/50" />
              </div>
            </div>
          </div>

          {/* Row 2A: Display Brightness Liquid Glass Slider (sliders.rs 1:1) */}
          <div className={`${bentoTile} flex flex-col gap-[6px] px-[11px] py-[8px]`}>
            <div className="flex items-center justify-between text-[11.5px]">
              <span className="font-semibold">{ccIsZh ? "显示器" : "Display"}</span>
              <span className="font-medium tabular-nums text-zinc-700 dark:text-white/80">
                {brightnessPct}%
              </span>
            </div>
            <div className="flex h-[24px] items-center gap-[8px]">
              <span className="flex h-[24px] w-[24px] shrink-0 items-center justify-center text-zinc-700 dark:text-white/80">
                <Sun className="h-[14.5px] w-[14.5px]" strokeWidth={2.1} />
              </span>
              <div className="relative h-[24px] flex-1 rounded-full border border-black/[0.08] bg-black/[0.10] dark:border-white/[0.10] dark:bg-white/[0.14]">
                {/* Invisible exact cursor anchors at 82% and 96% */}
                <span
                  data-demo-id="cc-brightness-start"
                  className="pointer-events-none absolute top-1/2 h-4 w-4 -translate-x-1/2 -translate-y-1/2"
                  style={{ left: "82%" }}
                />
                <span
                  data-demo-id="cc-brightness-end"
                  className="pointer-events-none absolute top-1/2 h-4 w-4 -translate-x-1/2 -translate-y-1/2"
                  style={{ left: "95%" }}
                />
                {/* Pure white active fill pill (cc_slider_fill_color) */}
                <div
                  className="absolute left-[2px] top-[2px] h-[18px] rounded-full border border-black/[0.06] bg-white shadow-[0_1px_2px_rgba(0,0,0,0.08)] dark:border-transparent dark:bg-white/95"
                  style={{ width: `calc(${brightnessPct}% - 4px)` }}
                />
                {/* Rest circular thumb -> Morphs into Liquid Glass Magnify Lens on drag */}
                <div
                  className={`absolute top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-full transition-[width,height,background-color,box-shadow] duration-150 ${
                    brightnessDragging
                      ? "h-[22px] w-[34px] border border-white/95 bg-white/55 shadow-[inset_0_1px_1px_rgba(255,255,255,0.95),0_4px_12px_rgba(0,0,0,0.28)] backdrop-blur-md dark:bg-white/35"
                      : "h-[18px] w-[18px] border border-black/10 bg-white shadow-[0_1px_3px_rgba(0,0,0,0.32)]"
                  }`}
                  style={{ left: `calc(${brightnessPct}% - 10px)` }}
                />
              </div>
            </div>
          </div>

          {/* Row 2B: Sound Volume Liquid Glass Slider (sliders.rs 1:1) */}
          <div className={`${bentoTile} flex flex-col gap-[6px] px-[11px] py-[8px]`}>
            <div className="flex items-center justify-between text-[11.5px]">
              <span className="font-semibold">{ccIsZh ? "声音" : "Sound"}</span>
              <span className="inline-flex items-center gap-1 font-medium tabular-nums text-zinc-700 dark:text-white/80">
                <span>{volumePct}%</span>
                <ChevronRight className="h-3 w-3 opacity-70" />
              </span>
            </div>
            <div className="flex h-[24px] items-center gap-[8px]">
              <span className="flex h-[24px] w-[24px] shrink-0 items-center justify-center text-zinc-700 dark:text-white/80">
                <Volume2 className="h-[14.5px] w-[14.5px]" strokeWidth={2.1} />
              </span>
              <div className="relative h-[24px] flex-1 rounded-full border border-black/[0.08] bg-black/[0.10] dark:border-white/[0.10] dark:bg-white/[0.14]">
                <div
                  className="absolute left-[2px] top-[2px] h-[18px] rounded-full border border-black/[0.06] bg-white shadow-[0_1px_2px_rgba(0,0,0,0.08)] dark:border-transparent dark:bg-white/95"
                  style={{ width: `calc(${volumePct}% - 4px)` }}
                />
                <div
                  className="absolute top-1/2 h-[18px] w-[18px] -translate-x-1/2 -translate-y-1/2 rounded-full border border-black/10 bg-white shadow-[0_1px_3px_rgba(0,0,0,0.32)]"
                  style={{ left: `calc(${volumePct}% - 10px)` }}
                />
              </div>
            </div>
          </div>

          {/* Row 3: GSMTC Global Media Controller Card (media_and_footer.rs 1:1) */}
          <div className={`${bentoTile} flex h-[58px] items-center gap-[10px] px-[10px]`}>
            {/* 40x40 Apple Music coral-magenta squircle cover art */}
            <div className="relative flex h-[40px] w-[40px] shrink-0 items-center justify-center rounded-[10px] border border-white/30 bg-gradient-to-br from-[#FF6B8B] via-[#FA2D55] to-[#B71D5C] text-white shadow-[0_4px_12px_rgba(250,45,85,0.32)]">
              <Music className="h-[18px] w-[18px]" strokeWidth={2.2} />
              {/* Live 4-bar equalizer overlay in bottom-right corner */}
              <span className="absolute bottom-[4px] right-[4px] flex h-[10px] items-end gap-[1.5px]">
                {eqBars.map((h, idx) => (
                  <span
                    key={idx}
                    className="w-[2px] rounded-full bg-white/95"
                    style={{ height: `${h}%` }}
                  />
                ))}
              </span>
            </div>

            <div className="min-w-0 flex-1 leading-tight">
              <div className="truncate text-[12px] font-semibold">Midnight Glacial</div>
              <div className="mt-0.5 flex items-center gap-1.5 text-[10px] text-zinc-600 dark:text-white/60">
                <span className="truncate">Sora · GSMTC</span>
                <span className="inline-flex h-[10px] items-end gap-[1.5px]">
                  {eqBars.slice(0, 3).map((h, idx) => (
                    <span
                      key={idx}
                      className="w-[2px] rounded-full bg-[#0091FF] dark:bg-[#5AC8FA]"
                      style={{ height: `${Math.max(25, h)}%` }}
                    />
                  ))}
                </span>
              </div>
            </div>

            {/* Transport cluster (28x28 circular discs) */}
            <div className="flex shrink-0 items-center gap-[2px] text-zinc-800 dark:text-white">
              <span className="flex h-[26px] w-[26px] items-center justify-center rounded-full hover:bg-black/[0.06] dark:hover:bg-white/15">
                <SkipBack className="h-[12.5px] w-[12.5px]" fill="currentColor" />
              </span>
              <span
                data-demo-id="cc-media-toggle"
                className="flex h-[26px] w-[26px] items-center justify-center rounded-full bg-black/[0.06] dark:bg-white/[0.14]"
              >
                {ccOpen ? (
                  <Pause className="h-[13px] w-[13px]" fill="currentColor" />
                ) : (
                  <Play className="h-[13px] w-[13px]" fill="currentColor" />
                )}
              </span>
              <span className="flex h-[26px] w-[26px] items-center justify-center rounded-full hover:bg-black/[0.06] dark:hover:bg-white/15">
                <SkipForward className="h-[12.5px] w-[12.5px]" fill="currentColor" />
              </span>
            </div>
          </div>

          {/* Row 4A: Live CPU / Memory Micro Telemetry Bar (media_and_footer.rs 1:1) */}
          <div className={`${bentoTile} flex h-[34px] items-center gap-[9px] px-[10px]`}>
            {/* CPU Metric (#30D158 emerald bar) */}
            <div className="flex flex-1 flex-col gap-[3px]">
              <div className="flex items-center justify-between text-[9.5px] leading-none">
                <span className="font-semibold text-zinc-600 dark:text-white/60">CPU</span>
                <span className="font-semibold tabular-nums">{cpuPct}%</span>
              </div>
              <div className="h-[3.5px] w-full overflow-hidden rounded-full bg-black/[0.10] dark:bg-white/[0.14]">
                <div
                  className="h-full rounded-full bg-[#30D158] transition-all duration-300"
                  style={{ width: `${cpuPct}%` }}
                />
              </div>
            </div>

            <span className="h-[16px] w-px shrink-0 bg-black/[0.12] dark:bg-white/[0.14]" />

            {/* Memory Metric (#0091FF blue bar) */}
            <div className="flex flex-1 flex-col gap-[3px]">
              <div className="flex items-center justify-between text-[9.5px] leading-none">
                <span className="font-semibold text-zinc-600 dark:text-white/60">
                  {ccIsZh ? "内存" : "MEM"}
                </span>
                <span className="font-semibold tabular-nums">{memPct}%</span>
              </div>
              <div className="h-[3.5px] w-full overflow-hidden rounded-full bg-black/[0.10] dark:bg-white/[0.14]">
                <div
                  className="h-full rounded-full bg-[#0091FF] transition-all duration-300"
                  style={{ width: `${memPct}%` }}
                />
              </div>
            </div>
          </div>

          {/* Row 4B: 4-Locale Quick Switcher (简 | 台 | 港 | EN) */}
          <div className="grid grid-cols-4 gap-[3px] rounded-[12px] border border-white/60 bg-black/[0.06] p-[3px] dark:border-white/[0.12] dark:bg-white/[0.07]">
            {CC_LANG_OPTIONS.map((opt) => {
              const selected = activeCcLang === opt.code;
              const demoId =
                opt.code === altLang
                  ? "cc-locale-alt"
                  : opt.code === baseLang
                    ? "cc-locale-base"
                    : undefined;
              return (
                <div
                  key={opt.code}
                  data-demo-id={demoId}
                  className={`flex h-[22px] items-center justify-center rounded-[8px] text-[10.5px] font-semibold transition-all duration-200 ${
                    selected
                      ? "bg-white text-zinc-900 shadow-[0_1px_4px_rgba(0,0,0,0.14)] dark:bg-white/[0.22] dark:text-white"
                      : "text-zinc-600 dark:text-white/65"
                  }`}
                >
                  {opt.label}
                </div>
              );
            })}
          </div>
        </div>
      </div>

      {/* ========================================================================
          ACT 2 (8.5–11s): Floating WPN Liquid Glass Toast Notification Banner
          Matches shell-ui/src/toast_banner.rs (340px, 20px radius, 24px slide)
          ======================================================================== */}
      <div
        className="nano-glass-panel absolute right-[14px] top-[32px] z-30 w-[338px] overflow-hidden rounded-[20px] p-[12px] text-zinc-900 transition-all duration-300 dark:text-white"
        style={{
          opacity: toastVisible ? 1 : 0,
          transform: toastVisible ? "translateX(0px)" : "translateX(26px)",
          pointerEvents: toastVisible ? "auto" : "none",
        }}
      >
        {/* Diagonal Liquid Glass specular shimmer sweep */}
        <div
          aria-hidden
          className="pointer-events-none absolute inset-y-0 w-[120px] -skew-x-[24deg]"
          style={{
            left: `${-140 + toastShimmerT * 520}px`,
            opacity: toastVisible && toastShimmerT > 0 && toastShimmerT < 1 ? 0.85 : 0,
            background:
              "linear-gradient(90deg, transparent 0%, rgba(255,255,255,0.58) 50%, transparent 100%)",
          }}
        />

        <div className="relative z-10 flex items-center gap-[10px]">
          <GitHubAppBadge size={36} radius={9} />
          <div className="min-w-0 flex-1">
            <div className="flex items-center justify-between gap-2 text-[10.5px] leading-tight">
              <span className="font-semibold text-zinc-600 dark:text-white/65">GitHub</span>
              <span className="tabular-nums text-zinc-500 dark:text-white/55">
                {isZh ? "刚刚" : "Just now"}
              </span>
            </div>
            <div className="mt-0.5 flex items-center gap-1.5">
              <span className="inline-flex h-[14px] w-[14px] shrink-0 items-center justify-center rounded-full bg-[#30D158] text-white">
                <Check className="h-[9px] w-[9px]" strokeWidth={3} />
              </span>
              <span className="truncate text-[12.5px] font-semibold leading-tight">
                {isZh ? "CI Build #1842 全部通过" : "CI Build #1842 Passed"}
              </span>
            </div>
            <div className="mt-0.5 truncate text-[11.5px] text-zinc-700 dark:text-white/75">
              {isZh
                ? "PR #418 · rune-mac-shell release-verify (38s)"
                : "PR #418 · rune-mac-shell release-verify (38s)"}
            </div>
          </div>
        </div>
      </div>

      {/* ========================================================================
          ACT 3 (11–17.5s): 336px WPN Notification Center Column
          Matches shell-ui/src/popover/{notification,notification_widgets}.rs 1:1
          ======================================================================== */}
      <div
        className="nano-glass-panel absolute right-3 top-[30px] z-20 flex w-[336px] flex-col gap-[8px] rounded-[24px] p-[10px] text-zinc-900 transition-all duration-300 dark:text-white"
        style={{
          opacity: ncOpen ? 1 : 0,
          transform: ncOpen ? "translateX(0px)" : "translateX(28px)",
          pointerEvents: ncOpen ? "auto" : "none",
        }}
      >
        {/* Top Accessory 2-Column Mini Widgets (notification_widgets.rs: 66px height, 16px radius) */}
        <div className="grid grid-cols-2 gap-[6px]">
          {/* Accessory 1: Liquid Glass Calendar Mini Widget */}
          <div className={`${ncCardTile} flex h-[66px] flex-col justify-between px-[11px] py-[8px]`}>
            <div className="flex items-center justify-between text-[9.5px] font-bold uppercase tracking-wide">
              <span className="text-[#FF3B30]">{isZh ? "十二月 · 周二" : "DEC · TUE"}</span>
              <span className="font-micro text-[9px] font-medium text-zinc-500 dark:text-white/55">
                {isZh ? "2 项日程" : "2 events"}
              </span>
            </div>
            <div className="flex items-end justify-between gap-1">
              <span className="text-[26px] font-bold leading-none tabular-nums">22</span>
              <div className="min-w-0 flex-1 border-l-2 border-[#0091FF] pl-1.5 leading-tight">
                <div className="truncate text-[10px] font-semibold">
                  {isZh ? "设计评审" : "UI Review"}
                </div>
                <div className="font-micro text-[9px] tabular-nums text-zinc-600 dark:text-white/60">
                  10:00
                </div>
              </div>
            </div>
          </div>

          {/* Accessory 2: Liquid Glass Weather Mini Widget (成都 14°) */}
          <div className="flex h-[66px] flex-col justify-between rounded-[16px] border border-white/45 bg-gradient-to-br from-[#3886d6]/90 via-[#2a6fc0]/88 to-[#1c5198]/92 px-[11px] py-[8px] text-white shadow-[inset_0_1px_0.5px_rgba(255,255,255,0.65),0_6px_16px_rgba(14,42,88,0.28)]">
            <div className="flex items-center justify-between text-[10.5px] font-semibold">
              <span>{isZh ? "成都" : "Chengdu"}</span>
              <CloudSun className="h-[15px] w-[15px] text-amber-200" />
            </div>
            <div className="flex items-end justify-between">
              <span className="text-[25px] font-semibold leading-none tabular-nums">14°</span>
              <div className="text-right leading-tight">
                <div className="text-[9.5px] font-medium text-white/90">
                  {isZh ? "多云转晴" : "Partly Sunny"}
                </div>
                <div className="font-micro text-[8.5px] tabular-nums text-white/75">
                  17° / 9°
                </div>
              </div>
            </div>
          </div>
        </div>

        {/* Grouped WPN Notification List (notification.rs) */}
        <div className="flex flex-col gap-[8px]">
          {/* Group 1: GitHub (2 stacked notifications -> click to expand -> click 清除 to cascade dismiss) */}
          <div
            className="overflow-hidden transition-all duration-[400ms]"
            style={{
              maxHeight: githubCleared ? "0px" : githubExpanded ? "170px" : "104px",
              opacity: githubCleared ? 0 : 1,
              marginBottom: githubCleared ? "-8px" : "0px",
            }}
          >
            {/* Group Header Row (24px height) */}
            <div className="mb-[4px] flex h-[22px] items-center justify-between px-[4px]">
              <div
                data-demo-id="nc-github-header"
                className={`inline-flex items-center gap-[6px] rounded-md px-1 py-0.5 transition-colors ${
                  cursor.hoveredId === "nc-github-header"
                    ? "bg-black/[0.06] dark:bg-white/[0.12]"
                    : ""
                }`}
              >
                <GitHubAppBadge size={16} radius={4} />
                <span className="text-[12px] font-semibold">GitHub</span>
                {githubExpanded ? (
                  <ChevronDown className="h-3 w-3 opacity-70" />
                ) : (
                  <ChevronRight className="h-3 w-3 opacity-70" />
                )}
              </div>

              {githubExpanded ? (
                <button
                  type="button"
                  tabIndex={-1}
                  data-demo-id="nc-github-clear"
                  className={`inline-flex h-[19px] items-center gap-1 rounded-full border px-2 text-[10px] font-semibold transition-all duration-150 ${
                    cursor.hoveredId === "nc-github-clear"
                      ? "border-white/75 bg-white/85 text-zinc-900 shadow-sm dark:border-white/30 dark:bg-white/25 dark:text-white"
                      : "border-white/55 bg-white/45 text-zinc-700 dark:border-white/15 dark:bg-white/[0.12] dark:text-white/85"
                  }`}
                >
                  <span>{isZh ? "清除" : "Clear"}</span>
                </button>
              ) : (
                <span className="rounded-full bg-black/[0.08] px-1.5 py-[1px] font-micro text-[9.5px] font-semibold tabular-nums text-zinc-700 dark:bg-white/[0.14] dark:text-white/80">
                  {isZh ? "2 条折叠" : "2 stacked"}
                </span>
              )}
            </div>

            {/* Cards / Collapsed Stack Deck */}
            <div className="relative flex flex-col gap-[5px]">
              {/* Card 1 */}
              <div
                className={`${ncCardTile} relative z-10 px-[10px] py-[7px]`}
                style={{
                  transform: githubDismissing ? "translateX(56px) scale(0.95)" : "translateX(0)",
                  opacity: githubDismissing ? 0 : 1,
                  transitionDelay: "0ms",
                }}
              >
                <div className="flex items-center justify-between text-[10px] text-zinc-500 dark:text-white/55">
                  <span className="tabular-nums">{isZh ? "刚刚" : "Just now"}</span>
                  <X className="h-3 w-3 opacity-55" />
                </div>
                <div className="mt-0.5 truncate text-[12px] font-semibold leading-snug">
                  {isZh ? "CI Build #1842 全部通过" : "CI Build #1842 Passed"}
                </div>
                <div className="truncate text-[11px] text-zinc-600 dark:text-white/72">
                  {isZh
                    ? "PR #418 · 142 项架构与视觉回归通过"
                    : "PR #418 · All 142 lint & snap checks passed"}
                </div>
              </div>

              {/* Stacked peek plate visible ONLY while collapsed */}
              {!githubExpanded ? (
                <div
                  aria-hidden
                  className="mx-[10px] -mt-[11px] h-[14px] rounded-b-[14px] border border-t-0 border-white/55 bg-white/40 backdrop-blur-sm dark:border-white/[0.10] dark:bg-white/[0.06]"
                />
              ) : (
                /* Card 2 (unfolds on click, cascade-dismisses 90ms after Card 1) */
                <div
                  className={`${ncCardTile} px-[10px] py-[7px]`}
                  style={{
                    transform: githubDismissing
                      ? "translateX(56px) scale(0.95)"
                      : "translateX(0)",
                    opacity: githubDismissing ? 0 : 1,
                    transitionDelay: githubDismissing ? "90ms" : "0ms",
                  }}
                >
                  <div className="flex items-center justify-between text-[10px] text-zinc-500 dark:text-white/55">
                    <span className="tabular-nums">{isZh ? "3 分钟前" : "3m ago"}</span>
                    <X className="h-3 w-3 opacity-55" />
                  </div>
                  <div className="mt-0.5 truncate text-[12px] font-semibold leading-snug">
                    {isZh ? "PR #419 审核已批准" : "PR #419 Approved"}
                  </div>
                  <div className="truncate text-[11px] text-zinc-600 dark:text-white/72">
                    {isZh
                      ? "@linus-dev 批准了 wpn-toast-glass 合并"
                      : "@linus-dev approved wpn-toast-glass merge"}
                  </div>
                </div>
              )}
            </div>
          </div>

          {/* Group 2: WeChat (1 notification) */}
          <div className="flex flex-col gap-[4px]">
            <div className="flex h-[22px] items-center justify-between px-[4px]">
              <div className="inline-flex items-center gap-[6px]">
                <RealAppIcon id="wechat" size={16} />
                <span className="text-[12px] font-semibold">{isZh ? "微信" : "WeChat"}</span>
                <ChevronDown className="h-3 w-3 opacity-65" />
              </div>
              <X className="h-3.5 w-3.5 opacity-55" />
            </div>
            <div className={`${ncCardTile} px-[10px] py-[7px]`}>
              <div className="flex items-center justify-between text-[10px] text-zinc-500 dark:text-white/55">
                <span className="tabular-nums">{isZh ? "6 分钟前" : "6m ago"}</span>
                <X className="h-3 w-3 opacity-55" />
              </div>
              <div className="mt-0.5 truncate text-[12px] font-semibold leading-snug">
                {isZh ? "产品设计群" : "Design Sync"}
              </div>
              <div className="truncate text-[11px] text-zinc-600 dark:text-white/72">
                {isZh
                  ? "林舒：Control Center 液态玻璃折射已定稿"
                  : "Lin: Liquid Glass specular rim tokens finalized"}
              </div>
            </div>
          </div>

          {/* Group 3: NanoDock Update (1 notification) */}
          <div className="flex flex-col gap-[4px]">
            <div className="flex h-[22px] items-center justify-between px-[4px]">
              <div className="inline-flex items-center gap-[6px]">
                <RealAppIcon id="nanodock" size={16} />
                <span className="text-[12px] font-semibold">
                  {isZh ? "NanoDock 更新" : "NanoDock Update"}
                </span>
                <ChevronDown className="h-3 w-3 opacity-65" />
              </div>
              <X className="h-3.5 w-3.5 opacity-55" />
            </div>
            <div className={`${ncCardTile} px-[10px] py-[7px]`}>
              <div className="flex items-center justify-between text-[10px] text-zinc-500 dark:text-white/55">
                <span className="tabular-nums">{isZh ? "18 分钟前" : "18m ago"}</span>
                <X className="h-3 w-3 opacity-55" />
              </div>
              <div className="mt-0.5 truncate text-[12px] font-semibold leading-snug">
                {isZh ? "NanoDock v0.9.4 已就绪" : "NanoDock v0.9.4 Ready"}
              </div>
              <div className="truncate text-[11px] text-zinc-600 dark:text-white/72">
                {isZh
                  ? "支持 WPN 分组折叠、4 语言热切换与镜头滑块"
                  : "Added WPN stacks, 4-locale toggle & lens sliders"}
              </div>
            </div>
          </div>
        </div>

        {/* Footer Action Row (render_notification_footer: 30px height, centered Edit Widgets + Clear All ×) */}
        <div className="mt-[2px] flex h-[28px] items-center justify-between">
          <span className="w-[28px]" aria-hidden />
          <span className="inline-flex h-[28px] items-center justify-center rounded-full border border-white/60 bg-white/55 px-3.5 text-[11px] font-semibold shadow-sm backdrop-blur-md dark:border-white/15 dark:bg-white/[0.11]">
            {isZh ? "编辑小组件" : "Edit Widgets"}
          </span>
          <span className="inline-flex h-[28px] w-[28px] items-center justify-center rounded-full border border-white/60 bg-white/55 shadow-sm backdrop-blur-md dark:border-white/15 dark:bg-white/[0.11]">
            <X className="h-3.5 w-3.5" />
          </span>
        </div>
      </div>

      {/* Ambient Bottom Liquid Glass Dock (grounds the 16:10 desktop frame cleanly) */}
      <div
        aria-hidden
        className="pointer-events-none absolute bottom-2.5 left-1/2 z-10 -translate-x-1/2"
      >
        <div className="nano-glass-dock flex items-center gap-[7px] rounded-[17px] px-[10px] py-[6px]">
          {DOCK_AMBIENT_ICONS.map((item) => (
            <div key={item.id} className="flex flex-col items-center">
              <RealAppIcon id={item.id} size={32} />
              <span
                className={`mt-[3px] h-[3.5px] w-[3.5px] rounded-full ${
                  item.running ? "bg-zinc-900/75 dark:bg-white/90" : "opacity-0"
                }`}
              />
            </div>
          ))}
        </div>
      </div>

      {/* Simulated Desktop Pointer with exact stage-to-viewport Y alignment */}
      <DemoCursor
        x={cursor.x}
        y={cursor.y}
        xPx={cursor.xPx}
        yPx={adjustedCursorYPx}
        visible={cursor.visible}
        clicking={cursor.clicking}
        clickKey={cursor.clickKey}
      />
    </DesktopStageShell>
  );
}
