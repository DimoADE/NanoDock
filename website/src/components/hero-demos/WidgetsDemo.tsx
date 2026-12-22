"use client";

import {
  ArrowUpRight,
  BatteryCharging,
  Check,
  CheckCircle2,
  Clock,
  Cloud,
  CloudSun,
  Code2,
  Cpu,
  FolderOpen,
  GitFork,
  Layers,
  MapPin,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  Sparkles,
  Star,
  Sun,
  Timer,
  Zap,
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

const TOTAL_MS = 17000;

type AppearanceMode = "full" | "clear" | "tinted" | "mono";

/**
 * 17s 3-act choreography:
 * Act 1 (0–5.5s):  Optical mode switching (FullColor -> Clear -> Tinted -> Monochrome -> FullColor)
 * Act 2 (5.5–11.5s): Sidebar -> Workshop -> Review & Install GitHub Repo Pulse -> Sandbox Security Modal -> Confirm & Pin to Desktop
 * Act 3 (11.5–16.5s): Interactive .rn desktop Habit Counter (+1 twice: 7 -> 8 -> 9) with KV persistence & 100ms hot-reload badge
 */
const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1: Appearance mode transitions
  { at: 0, target: "w-mode-full", fallbackX: 29, fallbackY: 10 },
  { at: 850, target: "w-mode-clear", clickAt: 1450, fallbackX: 36, fallbackY: 10 },
  { at: 2150, target: "w-mode-tinted", clickAt: 2750, fallbackX: 43, fallbackY: 10 },
  { at: 3450, target: "w-mode-mono", clickAt: 4050, fallbackX: 50, fallbackY: 10 },
  { at: 4650, target: "w-mode-full", clickAt: 5150, fallbackX: 29, fallbackY: 10 },

  // Act 2: Workshop -> Sandbox Security Review -> Confirm & Install
  { at: 5600, target: "w-nav-workshop", clickAt: 6200, fallbackX: 11, fallbackY: 62 },
  { at: 6850, target: "w-review-gh", clickAt: 7500, fallbackX: 47, fallbackY: 50 },
  { at: 8550, target: "w-confirm-install", clickAt: 9650, fallbackX: 40, fallbackY: 63 },

  // Act 3: Tap +1 twice on desktop workshop_habit_counter.rn (7 -> 8 -> 9)
  { at: 11500, target: "w-habit-plus", clickAt: 12450, fallbackX: 69, fallbackY: 71 },
  { at: 13650, target: "w-habit-plus", clickAt: 14450, fallbackX: 69, fallbackY: 71 },
];

type WidgetAccentKind = "weather" | "glass" | "habit" | "year" | "github";

