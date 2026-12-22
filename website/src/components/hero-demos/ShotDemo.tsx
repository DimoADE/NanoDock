"use client";

import { useMemo, useRef } from "react";
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Folder,
  Home,
  Image as ImageIcon,
  LayoutGrid,
  List,
  MoreVertical,
  Pin,
  Plus,
  ScanText,
  Search,
  Scissors,
  Trash2,
  X,
} from "lucide-react";
import {
  DemoCursor,
  DesktopStageShell,
  useAnchoredCursor,
  useDemoTimeline,
  type AnchoredCursorStep,
  type DemoProps,
} from "@/components/hero-demos/NanoDemoShell";

const TOTAL_MS = 17000;

type ToolbarToolId =
  | "select"
  | "rect"
  | "ellipse"
  | "arrow"
  | "polyline"
  | "line"
  | "freehand"
  | "step"
  | "text"
  | "watermark"
  | "highlighter"
  | "mosaic"
  | "blur"
  | "redact"
  | "spotlight"
  | "magnifier"
  | "eraser"
  | "undo"
  | "redo"
  | "ruler"
  | "stitch"
  | "record"
  | "ocr"
  | "pin"
  | "save"
  | "confirm"
  | "cancel";

type ToolbarItem =
  | { kind: "sep"; id: string }
  | {
      kind: "btn";
      id: ToolbarToolId;
      color: string;
      demoId?: string;
      idleBg?: string;
    };

// Exact tool order & light-glass semantic RGB palette from `shell-ui/src/shot/toolbar.rs` & `colors/shot.rs`
const TOOLBAR_ITEMS: readonly ToolbarItem[] = [
  { kind: "btn", id: "select", color: "#006EF0" },
  { kind: "btn", id: "rect", color: "#006EF0", demoId: "shot-tool-rect" },
  { kind: "btn", id: "ellipse", color: "#006EF0" },
  { kind: "btn", id: "arrow", color: "#E2521C" },
  { kind: "btn", id: "polyline", color: "#E2521C" },
  { kind: "btn", id: "line", color: "#E2521C" },
  { kind: "btn", id: "freehand", color: "#CA7A00" },
  { kind: "btn", id: "step", color: "#8E36D0", demoId: "shot-tool-step" },
  { kind: "btn", id: "text", color: "#8E36D0" },
  { kind: "btn", id: "watermark", color: "#8E36D0" },
  { kind: "btn", id: "highlighter", color: "#CA7A00" },
  { kind: "btn", id: "mosaic", color: "#0082B2" },
  { kind: "btn", id: "blur", color: "#0082B2" },
  { kind: "btn", id: "redact", color: "#0082B2" },
  { kind: "btn", id: "spotlight", color: "#169442" },
  { kind: "btn", id: "magnifier", color: "#169442" },
  { kind: "btn", id: "eraser", color: "#DA264E" },
  { kind: "sep", id: "sep-edit" },
  { kind: "btn", id: "undo", color: "#266CB0" },
  { kind: "btn", id: "redo", color: "#266CB0" },
  { kind: "btn", id: "ruler", color: "#08869C" },
  { kind: "sep", id: "sep-ext" },
  { kind: "btn", id: "stitch", color: "#0A76D6" },
  { kind: "btn", id: "record", color: "#E02A22" },
  { kind: "btn", id: "ocr", color: "#8A3AC2", demoId: "shot-tool-ocr" },
  { kind: "sep", id: "sep-export" },
  { kind: "btn", id: "pin", color: "#D87200", demoId: "shot-tool-pin" },
  { kind: "btn", id: "save", color: "#006AE8" },
  { kind: "btn", id: "confirm", color: "#14943A", idleBg: "rgba(40, 184, 78, 0.16)" },
  { kind: "btn", id: "cancel", color: "#DC2C24" },
];

const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1 (0–2.5s): Hover & snap-lock onto the frozen NanoFiles window
  { at: 0, fallbackX: 30, fallbackY: 28 },
  { at: 750, fallbackX: 40, fallbackY: 36, clickAt: 1050 },

  // Act 2 (2.5–6.5s): Pixel Loupe tracks beside cursor across 3 color samples, then [C] copies #007AFF
  { at: 2500, fallbackX: 33, fallbackY: 36 },
  { at: 3850, fallbackX: 46, fallbackY: 43 },
  { at: 4950, fallbackX: 52, fallbackY: 47, clickAt: 5450 },

  // Act 3 (6.5–11s): Click Rectangle tool -> draw red rect + arrow -> click Step Marker -> stamp ① & ②
  { at: 6500, target: "shot-tool-rect", clickAt: 7050 },
  { at: 7450, fallbackX: 36, fallbackY: 43 },
  { at: 7950, fallbackX: 69, fallbackY: 52 },
  { at: 8650, target: "shot-tool-step", clickAt: 9150 },
  { at: 9500, fallbackX: 33, fallbackY: 46, clickAt: 9800 },
  { at: 10150, fallbackX: 65, fallbackY: 30, clickAt: 10450 },

  // Act 4 (11–14.5s): Click Offline WinRT OCR button -> inspect highlighted text & copy
  { at: 11000, target: "shot-tool-ocr", clickAt: 11550 },
  { at: 12750, fallbackX: 77, fallbackY: 71, clickAt: 13350 },

  // Act 5 (14.5–17s): Click amber Pin icon -> detach as glowing Pin-on-Top window
  { at: 14500, target: "shot-tool-pin", clickAt: 15000 },
  { at: 15750, fallbackX: 52, fallbackY: 42 },
];

type LoupeSample = {
  hex: string;
  rgb: string;
  coord: string;
  showRgbPrimary: boolean;
  leftPct: number;
  topPct: number;
  matrix: readonly string[];
};

