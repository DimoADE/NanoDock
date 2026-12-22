"use client";

import type { ReactNode } from "react";
import { useEffect, useRef, useState } from "react";
import { BatteryFull, Search, SlidersHorizontal, Wifi } from "lucide-react";
import { BrandMark } from "@/components/BrandMark";
import { LiquidGlassOptics } from "@/components/hero-demos/LiquidGlassOptics";
import type { Locale } from "@/lib/locale";

export type DemoProps = {
  locale: Locale;
  externalPaused?: boolean;
  onCycleComplete?: () => void;
  onProgress?: (ratio: number) => void;
};

/**
 * 60fps requestAnimationFrame timeline matching vibex-site DimoDemoShell.
 * Pushes exact 0..1 ratio to the stage progress bar and triggers onCycleComplete on wrap.
 */
export function useDemoTimeline(
  totalMs: number,
  externalPaused = false,
  onCycleComplete?: () => void,
  onProgress?: (ratio: number) => void,
) {
  const [elapsedMs, setElapsedMs] = useState(0);
  const elapsedRef = useRef(0);
  const onCompleteRef = useRef(onCycleComplete);
  const onProgressRef = useRef(onProgress);
  onCompleteRef.current = onCycleComplete;
  onProgressRef.current = onProgress;

  useEffect(() => {
    elapsedRef.current = 0;
    setElapsedMs(0);
    onProgressRef.current?.(0);
  }, [totalMs]);

  useEffect(() => {
    if (externalPaused || totalMs <= 0) return;

    let rafId = 0;
    let lastNow = performance.now();
    let lastCommit = lastNow;

    const tick = (now: number) => {
      const delta = Math.min(80, Math.max(0, now - lastNow));
      lastNow = now;

      let next = elapsedRef.current + delta;
      let wrapped = false;
      if (next >= totalMs) {
        next = next % totalMs;
        wrapped = true;
      }
      elapsedRef.current = next;
      onProgressRef.current?.(Math.min(1, Math.max(0, next / totalMs)));

      if (wrapped) {
        lastCommit = now;
        setElapsedMs(next);
        onCompleteRef.current?.();
      } else if (now - lastCommit >= 32) {
        lastCommit = now;
        setElapsedMs(next);
      }

      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [externalPaused, totalMs]);

  return elapsedMs;
}

export function sliceTyped(
  text: string,
  startMs: number,
  charsPerSec: number,
  elapsedMs: number,
) {
  if (elapsedMs < startMs) return "";
  const count = Math.floor(((elapsedMs - startMs) / 1000) * charsPerSec);
  return text.slice(0, Math.min(text.length, Math.max(0, count)));
}

export type AnchoredCursorStep = {
  at: number;
  target?: string;
  offsetX?: number;
  offsetY?: number;
  fallbackX?: number;
  fallbackY?: number;
  clickAt?: number;
  visible?: boolean;
};

/**
 * Measures real `[data-demo-id="..."]` elements inside `stageRef` so the simulated
 * desktop pointer lands on exact button centers across every responsive width.
 */
export function useAnchoredCursor(
  stageRef: React.RefObject<HTMLDivElement | null>,
  steps: readonly AnchoredCursorStep[],
  elapsedMs: number,
) {
  const [pos, setPos] = useState<{ xPx: number | null; yPx: number | null }>({
    xPx: null,
    yPx: null,
  });

  let active = steps[0] ?? { at: 0, visible: false, fallbackX: 50, fallbackY: 50 };
  for (let i = 0; i < steps.length; i += 1) {
    if (elapsedMs >= steps[i].at) {
      active = steps[i];
    } else {
      break;
    }
  }

  const targetId = active.target ?? null;
  const arrived = elapsedMs >= active.at + 380;
  const hoveredId = targetId && arrived ? targetId : null;
  const clicking =
    typeof active.clickAt === "number" &&
    elapsedMs >= active.clickAt &&
    elapsedMs < active.clickAt + 360;

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;

    const measure = () => {
      const stageRect = stage.getBoundingClientRect();
      if (stageRect.width === 0 || stageRect.height === 0) return;

      if (targetId) {
        const el = stage.querySelector<HTMLElement>(`[data-demo-id="${targetId}"]`);
        if (el) {
          const rect = el.getBoundingClientRect();
          setPos({
            xPx: Math.round(rect.left - stageRect.left + rect.width / 2 + (active.offsetX ?? 0)),
            yPx: Math.round(rect.top - stageRect.top + rect.height / 2 + (active.offsetY ?? 0)),
          });
          return;
        }
      }

      if (typeof active.fallbackX === "number" && typeof active.fallbackY === "number") {
        setPos({
          xPx: Math.round((active.fallbackX / 100) * stageRect.width),
          yPx: Math.round((active.fallbackY / 100) * stageRect.height),
        });
      }
    };

    measure();
    const raf = window.requestAnimationFrame(measure);
    const settle = window.setTimeout(measure, 160);
    window.addEventListener("resize", measure);
    return () => {
      window.cancelAnimationFrame(raf);
      window.clearTimeout(settle);
      window.removeEventListener("resize", measure);
    };
  }, [
    stageRef,
    targetId,
    active.at,
    active.offsetX,
    active.offsetY,
    active.fallbackX,
    active.fallbackY,
  ]);

  return {
    x: active.fallbackX ?? 50,
    y: active.fallbackY ?? 50,
    xPx: pos.xPx,
    yPx: pos.yPx,
    visible: active.visible !== false && (pos.xPx !== null || targetId === null),
    clicking,
    clickKey: clicking && active.clickAt ? active.clickAt : 0,
    hoveredId,
  };
}