function getDesktopCardStyle(mode: AppearanceMode, kind: WidgetAccentKind) {
  if (mode === "clear") {
    return {
      surface:
        "bg-white/[0.24] dark:bg-slate-950/[0.28] border-white/75 dark:border-white/35 backdrop-blur-[7px] text-zinc-950 dark:text-white shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.92),inset_0_-1px_1px_rgba(255,255,255,0.28),0_16px_34px_-10px_rgba(8,26,58,0.28)]",
      muted: "text-zinc-900/75 dark:text-white/75",
      platter: "bg-white/35 dark:bg-white/[0.12] border border-white/45 dark:border-white/15",
      divider: "border-zinc-900/15 dark:border-white/20",
      isOnColor: false,
      ringTrack: "stroke-zinc-900/[0.18] dark:stroke-white/[0.22]",
      ringStroke: "stroke-zinc-950 dark:stroke-white",
      sparkStroke: "#0f172a",
      sparkStrokeDark: "#f8fafc",
      barCpu: "bg-zinc-900/85 dark:bg-white/90",
      barRam: "bg-zinc-900/65 dark:bg-white/70",
      barGpu: "bg-zinc-900/45 dark:bg-white/55",
      btnPrimary:
        "bg-zinc-950/85 text-white dark:bg-white/90 dark:text-zinc-950 shadow-sm",
      btnSecondary:
        "bg-white/45 text-zinc-900 border border-white/60 dark:bg-white/15 dark:text-white dark:border-white/20",
    };
  }

  if (mode === "tinted") {
    return {
      surface:
        "bg-gradient-to-br from-[#d2e6ff]/[0.78] to-[#b0d2fa]/[0.68] dark:from-[#162e50]/[0.82] dark:to-[#10203a]/[0.76] border-sky-200/85 dark:border-sky-400/35 backdrop-blur-xl text-[#0c2244] dark:text-[#ecf4ff] shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.88),0_18px_36px_-10px_rgba(12,42,96,0.32)]",
      muted: "text-[#124894]/[0.82] dark:text-[#b0d6ff]/[0.82]",
      platter:
        "bg-[#005cc4]/10 dark:bg-[#60aeff]/[0.14] border border-[#005cc4]/15 dark:border-[#60aeff]/20",
      divider: "border-[#005cc4]/[0.18] dark:border-[#60aeff]/[0.22]",
      isOnColor: false,
      ringTrack: "stroke-[#005cc4]/20 dark:stroke-[#60aeff]/[0.24]",
      ringStroke: "stroke-[#005cc4] dark:stroke-[#60aeff]",
      sparkStroke: "#005cc4",
      sparkStrokeDark: "#60aeff",
      barCpu: "bg-[#005cc4] dark:bg-[#60aeff]",
      barRam: "bg-[#1a73d8] dark:bg-[#82c0ff]",
      barGpu: "bg-[#3d8ce8] dark:bg-[#a6d4ff]",
      btnPrimary: "bg-[#005cc4] text-white dark:bg-[#4da3ff] dark:text-[#081b36] shadow-sm",
      btnSecondary:
        "bg-[#005cc4]/[0.12] text-[#0c2244] border border-[#005cc4]/20 dark:bg-[#60aeff]/[0.16] dark:text-[#ecf4ff] dark:border-[#60aeff]/25",
    };
  }

  if (mode === "mono") {
    return {
      surface:
        "bg-white/[0.76] dark:bg-zinc-900/[0.78] border-white/85 dark:border-white/[0.22] backdrop-blur-xl saturate-0 text-[#12141a] dark:text-[#f6f8fc] shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.9),0_18px_34px_-10px_rgba(0,0,0,0.28)]",
      muted: "text-[#3e444e] dark:text-[#c4cad4]",
      platter: "bg-[#d8dee8]/75 dark:bg-[#40444e]/75 border border-black/5 dark:border-white/10",
      divider: "border-black/10 dark:border-white/15",
      isOnColor: false,
      ringTrack: "stroke-black/[0.14] dark:stroke-white/[0.18]",
      ringStroke: "stroke-[#12141a] dark:stroke-[#f6f8fc]",
      sparkStroke: "#181a20",
      sparkStrokeDark: "#f6f8fc",
      barCpu: "bg-[#181a20] dark:bg-[#f6f8fc]",
      barRam: "bg-[#4a505c] dark:bg-[#b8beca]",
      barGpu: "bg-[#727986] dark:bg-[#8a919e]",
      btnPrimary: "bg-[#181a20] text-white dark:bg-[#f6f8fc] dark:text-[#12141a] shadow-sm",
      btnSecondary:
        "bg-black/[0.08] text-[#12141a] border border-black/10 dark:bg-white/[0.12] dark:text-[#f6f8fc] dark:border-white/15",
    };
  }

  // FullColor mode (1:1 gradients from weather_air.rn, workshop_habit_counter.rn, workshop_year_progress.rn, workshop_github_pulse.rn)
  if (kind === "weather") {
    return {
      surface:
        "bg-gradient-to-br from-[#3886d6]/[0.88] via-[#2d72be]/[0.86] to-[#1d549c]/90 border-white/45 backdrop-blur-xl text-white shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.68),0_18px_38px_-10px_rgba(10,30,68,0.36)]",
      muted: "text-white/80",
      platter: "bg-white/[0.14] border border-white/[0.18]",
      divider: "border-white/20",
      isOnColor: true,
      ringTrack: "stroke-white/25",
      ringStroke: "stroke-white",
      sparkStroke: "#ffffff",
      sparkStrokeDark: "#ffffff",
      barCpu: "bg-white",
      barRam: "bg-white/80",
      barGpu: "bg-white/65",
      btnPrimary: "bg-white text-[#1d549c] shadow-sm",
      btnSecondary: "bg-white/[0.16] text-white border border-white/[0.22]",
    };
  }

  if (kind === "habit") {
    return {
      surface:
        "bg-gradient-to-br from-[#185cba]/[0.86] to-[#2aa8e0]/[0.84] border-white/45 backdrop-blur-xl text-white shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.65),0_18px_36px_-10px_rgba(10,38,88,0.35)]",
      muted: "text-white/80",
      platter: "bg-white/[0.16] border border-white/20",
      divider: "border-white/20",
      isOnColor: true,
      ringTrack: "stroke-white/[0.24]",
      ringStroke: "stroke-white",
      sparkStroke: "#ffffff",
      sparkStrokeDark: "#ffffff",
      barCpu: "bg-white",
      barRam: "bg-white/80",
      barGpu: "bg-white/65",
      btnPrimary: "bg-white text-[#1455b0] shadow-sm",
      btnSecondary: "bg-white/[0.16] text-white border border-white/[0.22]",
    };
  }

  if (kind === "year") {
    return {
      surface:
        "bg-gradient-to-br from-[#3a3098]/[0.88] to-[#7456e8]/[0.84] border-white/45 backdrop-blur-xl text-white shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.62),0_18px_36px_-10px_rgba(32,20,96,0.38)]",
      muted: "text-white/[0.78]",
      platter: "bg-white/15 border border-white/20",
      divider: "border-white/20",
      isOnColor: true,
      ringTrack: "stroke-white/[0.22]",
      ringStroke: "stroke-[#c7b8ff]",
      sparkStroke: "#c7b8ff",
      sparkStrokeDark: "#c7b8ff",
      barCpu: "bg-white",
      barRam: "bg-white/80",
      barGpu: "bg-white/65",
      btnPrimary: "bg-white text-[#3a3098]",
      btnSecondary: "bg-white/[0.16] text-white border border-white/[0.22]",
    };
  }

  if (kind === "github") {
    return {
      surface:
        "bg-gradient-to-br from-[#0e4e42]/[0.88] to-[#1e9478]/[0.84] border-white/[0.42] backdrop-blur-xl text-white shadow-[inset_0_1.5px_1px_rgba(255,255,255,0.62),0_18px_36px_-10px_rgba(6,44,36,0.38)]",
      muted: "text-emerald-50/80",
      platter: "bg-white/[0.14] border border-white/[0.18]",
      divider: "border-white/20",
      isOnColor: true,
      ringTrack: "stroke-white/[0.24]",
      ringStroke: "stroke-[#4ade80]",
      sparkStroke: "#4ade80",
      sparkStrokeDark: "#4ade80",
      barCpu: "bg-[#4ade80]",
      barRam: "bg-white/80",
      barGpu: "bg-white/65",
      btnPrimary: "bg-white/95 text-[#0e4e42]",
      btnSecondary: "bg-white/[0.16] text-white border border-white/20",
    };
  }

  // SystemGlass (system_pulse.rn)
  return {
    surface: "nano-glass-panel border-white/55 dark:border-white/20 text-zinc-900 dark:text-zinc-50",
    muted: "text-zinc-600 dark:text-zinc-300",
    platter:
      "bg-black/[0.055] dark:bg-white/[0.10] border border-white/45 dark:border-white/[0.12]",
    divider: "border-black/10 dark:border-white/15",
    isOnColor: false,
    ringTrack: "stroke-black/10 dark:stroke-white/15",
    ringStroke: "stroke-[#007AFF] dark:stroke-[#40a8ff]",
    sparkStroke: "#007AFF",
    sparkStrokeDark: "#40a8ff",
    barCpu: "bg-[#007AFF] dark:bg-[#40a8ff]",
    barRam: "bg-[#34C759] dark:bg-[#32d74b]",
    barGpu: "bg-[#FF9500] dark:bg-[#ffb430]",
    btnPrimary: "bg-[#007AFF] text-white shadow-sm",
    btnSecondary: "bg-black/[0.06] text-zinc-800 dark:bg-white/[0.12] dark:text-zinc-100",
  };
}

