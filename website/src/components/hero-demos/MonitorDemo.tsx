"use client";

import {
  Activity,
  CheckCircle2,
  ChevronDown,
  Cpu,
  Gauge,
  HardDrive,
  Layers,
  LayoutGrid,
  List,
  Lock,
  MemoryStick,
  Minus,
  Play,
  Plug,
  Search,
  Settings,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Square,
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

const TOTAL_MS = 17000;

/**
 * 17-second choreographed NanoMonitor demo timeline:
 * - Act 1 (0–5.5s): Hardware Overview matching `all.png` pixel-for-pixel with live 60fps waveforms & P1 core spike
 * - Act 2 (5.5–10.0s): Switch to Ports tab -> click "释放端口" on TCP :3200 -> animated row removal & status toast
 * - Act 3 (10.0–13.5s): Click protected System (PID 4) -> authentic `terminate_pid_safely` safety guardrail banner
 * - Act 4 (13.5–17.0s): Switch to Governor (Dry-Run) -> user-mode EcoQoS simulation rules & live audit stream
 */
const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1: Inspect live CPU P1 spike & RTX 5060 telemetry in Overview
  { at: 0, target: "mon-card-cpu", offsetX: 36, offsetY: -6 },
  { at: 2300, target: "mon-card-gpu", offsetX: 28, offsetY: 4 },
  // Transition to Act 2: Move to sidebar "端口占用" and click at 5.5s
  { at: 4650, target: "mon-nav-ports", clickAt: 5500 },
  // Act 2: Move to TCP :3200 "释放端口" button and click at 7.4s
  { at: 6450, target: "mon-release-3200", clickAt: 7400 },
  // Act 3: Move to System (PID 4) action button and click at 10.2s -> Guardrail intercepts
  { at: 9350, target: "mon-release-4", clickAt: 10200 },
  // Transition to Act 4: Move to sidebar "资源调度 (演练)" and click at 13.5s
  { at: 12700, target: "mon-nav-governor", clickAt: 13500 },
  // Act 4: Inspect live Dry-Run EcoQoS audit entry before seamless loop
  { at: 14950, target: "mon-gov-audit-live", offsetX: 40, offsetY: 0 },
];

type ActiveTab = "overview" | "ports" | "governor";

type PortRow = {
  id: string;
  protocol: "TCP" | "UDP";
  localAddr: string;
  localPort: number;
  remoteAddr: string;
  state: "LISTEN" | "BOUND";
  pid: number;
  processName: string;
  cpuPct: string;
  memLabel: string;
  isProtected: boolean;
  demoReleaseId?: string;
};

const PORT_ROWS: readonly PortRow[] = [
  {
    id: "port-3200",
    protocol: "TCP",
    localAddr: "127.0.0.1",
    localPort: 3200,
    remoteAddr: "0.0.0.0",
    state: "LISTEN",
    pid: 18420,
    processName: "node.exe",
    cpuPct: "4.2%",
    memLabel: "486 MB",
    isProtected: false,
    demoReleaseId: "mon-release-3200",
  },
  {
    id: "port-5173",
    protocol: "TCP",
    localAddr: "127.0.0.1",
    localPort: 5173,
    remoteAddr: "0.0.0.0",
    state: "LISTEN",
    pid: 22104,
    processName: "vite.exe",
    cpuPct: "2.8%",
    memLabel: "264 MB",
    isProtected: false,
  },
  {
    id: "port-5432",
    protocol: "TCP",
    localAddr: "127.0.0.1",
    localPort: 5432,
    remoteAddr: "0.0.0.0",
    state: "LISTEN",
    pid: 6420,
    processName: "postgres.exe",
    cpuPct: "1.9%",
    memLabel: "412 MB",
    isProtected: false,
  },
  {
    id: "port-445",
    protocol: "TCP",
    localAddr: "0.0.0.0",
    localPort: 445,
    remoteAddr: "0.0.0.0",
    state: "LISTEN",
    pid: 4,
    processName: "System",
    cpuPct: "1.5%",
    memLabel: "148 MB",
    isProtected: true,
    demoReleaseId: "mon-release-4",
  },
  {
    id: "port-5353",
    protocol: "UDP",
    localAddr: "0.0.0.0",
    localPort: 5353,
    remoteAddr: "*",
    state: "BOUND",
    pid: 5240,
    processName: "chrome.exe",
    cpuPct: "6.4%",
    memLabel: "1.94 GB",
    isProtected: false,
  },
];

/**
 * Generates smooth Catmull-Rom-like cubic SVG stroke & filled area paths,
 * matching `charts/sparkline.rs` (`catmull_rom_subdivide` + area fill).
 */