/** Generates a crisp 11x11 (121-cell) magnified pixel grid matching real UI pixels in NanoShot.png */
function buildLoupeMatrix(variant: "sky" | "edge" | "accent"): string[] {
  const cells: string[] = [];
  for (let row = 0; row < 11; row += 1) {
    for (let col = 0; col < 11; col += 1) {
      if (variant === "sky") {
        // Matches NanoShot.png pixel loupe: sky-blue gradient cols 0..7, ice-cyan cols 8..10, gray border row 10
        if (row === 10) {
          cells.push(col < 3 ? "#BDC2C8" : col < 8 ? "#C7CCD2" : "#D4D8DE");
        } else if (row === 9) {
          cells.push(col < 7 ? "#86B5D2" : "#A7D3EC");
        } else if (col >= 9) {
          cells.push(row < 4 ? "#B5E2FA" : "#9AD4F4");
        } else if (col === 8) {
          cells.push(row < 4 ? "#85C7EE" : "#6FB9E6");
        } else if (col === 4 || col === 5) {
          cells.push(row === 5 && col === 5 ? "#53A4D7" : row < 5 ? "#4C9BCE" : "#4490C3");
        } else {
          const shades = ["#57A2D2", "#4E98C9", "#5DA8D8", "#4791C2", "#64B1DF"];
          cells.push(shades[(row * 3 + col * 5) % shades.length]);
        }
      } else if (variant === "edge") {
        // Crossing top boundary of the blue Downloads selected bar
        if (row <= 2) {
          cells.push(col % 2 === 0 ? "#F6F8FA" : "#EFF2F6");
        } else if (row === 3) {
          cells.push("#A8CEF7");
        } else if (row === 4) {
          cells.push("#489CF5");
        } else {
          const shades = ["#2B8AE2", "#1F83EB", "#2688E6", "#167FF0"];
          cells.push(row === 5 && col === 5 ? "#2B8AE2" : shades[(row + col) % shades.length]);
        }
      } else {
        // Pure #007AFF Downloads row with crisp white anti-aliased glyph stroke on the right
        if (col === 8 && row >= 2 && row <= 8) {
          cells.push("#FFFFFF");
        } else if ((col === 7 || col === 9) && row >= 2 && row <= 8) {
          cells.push("#6DB2FF");
        } else if (row === 5 && col === 5) {
          cells.push("#007AFF");
        } else {
          const shades = ["#007AFF", "#027CFF", "#0077FA", "#057EFF"];
          cells.push(shades[(row * 2 + col) % shades.length]);
        }
      }
    }
  }
  return cells;
}

const FILE_ROWS = [
  { name: ".cargo", date: "2026/12/18 09:10", kindZh: "文件夹", kindEn: "Folder" },
  { name: "Desktop", date: "2026/12/18 07:19", kindZh: "文件夹", kindEn: "Folder" },
  { name: ".codex", date: "2026/12/18 06:56", kindZh: "文件夹", kindEn: "Folder" },
  {
    name: "Downloads",
    date: "2026/12/17 16:40",
    kindZh: "文件夹",
    kindEn: "Folder",
    selected: true,
  },
  { name: ".cache", date: "2026/12/17 14:29", kindZh: "文件夹", kindEn: "Folder" },
  { name: "Pictures", date: "2026/12/16 18:18", kindZh: "文件夹", kindEn: "Folder" },
  { name: ".claude", date: "2026/12/16 03:16", kindZh: "文件夹", kindEn: "Folder" },
  { name: "orca", date: "2026/12/08 14:42", kindZh: "文件夹", kindEn: "Folder" },
] as const;

const SIDEBAR_QUICK = ["Downloads", "dist", "release", "NanoShot", "NanoDock"] as const;