export function WidgetsDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Act 1: 4 optical rendering modes (matching WidgetRenderMode: FullColor / Clear / Tinted / Vibrant)
  const mode: AppearanceMode =
    elapsed >= 1450 && elapsed < 2750
      ? "clear"
      : elapsed >= 2750 && elapsed < 4050
        ? "tinted"
        : elapsed >= 4050 && elapsed < 5150
          ? "mono"
          : "full";

  // Act 2: Gallery sidebar switches to Workshop -> Security Review Dialog -> GitHub Pulse installed on desktop
  const workshopOpen = elapsed >= 6200;
  const reviewDialogOpen = elapsed >= 7500 && elapsed < 9650;
  const ghInstalled = elapsed >= 9650;
  const ghSynced = elapsed >= 10350;

  // Act 3: Interactive Habit Counter (workshop_habit_counter.rn) +1 twice: 7 -> 8 -> 9
  const habitCount = elapsed >= 14450 ? 9 : elapsed >= 12450 ? 8 : 7;
  const habitJustPressed =
    (elapsed >= 12450 && elapsed < 12720) || (elapsed >= 14450 && elapsed < 14720);
  const showHotReloadBadge = elapsed >= 12450 && elapsed < 16400;

  // Live telemetry values & sparkline polyline driven smoothly by elapsed time
  const cpuPct = Math.round(13 + Math.sin(elapsed / 680) * 3.5 + Math.cos(elapsed / 1200) * 1.5);
  const ramPct = 38;
  const gpuPct = Math.round(22 + Math.cos(elapsed / 850) * 3);

  const wavePhase = elapsed / 520;
  const sparkCoords = Array.from({ length: 14 }, (_, i) => {
    const x = (i / 13) * 260;
    const y = 26 - (Math.sin(i * 0.72 + wavePhase) * 8 + Math.cos(i * 0.42 - wavePhase * 0.6) * 4.5);
    return [x, Math.max(4, Math.min(34, y))] as const;
  });
  const sparkPoints = sparkCoords.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
  const sparkArea = `0,36 ${sparkPoints} 260,36`;

  // Circular SVG ring calculations
  const habitProgress = Math.min(1, habitCount / 8);
  const habitR = 20;
  const habitCirc = 2 * Math.PI * habitR;
  const habitOffset = habitCirc * (1 - habitProgress);

  const yearProgress = 0.97;
  const yearR = 20;
  const yearCirc = 2 * Math.PI * yearR;
  const yearOffset = yearCirc * (1 - yearProgress);

  // Per-card resolved optical styles
  const weatherStyle = getDesktopCardStyle(mode, "weather");
  const sysStyle = getDesktopCardStyle(mode, "glass");
  const habitStyle = getDesktopCardStyle(mode, "habit");
  const yearStyle = getDesktopCardStyle(mode, "year");
  const ghStyle = getDesktopCardStyle(mode, "github");

  const modeLabels: readonly { id: AppearanceMode; label: string }[] = [
    { id: "full", label: isZh ? "全彩" : "Full" },
    { id: "clear", label: isZh ? "通透玻璃" : "Clear" },
    { id: "tinted", label: isZh ? "色调染色" : "Tinted" },
    { id: "mono", label: isZh ? "单色融合" : "Mono" },
  ];

  const builtInCards = [
    {
      id: "weather_air",
      name: isZh ? "天气与空气" : "Weather & Air",
      size: isZh ? "中" : "M",
      bg: "from-[#3886d6] to-[#1d549c]",
      preview: (
        <div className="flex h-full w-full flex-col justify-between p-2 text-white">
          <div className="flex items-center justify-between text-[9px] font-semibold">
            <span>{isZh ? "成都" : "Chengdu"}</span>
            <Sun className="h-3 w-3 text-amber-200" />
          </div>
          <div className="flex items-end justify-between">
            <span className="text-lg font-semibold leading-none tabular-nums">14°</span>
            <span className="text-[8.5px] opacity-85">17° / 8°</span>
          </div>
        </div>
      ),
    },
    {
      id: "system_pulse",
      name: isZh ? "系统遥测" : "System Monitor",
      size: isZh ? "中" : "M",
      bg: "from-slate-800/85 to-slate-900/90",
      preview: (
        <div className="flex h-full w-full flex-col justify-between p-2 text-white">
          <div className="flex items-center gap-1 text-[9px] font-semibold text-sky-300">
            <Cpu className="h-2.5 w-2.5" />
            <span>CPU {cpuPct}%</span>
          </div>
          <div className="space-y-1">
            <div className="h-1 w-full rounded-full bg-white/15">
              <div className="h-1 w-[38%] rounded-full bg-[#007AFF]" />
            </div>
            <div className="h-1 w-full rounded-full bg-white/15">
              <div className="h-1 w-[62%] rounded-full bg-[#34C759]" />
            </div>
            <div className="h-1 w-full rounded-full bg-white/15">
              <div className="h-1 w-[26%] rounded-full bg-[#FF9500]" />
            </div>
          </div>
        </div>
      ),
    },
    {
      id: "clock_calendar",
      name: isZh ? "时钟与日程" : "Clock & Calendar",
      size: isZh ? "小" : "S",
      bg: "from-zinc-100 to-zinc-200 dark:from-zinc-800 dark:to-zinc-900",
      preview: (
        <div className="flex h-full w-full items-center justify-center">
          <div className="relative flex h-11 w-11 items-center justify-center rounded-full border border-black/15 bg-white shadow-inner dark:border-white/20 dark:bg-zinc-900">
            <span className="absolute top-1 text-[7px] font-bold text-zinc-700 dark:text-zinc-200">12</span>
            <span className="h-3 w-[1.5px] -translate-y-1 rotate-[35deg] rounded-full bg-zinc-900 dark:bg-white" />
            <span className="absolute h-4 w-[1px] -translate-y-1.5 rotate-[140deg] rounded-full bg-[#FF9500]" />
            <span className="h-1.5 w-1.5 rounded-full bg-[#FF9500]" />
          </div>
        </div>
      ),
    },
    {
      id: "focus_pomodoro",
      name: isZh ? "番茄专注" : "Focus Timer",
      size: isZh ? "小" : "S",
      bg: "from-amber-500/20 to-orange-500/25",
      preview: (
        <div className="flex h-full w-full items-center justify-center gap-2 px-2">
          <div className="flex h-10 w-10 items-center justify-center rounded-full border-[3px] border-[#FF9500] text-[9.5px] font-bold tabular-nums text-zinc-900 dark:text-white">
            25:00
          </div>
          <div className="text-left">
            <div className="text-[9px] font-semibold text-zinc-900 dark:text-white">
              {isZh ? "专注" : "Focus"}
            </div>
            <div className="text-[8px] text-zinc-600 dark:text-zinc-300">1s tick</div>
          </div>
        </div>
      ),
    },
    {
      id: "batteries_devices",
      name: isZh ? "电池与外设" : "Batteries",
      size: isZh ? "小" : "S",
      bg: "from-emerald-500/20 to-teal-500/20",
      preview: (
        <div className="flex h-full w-full items-center justify-center gap-2 px-2">
          <div className="flex h-10 w-10 items-center justify-center rounded-full border-[3px] border-[#34C759] text-[9.5px] font-bold tabular-nums text-zinc-900 dark:text-white">
            94%
          </div>
          <div className="text-left">
            <div className="flex items-center gap-0.5 text-[9px] font-semibold text-emerald-700 dark:text-emerald-300">
              <BatteryCharging className="h-2.5 w-2.5" />
              <span>AC</span>
            </div>
            <div className="text-[8px] text-zinc-600 dark:text-zinc-300">
              {isZh ? "本机电源" : "Host"}
            </div>
          </div>
        </div>
      ),
    },
    {
      id: "workshop_year_progress",
      name: isZh ? "年度进度" : "Year Progress",
      size: isZh ? "小" : "S",
      bg: "from-[#3a3098] to-[#7456e8]",
      preview: (
        <div className="flex h-full w-full items-center justify-center gap-2 px-2 text-white">
          <div className="flex h-10 w-10 items-center justify-center rounded-full border-[3px] border-[#c7b8ff] text-[9.5px] font-bold tabular-nums">
            97%
          </div>
          <div className="text-left">
            <div className="text-[9px] font-semibold">2026</div>
            <div className="text-[8px] opacity-80">{isZh ? "余 9 天" : "9d left"}</div>
          </div>
        </div>
      ),
    },
  ];

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp={isZh ? "小组件库" : "Widget Gallery"}
      fpsText="60 fps"
      cpuText={`CPU ${cpuPct}.2%`}
      locale={locale}
    >
      <div className="grid flex-1 gap-3.5 overflow-hidden p-3.5 lg:grid-cols-[minmax(0,1.22fr)_minmax(0,0.88fr)] lg:gap-4 lg:p-4">
        {/* LEFT/CENTER: Solid Native Widget Gallery Window (Two-Pane Design, opaque non-glass window) */}
        <div className="relative flex min-h-0 flex-col overflow-hidden rounded-[18px] border border-black/[0.12] bg-[#f5f6f9] text-zinc-900 shadow-[0_28px_68px_-14px_rgba(6,24,58,0.42)] dark:border-white/[0.14] dark:bg-[#1b1d24] dark:text-zinc-50">
          {/* Window Chrome + Appearance Mode Segmented Bar */}
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-black/[0.08] bg-white px-3.5 py-2.5 dark:border-white/10 dark:bg-[#20232b]">
            <div className="flex items-center gap-2.5">
              {/* macOS Traffic Lights */}
              <div className="flex items-center gap-1.5">
                <span className="h-2.5 w-2.5 rounded-full bg-[#FF5F56] shadow-inner" />
                <span className="h-2.5 w-2.5 rounded-full bg-[#FFBD2E] shadow-inner" />
                <span className="h-2.5 w-2.5 rounded-full bg-[#27C93F] shadow-inner" />
              </div>
              <span className="text-[12.5px] font-semibold tracking-tight">
                {isZh ? "小组件库" : "Widget Gallery"}
              </span>
              <span className="hidden rounded-full bg-black/[0.06] px-2 py-0.5 font-micro text-[9.5px] font-medium text-zinc-600 dark:bg-white/10 dark:text-zinc-300 xl:inline">
                {isZh ? "11 内置 · .rn 沙盒" : "11 Built-in · .rn"}
              </span>
            </div>

            {/* 5-mode Appearance Segmented Bar (自动 badge + 全彩 / 通透玻璃 / 色调染色 / 单色融合) */}
            <div className="flex items-center gap-1.5">
              <span className="hidden rounded-md bg-black/[0.05] px-1.5 py-0.5 text-[10px] font-medium text-zinc-600 dark:bg-white/10 dark:text-zinc-300 sm:inline">
                {isZh ? "自动" : "Auto"}
              </span>
              <div className="flex items-center rounded-lg bg-black/[0.07] p-0.5 dark:bg-white/10">
                {modeLabels.map((item) => {
                  const active = mode === item.id;
                  const hovered = cursor.hoveredId === `w-mode-${item.id}`;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      data-demo-id={`w-mode-${item.id}`}
                      className={`rounded-[6px] px-2 py-1 text-[10.5px] font-semibold transition-all duration-200 ${
                        active
                          ? "bg-white text-zinc-950 shadow-sm dark:bg-white/25 dark:text-white"
                          : hovered
                            ? "bg-white/40 text-zinc-900 dark:bg-white/10 dark:text-white"
                            : "text-zinc-700 dark:text-zinc-300"
                      }`}
                    >
                      {item.label}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          {/* Two-Pane Body: Left Category Sidebar + Right Library/Workshop Stage */}
          <div className="flex min-h-0 flex-1 overflow-hidden">
            {/* Left Floating Island Category Sidebar (matching gallery_window_nav.rs) */}
            <aside className="hidden w-[158px] shrink-0 flex-col justify-between border-r border-black/[0.08] bg-[#eef0f5] p-2.5 dark:border-white/10 dark:bg-[#15171d] sm:flex">
              <div className="space-y-1.5">
                {/* Search input */}
                <div className="flex items-center gap-1.5 rounded-lg border border-black/[0.08] bg-white px-2 py-1 text-[10.5px] text-zinc-500 dark:border-white/10 dark:bg-[#242731] dark:text-zinc-400">
                  <Search className="h-3 w-3 shrink-0" />
                  <span className="truncate">{isZh ? "搜索小组件" : "Search…"}</span>
                </div>

                {/* Built-in Categories */}
                <div className="pt-1 text-[9.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {isZh ? "桌面组件" : "Desktop"}
                </div>
                <div className="space-y-0.5">
                  {[
                    {
                      id: "all",
                      label: isZh ? "全部小组件" : "All Widgets",
                      count: 11,
                      icon: Layers,
                      color: "bg-[#007AFF]",
                      active: !workshopOpen,
                    },
                    {
                      id: "system",
                      label: isZh ? "系统与遥测" : "System",
                      count: 2,
                      icon: Cpu,
                      color: "bg-[#34C759]",
                      active: false,
                    },
                    {
                      id: "weather_clock",
                      label: isZh ? "天气与时钟" : "Weather & Clock",
                      count: 2,
                      icon: CloudSun,
                      color: "bg-[#5AC8FA]",
                      active: false,
                    },
                    {
                      id: "productivity",
                      label: isZh ? "效率专注" : "Productivity",
                      count: 3,
                      icon: CheckCircle2,
                      color: "bg-[#FF9500]",
                      active: false,
                    },
                  ].map((cat) => {
                    const Icon = cat.icon;
                    return (
                      <div
                        key={cat.id}
                        className={`flex items-center justify-between rounded-lg px-2 py-1.5 text-[11px] font-medium transition-colors ${
                          cat.active
                            ? "bg-[#007AFF] text-white shadow-sm"
                            : "text-zinc-800 dark:text-zinc-200"
                        }`}
                      >
                        <span className="flex min-w-0 items-center gap-1.5">
                          <span
                            className={`flex h-4 w-4 shrink-0 items-center justify-center rounded-[5px] text-white ${
                              cat.active ? "bg-white/25" : cat.color
                            }`}
                          >
                            <Icon className="h-2.5 w-2.5" />
                          </span>
                          <span className="truncate">{cat.label}</span>
                        </span>
                        <span
                          className={`font-micro text-[9.5px] tabular-nums ${
                            cat.active ? "text-white/85" : "text-zinc-500 dark:text-zinc-400"
                          }`}
                        >
                          {cat.count}
                        </span>
                      </div>
                    );
                  })}
                </div>

                {/* DIY & Workshop Section */}
                <div className="pt-2 text-[9.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {isZh ? "DIY · 社区扩展" : "DIY · Community"}
                </div>
                <div className="space-y-0.5">
                  <div className="flex items-center justify-between rounded-lg px-2 py-1.5 text-[11px] font-medium text-zinc-800 dark:text-zinc-200">
                    <span className="flex min-w-0 items-center gap-1.5">
                      <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-[5px] bg-indigo-500 text-white">
                        <Code2 className="h-2.5 w-2.5" />
                      </span>
                      <span className="truncate">{isZh ? "我的 DIY 小组件" : "My DIY"}</span>
                    </span>
                    <span className="font-micro text-[9.5px] tabular-nums text-zinc-500 dark:text-zinc-400">
                      {ghInstalled ? 3 : 2}
                    </span>
                  </div>

                  <button
                    type="button"
                    data-demo-id="w-nav-workshop"
                    className={`flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-left text-[11px] font-semibold transition-all ${
                      workshopOpen
                        ? "bg-[#007AFF] text-white shadow-sm"
                        : cursor.hoveredId === "w-nav-workshop"
                          ? "bg-[#007AFF]/15 text-[#007AFF] dark:text-sky-300"
                          : "text-zinc-800 dark:text-zinc-200"
                    }`}
                  >
                    <span className="flex min-w-0 items-center gap-1.5">
                      <span
                        className={`flex h-4 w-4 shrink-0 items-center justify-center rounded-[5px] ${
                          workshopOpen
                            ? "bg-white/25 text-white"
                            : "bg-gradient-to-br from-sky-500 to-indigo-500 text-white"
                        }`}
                      >
                        <Sparkles className="h-2.5 w-2.5" />
                      </span>
                      <span className="truncate">
                        {isZh ? "创意工坊" : "Workshop"}
                      </span>
                    </span>
                    <span
                      className={`rounded-full px-1.5 py-[1px] font-micro text-[8.5px] ${
                        workshopOpen
                          ? "bg-white/25 text-white"
                          : "bg-[#007AFF]/[0.12] text-[#007AFF] dark:text-sky-300"
                      }`}
                    >
                      3
                    </span>
                  </button>
                </div>
              </div>

              {/* Sandbox Guard Footer */}
              <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/10 p-2 text-[9.5px] leading-snug text-emerald-900 dark:text-emerald-200">
                <div className="flex items-center gap-1 font-semibold">
                  <ShieldCheck className="h-3 w-3 shrink-0 text-emerald-600 dark:text-emerald-400" />
                  <span>rune-script 沙盒</span>
                </div>
                <div className="mt-0.5 font-micro text-[8.8px] opacity-80">
                  250k ops · 4 MiB · 100ms
                </div>
              </div>
            </aside>

            {/* Right Main Gallery Content Pane */}
            <div className="flex min-h-0 flex-1 flex-col overflow-hidden p-3">
              {!workshopOpen ? (
                /* Built-in 2-Column Widget Library Grid (matching gallery_window.rs library_card) */
                <div className="flex min-h-0 flex-1 flex-col">
                  <div className="mb-2 flex items-center justify-between">
                    <span className="text-[12px] font-semibold">
                      {isZh ? "全部内置小组件" : "All Built-in Widgets"}
                    </span>
                    <span className="text-[10px] text-zinc-500 dark:text-zinc-400">
                      {isZh ? "拖拽或点击 + 添加到桌面" : "Drag or click + to pin"}
                    </span>
                  </div>
                  <div className="grid flex-1 grid-cols-2 gap-2.5 overflow-hidden">
                    {builtInCards.map((card) => (
                      <div
                        key={card.id}
                        className="flex flex-col justify-between rounded-[14px] border border-black/[0.08] bg-white p-2 shadow-[0_1px_3px_rgba(15,23,42,0.05)] transition-colors dark:border-white/10 dark:bg-[#242731]"
                      >
                        <div
                          className={`h-[64px] w-full overflow-hidden rounded-[10px] bg-gradient-to-br shadow-inner ${card.bg}`}
                        >
                          {card.preview}
                        </div>
                        <div className="mt-1.5 flex items-center justify-between gap-1">
                          <div className="min-w-0">
                            <div className="truncate text-[11px] font-semibold leading-tight">
                              {card.name}
                            </div>
                            <div className="font-micro text-[9px] text-zinc-500 dark:text-zinc-400">
                              {card.id}.rn · {card.size}
                            </div>
                          </div>
                          <span className="inline-flex h-5 shrink-0 items-center gap-0.5 rounded-full bg-[#007AFF]/[0.14] px-2 text-[9.5px] font-semibold text-[#007AFF] dark:bg-[#007AFF]/25 dark:text-sky-300">
                            <Plus className="h-2.5 w-2.5" />
                            {isZh ? "添加" : "Add"}
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              ) : (
                /* Widget Workshop & DIY Pane (1:1 with gallery_workshop.rs render_workshop_pane) */
                <div className="nano-pop-in flex min-h-0 flex-1 flex-col gap-2.5 overflow-hidden">
                  {/* Workshop Header */}
                  <div className="flex flex-wrap items-center justify-between gap-1.5">
                    <div>
                      <div className="text-[12.5px] font-semibold leading-tight">
                        {isZh ? "创意工坊 & DIY 小组件" : "Widget Workshop & DIY"}
                      </div>
                      <div className="text-[9.5px] text-zinc-600 dark:text-zinc-400">
                        {isZh
                          ? "纯 Rust Rune 沙盒运行时 · 保存 .rn 即 100ms 热重载"
                          : "Sandboxed Rune runtime · 100ms instant hot-reload"}
                      </div>
                    </div>
                    <div className="flex items-center gap-1">
                      <span className="inline-flex items-center gap-1 rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium dark:bg-white/10">
                        <RefreshCw className="h-2.5 w-2.5" />
                        {isZh ? "同步工坊" : "Sync"}
                      </span>
                      <span className="hidden items-center gap-1 rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium dark:bg-white/10 xl:inline-flex">
                        <FolderOpen className="h-2.5 w-2.5" />
                        {isZh ? "脚本目录" : "Dir"}
                      </span>
                      <span className="inline-flex items-center rounded-full bg-[#007AFF] px-2 py-0.5 text-[9.5px] font-semibold text-white">
                        {isZh ? "Dev: 开" : "Dev: On"}
                      </span>
                    </div>
                  </div>

                  {/* Quick DIY Starter Scaffolds (render_starter_section) */}
                  <div className="rounded-[12px] border border-black/[0.08] bg-white px-2.5 py-2 dark:border-white/10 dark:bg-[#242731]">
                    <div className="mb-1.5 flex items-center justify-between text-[10px] font-semibold">
                      <span>{isZh ? "快速创建 DIY 小组件" : "Create a DIY Widget"}</span>
                      <span className="font-micro text-[9px] text-zinc-500 dark:text-zinc-400">
                        %APPDATA%\rune-mac-shell\widgets\*.rn
                      </span>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      <span className="rounded-full bg-[#007AFF] px-2 py-0.5 text-[9.5px] font-semibold text-white">
                        {isZh ? "+ 打卡计数器" : "+ Counter"}
                      </span>
                      <span className="rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium dark:bg-white/10">
                        {isZh ? "+ 目标倒数日" : "+ Countdown"}
                      </span>
                      <span className="rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium dark:bg-white/10">
                        {isZh ? "+ API 看板" : "+ API Pulse"}
                      </span>
                    </div>
                  </div>

                  {/* Curated Community Workshop Catalog (registry.json 1:1) */}
                  <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden rounded-[12px] border border-black/[0.08] bg-white p-2.5 dark:border-white/10 dark:bg-[#242731]">
                    <div className="flex items-center justify-between text-[10.5px] font-semibold">
                      <span>{isZh ? "精选社区创意工坊" : "Curated Community Workshop"}</span>
                      <span className="font-micro text-[9px] text-zinc-500 dark:text-zinc-400">
                        registry.json · schema v1
                      </span>
                    </div>

                    {/* Featured Workshop Item #1: GitHub Repo Pulse */}
                    <div
                      className={`rounded-[11px] border p-2.5 transition-all ${
                        ghInstalled
                          ? "border-emerald-500/35 bg-emerald-500/[0.08]"
                          : "border-[#007AFF]/25 bg-[#f7f9fc] shadow-sm dark:bg-[#2a2d38]"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <Star className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                            <span className="truncate text-[11.5px] font-semibold">
                              GitHub Repo Pulse
                            </span>
                            <span className="hidden font-micro text-[9px] text-zinc-500 dark:text-zinc-400 xl:inline">
                              v1.0.0 · NanoDock Community
                            </span>
                          </div>
                          <p className="mt-0.5 truncate text-[10px] text-zinc-600 dark:text-zinc-300">
                            {isZh
                              ? "通过域名白名单拉取 GitHub 公开仓库的 Star、Fork 与状态数据。"
                              : "Fetch public GitHub stars & forks via allowlisted HTTPS."}
                          </p>
                        </div>
                        <button
                          type="button"
                          data-demo-id="w-review-gh"
                          className={`shrink-0 rounded-full px-2.5 py-1 text-[10px] font-semibold transition-all ${
                            ghInstalled
                              ? "bg-emerald-500 text-white"
                              : cursor.hoveredId === "w-review-gh"
                                ? "bg-[#0066d6] text-white ring-2 ring-[#007AFF]/40"
                                : "bg-[#007AFF] text-white shadow-sm"
                          }`}
                        >
                          {ghInstalled
                            ? isZh
                              ? "已安装 ✓"
                              : "Installed ✓"
                            : isZh
                              ? "审阅并安装"
                              : "Review & Install"}
                        </button>
                      </div>
                      <div className="mt-1.5 flex flex-wrap items-center gap-1 font-micro text-[9px]">
                        <span className="rounded-md bg-[#007AFF]/[0.14] px-1.5 py-0.5 font-semibold text-[#007AFF] dark:text-sky-300">
                          net.http
                        </span>
                        <span className="rounded-md bg-[#007AFF]/[0.14] px-1.5 py-0.5 font-semibold text-[#007AFF] dark:text-sky-300">
                          deep_link
                        </span>
                        <span className="rounded-md bg-emerald-500/[0.16] px-1.5 py-0.5 font-semibold text-emerald-700 dark:text-emerald-300">
                          api.github.com
                        </span>
                      </div>
                    </div>

                    {/* Workshop Item #2: Habit Counter */}
                    <div className="rounded-[10px] border border-black/[0.07] bg-[#f7f8fb] px-2.5 py-1.5 dark:border-white/[0.08] dark:bg-[#1e212a]">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <CheckCircle2 className="h-3 w-3 shrink-0 text-[#007AFF]" />
                          <span className="truncate text-[11px] font-semibold">
                            {isZh ? "习惯打卡计数器" : "Habit Counter"}
                          </span>
                          <span className="rounded bg-[#007AFF]/[0.12] px-1.5 py-0.5 font-micro text-[8.5px] font-semibold text-[#007AFF] dark:text-sky-300">
                            storage.kv
                          </span>
                        </div>
                        <span className="shrink-0 rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium text-zinc-600 dark:bg-white/10 dark:text-zinc-300">
                          {isZh ? "已固定桌面" : "Pinned"}
                        </span>
                      </div>
                    </div>

                    {/* Workshop Item #3: Year Progress */}
                    <div className="rounded-[10px] border border-black/[0.07] bg-[#f7f8fb] px-2.5 py-1.5 dark:border-white/[0.08] dark:bg-[#1e212a]">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <Clock className="h-3 w-3 shrink-0 text-indigo-500" />
                          <span className="truncate text-[11px] font-semibold">
                            {isZh ? "年度进度与倒计时" : "Year Progress"}
                          </span>
                          <span className="rounded bg-[#007AFF]/[0.12] px-1.5 py-0.5 font-micro text-[8.5px] font-semibold text-[#007AFF] dark:text-sky-300">
                            time
                          </span>
                        </div>
                        <span className="shrink-0 rounded-full bg-black/[0.07] px-2 py-0.5 text-[9.5px] font-medium text-zinc-600 dark:bg-white/10 dark:text-zinc-300">
                          {isZh ? "已固定桌面" : "Pinned"}
                        </span>
                      </div>
                    </div>
                  </div>
                </div>
              )}
            </div>
          </div>

          {/* 1:1 Pre-Install Sandbox Security Review Dialog (Act 2: 7500ms - 9650ms) */}
          {reviewDialogOpen ? (
            <div className="absolute inset-0 z-20 flex items-center justify-center rounded-[18px] bg-slate-950/35 p-4">
              <div className="nano-pop-in w-full max-w-[390px] rounded-[16px] border border-black/[0.12] bg-white p-4 text-zinc-900 shadow-[0_24px_56px_-10px_rgba(8,22,52,0.45)] dark:border-white/20 dark:bg-[#20232b] dark:text-zinc-50">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="flex h-7 w-7 items-center justify-center rounded-xl bg-[#007AFF]/[0.14] text-[#007AFF] dark:bg-[#007AFF]/25 dark:text-sky-300">
                      <ShieldCheck className="h-4 w-4" />
                    </span>
                    <div>
                      <div className="text-[12.5px] font-bold leading-tight">
                        {isZh ? "安装前沙盒安全审阅" : "Pre-Install Sandbox Review"}
                      </div>
                      <div className="font-micro text-[9.5px] text-zinc-500 dark:text-zinc-400">
                        workshop_github_pulse.rn · NanoDock Community
                      </div>
                    </div>
                  </div>
                  <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 font-micro text-[9px] font-semibold text-emerald-700 dark:text-emerald-300">
                    {isZh ? "AST 校验通过" : "AST Verified"}
                  </span>
                </div>

                {/* Manifest Permissions & Allowlisted Domains */}
                <div className="mt-3 space-y-2 rounded-xl border border-black/[0.08] bg-black/[0.03] p-2.5 font-micro text-[10px] dark:border-white/10 dark:bg-white/[0.05]">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-zinc-500 dark:text-zinc-400">permissions</span>
                    <div className="flex items-center gap-1">
                      <span className="rounded-md bg-[#007AFF]/[0.14] px-1.5 py-0.5 font-semibold text-[#007AFF] dark:text-sky-300">
                        &quot;net.http&quot;
                      </span>
                      <span className="rounded-md bg-[#007AFF]/[0.14] px-1.5 py-0.5 font-semibold text-[#007AFF] dark:text-sky-300">
                        &quot;deep_link&quot;
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-zinc-500 dark:text-zinc-400">allow_domains</span>
                    <span className="rounded-md bg-emerald-500/[0.16] px-1.5 py-0.5 font-semibold text-emerald-700 dark:text-emerald-300">
                      &quot;api.github.com&quot;
                    </span>
                  </div>
                  <div className="border-t border-black/[0.08] pt-2 text-[9.5px] text-zinc-600 dark:border-white/10 dark:text-zinc-300">
                    {isZh
                      ? "250,000 指令预算 · 4 MiB 堆隔离 · 禁止内网/磁盘访问"
                      : "250,000 op budget · 4 MiB heap · No disk/shell access"}
                  </div>
                </div>

                <div className="mt-3.5 flex items-center justify-end gap-2">
                  <span className="rounded-full bg-black/[0.07] px-3 py-1.5 text-[11px] font-medium text-zinc-700 dark:bg-white/10 dark:text-zinc-300">
                    {isZh ? "取消" : "Cancel"}
                  </span>
                  <button
                    type="button"
                    data-demo-id="w-confirm-install"
                    className={`inline-flex items-center gap-1 rounded-full bg-[#007AFF] px-3.5 py-1.5 text-[11px] font-semibold text-white shadow-md transition-transform ${
                      cursor.clicking && cursor.hoveredId === "w-confirm-install"
                        ? "scale-95"
                        : cursor.hoveredId === "w-confirm-install"
                          ? "ring-2 ring-[#007AFF]/45"
                          : ""
                    }`}
                  >
                    <Check className="h-3.5 w-3.5" />
                    {isZh ? "确认并安装" : "Confirm & Install"}
                  </button>
                </div>
              </div>
            </div>
          ) : null}
        </div>

        {/* RIGHT: Live Desktop Widgets Floating Directly on Glacial Pine-Snow Wallpaper */}
        <div className="flex min-h-0 flex-col justify-between gap-2.5">
          {/* 1. Open-Meteo Weather Medium Widget (weather_air.rn) */}
          <div
            className={`rounded-[22px] border px-3.5 py-3 transition-all duration-500 ${weatherStyle.surface}`}
          >
            <div className="flex items-start justify-between gap-2">
              <div>
                <div className="flex items-center gap-1 text-[12px] font-semibold leading-none">
                  <span>{isZh ? "成都" : "Chengdu"}</span>
                  <MapPin className="h-3 w-3 opacity-85" />
                </div>
                <div className="mt-1 text-[34px] font-light leading-none tracking-tight tabular-nums">
                  14°
                </div>
              </div>
              <div className="flex flex-col items-end text-right">
                <CloudSun
                  className={`h-4 w-4 ${
                    mode === "full" ? "text-amber-200" : ""
                  }`}
                />
                <span className="mt-1 text-[11px] font-semibold">
                  {isZh ? "晴朗微风" : "Mostly Clear"}
                </span>
                <span className={`text-[10px] tabular-nums ${weatherStyle.muted}`}>
                  {isZh ? "最高 17° · 最低 8°" : "H:17° L:8°"}
                </span>
              </div>
            </div>
            <div className={`my-2 border-t ${weatherStyle.divider}`} />
            <div className="grid grid-cols-4 gap-1.5 text-center text-[10px] tabular-nums">
              {(
                [
                  ["10:00", Sun, "13°"],
                  ["13:00", Sun, "16°"],
                  ["16:00", CloudSun, "15°"],
                  ["19:00", Cloud, "11°"],
                ] as const
              ).map(([hr, Icon, temp]) => (
                <div
                  key={hr}
                  className={`flex flex-col items-center gap-0.5 rounded-[9px] py-1 ${weatherStyle.platter}`}
                >
                  <span className={`text-[9.5px] ${weatherStyle.muted}`}>{hr}</span>
                  <Icon className="h-3 w-3 opacity-90" />
                  <span className="font-semibold">{temp}</span>
                </div>
              ))}
            </div>
          </div>

          {/* 2. Live System Telemetry Medium Widget (system_pulse.rn) */}
          <div
            className={`rounded-[22px] border px-3.5 py-2.5 transition-all duration-500 ${sysStyle.surface}`}
          >
            <div className="flex items-center justify-between text-[11.5px] font-semibold">
              <span className="inline-flex items-center gap-1.5">
                <Cpu
                  className={`h-3.5 w-3.5 ${
                    mode === "full" ? "text-[#007AFF] dark:text-[#40a8ff]" : ""
                  }`}
                />
                <span>{isZh ? "系统遥测" : "System Monitor"}</span>
              </span>
              <span className={`font-micro text-[10px] tabular-nums ${sysStyle.muted}`}>
                12.1/32 GB · 1s
              </span>
            </div>

            <div className="mt-2 grid grid-cols-3 gap-1.5 tabular-nums">
              {[
                { label: "CPU", val: `${cpuPct}%`, pct: cpuPct, bar: sysStyle.barCpu },
                { label: isZh ? "内存" : "RAM", val: `${ramPct}%`, pct: ramPct, bar: sysStyle.barRam },
                { label: "GPU", val: `${gpuPct}%`, pct: gpuPct, bar: sysStyle.barGpu },
              ].map((m) => (
                <div key={m.label} className={`rounded-[9px] px-2 py-1.5 ${sysStyle.platter}`}>
                  <div className="flex items-center justify-between text-[9.5px]">
                    <span className={sysStyle.muted}>{m.label}</span>
                    <span className="font-bold">{m.val}</span>
                  </div>
                  <div className="mt-1 h-1 w-full overflow-hidden rounded-full bg-black/10 dark:bg-white/15">
                    <div
                      className={`h-full rounded-full transition-all duration-300 ${m.bar}`}
                      style={{ width: `${m.pct}%` }}
                    />
                  </div>
                </div>
              ))}
            </div>

            {/* Live animated LTTB telemetry sparkline */}
            <svg viewBox="0 0 260 36" className="mt-1.5 h-8 w-full overflow-visible" aria-hidden>
              <defs>
                <linearGradient id="nano-sys-spark-fill" x1="0" y1="0" x2="0" y2="1">
                  <stop
                    offset="0%"
                    stopColor={sysStyle.sparkStroke}
                    stopOpacity={mode === "mono" ? 0.2 : 0.28}
                  />
                  <stop offset="100%" stopColor={sysStyle.sparkStroke} stopOpacity={0} />
                </linearGradient>
              </defs>
              <polygon points={sparkArea} fill="url(#nano-sys-spark-fill)" />
              <polyline
                points={sparkPoints}
                fill="none"
                stroke={sysStyle.sparkStroke}
                strokeWidth="2.2"
                strokeLinecap="round"
                strokeLinejoin="round"
                className="dark:hidden"
              />
              <polyline
                points={sparkPoints}
                fill="none"
                stroke={sysStyle.sparkStrokeDark}
                strokeWidth="2.2"
                strokeLinecap="round"
                strokeLinejoin="round"
                className="hidden dark:inline"
              />
            </svg>
          </div>

          {/* 3. Two Small (2x2) Widgets Side-by-Side: Habit Counter + Year Progress */}
          <div className="grid grid-cols-2 gap-2.5">
            {/* Interactive Habit Counter (workshop_habit_counter.rn) */}
            <div
              className={`relative flex flex-col justify-between rounded-[22px] border p-3 transition-all duration-500 ${habitStyle.surface}`}
            >
              <div className="flex items-center justify-between gap-1">
                <span className="inline-flex items-center gap-1 truncate text-[11px] font-semibold">
                  <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                  <span className="truncate">{isZh ? "习惯打卡" : "Habit"}</span>
                </span>
                {showHotReloadBadge ? (
                  <span className="nano-pop-in inline-flex shrink-0 items-center gap-0.5 rounded-full bg-emerald-400/25 px-1.5 py-0.5 font-micro text-[8px] font-semibold text-white ring-1 ring-emerald-300/50">
                    <Zap className="h-2.5 w-2.5" />
                    {isZh ? "100ms 热重载" : "100ms Hot"}
                  </span>
                ) : (
                  <span className={`rounded-full px-1.5 py-0.5 font-micro text-[9px] font-semibold tabular-nums ${habitStyle.platter}`}>
                    {habitCount}
                  </span>
                )}
              </div>

              <div className="my-2 flex items-center gap-2.5">
                <svg viewBox="0 0 48 48" className="h-11 w-11 shrink-0 -rotate-90" aria-hidden>
                  <circle
                    cx="24"
                    cy="24"
                    r={habitR}
                    fill="none"
                    strokeWidth="4.5"
                    className={habitStyle.ringTrack}
                  />
                  <circle
                    cx="24"
                    cy="24"
                    r={habitR}
                    fill="none"
                    strokeWidth="4.5"
                    strokeLinecap="round"
                    strokeDasharray={habitCirc}
                    strokeDashoffset={habitOffset}
                    className={`transition-all duration-300 ${habitStyle.ringStroke}`}
                  />
                </svg>
                <div className="min-w-0">
                  <div
                    className={`text-[22px] font-bold leading-none tabular-nums transition-transform duration-150 ${
                      habitJustPressed ? "scale-[1.12]" : "scale-100"
                    }`}
                  >
                    {habitCount}
                  </div>
                  <div className={`mt-0.5 truncate text-[9.5px] tabular-nums ${habitStyle.muted}`}>
                    {isZh ? `今日目标 ${habitCount}/8` : `Goal ${habitCount}/8`}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  data-demo-id="w-habit-plus"
                  className={`inline-flex flex-1 items-center justify-center gap-0.5 rounded-lg py-1 text-[10.5px] font-bold transition-transform duration-150 ${habitStyle.btnPrimary} ${
                    habitJustPressed ? "scale-[0.92]" : "scale-100"
                  }`}
                >
                  <Plus className="h-3 w-3" />1
                </button>
                <span
                  className={`inline-flex items-center justify-center rounded-lg px-2 py-1 text-[10px] font-medium ${habitStyle.btnSecondary}`}
                >
                  <RotateCcw className="h-3 w-3" />
                </span>
              </div>
            </div>

            {/* Year Progress Ring Gauge (workshop_year_progress.rn) */}
            <div
              className={`flex flex-col justify-between rounded-[22px] border p-3 transition-all duration-500 ${yearStyle.surface}`}
            >
              <div className="flex items-center justify-between gap-1">
                <span className="inline-flex items-center gap-1 truncate text-[11px] font-semibold">
                  <Timer className="h-3.5 w-3.5 shrink-0" />
                  <span className="truncate">{isZh ? "年度进度" : "Year"}</span>
                </span>
                <span className={`rounded-full px-1.5 py-0.5 font-micro text-[9px] font-semibold tabular-nums ${yearStyle.platter}`}>
                  2026
                </span>
              </div>

              <div className="my-2 flex items-center gap-2.5">
                <svg viewBox="0 0 48 48" className="h-11 w-11 shrink-0 -rotate-90" aria-hidden>
                  <circle
                    cx="24"
                    cy="24"
                    r={yearR}
                    fill="none"
                    strokeWidth="4.5"
                    className={yearStyle.ringTrack}
                  />
                  <circle
                    cx="24"
                    cy="24"
                    r={yearR}
                    fill="none"
                    strokeWidth="4.5"
                    strokeLinecap="round"
                    strokeDasharray={yearCirc}
                    strokeDashoffset={yearOffset}
                    className={`transition-all duration-500 ${yearStyle.ringStroke}`}
                  />
                </svg>
                <div className="min-w-0">
                  <div className="text-[20px] font-bold leading-none tabular-nums">97%</div>
                  <div className={`mt-0.5 truncate text-[9.5px] ${yearStyle.muted}`}>
                    {isZh ? "今年剩余 9 天" : "9 days left"}
                  </div>
                </div>
              </div>

              <div className={`flex items-center justify-between font-micro text-[9.5px] tabular-nums ${yearStyle.muted}`}>
                <span>2026-12-22</span>
                <span>year.rn</span>
              </div>
            </div>
          </div>

          {/* 4. Open Desktop Grid Slot -> GitHub Repo Pulse flies in upon Confirm & Install (Act 2) */}
          <div className="min-h-[82px]">
            {ghInstalled ? (
              <div
                className={`nano-pop-in flex h-full flex-col justify-between rounded-[22px] border px-3.5 py-2.5 transition-all duration-500 ${ghStyle.surface}`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold">
                    <Sparkles className="h-3.5 w-3.5 text-emerald-200" />
                    <span>{isZh ? "GitHub 看板" : "GitHub Pulse"}</span>
                    <span className={`font-micro text-[9.5px] font-normal ${ghStyle.muted}`}>
                      DimoADE/NanoDock
                    </span>
                  </span>
                  <span className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 font-micro text-[9px] font-semibold ${ghStyle.platter}`}>
                    {ghSynced
                      ? isZh
                        ? "实时已同步"
                        : "Live synced"
                      : isZh
                        ? "同步中…"
                        : "Syncing…"}
                  </span>
                </div>

                <div className="mt-1.5 flex items-end justify-between gap-2 tabular-nums">
                  <div className="flex items-center gap-4">
                    <div className="flex items-baseline gap-1.5">
                      <Star className="h-3.5 w-3.5 self-center text-amber-300" />
                      <span className="text-[19px] font-bold leading-none">
                        {ghSynced ? "1,482" : "--"}
                      </span>
                      <span className={`text-[9.5px] ${ghStyle.muted}`}>Stars</span>
                    </div>
                    <div className="flex items-baseline gap-1.5">
                      <GitFork className="h-3.5 w-3.5 self-center opacity-85" />
                      <span className="text-[19px] font-bold leading-none">
                        {ghSynced ? "128" : "--"}
                      </span>
                      <span className={`text-[9.5px] ${ghStyle.muted}`}>Forks</span>
                    </div>
                  </div>
                  <span className={`inline-flex items-center gap-0.5 rounded-full px-2 py-0.5 text-[9.5px] font-semibold ${ghStyle.btnPrimary}`}>
                    {isZh ? "打开" : "Open"}
                    <ArrowUpRight className="h-2.5 w-2.5" />
                  </span>
                </div>
              </div>
            ) : (
              /* Subtle transparent desktop grid slot showing the glacial wallpaper behind */
              <div className="flex h-full items-center justify-between rounded-[22px] border border-dashed border-white/40 bg-white/10 px-4 py-3 text-[10.5px] text-white/85 backdrop-blur-[2px] dark:border-white/20 dark:bg-black/15">
                <span className="inline-flex items-center gap-2 font-medium drop-shadow-[0_1px_2px_rgba(0,0,0,0.35)]">
                  <Layers className="h-3.5 w-3.5" />
                  {isZh ? "桌面智能网格槽位 · 等待创意工坊安装" : "Desktop Smart Grid Slot · Ready for Workshop"}
                </span>
                <span className="font-micro text-[9.5px] opacity-85">180 DIP</span>
              </div>
            )}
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