function buildSparklinePaths(
  values: readonly number[],
  width: number,
  height: number,
  minVal: number,
  maxVal: number,
  padY = 4,
): { line: string; area: string; lastX: number; lastY: number } {
  const n = values.length;
  if (n < 2) {
    return { line: "", area: "", lastX: 0, lastY: height - padY };
  }
  const span = Math.max(0.0001, maxVal - minVal);
  const usableH = Math.max(1, height - padY * 2);
  const pts: Array<[number, number]> = values.map((v, i) => {
    const x = 1.5 + (i / (n - 1)) * (width - 3);
    const norm = Math.max(0, Math.min(1, (v - minVal) / span));
    const y = height - padY - norm * usableH;
    return [x, y];
  });

  let line = `M ${pts[0][0].toFixed(1)},${pts[0][1].toFixed(1)}`;
  for (let i = 0; i < n - 1; i += 1) {
    const p0 = pts[Math.max(0, i - 1)];
    const p1 = pts[i];
    const p2 = pts[i + 1];
    const p3 = pts[Math.min(n - 1, i + 2)];

    const cp1x = p1[0] + (p2[0] - p0[0]) / 6;
    const cp1y = Math.max(padY, Math.min(height - padY, p1[1] + (p2[1] - p0[1]) / 6));
    const cp2x = p2[0] - (p3[0] - p1[0]) / 6;
    const cp2y = Math.max(padY, Math.min(height - padY, p2[1] - (p3[1] - p1[1]) / 6));

    line += ` C ${cp1x.toFixed(1)},${cp1y.toFixed(1)} ${cp2x.toFixed(1)},${cp2y.toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }

  const last = pts[n - 1];
  const area = `${line} L ${last[0].toFixed(1)},${height.toFixed(1)} L ${pts[0][0].toFixed(1)},${height.toFixed(1)} Z`;
  return { line, area, lastX: last[0], lastY: last[1] };
}

function clamp(v: number, lo: number, hi: number) {
  return Math.max(lo, Math.min(hi, v));
}

export function MonitorDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Active tab state driven by 17s choreographed timeline
  const activeTab: ActiveTab =
    elapsed < 5500 ? "overview" : elapsed < 13500 ? "ports" : "governor";

  // Act 2 & Act 3 interaction states
  const port3200Releasing = elapsed >= 7400 && elapsed < 7760;
  const port3200Removed = elapsed >= 7760;
  const releaseToastVisible =
    activeTab === "ports" && elapsed >= 7520 && elapsed < 10150;
  const guardTriggered = activeTab === "ports" && elapsed >= 10200;

  // Act 4 live Dry-Run audit event arrival
  const liveAuditArrived = elapsed >= 14550;

  // Live 60fps scrolling phase
  const phase = elapsed / 520;

  // Dynamic P-Core P1 spike envelope in Act 1 (starts at 9.1% like all.png, surges to 78.4% at ~2.9s, then settles)
  const spikeBell =
    elapsed >= 1300 && elapsed <= 4800
      ? Math.pow(Math.sin(((elapsed - 1300) / 3500) * Math.PI), 1.45)
      : 0;
  const p1PeakPct = 9.1 + spikeBell * 69.3 + Math.sin(phase * 1.4) * 0.9;
  const p1IsBottleneck = p1PeakPct >= 62;
  const cpuKernelPct = 1.5 + spikeBell * 1.1 + Math.sin(phase * 0.9) * 0.18;
  const cpuTotalPct = 6.0 + spikeBell * 16.4 + Math.sin(phase * 1.1) * 0.7;

  // GPU RTX 5060 live telemetry (anchored to all.png: 9.9%, 3D 10% · Video 9% · Copy 0%)
  const gpuPct = 9.9 + Math.sin(phase * 0.75) * 1.3;
  const gpu3d = Math.round(10 + Math.sin(phase * 0.75) * 1.6);
  const gpuVideo = Math.round(9 + Math.cos(phase * 0.6) * 1.2);
  const gpuCopy = Math.max(0, Math.round(0.3 + Math.sin(phase * 1.3) * 0.6));

  // Disk live R/W rates (anchored to all.png: R 30.2 KB/s · W 29.0 KB/s, total ~59 KB/s)
  const diskReadKbs = 30.2 + Math.max(0, Math.sin(phase * 2.1)) * 18.4;
  const diskWriteKbs = 29.0 + Math.max(0, Math.cos(phase * 1.7 + 0.8)) * 9.6;
  const diskTotalKbs = diskReadKbs + diskWriteKbs;

  // Network WLAN live rates (anchored to all.png: 192.168.31.101 · 433 Mbps, ~2 KB/s)
  const netDownKbs = 1.8 + Math.max(0, Math.sin(phase * 1.35)) * 2.6;
  const netUpKbs = 0.6 + Math.max(0, Math.cos(phase * 1.1 + 1.2)) * 0.9;
  const netTotalKbs = Math.max(1, Math.round(netDownKbs + netUpKbs));

  // Generate 36-point smooth scrolling histories matching `all.png` silhouettes
  const N = 36;
  const cpuTotalSeries: number[] = [];
  const cpuKernelSeries: number[] = [];
  const memSeries: number[] = [];
  const gpuSeries: number[] = [];
  const diskReadSeries: number[] = [];
  const diskWriteSeries: number[] = [];
  const netDownSeries: number[] = [];
  const netUpSeries: number[] = [];

  for (let i = 0; i < N; i += 1) {
    const t = i / (N - 1);
    const s = i * 0.34 + phase;

    // CPU: low steady ~8-12% with right-edge P1 surge wave
    const surgeInfluence = Math.max(0, (t - 0.52) / 0.48) * spikeBell;
    const cTot = clamp(
      8.5 + Math.sin(s * 0.65) * 2.2 + Math.cos(s * 1.1) * 1.1 + surgeInfluence * 36,
      3,
      92,
    );
    const cKer = clamp(
      1.6 + Math.sin(s * 0.5 + 0.7) * 0.5 + surgeInfluence * 5.2,
      0.8,
      24,
    );
    cpuTotalSeries.push(cTot);
    cpuKernelSeries.push(cKer);

    // Memory: crisp flat green line at ~37.4% (11.94 / 31.90 GB, exact all.png silhouette)
    memSeries.push(clamp(37.4 + Math.sin(s * 0.18) * 0.55, 34, 42));

    // GPU RTX 5060: gentle emerald curve around ~10–14%
    gpuSeries.push(
      clamp(10.5 + Math.sin(s * 0.52) * 2.8 + Math.cos(s * 0.95) * 1.4, 4, 34),
    );

    // Disk Throughput: characteristic periodic spiky blue read bursts + low orange write baseline (matching all.png)
    const burstCycle = ((i * 0.24 + phase * 0.42) % 1 + 1) % 1;
    const spike = Math.exp(-Math.pow((burstCycle - 0.5) / 0.13, 2)) * 58;
    const rVal = clamp(6 + spike + Math.sin(s * 1.8) * 2.5, 2, 86);
    const wVal = clamp(5 + Math.exp(-Math.pow((burstCycle - 0.62) / 0.18, 2)) * 14, 1.5, 36);
    diskReadSeries.push(rVal);
    diskWriteSeries.push(wVal);

    // Network WLAN: twin emerald hills + lower violet-blue upload wave (matching all.png)
    const hillA = Math.exp(-Math.pow((((i * 0.11 + phase * 0.22) % 1 + 1) % 1 - 0.28) / 0.11, 2)) * 46;
    const hillB = Math.exp(-Math.pow((((i * 0.11 + phase * 0.22) % 1 + 1) % 1 - 0.68) / 0.12, 2)) * 62;
    const dl = clamp(7 + hillA + hillB + Math.sin(s * 1.4) * 3.2, 3, 92);
    const ul = clamp(4.5 + Math.max(0, Math.sin(s * 0.72 + 1.1)) * 16 + Math.cos(s * 1.3) * 2.2, 2, 38);
    netDownSeries.push(dl);
    netUpSeries.push(ul);
  }

  const cpuSpark = buildSparklinePaths(cpuTotalSeries, 240, 48, 0, 100, 3);
  const cpuKerSpark = buildSparklinePaths(cpuKernelSeries, 240, 48, 0, 100, 3);
  const memSpark = buildSparklinePaths(memSeries, 240, 38, 0, 100, 3);
  const gpuSpark = buildSparklinePaths(gpuSeries, 240, 48, 0, 100, 3);
  const diskReadSpark = buildSparklinePaths(diskReadSeries, 240, 48, 0, 95, 3);
  const diskWriteSpark = buildSparklinePaths(diskWriteSeries, 240, 48, 0, 95, 3);
  const netDownSpark = buildSparklinePaths(netDownSeries, 520, 44, 0, 100, 3);
  const netUpSpark = buildSparklinePaths(netUpSeries, 520, 44, 0, 100, 3);

  const activePortCount = port3200Removed ? 4 : 5;
  const visiblePorts = PORT_ROWS.filter((p) => !(port3200Removed && p.id === "port-3200"));

  const tabTitle =
    activeTab === "overview"
      ? isZh
        ? "概览"
        : "Overview"
      : activeTab === "ports"
        ? isZh
          ? "端口占用"
          : "Ports"
        : isZh
          ? "资源调度"
          : "Governor";

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoMonitor"
      fpsText="60 fps"
      cpuText={`P1 ${p1PeakPct.toFixed(1)}%`}
      locale={locale}
    >
      <div className="flex flex-1 items-center justify-center overflow-hidden p-2.5 sm:p-4 lg:p-5">
        {/* 1:1 NanoMonitor v2 Solid Native Window */}
        <div className="relative flex h-full max-h-[592px] w-full max-w-[1040px] overflow-hidden rounded-[18px] border border-black/[0.12] bg-[#f4f6fa] text-[#14161c] shadow-[0_28px_72px_-16px_rgba(8,26,58,0.42),0_6px_20px_-4px_rgba(8,26,58,0.16)] dark:border-white/[0.14] dark:bg-[#161922] dark:text-[#f6f8fc]">
          {/* Left Solid Sidebar (matching sidebar.rs & all.png) */}
          <aside className="hidden w-[198px] shrink-0 flex-col justify-between border-r border-black/[0.06] bg-white px-2 py-2.5 dark:border-white/[0.09] dark:bg-[#1d202b] sm:flex lg:w-[208px]">
            <div className="flex min-h-0 flex-col gap-2 overflow-hidden">
              {/* Section 1: 总览与进程 */}
              <div>
                <p className="px-2 pb-0.5 text-[10px] font-semibold tracking-tight text-[#6c7484]/90 dark:text-[#949cac]/80">
                  {isZh ? "总览与进程" : "Overview & Processes"}
                </p>
                <div className="space-y-[1px]">
                  <SidebarItem
                    demoId="mon-nav-overview"
                    icon={<LayoutGrid className="h-3.5 w-3.5" />}
                    label={isZh ? "概览" : "Overview"}
                    badge={isZh ? "大盘" : "Dash"}
                    selected={activeTab === "overview"}
                    hovered={cursor.hoveredId === "mon-nav-overview"}
                  />
                  <SidebarItem
                    icon={<List className="h-3.5 w-3.5" />}
                    label={isZh ? "全部进程" : "All Processes"}
                    badge="246"
                    selected={false}
                  />
                </div>
              </div>

              {/* Section 2: 硬件设备 (exact rows from all.png + sidebar.rs) */}
              <div>
                <p className="px-2 pb-0.5 text-[10px] font-semibold tracking-tight text-[#6c7484]/90 dark:text-[#949cac]/80">
                  {isZh ? "硬件设备" : "Hardware Devices"}
                </p>
                <div className="space-y-[1px]">
                  <SidebarItem
                    icon={<Cpu className="h-3.5 w-3.5" />}
                    label="CPU"
                    badge={`${Math.round(cpuTotalPct)}%`}
                    selected={false}
                  />
                  <SidebarItem
                    icon={<MemoryStick className="h-3.5 w-3.5" />}
                    label={isZh ? "内存" : "Memory"}
                    badge="37%"
                    selected={false}
                  />
                  <SidebarItem
                    icon={<Layers className="h-3.5 w-3.5" />}
                    label="GPU"
                    badge={`${Math.round(gpuPct)}%`}
                    selected={false}
                  />
                  <SidebarItem
                    icon={<HardDrive className="h-3.5 w-3.5" />}
                    label={isZh ? "磁盘" : "Disk"}
                    badge={`${Math.round(diskTotalKbs)} KB/s`}
                    selected={false}
                  />
                  <SidebarItem
                    icon={<Activity className="h-3.5 w-3.5" />}
                    label={isZh ? "网络" : "Network"}
                    badge={`${netTotalKbs} KB/s`}
                    selected={false}
                  />
                </div>
              </div>

              {/* Section 3: 管理与诊断 (exact rows from all.png + sidebar.rs) */}
              <div>
                <p className="px-2 pb-0.5 text-[10px] font-semibold tracking-tight text-[#6c7484]/90 dark:text-[#949cac]/80">
                  {isZh ? "管理与诊断" : "Management & Diagnostics"}
                </p>
                <div className="space-y-[1px]">
                  <SidebarItem
                    icon={<Play className="h-3.5 w-3.5" />}
                    label={isZh ? "启动项" : "Startup"}
                    badge="3/4"
                    selected={false}
                  />
                  <SidebarItem
                    icon={<SlidersHorizontal className="h-3.5 w-3.5" />}
                    label={isZh ? "系统服务" : "Services"}
                    badge="3"
                    selected={false}
                  />
                  <SidebarItem
                    demoId="mon-nav-ports"
                    icon={<Plug className="h-3.5 w-3.5" />}
                    label={isZh ? "端口占用" : "Ports"}
                    badge={String(activePortCount)}
                    selected={activeTab === "ports"}
                    hovered={cursor.hoveredId === "mon-nav-ports"}
                  />
                  <SidebarItem
                    demoId="mon-nav-governor"
                    icon={<Gauge className="h-3.5 w-3.5" />}
                    label={isZh ? "资源调度" : "Governor"}
                    badge={isZh ? "演练" : "Dry-Run"}
                    badgeTone="amber"
                    selected={activeTab === "governor"}
                    hovered={cursor.hoveredId === "mon-nav-governor"}
                  />
                </div>
              </div>
            </div>

            {/* Sidebar Footer (takeover pill + gear, interval popup + privilege) */}
            <div className="mt-1.5 flex shrink-0 flex-col gap-1.5 border-t border-black/[0.06] px-1 pt-2 dark:border-white/[0.08]">
              <div className="flex items-center justify-between gap-1.5">
                <span className="inline-flex h-[19px] items-center gap-1.5 rounded-full border border-[#189840]/35 bg-[#28b04e]/14 px-2 text-[10px] font-semibold text-[#148e3a] dark:border-[#34d760]/40 dark:bg-[#30d158]/16 dark:text-[#44de76]">
                  <span className="h-1.5 w-1.5 rounded-full bg-current" />
                  {isZh ? "已接管" : "Taken Over"}
                </span>
                <span className="flex h-5 w-5 items-center justify-center rounded-md text-[#6c7484] dark:text-[#949cac]">
                  <Settings className="h-3 w-3" />
                </span>
              </div>
              <div className="flex items-center justify-between gap-1 text-[10px] text-[#6c7484] dark:text-[#949cac]">
                <span className="inline-flex items-center gap-1 rounded-full border border-black/[0.08] bg-black/[0.03] px-2 py-0.5 font-medium text-[#444c5c] tabular-nums dark:border-white/[0.1] dark:bg-white/[0.06] dark:text-[#c4ccda]">
                  {isZh ? "1 秒" : "1s"}
                  <ChevronDown className="h-2.5 w-2.5 opacity-70" />
                </span>
                <span className="inline-flex items-center gap-1 truncate">
                  <Lock className="h-2.5 w-2.5 shrink-0 opacity-75" />
                  <span className="truncate">{isZh ? "标准权限" : "Standard"}</span>
                </span>
              </div>
            </div>
          </aside>

          {/* Right Main Window Content Area */}
          <div className="relative flex min-w-0 flex-1 flex-col overflow-hidden">
            {/* Unified Toolbar (matching view.rs & toolbar.rs with Win caption controls) */}
            <header className="flex h-[40px] shrink-0 items-center justify-between border-b border-black/[0.06] bg-white px-3.5 dark:border-white/[0.08] dark:bg-[#1a1d27]">
              <div className="flex items-center gap-2">
                <h3 className="text-[13.5px] font-semibold tracking-tight text-[#14161c] dark:text-[#f6f8fc]">
                  {tabTitle}
                </h3>
                {activeTab === "overview" ? (
                  <span className="hidden rounded-full border border-black/[0.07] bg-white/80 px-2 py-0.5 text-[10px] font-medium text-[#6c7484] tabular-nums dark:border-white/[0.1] dark:bg-white/[0.06] dark:text-[#949cac] md:inline-flex">
                    {isZh ? "实时 60fps 硬件遥测" : "Live 60fps Telemetry"}
                  </span>
                ) : activeTab === "ports" ? (
                  <span className="hidden rounded-full border border-[#0072eb]/25 bg-[#0072eb]/10 px-2 py-0.5 text-[10px] font-semibold text-[#0072eb] tabular-nums dark:border-[#40a8ff]/30 dark:bg-[#40a8ff]/15 dark:text-[#40a8ff] md:inline-flex">
                    {isZh ? `${activePortCount} 个监听端口` : `${activePortCount} Active Ports`}
                  </span>
                ) : (
                  <span className="hidden rounded-full border border-[#ca6e00]/30 bg-[#e88600]/14 px-2 py-0.5 text-[10px] font-semibold text-[#bc6200] dark:border-[#ffb430]/35 dark:bg-[#ff9f0a]/18 dark:text-[#ffbc42] md:inline-flex">
                    {isZh ? "用户态演练模式" : "User-Mode Dry-Run"}
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2.5">
                {activeTab !== "overview" ? (
                  <div className="hidden h-[24px] w-[166px] items-center gap-1.5 rounded-full border border-black/[0.09] bg-white/85 px-2.5 text-[10.5px] text-[#6c7484] dark:border-white/[0.12] dark:bg-white/[0.07] dark:text-[#949cac] md:flex">
                    <Search className="h-3 w-3 shrink-0 opacity-70" />
                    <span className="truncate">
                      {isZh ? "搜索进程、PID 或端口" : "Search process, PID, or port"}
                    </span>
                  </div>
                ) : null}

                {/* Authentic Windows Caption Controls (pin_top_right_controls in view.rs & all.png) */}
                <div className="flex items-center gap-1 pl-1 text-[#444c5c] dark:text-[#c4ccda]">
                  <span className="flex h-6 w-6 items-center justify-center rounded-md opacity-70">
                    <Minus className="h-3 w-3" />
                  </span>
                  <span className="flex h-6 w-6 items-center justify-center rounded-md opacity-70">
                    <Square className="h-2.5 w-2.5" />
                  </span>
                  <span className="flex h-6 w-6 items-center justify-center rounded-md opacity-70">
                    <X className="h-3 w-3" />
                  </span>
                </div>
              </div>
            </header>

            {/* Floating Status Banner Toast (matches overlays.rs build_status_banner) */}
            {releaseToastVisible ? (
              <div
                key="toast-release"
                className="nano-pop-in pointer-events-none absolute right-3.5 top-[48px] z-30 flex max-w-[390px] items-center gap-2 rounded-[10px] border border-[#148e3a]/35 bg-white px-3 py-2 text-[11px] font-medium text-[#14161c] shadow-[0_14px_34px_-8px_rgba(15,23,42,0.28)] dark:border-[#44de76]/40 dark:bg-[#2c2f39] dark:text-[#f6f8fc]"
              >
                <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[#28b04e]/15 text-[#148e3a] dark:bg-[#30d158]/20 dark:text-[#44de76]">
                  <CheckCircle2 className="h-3.5 w-3.5" />
                </span>
                <span className="leading-snug tabular-nums">
                  {isZh
                    ? "已优雅终止 node.exe (PID 18420)，端口 TCP :3200 已释放"
                    : "Gracefully closed node.exe (PID 18420); TCP :3200 released"}
                </span>
              </div>
            ) : null}

            {guardTriggered ? (
              <div
                key="toast-guard"
                className="nano-pop-in pointer-events-none absolute right-3.5 top-[48px] z-30 flex max-w-[420px] items-center gap-2 rounded-[10px] border border-[#d02424]/40 bg-white px-3 py-2 text-[11px] font-medium text-[#14161c] shadow-[0_16px_38px_-8px_rgba(208,36,36,0.28)] dark:border-[#ff5c58]/45 dark:bg-[#2c2f39] dark:text-[#f6f8fc]"
              >
                <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[#dc2c2c]/14 text-[#d02424] dark:bg-[#ff453a]/20 dark:text-[#ff5c58]">
                  <ShieldAlert className="h-3.5 w-3.5" />
                </span>
                <span className="leading-snug">
                  <strong className="font-micro font-semibold text-[#d02424] dark:text-[#ff5c58]">
                    terminate_pid_safely
                  </strong>{" "}
                  {isZh
                    ? "安全护栏已拦截：禁止终止 System (PID 4)"
                    : "guardrail blocked: System (PID 4) is protected"}
                </span>
              </div>
            ) : null}

            {/* ============================================================== */}
            {/* ACT 1: HARDWARE OVERVIEW (1:1 overview_view.rs + all.png)      */}
            {/* ============================================================== */}
            {activeTab === "overview" ? (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden p-2.5 sm:gap-2.5 sm:p-3">
                {/* Summary Banner (build_summary_banner) */}
                <div className="flex shrink-0 items-center justify-between gap-3 rounded-[12px] border border-black/[0.08] bg-white px-3 py-1.5 dark:border-white/[0.1] dark:bg-[#22252e]">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                        {isZh ? "硬件总览大盘" : "Hardware Overview"}
                      </span>
                      <span className="hidden truncate text-[10px] text-[#6c7484] dark:text-[#949cac] lg:inline">
                        {isZh
                          ? "纯遥测视图 · 点击任意卡片进入对应设备专页"
                          : "Live telemetry dashboard · Click any card to inspect"}
                      </span>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-3 text-[10.5px] tabular-nums">
                    <BannerStat label={isZh ? "进程" : "Procs"} value="246" />
                    <BannerStat label={isZh ? "线程" : "Threads"} value="3,418" />
                    <BannerStat
                      label={isZh ? "句柄" : "Handles"}
                      value="112,840"
                      className="hidden md:inline-flex"
                    />
                    <BannerStat
                      label={isZh ? "运行时间" : "Uptime"}
                      value={isZh ? "2天 7小时" : "2d 7h"}
                      className="hidden sm:inline-flex"
                    />
                    <BannerStat
                      label={isZh ? "整机功耗" : "Power"}
                      value="54.2 W"
                      className="hidden lg:inline-flex"
                    />
                  </div>
                </div>

                {/* 5 Telemetry Cards Grid: Row 1 (CPU + Memory), Row 2 (GPU + Disk), Row 3 (Network full-width) */}
                <div className="grid min-h-0 flex-1 grid-cols-2 grid-rows-[1fr_1fr_0.86fr] gap-2 sm:gap-2.5">
                  {/* Card 1: CPU (with dynamic P1 single-core bottleneck spike) */}
                  <div
                    data-demo-id="mon-card-cpu"
                    className={`flex min-h-0 flex-col justify-between rounded-[13px] border bg-white px-3 py-2 transition-colors dark:bg-[#22252e] ${
                      p1IsBottleneck
                        ? "border-[#d47000]/45 shadow-[0_0_0_1px_rgba(212,112,0,0.12)] dark:border-[#ffb340]/50"
                        : "border-black/[0.08] dark:border-white/[0.1]"
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="h-[7px] w-[7px] shrink-0 rounded-full bg-[#0072eb] dark:bg-[#40a8ff]" />
                          <span className="truncate text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            CPU · 8P + 8E
                          </span>
                        </div>
                        <p className="truncate text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                          Intel Core i7-14700K · 4.92 GHz
                        </p>
                      </div>
                      <div className="shrink-0 text-right tabular-nums">
                        <div className="text-[16px] font-bold leading-none text-[#0072eb] dark:text-[#40a8ff]">
                          {cpuTotalPct.toFixed(1)}%
                        </div>
                        <div className="mt-0.5 text-[9.5px] text-[#444c5c] dark:text-[#c4ccda]">
                          58°C · 36.2 W
                        </div>
                      </div>
                    </div>

                    <svg
                      viewBox="0 0 240 48"
                      preserveAspectRatio="none"
                      className="my-1 min-h-[28px] w-full flex-1"
                      aria-hidden
                    >
                      <line x1="1.5" y1="16" x2="238.5" y2="16" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      <line x1="1.5" y1="32" x2="238.5" y2="32" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      {/* Secondary Kernel Curve */}
                      <path d={cpuKerSpark.area} fill="#d62e5c" fillOpacity="0.08" />
                      <path d={cpuKerSpark.line} fill="none" stroke="#d62e5c" strokeWidth="1.35" strokeLinecap="round" />
                      {/* Primary CPU Total Curve */}
                      <path
                        d={cpuSpark.area}
                        fill={p1IsBottleneck ? "#d47000" : "#0072eb"}
                        fillOpacity="0.15"
                      />
                      <path
                        d={cpuSpark.line}
                        fill="none"
                        stroke={p1IsBottleneck ? "#d47000" : "#0072eb"}
                        strokeWidth="1.9"
                        strokeLinecap="round"
                      />
                      {p1IsBottleneck ? (
                        <circle
                          cx={cpuSpark.lastX}
                          cy={cpuSpark.lastY}
                          r="3.2"
                          fill="#ff9500"
                          stroke="#ffffff"
                          strokeWidth="1.2"
                        />
                      ) : null}
                    </svg>

                    <div className="flex items-center justify-between gap-2 text-[10px] tabular-nums">
                      <span className="truncate text-[#6c7484] dark:text-[#949cac]">
                        {isZh ? "内核态" : "Kernel"} {cpuKernelPct.toFixed(1)}%
                      </span>
                      <span
                        className={`inline-flex shrink-0 items-center gap-1 rounded px-1 py-0.5 font-semibold transition-colors ${
                          p1IsBottleneck
                            ? "bg-[#e88600]/16 text-[#d47000] dark:bg-[#ff9f0a]/20 dark:text-[#ffb340]"
                            : "text-[#444c5c] dark:text-[#c4ccda]"
                        }`}
                      >
                        {p1IsBottleneck ? (
                          <span className="h-1.5 w-1.5 rounded-full bg-[#ff9500]" />
                        ) : null}
                        {isZh ? "单核峰值" : "Peak Core"} P1 {p1PeakPct.toFixed(1)}%
                      </span>
                    </div>
                  </div>

                  {/* Card 2: Memory (exact all.png: 11.94 GB / 31.90 GB · 缓存 14.62 GB · 已压缩 71.9 MB) */}
                  <div className="flex min-h-0 flex-col justify-between rounded-[13px] border border-black/[0.08] bg-white/92 px-3 py-2 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="h-[7px] w-[7px] shrink-0 rounded-full bg-[#189840] dark:bg-[#34d760]" />
                          <span className="truncate text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            {isZh ? "内存" : "Memory"}
                          </span>
                        </div>
                        <p className="truncate text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                          11.94 GB / 31.90 GB · {isZh ? "缓存" : "Cached"} 14.62 GB
                        </p>
                      </div>
                      <div className="shrink-0 text-right tabular-nums">
                        <div className="text-[16px] font-bold leading-none text-[#189840] dark:text-[#34d760]">
                          37%
                        </div>
                        <div className="mt-0.5 text-[9.5px] text-[#444c5c] dark:text-[#c4ccda]">
                          {isZh ? "平稳" : "Nominal"}
                        </div>
                      </div>
                    </div>

                    <div className="my-1 flex min-h-0 flex-1 flex-col justify-center gap-1.5">
                      <svg
                        viewBox="0 0 240 38"
                        preserveAspectRatio="none"
                        className="min-h-[22px] w-full flex-1"
                        aria-hidden
                      >
                        <line x1="1.5" y1="12.6" x2="238.5" y2="12.6" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                        <line x1="1.5" y1="25.3" x2="238.5" y2="25.3" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                        <path d={memSpark.area} fill="#189840" fillOpacity="0.14" />
                        <path d={memSpark.line} fill="none" stroke="#189840" strokeWidth="1.9" strokeLinecap="round" />
                      </svg>
                      {/* Segmented Memory Pressure Bar (overview_view.rs render_segmented_pressure_bar) */}
                      <div className="flex h-[6px] w-full shrink-0 gap-[1px] overflow-hidden rounded-full bg-black/[0.07] dark:bg-white/[0.11]">
                        <div className="h-full bg-[#189840] dark:bg-[#34d760]" style={{ width: "37.4%" }} />
                        <div className="h-full bg-[#169e8e] dark:bg-[#5ed4c6]" style={{ width: "29.8%" }} />
                        <div className="h-full bg-[#8e44c6] dark:bg-[#bf7af5]" style={{ width: "3.2%" }} />
                      </div>
                    </div>

                    <div className="flex items-center justify-between gap-2 text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                      <span className="truncate">
                        {isZh ? "已压缩 71.9 MB · 缓存 14.62 GB" : "Compressed 71.9 MB · Cached 14.62 GB"}
                      </span>
                      <span className="hidden shrink-0 xl:inline">
                        {isZh ? "已提交 15.8 / 36.0 GB" : "Commit 15.8 / 36.0 GB"}
                      </span>
                    </div>
                  </div>

                  {/* Card 3: GPU · NVIDIA GeForce RTX 5060 (exact all.png details) */}
                  <div
                    data-demo-id="mon-card-gpu"
                    className={`flex min-h-0 flex-col justify-between rounded-[13px] border bg-white px-3 py-2 transition-colors dark:bg-[#22252e] ${
                      cursor.hoveredId === "mon-card-gpu"
                        ? "border-[#129c68]/40 dark:border-[#30d598]/45"
                        : "border-black/[0.08] dark:border-white/[0.1]"
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="h-[7px] w-[7px] shrink-0 rounded-full bg-[#129c68] dark:bg-[#30d598]" />
                          <span className="truncate text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            GPU · NVIDIA GeForce RTX 5060
                          </span>
                        </div>
                        <p className="truncate text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                          3D {gpu3d}% · Video {gpuVideo}% · Copy {gpuCopy}%
                        </p>
                      </div>
                      <div className="shrink-0 text-right tabular-nums">
                        <div className="text-[16px] font-bold leading-none text-[#129c68] dark:text-[#30d598]">
                          {gpuPct.toFixed(1)}%
                        </div>
                        <div className="mt-0.5 text-[9.5px] text-[#444c5c] dark:text-[#c4ccda]">
                          46°C · 22.4 W
                        </div>
                      </div>
                    </div>

                    <svg
                      viewBox="0 0 240 48"
                      preserveAspectRatio="none"
                      className="my-1 min-h-[28px] w-full flex-1"
                      aria-hidden
                    >
                      <line x1="1.5" y1="16" x2="238.5" y2="16" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      <line x1="1.5" y1="32" x2="238.5" y2="32" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      <path d={gpuSpark.area} fill="#129c68" fillOpacity="0.16" />
                      <path d={gpuSpark.line} fill="none" stroke="#129c68" strokeWidth="1.9" strokeLinecap="round" />
                    </svg>

                    <div className="flex items-center justify-between gap-2 text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                      <span className="truncate">
                        {isZh ? "显存占用 789 MB / 6.96 GB" : "VRAM 789 MB / 6.96 GB"}
                      </span>
                      <span className="shrink-0">
                        {isZh ? "共享 GPU 内存 66.4 MB" : "Shared VRAM 66.4 MB"}
                      </span>
                    </div>
                  </div>

                  {/* Card 4: Disk Throughput (exact all.png spiky blue wave + R 30.2 KB/s · W 29.0 KB/s) */}
                  <div className="flex min-h-0 flex-col justify-between rounded-[13px] border border-black/[0.08] bg-white/92 px-3 py-2 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="h-[7px] w-[7px] shrink-0 rounded-full bg-[#da6016] dark:bg-[#ff9448]" />
                          <span className="truncate text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            {isZh ? "磁盘吞吐" : "Disk Throughput"}
                          </span>
                        </div>
                        <p className="truncate text-[10px] text-[#6c7484] dark:text-[#949cac]">
                          {isZh ? "需要管理员权限读取 S.M.A.R.T." : "Admin required for S.M.A.R.T."}
                        </p>
                      </div>
                      <div className="shrink-0 text-right tabular-nums">
                        <div className="text-[16px] font-bold leading-none text-[#da6016] dark:text-[#ff9448]">
                          {diskTotalKbs.toFixed(1)} KB/s
                        </div>
                        <div className="mt-0.5 text-[9.5px] text-[#444c5c] dark:text-[#c4ccda]">
                          NVMe PCIe 4.0
                        </div>
                      </div>
                    </div>

                    <svg
                      viewBox="0 0 240 48"
                      preserveAspectRatio="none"
                      className="my-1 min-h-[28px] w-full flex-1"
                      aria-hidden
                    >
                      <line x1="1.5" y1="16" x2="238.5" y2="16" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      <line x1="1.5" y1="32" x2="238.5" y2="32" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      {/* Secondary Write Curve */}
                      <path d={diskWriteSpark.area} fill="#da6016" fillOpacity="0.09" />
                      <path d={diskWriteSpark.line} fill="none" stroke="#da6016" strokeWidth="1.4" strokeLinecap="round" />
                      {/* Primary Read Spiky Curve */}
                      <path d={diskReadSpark.area} fill="#007cda" fillOpacity="0.16" />
                      <path d={diskReadSpark.line} fill="none" stroke="#007cda" strokeWidth="1.9" strokeLinecap="round" />
                    </svg>

                    <div className="flex items-center justify-between gap-2 text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                      <span className="truncate">
                        R {diskReadKbs.toFixed(1)} KB/s · W {diskWriteKbs.toFixed(1)} KB/s
                      </span>
                      <span className="shrink-0">
                        {isZh ? "平均响应 0.3 ms" : "Latency 0.3 ms"}
                      </span>
                    </div>
                  </div>

                  {/* Card 5: Network · WLAN (full-width dual emerald/violet-blue curve matching all.png) */}
                  <div className="col-span-2 flex min-h-0 flex-col justify-between rounded-[13px] border border-black/[0.08] bg-white/92 px-3 py-2 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="h-[7px] w-[7px] shrink-0 rounded-full bg-[#189a48] dark:bg-[#34d778]" />
                          <span className="truncate text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            {isZh ? "网络 · WLAN" : "Network · WLAN"}
                          </span>
                        </div>
                        <p className="truncate text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                          192.168.31.101 · 433 Mbps
                        </p>
                      </div>
                      <div className="flex shrink-0 items-center gap-3.5 tabular-nums">
                        <div className="flex items-center gap-1 text-[13px] font-bold text-[#189a48] dark:text-[#34d778]">
                          <span className="text-[10px] font-semibold text-[#6c7484] dark:text-[#949cac]">↓</span>
                          <span>{netDownKbs.toFixed(1)} KB/s</span>
                        </div>
                        <div className="flex items-center gap-1 text-[13px] font-bold text-[#7448d6] dark:text-[#a480ff]">
                          <span className="text-[10px] font-semibold text-[#6c7484] dark:text-[#949cac]">↑</span>
                          <span>{netUpKbs.toFixed(1)} KB/s</span>
                        </div>
                      </div>
                    </div>

                    <svg
                      viewBox="0 0 520 44"
                      preserveAspectRatio="none"
                      className="my-1 min-h-[24px] w-full flex-1"
                      aria-hidden
                    >
                      <line x1="1.5" y1="14.6" x2="518.5" y2="14.6" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      <line x1="1.5" y1="29.3" x2="518.5" y2="29.3" stroke="currentColor" strokeOpacity="0.08" strokeWidth="0.75" />
                      {/* Upload secondary wave */}
                      <path d={netUpSpark.area} fill="#7448d6" fillOpacity="0.09" />
                      <path d={netUpSpark.line} fill="none" stroke="#7448d6" strokeWidth="1.45" strokeLinecap="round" />
                      {/* Download primary emerald wave */}
                      <path d={netDownSpark.area} fill="#189a48" fillOpacity="0.16" />
                      <path d={netDownSpark.line} fill="none" stroke="#189a48" strokeWidth="1.95" strokeLinecap="round" />
                    </svg>

                    <div className="flex items-center justify-between gap-2 text-[10px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
                      <span>
                        {isZh ? "端口占用" : "Ports"} {activePortCount}
                      </span>
                      <span>↓ 4.28 GB / ↑ 612 MB</span>
                    </div>
                  </div>
                </div>
              </div>
            ) : null}

            {/* ============================================================== */}
            {/* ACT 2 & ACT 3: PORTS & SAFETY GUARDRAIL (ports_view.rs)        */}
            {/* ============================================================== */}
            {activeTab === "ports" ? (
              <div className="nano-pop-in flex min-h-0 flex-1 flex-col gap-2.5 overflow-hidden p-3">
                {/* Filter & Guardrail Summary Strip */}
                <div className="flex shrink-0 items-center justify-between gap-2 rounded-[11px] border border-black/[0.07] bg-white/85 px-3 py-1.5 text-[10.5px] dark:border-white/[0.1] dark:bg-[#22252e]/80">
                  <div className="flex items-center gap-1.5">
                    <span className="rounded-full border border-[#007aff]/35 bg-[#007aff]/12 px-2.5 py-0.5 font-semibold text-[#006ce2] tabular-nums dark:border-[#0a84ff]/40 dark:bg-[#0a84ff]/20 dark:text-[#58b0ff]">
                      {isZh ? `全部 (${activePortCount})` : `All (${activePortCount})`}
                    </span>
                    <span className="rounded-full border border-black/[0.08] bg-white/80 px-2 py-0.5 text-[#6c7484] dark:border-white/[0.1] dark:bg-white/[0.05] dark:text-[#949cac]">
                      TCP
                    </span>
                    <span className="rounded-full border border-black/[0.08] bg-white/80 px-2 py-0.5 text-[#6c7484] dark:border-white/[0.1] dark:bg-white/[0.05] dark:text-[#949cac]">
                      UDP
                    </span>
                  </div>
                  <span className="inline-flex items-center gap-1 font-medium text-[#148e3a] dark:text-[#44de76]">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    <span className="hidden sm:inline">
                      {isZh
                        ? "terminate_pid_safely 核心进程护栏已启用"
                        : "terminate_pid_safely kernel guardrail active"}
                    </span>
                  </span>
                </div>

                {/* 7-Column MacTable matching ports_view.rs */}
                <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[13px] border border-black/[0.08] bg-white/92 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                  <div className="grid grid-cols-[52px_118px_1fr_72px_58px_1.35fr_126px] items-center gap-2 border-b border-black/[0.07] bg-black/[0.02] px-3.5 py-2 text-[10.5px] font-semibold text-[#6c7484] dark:border-white/[0.09] dark:bg-white/[0.03] dark:text-[#949cac]">
                    <span>{isZh ? "协议" : "Proto"}</span>
                    <span>{isZh ? "本地端口" : "Local Port"}</span>
                    <span className="hidden md:inline">{isZh ? "远程地址" : "Remote"}</span>
                    <span className="hidden md:inline">{isZh ? "状态" : "State"}</span>
                    <span className="text-right">PID</span>
                    <span>{isZh ? "所属进程 (CPU · 内存)" : "Process (CPU · Mem)"}</span>
                    <span className="text-right">{isZh ? "操作" : "Actions"}</span>
                  </div>

                  <div className="flex-1 divide-y divide-black/[0.05] overflow-hidden dark:divide-white/[0.07]">
                    {visiblePorts.map((row) => {
                      const isRemoving = port3200Releasing && row.id === "port-3200";
                      const isGuardHit = guardTriggered && row.pid === 4;
                      const isHoveredRelease =
                        Boolean(row.demoReleaseId) && cursor.hoveredId === row.demoReleaseId;

                      return (
                        <div
                          key={row.id}
                          className={`grid grid-cols-[52px_118px_1fr_72px_58px_1.35fr_126px] items-center gap-2 px-3.5 py-2.5 text-[11.5px] transition-all duration-300 ${
                            isRemoving
                              ? "translate-x-3 bg-rose-500/[0.08] opacity-0"
                              : isGuardHit
                                ? "bg-[#dc2c2c]/[0.07] ring-1 ring-inset ring-[#d02424]/30 dark:bg-[#ff453a]/[0.12] dark:ring-[#ff5c58]/35"
                                : "hover:bg-black/[0.02] dark:hover:bg-white/[0.03]"
                          }`}
                        >
                          <span className="font-micro text-[10.5px] font-semibold text-[#444c5c] dark:text-[#c4ccda]">
                            {row.protocol}
                          </span>
                          <span className="truncate font-micro font-semibold text-[#0072eb] tabular-nums dark:text-[#40a8ff]">
                            {row.localAddr}:{row.localPort}
                          </span>
                          <span className="hidden truncate font-micro text-[10.5px] text-[#6c7484] tabular-nums dark:text-[#949cac] md:inline">
                            {row.remoteAddr}
                          </span>
                          <span className="hidden md:inline">
                            <span
                              className={`inline-flex rounded px-1.5 py-0.5 font-micro text-[9.5px] font-semibold ${
                                row.state === "LISTEN"
                                  ? "bg-[#28b04e]/13 text-[#148e3a] dark:bg-[#30d158]/16 dark:text-[#44de76]"
                                  : "bg-black/[0.05] text-[#6c7484] dark:bg-white/[0.08] dark:text-[#949cac]"
                              }`}
                            >
                              {row.state}
                            </span>
                          </span>
                          <span className="text-right font-micro text-[11px] text-[#444c5c] tabular-nums dark:text-[#c4ccda]">
                            {row.pid}
                          </span>
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className="truncate font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                              {row.processName}
                            </span>
                            {row.isProtected ? (
                              <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-black/[0.06] px-1.5 py-0.5 text-[9.5px] font-semibold text-[#586070] dark:bg-white/[0.1] dark:text-[#c2c6d2]">
                                <Lock className="h-2.5 w-2.5" />
                                {isZh ? "受保护" : "Protected"}
                              </span>
                            ) : (
                              <span className="hidden shrink-0 font-micro text-[9.5px] text-[#6c7484] tabular-nums dark:text-[#949cac] lg:inline">
                                {row.cpuPct} · {row.memLabel}
                              </span>
                            )}
                          </div>
                          <div className="flex items-center justify-end gap-1.5">
                            <span className="rounded-[6px] border border-black/[0.09] bg-white px-2 py-0.5 text-[10px] font-medium text-[#444c5c] dark:border-white/[0.12] dark:bg-white/[0.07] dark:text-[#c4ccda]">
                              {isZh ? "检查器" : "Inspect"}
                            </span>
                            <span
                              data-demo-id={row.demoReleaseId}
                              className={`rounded-[6px] px-2 py-0.5 text-[10px] font-semibold transition-all ${
                                row.isProtected
                                  ? isGuardHit
                                    ? "border border-[#d02424]/45 bg-[#dc2c2c]/15 text-[#d02424] dark:border-[#ff5c58]/50 dark:bg-[#ff453a]/20 dark:text-[#ff5c58]"
                                    : "border border-black/[0.08] bg-black/[0.04] text-[#6c7484] dark:border-white/[0.1] dark:bg-white/[0.07] dark:text-[#949cac]"
                                  : isHoveredRelease
                                    ? "scale-[1.03] border border-[#d02424]/45 bg-[#d02424] text-white shadow-sm"
                                    : "border border-[#d02424]/25 bg-[#dc2c2c]/11 text-[#d02424] dark:border-[#ff5c58]/30 dark:bg-[#ff453a]/16 dark:text-[#ff6961]"
                              }`}
                            >
                              {isZh ? "释放端口" : "Release"}
                            </span>
                          </div>
                        </div>
                      );
                    })}
                  </div>

                  {/* Bottom Contextual Guardrail / Release Status Footer */}
                  <div className="shrink-0 border-t border-black/[0.06] bg-black/[0.015] px-3.5 py-2.5 dark:border-white/[0.08] dark:bg-white/[0.02]">
                    {guardTriggered ? (
                      <div className="nano-pop-in flex items-center gap-2.5 rounded-[10px] border border-[#d02424]/35 bg-[#dc2c2c]/10 px-3 py-2 text-[11px] dark:border-[#ff5c58]/40 dark:bg-[#ff453a]/16">
                        <ShieldAlert className="h-4 w-4 shrink-0 text-[#d02424] dark:text-[#ff5c58]" />
                        <div className="min-w-0 leading-snug">
                          <span className="font-micro font-bold text-[#d02424] dark:text-[#ff5c58]">
                            terminate_pid_safely
                          </span>{" "}
                          <span className="font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                            {isZh ? "安全护栏拦截提示：" : "Safety Guardrail Blocked: "}
                          </span>
                          <span className="text-[#444c5c] dark:text-[#c4ccda]">
                            {isZh
                              ? "拒绝终止关键系统进程 System (PID 4)。受保护白名单（System / explorer.exe / dwm.exe / csrss.exe）始终不可结束。"
                              : "Refused to terminate System (PID 4). Protected processes (System / explorer.exe / dwm.exe / csrss.exe) are never killed."}
                          </span>
                        </div>
                      </div>
                    ) : port3200Removed ? (
                      <div className="nano-pop-in flex items-center justify-between gap-2 rounded-[10px] border border-[#148e3a]/30 bg-[#28b04e]/11 px-3 py-2 text-[11px] text-[#148e3a] dark:border-[#44de76]/35 dark:bg-[#30d158]/16 dark:text-[#44de76]">
                        <span className="inline-flex items-center gap-2 font-medium">
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                          {isZh
                            ? "端口 TCP :3200 已安全释放（node.exe PID 18420 已优雅退出），点击 System 可触发护栏校验"
                            : "Port TCP :3200 released cleanly (node.exe PID 18420 exited gracefully)"}
                        </span>
                        <span className="font-micro text-[10px] opacity-80 tabular-nums">
                          0ms hang
                        </span>
                      </div>
                    ) : (
                      <div className="flex items-center justify-between text-[10.5px] text-[#6c7484] dark:text-[#949cac]">
                        <span>
                          {isZh
                            ? "按 PID + CreationTime 双重校验，释放端口前自动过滤系统关键进程"
                            : "Verified by PID + CreationTime; critical Windows processes are protected"}
                        </span>
                        <span className="font-micro tabular-nums">GetExtendedTcpTable</span>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            ) : null}

            {/* ============================================================== */}
            {/* ACT 4: RESOURCE GOVERNOR DRY-RUN (governor_view.rs 1:1)        */}
            {/* ============================================================== */}
            {activeTab === "governor" ? (
              <div className="nano-pop-in flex min-h-0 flex-1 flex-col gap-2.5 overflow-hidden p-3">
                {/* Top Governor Status & Policy Card (build_governor_header) */}
                <div className="flex shrink-0 flex-col gap-2 rounded-[12px] border border-black/[0.08] bg-white/92 px-3.5 py-2.5 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <span className="text-[13px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                        {isZh ? "资源调度引擎" : "Resource Governor"}
                      </span>
                      <span className="inline-flex h-[19px] items-center rounded-full bg-[#e88600]/15 px-2 text-[10px] font-semibold text-[#bc6200] dark:bg-[#ff9f0a]/20 dark:text-[#ffbc42]">
                        {isZh ? "演练" : "Dry-Run"}
                      </span>
                    </div>

                    <div className="flex items-center gap-3 text-[10.5px]">
                      <SwitchChip label={isZh ? "启用自动调度" : "Enable Governor"} checked />
                      <SwitchChip
                        label={isZh ? "演练模式（仅记录不改动）" : "Dry-Run (Log Only)"}
                        checked
                        tone="amber"
                      />
                      <span className="hidden rounded-[7px] border border-black/[0.09] bg-white px-2.5 py-1 text-[10px] font-medium text-[#444c5c] dark:border-white/[0.12] dark:bg-white/[0.07] dark:text-[#c4ccda] lg:inline-block">
                        {isZh ? "导出审计日志" : "Export Audit"}
                      </span>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-4 border-t border-black/[0.05] pt-1.5 text-[10.5px] tabular-nums dark:border-white/[0.07]">
                    <GovMeta label={isZh ? "触发阈值" : "CPU Threshold"} value="80%" />
                    <GovMeta label={isZh ? "前台窗口保护" : "Foreground Shield"} value="ON" />
                    <GovMeta label={isZh ? "优先效率模式" : "Prefer EcoQoS"} value="ON" />
                    <GovMeta label={isZh ? "已纳管进程" : "Managed"} value="3" />
                  </div>
                </div>

                {/* Two-Column Split: Per-Process Rules + Recent Audit Stream */}
                <div className="grid min-h-0 flex-1 grid-cols-1 gap-2.5 overflow-hidden sm:grid-cols-[1fr_1.3fr]">
                  {/* Left Pane: Per-Process Throttling Rules */}
                  <div className="flex min-h-0 flex-col gap-2 overflow-hidden rounded-[12px] border border-black/[0.08] bg-white/92 p-3 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                    <h4 className="shrink-0 text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                      {isZh ? "按进程名调度规则" : "Per-Process Rules"}
                    </h4>
                    <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden">
                      <GovernorRuleRow
                        name="SearchIndexer.exe"
                        action={isZh ? "效率模式 · E-Cores" : "EcoQoS · E-Cores"}
                        removeLabel={isZh ? "移除" : "Remove"}
                      />
                      <GovernorRuleRow
                        name="chrome.exe"
                        action={isZh ? "低于正常" : "Below Normal"}
                        removeLabel={isZh ? "移除" : "Remove"}
                      />
                      <GovernorRuleRow
                        name="Code.exe"
                        action={isZh ? "豁免保护" : "Exempt"}
                        removeLabel={isZh ? "移除" : "Remove"}
                      />
                    </div>
                  </div>

                  {/* Right Pane: In-Memory Dry-Run / Execution Audit Stream */}
                  <div className="flex min-h-0 flex-col gap-2 overflow-hidden rounded-[12px] border border-black/[0.08] bg-white/92 p-3 dark:border-white/[0.1] dark:bg-[#22252e]/84">
                    <div className="flex shrink-0 items-center justify-between">
                      <h4 className="text-[12px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
                        {isZh ? "最近调度审计流" : "Recent Audit Stream"}
                      </h4>
                      <span className="font-micro text-[9.5px] text-[#6c7484] dark:text-[#949cac]">
                        {isZh ? "零破坏 · 仅模拟" : "Non-destructive"}
                      </span>
                    </div>

                    <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden">
                      {liveAuditArrived ? (
                        <GovernorAuditRow
                          demoId="mon-gov-audit-live"
                          highlight
                          timestamp="14:22:19"
                          process="vite.exe (22104)"
                          action="EcoQoS"
                          dryRunLabel={isZh ? "演练" : "Dry-Run"}
                          reason={
                            isZh
                              ? "模拟切换至效率模式 + 低于正常优先级（演练模式未改动进程）"
                              : "Simulated EcoQoS + BelowNormal priority (Dry-Run: no process altered)"
                          }
                        />
                      ) : null}
                      <GovernorAuditRow
                        timestamp="14:22:08"
                        process="rust-analyzer.exe (4188)"
                        action="EcoQoS"
                        dryRunLabel={isZh ? "演练" : "Dry-Run"}
                        reason={
                          isZh
                            ? "CPU > 80%（持续 6s，后台进程触发模拟限频）"
                            : "CPU > 80% (6s sustained, background simulation)"
                        }
                      />
                      <GovernorAuditRow
                        timestamp="14:21:41"
                        process="SearchIndexer.exe (7420)"
                        action="EcoQoS + E-Cores"
                        dryRunLabel={isZh ? "演练" : "Dry-Run"}
                        reason={isZh ? "命中已保存进程规则" : "Matched saved process rule"}
                      />
                      {!liveAuditArrived ? (
                        <GovernorAuditRow
                          timestamp="14:19:12"
                          process="Code.exe (4120)"
                          action={isZh ? "豁免保护" : "Exempt"}
                          dryRunLabel={isZh ? "演练" : "Dry-Run"}
                          reason={
                            isZh
                              ? "前台窗口保护生效，跳过降级调度"
                              : "Foreground window shield active"
                          }
                        />
                      ) : null}
                    </div>
                  </div>
                </div>
              </div>
            ) : null}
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

function SidebarItem({
  demoId,
  icon,
  label,
  badge,
  badgeTone = "neutral",
  selected,
  hovered = false,
}: {
  demoId?: string;
  icon: React.ReactNode;
  label: string;
  badge?: string;
  badgeTone?: "neutral" | "amber";
  selected: boolean;
  hovered?: boolean;
}) {
  return (
    <div
      data-demo-id={demoId}
      className={`flex h-[24px] items-center justify-between gap-1.5 rounded-[7px] px-2 text-[11.5px] transition-colors ${
        selected
          ? "bg-[#007aff] font-semibold text-white shadow-[0_1px_3px_rgba(0,122,255,0.28)]"
          : hovered
            ? "bg-black/[0.06] font-medium text-[#14161c] dark:bg-white/[0.09] dark:text-[#f6f8fc]"
            : "font-medium text-[#2c313c] dark:text-[#dce1ec]"
      }`}
    >
      <span className="flex min-w-0 items-center gap-2">
        <span
          className={
            selected
              ? "shrink-0 text-white"
              : "shrink-0 text-[#007aff] dark:text-[#40a8ff]"
          }
        >
          {icon}
        </span>
        <span className="truncate">{label}</span>
      </span>
      {badge ? (
        <span
          className={`shrink-0 text-[10px] tabular-nums ${
            selected
              ? "text-white/90"
              : badgeTone === "amber"
                ? "font-medium text-[#bc6200] dark:text-[#ffbc42]"
                : "text-[#6c7484] dark:text-[#949cac]"
          }`}
        >
          {badge}
        </span>
      ) : null}
    </div>
  );
}

function BannerStat({
  label,
  value,
  className = "",
}: {
  label: string;
  value: string;
  className?: string;
}) {
  return (
    <span className={`inline-flex items-center gap-1 ${className}`}>
      <span className="text-[#6c7484] dark:text-[#949cac]">{label}</span>
      <span className="font-semibold text-[#14161c] dark:text-[#f6f8fc]">{value}</span>
    </span>
  );
}

function SwitchChip({
  label,
  checked,
  tone = "blue",
}: {
  label: string;
  checked: boolean;
  tone?: "blue" | "amber";
}) {
  return (
    <span className="inline-flex items-center gap-1.5 text-[#444c5c] dark:text-[#c4ccda]">
      <span className="hidden sm:inline">{label}</span>
      <span
        className={`relative inline-flex h-[15px] w-[26px] items-center rounded-full p-[2px] ${
          checked
            ? tone === "amber"
              ? "bg-[#e88600] dark:bg-[#ff9f0a]"
              : "bg-[#007aff]"
            : "bg-black/20 dark:bg-white/20"
        }`}
      >
        <span
          className={`h-[11px] w-[11px] rounded-full bg-white shadow-sm transition-transform ${
            checked ? "translate-x-[11px]" : "translate-x-0"
          }`}
        />
      </span>
    </span>
  );
}

function GovMeta({ label, value }: { label: string; value: string }) {
  return (
    <span className="inline-flex items-center gap-1">
      <span className="text-[#6c7484] dark:text-[#949cac]">{label}</span>
      <span className="font-semibold text-[#14161c] dark:text-[#f6f8fc]">{value}</span>
    </span>
  );
}

function GovernorRuleRow({
  name,
  action,
  removeLabel,
}: {
  name: string;
  action: string;
  removeLabel: string;
}) {
  return (
    <div className="flex items-center justify-between gap-2 rounded-[8px] bg-black/[0.035] px-2.5 py-2 dark:bg-white/[0.06]">
      <div className="min-w-0">
        <div className="truncate text-[11.5px] font-semibold text-[#14161c] dark:text-[#f6f8fc]">
          {name}
        </div>
        <div className="truncate text-[10px] text-[#6c7484] dark:text-[#949cac]">
          {action}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <span className="relative inline-flex h-[14px] w-[24px] items-center rounded-full bg-[#007aff] p-[2px]">
          <span className="h-[10px] w-[10px] translate-x-[10px] rounded-full bg-white shadow-sm" />
        </span>
        <span className="rounded-[5px] border border-black/[0.09] bg-white px-1.5 py-0.5 text-[9.5px] font-medium text-[#444c5c] dark:border-white/[0.12] dark:bg-white/[0.08] dark:text-[#c4ccda]">
          {removeLabel}
        </span>
      </div>
    </div>
  );
}

function GovernorAuditRow({
  demoId,
  highlight = false,
  timestamp,
  process,
  action,
  dryRunLabel,
  reason,
}: {
  demoId?: string;
  highlight?: boolean;
  timestamp: string;
  process: string;
  action: string;
  dryRunLabel: string;
  reason: string;
}) {
  return (
    <div
      data-demo-id={demoId}
      className={`flex flex-col gap-0.5 rounded-[8px] px-2.5 py-2 transition-all ${
        highlight
          ? "nano-pop-in border border-[#ca6e00]/35 bg-[#e88600]/[0.09] dark:border-[#ffb430]/40 dark:bg-[#ff9f0a]/[0.14]"
          : "bg-black/[0.035] dark:bg-white/[0.06]"
      }`}
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="shrink-0 font-micro text-[9.5px] text-[#6c7484] tabular-nums dark:text-[#949cac]">
            {timestamp}
          </span>
          <span className="truncate text-[11px] font-semibold text-[#14161c] tabular-nums dark:text-[#f6f8fc]">
            {process}
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <span className="text-[10px] font-semibold text-[#bc6200] dark:text-[#ffbc42]">
            {action}
          </span>
          <span className="rounded bg-[#e88600]/15 px-1.5 py-0.5 text-[9px] font-semibold text-[#bc6200] dark:bg-[#ff9f0a]/20 dark:text-[#ffbc42]">
            {dryRunLabel}
          </span>
        </div>
      </div>
      <p className="truncate text-[10px] text-[#444c5c] dark:text-[#c4ccda]">{reason}</p>
    </div>
  );
}