function ShotToolbarGlyph({ id }: { id: ToolbarToolId }) {
  switch (id) {
    case "select":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none">
          <path
            d="M5.2 3.2L15.6 10.6L10.7 11.4L12.7 16L10.7 16.9L8.7 12.2L5.2 15.1V3.2Z"
            fill="currentColor"
          />
        </svg>
      );
    case "rect":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.75">
          <rect x="3.5" y="4.5" width="13" height="11" rx="2" />
        </svg>
      );
    case "ellipse":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.75">
          <circle cx="10" cy="10" r="6.2" />
        </svg>
      );
    case "arrow":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
          <path d="M5 15L15 5M8.5 5H15V11.5" />
        </svg>
      );
    case "polyline":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
          <path d="M3.5 14L7.2 6.2L12.6 13.8L16.5 6" />
        </svg>
      );
    case "line":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round">
          <circle cx="5.2" cy="14.8" r="1.7" />
          <circle cx="14.8" cy="5.2" r="1.7" />
          <path d="M6.6 13.4L13.4 6.6" />
        </svg>
      );
    case "freehand":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
          <path d="M13.6 4.2L15.8 6.4L7.2 15L4.2 15.8L5 12.8L13.6 4.2Z" />
        </svg>
      );
    case "step":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none">
          <circle cx="10" cy="10" r="6.5" stroke="currentColor" strokeWidth="1.65" />
          <path
            d="M10.4 6.6V13.4M8.8 8.1L10.4 6.6M8.8 13.4H11.9"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "text":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
          <path d="M4.8 5.2H15.2M10 5.2V15.2M7.6 15.2H12.4" />
        </svg>
      );
    case "watermark":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.55" strokeLinecap="round">
          <rect x="3.5" y="4" width="13" height="12" rx="2.5" />
          <path d="M6.5 13.2L13.5 6.8M6.5 9.2L9.8 6.4M10.4 13.6L13.6 10.6" />
        </svg>
      );
    case "highlighter":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
          <path d="M12.2 4.2L15.8 7.8L9.2 14.4L5.6 10.8L12.2 4.2Z" />
          <path d="M5.6 10.8L4 15.2L8.4 14.4M4 16.4H12.5" />
        </svg>
      );
    case "mosaic":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none">
          <rect x="3.5" y="3.5" width="13" height="13" rx="2.4" stroke="currentColor" strokeWidth="1.55" />
          <rect x="6" y="6" width="2.7" height="2.7" fill="currentColor" />
          <rect x="11.3" y="6" width="2.7" height="2.7" fill="currentColor" />
          <rect x="8.65" y="8.65" width="2.7" height="2.7" fill="currentColor" />
          <rect x="6" y="11.3" width="2.7" height="2.7" fill="currentColor" />
          <rect x="11.3" y="11.3" width="2.7" height="2.7" fill="currentColor" />
        </svg>
      );
    case "blur":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round">
          <path d="M10 3.6C10 3.6 5.2 9.1 5.2 12.2C5.2 14.8 7.35 16.7 10 16.7C12.65 16.7 14.8 14.8 14.8 12.2C14.8 9.1 10 3.6 10 3.6Z" />
        </svg>
      );
    case "redact":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.55" strokeLinecap="round">
          <rect x="3.5" y="5" width="13" height="10" rx="2" />
          <path d="M5.5 13L10.5 7M9.2 13L14.2 7" />
        </svg>
      );
    case "spotlight":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round">
          <circle cx="10" cy="10" r="3.1" />
          <path d="M10 3.2V5M10 15V16.8M3.2 10H5M15 10H16.8M5.2 5.2L6.5 6.5M13.5 13.5L14.8 14.8M14.8 5.2L13.5 6.5M6.5 13.5L5.2 14.8" />
        </svg>
      );
    case "magnifier":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round">
          <circle cx="9.1" cy="9.1" r="4.9" />
          <path d="M12.9 12.9L16.4 16.4M9.1 7.1V11.1M7.1 9.1H11.1" />
        </svg>
      );
    case "eraser":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
          <path d="M6.8 15.2L4.2 12.6C3.6 12 3.6 11.1 4.2 10.5L10.3 4.4C10.9 3.8 11.8 3.8 12.4 4.4L15.6 7.6C16.2 8.2 16.2 9.1 15.6 9.7L10.2 15.2H6.8Z" />
          <path d="M8.5 6.2L13.8 11.5M5.5 15.2H15.8" />
        </svg>
      );
    case "undo":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
          <path d="M7.5 6.2L4.2 9.2L7.5 12.2M4.8 9.2H12.2C14.3 9.2 15.8 10.7 15.8 12.6C15.8 14.3 14.4 15.5 12.5 15.5H10.2" />
        </svg>
      );
    case "redo":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
          <path d="M12.5 6.2L15.8 9.2L12.5 12.2M15.2 9.2H7.8C5.7 9.2 4.2 10.7 4.2 12.6C4.2 14.3 5.6 15.5 7.5 15.5H9.8" />
        </svg>
      );
    case "ruler":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
          <rect x="3" y="6.8" width="14" height="6.4" rx="1.6" />
          <path d="M6.4 6.8V9.6M10 6.8V10.6M13.6 6.8V9.6" />
        </svg>
      );
    case "stitch":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
          <rect x="5.2" y="3.2" width="9.6" height="13.6" rx="2.2" />
          <path d="M10 6.3V13.7M8.1 8.1L10 6.2L11.9 8.1M8.1 11.9L10 13.8L11.9 11.9" />
        </svg>
      );
    case "record":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none">
          <circle cx="10" cy="10" r="6.4" stroke="currentColor" strokeWidth="1.65" />
          <circle cx="10" cy="10" r="3" fill="currentColor" />
        </svg>
      );
    case "ocr":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round">
          <path d="M4 7V5.2C4 4.5 4.5 4 5.2 4H7M13 4H14.8C15.5 4 16 4.5 16 5.2V7M16 13V14.8C16 15.5 15.5 16 14.8 16H13M7 16H5.2C4.5 16 4 15.5 4 14.8V13" />
          <path d="M6.8 8H13.2M6.8 10.6H11.8M6.8 13.2H10.2" />
        </svg>
      );
    case "pin":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
          <path d="M11.6 4.2L15.8 8.4L14.3 9.9L12.8 9.2L10.3 11.7L10.9 13.5L9.4 15L6.5 12.1L4 16L7.9 13.5L5 10.6L6.5 9.1L8.3 9.7L10.8 7.2L10.1 5.7L11.6 4.2Z" />
        </svg>
      );
    case "save":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
          <path d="M4.5 4H13.4L16 6.6V15.5C16 15.8 15.8 16 15.5 16H4.5C4.2 16 4 15.8 4 15.5V4.5C4 4.2 4.2 4 4.5 4Z" />
          <path d="M6.8 4V8H12.4V4M6.8 16V11.2H13.2V16" />
        </svg>
      );
    case "confirm":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="2.15" strokeLinecap="round" strokeLinejoin="round">
          <path d="M4.8 10.4L8.3 13.9L15.4 6.5" />
        </svg>
      );
    case "cancel":
      return (
        <svg viewBox="0 0 20 20" className="h-[15px] w-[15px]" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
          <path d="M5.6 5.6L14.4 14.4M14.4 5.6L5.6 14.4" />
        </svg>
      );
  }
}