export function DemoCursor({
  x = 50,
  y = 50,
  xPx = null,
  yPx = null,
  visible = true,
  clicking = false,
  clickKey = 0,
  dragGhost = null,
}: {
  x?: number;
  y?: number;
  xPx?: number | null;
  yPx?: number | null;
  visible?: boolean;
  clicking?: boolean;
  clickKey?: number;
  dragGhost?: ReactNode;
}) {
  const leftVal = xPx !== null ? `${xPx}px` : `${x}%`;
  const topVal = yPx !== null ? `${yPx}px` : `${y}%`;

  return (
    <div
      aria-hidden
      className="pointer-events-none absolute z-50"
      style={{
        left: leftVal,
        top: topVal,
        opacity: visible ? 1 : 0,
        transition:
          "left 580ms cubic-bezier(0.22, 1, 0.36, 1), top 580ms cubic-bezier(0.22, 1, 0.36, 1), opacity 200ms ease",
      }}
    >
      {dragGhost ? (
        <div className="nano-pop-in absolute left-3 top-2 whitespace-nowrap">
          {dragGhost}
        </div>
      ) : null}
      {clicking && clickKey > 0 ? (
        <span
          key={clickKey}
          className="nano-cursor-ripple absolute left-0 top-0 h-7 w-7 rounded-full border-2 border-[#007AFF]/80 bg-[#007AFF]/20"
        />
      ) : null}
      <svg
        width="22"
        height="22"
        viewBox="0 0 24 24"
        fill="none"
        className="-ml-[2px] -mt-[2px] drop-shadow-[0_4px_8px_rgba(0,0,0,0.38)] transition-transform duration-150"
        style={{
          transform: clicking || Boolean(dragGhost) ? "scale(0.86)" : "scale(1)",
        }}
      >
        <path
          d="M4.5 3.2L18.8 11.4L12.3 13.1L9.6 19.3L4.5 3.2Z"
          fill="#111114"
          stroke="#ffffff"
          strokeWidth="1.7"
          strokeLinejoin="round"
        />
      </svg>
    </div>
  );
}

/**
 * True 16:10 Windows 11 desktop monitor frame with rich glacial alpine forest wallpaper
 * (giving Liquid Glass surfaces genuine high-contrast detail to refract and blur).
 */
export function DesktopStageShell({
  stageRef,
  activeApp,
  fpsText = "静止 0 fps",
  cpuText = "CPU 2.8%",
  locale,
  children,
}: {
  stageRef: React.RefObject<HTMLDivElement | null>;
  activeApp: string;
  fpsText?: string;
  cpuText?: string;
  locale: Locale;
  children: ReactNode;
}) {
  const isZh = locale === "zh";

  return (
    <div
      ref={stageRef}
      className="relative flex aspect-[16/10] min-h-[560px] w-full flex-col overflow-hidden rounded-[12px] bg-[#64a8e8] text-zinc-900 select-none dark:bg-[#0b162c] dark:text-zinc-50 lg:min-h-[680px]"
    >
      <LiquidGlassOptics />

      {/* Photorealistic 16:10 Wallpapers so real Liquid Glass convex-bezel refraction is unmistakable */}
      <img
        src="/images/wallpaper-light.jpg"
        alt=""
        aria-hidden
        className="pointer-events-none absolute inset-0 h-full w-full object-cover object-center dark:hidden"
      />
      <img
        src="/images/wallpaper-dark.jpg"
        alt=""
        aria-hidden
        className="pointer-events-none absolute inset-0 hidden h-full w-full object-cover object-center dark:block"
      />

      {/* 28 DIP Liquid Glass Top Menu Bar */}
      <div className="nano-glass-menubar relative z-30 flex h-[30px] shrink-0 items-center justify-between px-4 text-[12px] font-medium text-zinc-900 dark:text-zinc-50">
        <div className="flex items-center gap-4">
          <span className="inline-flex items-center gap-1.5 font-semibold">
            <BrandMark size={16} />
            <span>{activeApp}</span>
          </span>
          <span className="hidden opacity-85 sm:inline">{isZh ? "文件" : "File"}</span>
          <span className="hidden opacity-85 sm:inline">{isZh ? "窗口" : "Window"}</span>
          <span className="hidden opacity-85 md:inline">{isZh ? "工作区" : "Workspace"}</span>
          <span className="hidden opacity-85 md:inline">{isZh ? "小组件" : "Widgets"}</span>
        </div>

        <div className="flex items-center gap-3 tabular-nums">
          <span className="hidden rounded-full border border-white/60 bg-white/45 px-2 py-0.5 font-micro text-[10.5px] font-medium backdrop-blur dark:border-white/15 dark:bg-white/10 sm:inline">
            {cpuText} · {fpsText}
          </span>
          <span className="hidden text-[11px] font-semibold opacity-85 sm:inline">中</span>
          <Search className="h-3.5 w-3.5 opacity-85" />
          <Wifi className="h-3.5 w-3.5 opacity-85" />
          <SlidersHorizontal className="h-3.5 w-3.5 opacity-85" />
          <BatteryFull className="hidden h-4 w-4 opacity-85 sm:inline" />
          <span className="text-[11.5px] font-medium">12月22日 周二 08:53</span>
        </div>
      </div>

      {/* Main 16:10 Desktop Viewport Content */}
      <div className="relative z-10 flex flex-1 flex-col overflow-hidden">
        {children}
      </div>
    </div>
  );
}