export function ShotDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  const skyMatrix = useMemo(() => buildLoupeMatrix("sky"), []);
  const edgeMatrix = useMemo(() => buildLoupeMatrix("edge"), []);
  const accentMatrix = useMemo(() => buildLoupeMatrix("accent"), []);

  // Act state derivation (17s choreographed timeline)
  const snapLocked = elapsed >= 1050;
  const showLoupe = elapsed >= 2500 && elapsed < 6450;
  const loupeCopied = elapsed >= 5450 && elapsed < 6450;

  const loupeSample: LoupeSample =
    elapsed < 3850
      ? {
          hex: "#53A4D7",
          rgb: "RGB(83, 164, 215)",
          coord: "1322, 339",
          showRgbPrimary: false,
          leftPct: 35,
          topPct: 16,
          matrix: skyMatrix,
        }
      : elapsed < 4950
        ? {
            hex: "#2B8AE2",
            rgb: "RGB(43, 138, 226)",
            coord: "1418, 396",
            showRgbPrimary: true,
            leftPct: 48,
            topPct: 24,
            matrix: edgeMatrix,
          }
        : {
            hex: "#007AFF",
            rgb: "RGB(0, 122, 255)",
            coord: "1480, 412",
            showRgbPrimary: false,
            leftPct: 54,
            topPct: 27,
            matrix: accentMatrix,
          };

  const activeTool: ToolbarToolId =
    elapsed >= 11550 && elapsed < 15000
      ? "ocr"
      : elapsed >= 9150 && elapsed < 11550
        ? "step"
        : elapsed >= 7050 && elapsed < 9150
          ? "rect"
          : "select";

  const showPropertyPill =
    snapLocked &&
    elapsed < 11550 &&
    (activeTool === "rect" || activeTool === "step");

  // Non-destructive tiny-skia vector overlay progression (Act 3, persists through Act 4 & Act 5 Pin)
  const rectDrawProgress =
    elapsed < 7550 ? 0 : Math.min(1, (elapsed - 7550) / 550);
  const showRectAnnotation = rectDrawProgress > 0;
  const showArrowAnnotation = elapsed >= 8250;
  const showStampOne = elapsed >= 9800;
  const showStampTwo = elapsed >= 10450;
  const canUndo = showRectAnnotation;

  // Act 4: WinRT Offline OCR
  const showOcr = elapsed >= 11550 && elapsed < 15000;
  const ocrScanning = elapsed >= 11550 && elapsed < 12050;
  const ocrCopied = elapsed >= 13350 && elapsed < 15000;

  // Act 5: Pin-on-Top floating window
  const pinned = elapsed >= 15000;

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoShot"
      fpsText={pinned ? "Pin · TopMost" : "120 fps"}
      cpuText="DXGI Freeze"
      locale={locale}
    >
      <div className="relative flex flex-1 flex-col overflow-hidden">
        {/* Background Desktop Peek (Right edge secondary window just like NanoShot.png) */}
        <div
          aria-hidden
          className="pointer-events-none absolute right-0 top-8 bottom-8 w-20 rounded-l-xl border border-white/25 bg-white/80 p-2 text-[9px] text-zinc-500 shadow-lg"
        >
          <div className="font-semibold text-zinc-700">Mi…</div>
          <div className="mt-2 h-2 w-10 rounded bg-zinc-300/80" />
          <div className="mt-1.5 h-2 w-12 rounded bg-zinc-200/80" />
          <div className="mt-5 font-semibold text-zinc-700">占用</div>
          <div className="mt-1 text-[8px] tabular-nums">1.74 GB</div>
        </div>

        {/* 4-Strip Frozen Screen Dimming Veil (clears cleanly when detached as Pin-on-Top in Act 5) */}
        <div
          aria-hidden
          className="pointer-events-none absolute inset-0 z-10 transition-opacity duration-500"
          style={{ opacity: pinned ? 0 : 1 }}
        >
          {snapLocked ? (
            <>
              <div className="absolute inset-x-0 top-0 h-[34px] bg-slate-950/42" />
              <div className="absolute inset-x-0 bottom-0 h-[62px] bg-slate-950/42" />
              <div className="absolute left-0 top-[34px] bottom-[62px] w-[3.5%] bg-slate-950/42" />
              <div className="absolute right-0 top-[34px] bottom-[62px] w-[3.5%] bg-slate-950/42" />
            </>
          ) : (
            <div className="absolute inset-0 bg-slate-950/32 transition-colors duration-300" />
          )}
        </div>

        {/* Main Capture Selection / Pinned Window Area */}
        <div className="relative z-20 flex flex-1 flex-col px-[3.5%] pt-[34px] pb-[62px]">
          {/* Top-Left Dimension Pill (`1838 × 1133`) hovering outside the top-left of selection (1:1 NanoShot.png) */}
          {!pinned ? (
            <div className="pointer-events-none absolute left-[3.5%] top-[6px] z-30 flex items-center gap-2">
              {snapLocked ? (
                <span className="nano-pop-in inline-flex h-[22px] items-center rounded-full border border-white/85 bg-white/94 px-2.5 font-micro text-[11px] font-semibold tracking-tight text-zinc-900 shadow-[0_4px_14px_rgba(0,0,0,0.22)] tabular-nums">
                  1838 × 1133
                </span>
              ) : (
                <span className="inline-flex h-[22px] items-center gap-1.5 rounded-full border border-[#007AFF]/70 bg-zinc-900/85 px-2.5 font-micro text-[10.5px] font-semibold text-white shadow">
                  <span className="h-1.5 w-1.5 rounded-full bg-[#38BDF8]" />
                  <span>{isZh ? "智能吸附 · NanoFiles 窗口" : "Window Snap · NanoFiles"}</span>
                </span>
              )}
            </div>
          ) : null}

          {/* Selection Marquee / Pin-on-Top Floating Capture Surface */}
          <div
            className="relative flex flex-1 flex-col transition-all duration-500 ease-[cubic-bezier(0.22,1,0.36,1)]"
            style={{
              transform: pinned ? "scale(0.84) translateY(8px)" : "scale(1) translateY(0px)",
            }}
          >
            {/* Selection Border & 8 Crisp White-Filled Blue-Ringed Resize Handles (1:1 NanoShot.png) */}
            {!pinned ? (
              <div
                aria-hidden
                className={`pointer-events-none absolute -inset-[1.5px] z-30 transition-all duration-300 ${
                  snapLocked
                    ? "border-[1.5px] border-[#007AFF]"
                    : "rounded-[14px] border-2 border-[#38BDF8] shadow-[0_0_0_4px_rgba(56,189,248,0.2)]"
                }`}
              >
                {snapLocked ? (
                  <>
                    {/* Top row: TL, TC, TR */}
                    <span className="absolute -left-[4.5px] -top-[4.5px] h-[9px] w-[9px] rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    <span className="absolute left-1/2 -top-[4.5px] h-[9px] w-[9px] -translate-x-1/2 rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    <span className="absolute -right-[4.5px] -top-[4.5px] h-[9px] w-[9px] rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    {/* Middle row: ML, MR */}
                    <span className="absolute -left-[4.5px] top-1/2 h-[9px] w-[9px] -translate-y-1/2 rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    <span className="absolute -right-[4.5px] top-1/2 h-[9px] w-[9px] -translate-y-1/2 rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    {/* Bottom row: BL, BC, BR */}
                    <span className="absolute -bottom-[4.5px] -left-[4.5px] h-[9px] w-[9px] rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    <span className="absolute -bottom-[4.5px] left-1/2 h-[9px] w-[9px] -translate-x-1/2 rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                    <span className="absolute -bottom-[4.5px] -right-[4.5px] h-[9px] w-[9px] rounded-full border-[1.5px] border-[#007AFF] bg-white shadow-sm" />
                  </>
                ) : null}
              </div>
            ) : null}

            {/* Captured Sharp NanoFiles Window (1:1 layout from NanoShot.png) */}
            <div
              className={`relative flex flex-1 overflow-hidden rounded-[13px] bg-[#f7f8fa] text-zinc-900 transition-all duration-500 ${
                pinned
                  ? "border-[1.5px] border-[#007AFF]/75 shadow-[0_28px_72px_rgba(0,0,0,0.36),0_0_32px_rgba(0,122,255,0.34)]"
                  : "border border-black/[0.08] shadow-[0_22px_60px_rgba(0,0,0,0.28)]"
              }`}
            >
              {/* Left Frosted Sidebar Card */}
              <aside className="hidden w-[176px] shrink-0 flex-col p-2.5 sm:flex">
                <div className="flex flex-1 flex-col rounded-[11px] border border-black/[0.06] bg-white px-2.5 py-2 shadow-[0_2px_10px_rgba(0,0,0,0.04)]">
                  {/* Recent NanoShot files card (exact detail from NanoShot.png) */}
                  <div className="space-y-1.5 rounded-[8px] border border-black/[0.05] bg-[#fafbfc] p-2 text-[10px] text-zinc-700">
                    {[1, 2, 3].map((idx) => (
                      <div key={idx} className="flex items-center gap-1.5 truncate">
                        <ImageIcon className="h-3 w-3 shrink-0 text-rose-500" />
                        <span className="truncate font-medium">NanoShot_20261218_…</span>
                      </div>
                    ))}
                  </div>

                  {/* Home */}
                  <div className="mt-2.5 flex items-center gap-1.5 px-1.5 py-1 text-[11px] font-medium text-zinc-800">
                    <Home className="h-3.5 w-3.5 text-[#007AFF]" />
                    <span>{isZh ? "主文件夹" : "Home"}</span>
                  </div>

                  {/* Quick Access */}
                  <div className="mt-1.5 px-1.5 text-[9.5px] font-medium text-zinc-400">
                    {isZh ? "快速访问" : "Quick Access"}
                  </div>
                  <div className="mt-1 space-y-0.5">
                    {SIDEBAR_QUICK.map((name) => (
                      <div
                        key={name}
                        className="flex items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[10.5px] text-zinc-700"
                      >
                        <Folder className="h-3.5 w-3.5 text-[#3B82F6]" />
                        <span className="truncate">{name}</span>
                      </div>
                    ))}
                  </div>

                  {/* Bookmarks */}
                  <div className="mt-2 px-1.5 text-[9.5px] font-medium text-zinc-400">
                    {isZh ? "书签" : "Bookmarks"}
                  </div>
                  <div className="mt-1 space-y-0.5 text-[10.5px] text-zinc-700">
                    {(isZh ? ["桌面", "下载", "文稿", "图片"] : ["Desktop", "Downloads", "Documents", "Pictures"]).map(
                      (item) => (
                        <div key={item} className="flex items-center gap-1.5 px-1.5 py-0.5">
                          <span className="h-2.5 w-2.5 rounded-[3px] border border-[#3B82F6]/70 bg-[#3B82F6]/12" />
                          <span>{item}</span>
                        </div>
                      ),
                    )}
                  </div>
                </div>
              </aside>

              {/* Right Main File Explorer Pane */}
              <div className="flex min-w-0 flex-1 flex-col pr-2.5 py-2">
                {/* Tab Bar + Window Controls */}
                <div className="flex items-center justify-between gap-2 px-1">
                  <div className="flex items-center gap-1.5 overflow-hidden text-[10.5px]">
                    <span className="hidden items-center gap-1.5 rounded-full px-2.5 py-1 text-zinc-500 md:inline-flex">
                      <Folder className="h-3 w-3 text-zinc-400" />
                      <span>images</span>
                      <X className="h-2.5 w-2.5 opacity-60" />
                    </span>
                    <span className="inline-flex items-center gap-1.5 rounded-full border border-black/[0.06] bg-white px-3 py-1 font-medium text-zinc-900 shadow-xs">
                      <Folder className="h-3 w-3 text-[#007AFF]" />
                      <span>18190</span>
                      <X className="h-2.5 w-2.5 text-zinc-400" />
                    </span>
                    <span className="hidden items-center gap-1.5 rounded-full px-2.5 py-1 text-zinc-500 sm:inline-flex">
                      <Folder className="h-3 w-3 text-zinc-400" />
                      <span>NanoShot</span>
                      <X className="h-2.5 w-2.5 opacity-60" />
                    </span>
                    <Plus className="ml-1 h-3.5 w-3.5 text-zinc-500" />
                  </div>
                  <div className="flex items-center gap-2 rounded-full border border-black/[0.06] bg-white/90 px-2.5 py-1 text-zinc-600">
                    <span className="h-[1.5px] w-2 bg-zinc-500" />
                    <span className="h-2 w-2 rounded-[2px] border border-zinc-500" />
                    <X className="h-3 w-3" />
                  </div>
                </div>

                {/* Navigation & Breadcrumb Pill */}
                <div className="mt-1.5 flex items-center gap-2 px-1">
                  <div className="flex items-center gap-1 rounded-full border border-black/[0.05] bg-white px-2 py-1 text-zinc-400">
                    <ChevronLeft className="h-3 w-3 text-zinc-700" />
                    <ChevronRight className="h-3 w-3" />
                    <ChevronUp className="h-3 w-3 text-zinc-700" />
                  </div>
                  <div className="relative flex flex-1 items-center gap-1.5 rounded-full border border-black/[0.05] bg-[#eef0f3] px-3 py-1 text-[11px] text-zinc-600">
                    <Folder className="h-3.5 w-3.5 text-[#3B82F6]" />
                    <span>C:</span>
                    <ChevronRight className="h-3 w-3 text-zinc-400" />
                    <span>Users</span>
                    <ChevronRight className="h-3 w-3 text-zinc-400" />
                    <span className="font-semibold text-zinc-900">18190</span>
                    {/* OCR line highlight on breadcrumb */}
                    {showOcr ? (
                      <span className="nano-pop-in pointer-events-none absolute inset-y-0.5 left-2 w-44 rounded-[4px] border border-[#007AFF]/75 bg-[#007AFF]/14" />
                    ) : null}
                  </div>
                  <div className="hidden items-center gap-1 rounded-full border border-black/[0.05] bg-white px-2 py-1 text-zinc-500 sm:flex">
                    <LayoutGrid className="h-3 w-3" />
                    <List className="h-3 w-3 text-[#007AFF]" />
                    <MoreVertical className="h-3 w-3" />
                  </div>
                </div>

                {/* Command Bar */}
                <div className="mt-1.5 flex items-center justify-between gap-2 px-1 text-[10.5px] text-zinc-700">
                  <div className="flex items-center gap-2.5">
                    <span className="inline-flex items-center gap-1 rounded-full bg-[#e3effd] px-2.5 py-0.5 font-medium text-[#0066D6]">
                      <Plus className="h-3 w-3" />
                      <span>{isZh ? "新建" : "New"}</span>
                      <ChevronDown className="h-2.5 w-2.5" />
                    </span>
                    <span className="hidden items-center gap-1 text-zinc-600 sm:inline-flex">
                      <Scissors className="h-3 w-3" />
                      <span>{isZh ? "剪切" : "Cut"}</span>
                    </span>
                    <span className="hidden text-zinc-600 md:inline">
                      {isZh ? "重命名" : "Rename"}
                    </span>
                    <span className="hidden items-center gap-1 text-zinc-600 md:inline-flex">
                      <Trash2 className="h-3 w-3" />
                      <span>{isZh ? "删除" : "Delete"}</span>
                    </span>
                  </div>
                  <div className="relative flex items-center gap-2 text-[10px] text-zinc-400 tabular-nums">
                    <span>{isZh ? "179 项 · 1 已选" : "179 items · 1 selected"}</span>
                    <Search className="h-3 w-3 text-zinc-500" />
                    {showOcr ? (
                      <span className="nano-pop-in pointer-events-none absolute -inset-x-1 -inset-y-0.5 rounded-[4px] border border-[#007AFF]/70 bg-[#007AFF]/12" />
                    ) : null}
                  </div>
                </div>

                {/* Table Column Headers */}
                <div className="mt-2 grid grid-cols-[1.5fr_1.1fr_0.4fr_0.6fr] items-center border-b border-black/[0.06] px-2.5 pb-1 text-[10px] font-medium text-zinc-500">
                  <span>{isZh ? "名称" : "Name"}</span>
                  <span className="inline-flex items-center gap-1 text-zinc-700">
                    <span>{isZh ? "修改日期" : "Date Modified"}</span>
                    <ChevronDown className="h-2.5 w-2.5" />
                  </span>
                  <span>{isZh ? "大小" : "Size"}</span>
                  <span>{isZh ? "种类" : "Kind"}</span>
                </div>

                {/* File List Rows (zebra striped + vivid #007AFF Downloads row matching NanoShot.png) */}
                <div className="mt-1 flex flex-1 flex-col justify-between gap-[1px] overflow-hidden text-[11px]">
                  {FILE_ROWS.map((row, idx) => {
                    const isSelected = "selected" in row && row.selected;
                    const ocrLineMatch = showOcr && (idx === 0 || idx === 1 || idx === 3);
                    return (
                      <div
                        key={row.name}
                        className={`relative grid grid-cols-[1.5fr_1.1fr_0.4fr_0.6fr] items-center rounded-[7px] px-2.5 py-[4.5px] tabular-nums ${
                          isSelected
                            ? "bg-[#007AFF] font-medium text-white shadow-[0_1px_4px_rgba(0,122,255,0.28)]"
                            : idx % 2 === 1
                              ? "bg-[#eef0f3]/75 text-zinc-800"
                              : "bg-white/80 text-zinc-800"
                        }`}
                      >
                        <span className="flex items-center gap-1.5 truncate">
                          <ChevronRight
                            className={`h-3 w-3 shrink-0 ${
                              isSelected ? "text-white/85" : "text-zinc-400"
                            }`}
                          />
                          <Folder
                            className={`h-3.5 w-3.5 shrink-0 ${
                              isSelected ? "text-white" : "text-[#3B82F6]"
                            }`}
                          />
                          <span className="truncate">{row.name}</span>
                        </span>
                        <span
                          className={`truncate font-micro text-[10.5px] ${
                            isSelected ? "text-white/95" : "text-zinc-500"
                          }`}
                        >
                          {row.date}
                        </span>
                        <span className={isSelected ? "text-white/80" : "text-zinc-400"}>--</span>
                        <span className={isSelected ? "text-white/90" : "text-zinc-500"}>
                          {isZh ? row.kindZh : row.kindEn}
                        </span>

                        {/* WinRT OCR line highlight overlay */}
                        {ocrLineMatch ? (
                          <span
                            className={`nano-pop-in pointer-events-none absolute inset-y-[2px] left-6 right-4 rounded-[4px] border ${
                              isSelected
                                ? "border-amber-300/90 bg-amber-300/20"
                                : "border-[#007AFF]/75 bg-[#007AFF]/14"
                            }`}
                          />
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              </div>

              {/* Non-Destructive tiny-skia Vector Annotation SVG Layer (Act 3, stays crisp into Act 5 Pin) */}
              {showRectAnnotation ? (
                <svg
                  viewBox="0 0 1000 560"
                  preserveAspectRatio="none"
                  className="pointer-events-none absolute inset-0 z-20 h-full w-full"
                >
                  {/* Crisp red vector rectangle smoothly drawn over the Downloads row */}
                  <rect
                    x="244"
                    y="246"
                    width={Math.round(528 * rectDrawProgress)}
                    height={Math.round(54 * Math.min(1, rectDrawProgress * 1.4))}
                    rx="10"
                    fill="rgba(255, 59, 48, 0.08)"
                    stroke="#FF3B30"
                    strokeWidth="3.5"
                  />

                  {/* Curved red vector arrow pointing at the Downloads date */}
                  {showArrowAnnotation ? (
                    <g className="nano-pop-in">
                      <path
                        d="M 792 178 Q 748 192 708 242"
                        fill="none"
                        stroke="#FF3B30"
                        strokeWidth="3.6"
                        strokeLinecap="round"
                      />
                      <path
                        d="M 702 224 L 706 245 L 726 239"
                        fill="none"
                        stroke="#FF3B30"
                        strokeWidth="3.6"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                      />
                    </g>
                  ) : null}
                </svg>
              ) : null}

              {/* Auto-incrementing Vector Numbered Stamps ① & ② */}
              {showStampOne ? (
                <div className="nano-pop-in pointer-events-none absolute left-[22.2%] top-[43.5%] z-20 flex h-7 w-7 items-center justify-center rounded-full border-2 border-white bg-[#FF3B30] font-micro text-xs font-bold text-white shadow-[0_6px_16px_rgba(255,59,48,0.42)]">
                  1
                </div>
              ) : null}
              {showStampTwo ? (
                <div className="nano-pop-in pointer-events-none absolute left-[78.5%] top-[27.5%] z-20 flex h-7 w-7 items-center justify-center rounded-full border-2 border-white bg-[#FF3B30] font-micro text-xs font-bold text-white shadow-[0_6px_16px_rgba(255,59,48,0.42)]">
                  2
                </div>
              ) : null}

              {/* OCR Vertical Scan Sweep Line */}
              {ocrScanning ? (
                <div
                  aria-hidden
                  className="pointer-events-none absolute inset-x-0 z-20 h-16 bg-gradient-to-b from-transparent via-[#007AFF]/22 to-[#007AFF]/45 transition-all duration-300"
                  style={{
                    top: `${Math.min(82, ((elapsed - 11550) / 500) * 85)}%`,
                  }}
                />
              ) : null}

              {/* Iconic Cursor-Following 11×11 Pixel Loupe Color Picker Card (1:1 NanoShot.png & loupe_view.rs) */}
              {showLoupe ? (
                <div
                  className="pointer-events-none absolute z-30 w-[156px] rounded-[14px] border border-black/[0.09] bg-white/95 p-2.5 shadow-[0_18px_44px_rgba(0,0,0,0.24)] backdrop-blur-xl transition-[left,top] duration-500 ease-[cubic-bezier(0.22,1,0.36,1)]"
                  style={{
                    left: `${loupeSample.leftPct}%`,
                    top: `${loupeSample.topPct}%`,
                  }}
                >
                  {/* 11×11 Magnified Pixel Matrix */}
                  <div className="relative grid aspect-square w-full grid-cols-11 grid-rows-11 overflow-hidden rounded-[8px] border border-black/10">
                    {loupeSample.matrix.map((cellHex, idx) => (
                      <span
                        key={idx}
                        className="border-[0.25px] border-white/15"
                        style={{ backgroundColor: cellHex }}
                      />
                    ))}
                    {/* Thin blue crosshair lines */}
                    <span className="absolute inset-x-0 top-1/2 h-px -translate-y-1/2 bg-[#007AFF]/90" />
                    <span className="absolute inset-y-0 left-1/2 w-px -translate-x-1/2 bg-[#007AFF]/90" />
                    {/* Highlighted center pixel square */}
                    <span className="absolute left-1/2 top-1/2 h-[12px] w-[12px] -translate-x-1/2 -translate-y-1/2 border-[1.5px] border-[#007AFF] bg-transparent shadow-[inset_0_0_0_1px_rgba(255,255,255,0.95)]" />
                  </div>

                  {/* Color swatch + HEX/RGB + right-aligned coordinates */}
                  <div className="mt-2 flex items-center justify-between gap-1 text-[11px] tabular-nums">
                    <span className="inline-flex min-w-0 items-center gap-1.5">
                      <span
                        className="h-3 w-3 shrink-0 rounded-[3.5px] border border-black/15"
                        style={{ backgroundColor: loupeSample.hex }}
                      />
                      <span className="truncate font-micro font-bold text-zinc-900">
                        {loupeSample.showRgbPrimary ? loupeSample.rgb : loupeSample.hex}
                      </span>
                    </span>
                    <span className="shrink-0 font-micro text-[9.5px] text-zinc-400">
                      {loupeSample.coord}
                    </span>
                  </div>

                  {/* Secondary color readout */}
                  <div className="mt-0.5 truncate font-micro text-[10px] text-zinc-500 tabular-nums">
                    {loupeSample.showRgbPrimary
                      ? `${loupeSample.hex} (${loupeSample.coord})`
                      : loupeSample.rgb}
                  </div>

                  {/* Footer shortcut hint / copied flash */}
                  <div
                    className={`mt-1 truncate text-[9.5px] font-medium transition-colors ${
                      loupeCopied ? "text-emerald-600" : "text-zinc-400"
                    }`}
                  >
                    {loupeCopied
                      ? isZh
                        ? "✓ [C] 已复制 #007AFF"
                        : "✓ [C] Copied #007AFF"
                      : isZh
                        ? "[C] 复制 · [Shift] 切换 HEX/RGB"
                        : "[C] Copy · [Shift] HEX/RGB"}
                  </div>
                </div>
              ) : null}

              {/* Act 4: Native WinRT Offline OCR Floating Popover (matches ocr_view.rs) */}
              {showOcr ? (
                <div className="nano-pop-in absolute bottom-3.5 right-3.5 z-30 w-[308px] rounded-[14px] border border-black/[0.1] bg-white/95 p-3 text-zinc-900 shadow-[0_22px_50px_rgba(0,0,0,0.26)] backdrop-blur-2xl">
                  <div className="flex items-center justify-between gap-1.5">
                    <div className="flex items-center gap-1.5">
                      <ScanText className="h-3.5 w-3.5 text-[#8A3AC2]" />
                      <span className="text-[11.5px] font-semibold">
                        {isZh ? "文字识别" : "Live Text OCR"}
                      </span>
                      <span className="rounded-full bg-[#007AFF]/12 px-1.5 py-0.5 font-micro text-[9.5px] font-semibold text-[#007AFF]">
                        {isZh ? "零云端 · Windows.Media.Ocr" : "Offline · Windows.Media.Ocr"}
                      </span>
                    </div>
                    <span className="rounded-full bg-zinc-100 px-1.5 py-0.5 font-micro text-[9px] text-zinc-500">
                      zh-Hans
                    </span>
                  </div>

                  <div className="mt-2 rounded-[9px] border border-[#007AFF]/35 bg-[#f7f9fc] p-2 font-micro text-[10.5px] leading-[1.55] text-zinc-800">
                    <div>C:\Users\18190</div>
                    <div className="rounded bg-[#007AFF]/12 px-1 font-medium text-[#0066D6]">
                      Downloads · 2026/12/17 16:40 · 文件夹
                    </div>
                    <div>Desktop · 2026/12/18 07:19 · 文件夹</div>
                    <div className="text-zinc-500">179 项 · 1 已选</div>
                  </div>

                  <div className="mt-2 flex items-center justify-between gap-2">
                    <span className="rounded-lg border border-black/[0.08] bg-white px-2.5 py-1 text-[10.5px] font-medium text-zinc-600">
                      {isZh ? "译文对照" : "Translate"}
                    </span>
                    <span
                      className={`inline-flex items-center gap-1 rounded-lg px-2.5 py-1 text-[10.5px] font-semibold text-white transition-colors ${
                        ocrCopied ? "bg-emerald-600" : "bg-[#007AFF]"
                      }`}
                    >
                      {ocrCopied
                        ? isZh
                          ? "✓ 已复制 4 行文本"
                          : "✓ Copied 4 lines"
                        : isZh
                          ? "复制原文"
                          : "Copy All"}
                    </span>
                  </div>
                </div>
              ) : null}

              {/* Act 5: RustPin Hover Liquid Glass Mini-Bar & Bottom-Right HUD Badge (matches pin_view.rs) */}
              {pinned ? (
                <>
                  <div className="nano-pop-in absolute left-1/2 top-2.5 z-30 flex -translate-x-1/2 items-center gap-1 rounded-full border border-white/85 bg-white/92 px-2.5 py-1 text-[10.5px] font-medium text-zinc-700 shadow-[0_10px_28px_rgba(0,0,0,0.2)] backdrop-blur-xl">
                    <span className="flex h-5 w-5 items-center justify-center rounded-full text-amber-600">
                      <ShotToolbarGlyph id="freehand" />
                    </span>
                    <span className="flex h-5 w-5 items-center justify-center rounded-full text-[#8A3AC2]">
                      <ShotToolbarGlyph id="ocr" />
                    </span>
                    <span className="mx-0.5 h-3.5 w-px bg-black/12" />
                    <span className="font-micro text-[10px] font-semibold text-zinc-600 tabular-nums">
                      95%
                    </span>
                    <span className="font-micro text-[10px] font-semibold text-zinc-600 tabular-nums">
                      100%
                    </span>
                    <span className="mx-0.5 h-3.5 w-px bg-black/12" />
                    <span className="flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/15 text-emerald-600">
                      <ShotToolbarGlyph id="confirm" />
                    </span>
                    <span className="flex h-5 w-5 items-center justify-center rounded-full text-rose-500">
                      <ShotToolbarGlyph id="cancel" />
                    </span>
                  </div>

                  <div className="nano-pop-in absolute bottom-3 right-3 z-30 inline-flex items-center gap-1.5 rounded-full border border-amber-400/60 bg-zinc-900/86 px-3 py-1 text-[11px] font-semibold text-white shadow-xl backdrop-blur-md tabular-nums">
                    <Pin className="h-3.5 w-3.5 text-amber-400" />
                    <span>
                      {isZh
                        ? "桌面置顶贴图 · 透明度 95% · 100%"
                        : "Pinned on Top · Opacity 95% · 100%"}
                    </span>
                  </div>
                </>
              ) : null}
            </div>
          </div>
        </div>

        {/* Secondary Annotation Property Capsule (appears neatly above primary bar in Act 3) */}
        {showPropertyPill ? (
          <div className="nano-pop-in pointer-events-none absolute bottom-[56px] left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-full border border-white/90 bg-white/95 px-3 py-1 shadow-[0_10px_28px_rgba(0,0,0,0.22)] backdrop-blur-2xl">
            <div className="flex items-center gap-1.5">
              <span className="h-1.5 w-1.5 rounded-full bg-zinc-400" />
              <span className="h-2.5 w-2.5 rounded-full bg-[#007AFF] ring-2 ring-[#007AFF]/25" />
              <span className="h-3 w-3 rounded-full bg-zinc-400" />
            </div>
            <span className="h-3.5 w-px bg-black/12" />
            <div className="flex items-center gap-1.5">
              {["#FF3B30", "#FF9500", "#FFCC00", "#34C759", "#007AFF", "#AF52DE"].map((swatch) => (
                <span
                  key={swatch}
                  className={`h-3.5 w-3.5 rounded-full ${
                    swatch === "#FF3B30" ? "ring-2 ring-zinc-900/75 ring-offset-1" : ""
                  }`}
                  style={{ backgroundColor: swatch }}
                />
              ))}
            </div>
            <span className="h-3.5 w-px bg-black/12" />
            <span className="font-micro text-[10px] font-medium text-zinc-600">
              {activeTool === "step"
                ? isZh
                  ? "步骤编号 ①→② · tiny-skia"
                  : "Step Stamp ①→② · tiny-skia"
                : isZh
                  ? "描边 · 矢量非破坏层"
                  : "Outline · Vector Layer"}
            </span>
          </div>
        ) : null}

        {/* Iconic Bottom Floating 27-Tool White Frosted Capsule (1:1 NanoShot.png & toolbar.rs) */}
        <div
          className="absolute inset-x-2 bottom-2.5 z-30 flex justify-center transition-all duration-400"
          style={{
            opacity: snapLocked && !pinned ? 1 : 0,
            transform: snapLocked && !pinned ? "translateY(0)" : "translateY(14px)",
            pointerEvents: snapLocked && !pinned ? "auto" : "none",
          }}
        >
          <div className="flex max-w-full items-center gap-[2px] overflow-x-auto rounded-full border border-white/90 bg-white/95 px-2 py-[5px] shadow-[0_14px_38px_rgba(0,0,0,0.28),0_1px_0_rgba(255,255,255,0.9)_inset] backdrop-blur-2xl [scrollbar-width:none]">
            {TOOLBAR_ITEMS.map((item) => {
              if (item.kind === "sep") {
                return (
                  <span
                    key={item.id}
                    aria-hidden
                    className="mx-[3px] h-[18px] w-px shrink-0 bg-black/[0.12]"
                  />
                );
              }
              const isActive = activeTool === item.id;
              const isDisabled =
                (item.id === "undo" && !canUndo) || item.id === "redo";
              return (
                <span
                  key={item.id}
                  data-demo-id={item.demoId}
                  className="flex h-[28px] w-[28px] shrink-0 items-center justify-center rounded-[8px] transition-colors duration-150"
                  style={{
                    backgroundColor: isActive
                      ? item.color
                      : item.idleBg ?? "transparent",
                    color: isActive ? "#FFFFFF" : item.color,
                    opacity: isDisabled ? 0.34 : 1,
                  }}
                >
                  <ShotToolbarGlyph id={item.id} />
                </span>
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
