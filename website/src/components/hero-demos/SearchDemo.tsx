"use client";

import {
  Archive,
  ArrowDown,
  Copy,
  FileCode2,
  FileImage,
  FileText,
  Film,
  Folder,
  FolderOpen,
  HelpCircle,
  LayoutGrid,
  Music,
  PanelRight,
  Play,
  Search,
  Settings,
  Terminal,
  X,
  XCircle,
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

const TOTAL_MS = 16500;

const CURSOR_STEPS: readonly AnchoredCursorStep[] = [
  // Act 1 (0–3.2s): Click [?] Syntax Helper -> inspect recipes -> close cleanly
  { at: 0, target: "srch-syntax-btn", clickAt: 650 },
  { at: 1350, target: "srch-syntax-row-ext" },
  { at: 2350, target: "srch-syntax-close", clickAt: 2850 },
  // Act 2 (3.2–7.8s): Focus search capsule -> auto-type "ext:wgsl liquid"
  { at: 3200, target: "srch-input", clickAt: 3600 },
  // Act 3 (7.8–12.2s): Click clear button -> auto-type pinyin initials "nd" -> click .zip row
  { at: 7800, target: "srch-clear", clickAt: 8200 },
  { at: 9550, target: "srch-row-zip", clickAt: 10100 },
  // Act 4 (12.2–16.5s): Click "图片" filter chip -> click wallpaper row to preview image
  { at: 12200, target: "srch-chip-picture", clickAt: 12750 },
  { at: 14100, target: "srch-row-wall-light", clickAt: 14650 },
];

type CategoryId =
  | "all"
  | "folder"
  | "document"
  | "picture"
  | "video"
  | "audio"
  | "archive"
  | "application";

type SearchKind = "code" | "folder" | "document" | "picture" | "archive" | "application";

type HighlightSpan = { start: number; end: number };

type CodeToken = { text: string; tone?: "kw" | "fn" | "type" | "comment" | "num" | "str" };

type ArchiveEntry = { name: string; size: string; isDir?: boolean };

type SearchRow = {
  id: string;
  name: string;
  extension: string;
  parentPath: string;
  fullPath: string;
  size: string;
  modified: string;
  runCount: number;
  kind: SearchKind;
  category: CategoryId;
  pinyin: string;
  initials?: readonly number[];
  codeLines?: readonly (readonly CodeToken[])[];
  archiveEntries?: readonly ArchiveEntry[];
  imageSrc?: string;
  imageDims?: string;
  imageNoteZh?: string;
  imageNoteEn?: string;
  summaryZh?: string;
  summaryEn?: string;
};

const ROWS: readonly SearchRow[] = [
  {
    id: "wgsl",
    name: "liquid_glass.wgsl",
    extension: "wgsl",
    parentPath: "C:\\projects\\NanoDock\\crates\\macos-optical\\shaders",
    fullPath: "C:\\projects\\NanoDock\\crates\\macos-optical\\shaders\\liquid_glass.wgsl",
    size: "14.2 KB",
    modified: "2026/12/21 19:40",
    runCount: 42,
    kind: "code",
    category: "document",
    pinyin: "lg wgsl ytbl liquid glass",
    codeLines: [
      [
        { text: "@fragment ", tone: "kw" },
        { text: "fn ", tone: "kw" },
        { text: "fs_liquid_glass", tone: "fn" },
        { text: "(in: " },
        { text: "VertexOut", tone: "type" },
        { text: ") -> " },
        { text: "vec4<f32>", tone: "type" },
        { text: " {" },
      ],
      [{ text: "  // Clear / Regular optical convex bezel", tone: "comment" }],
      [
        { text: "  let ", tone: "kw" },
        { text: "n = " },
        { text: "bezel_normal", tone: "fn" },
        { text: "(in.uv, u.radius);" },
      ],
      [
        { text: "  let ", tone: "kw" },
        { text: "refr = " },
        { text: "sample_backdrop", tone: "fn" },
        { text: "(in.uv + n.xy * " },
        { text: "0.018", tone: "num" },
        { text: ");" },
      ],
      [
        { text: "  return ", tone: "kw" },
        { text: "composite_specular_rim", tone: "fn" },
        { text: "(refr, n);" },
      ],
      [{ text: "}" }],
    ],
  },
  {
    id: "specular",
    name: "specular_edge.wgsl",
    extension: "wgsl",
    parentPath: "C:\\projects\\NanoDock\\crates\\macos-optical\\shaders",
    fullPath: "C:\\projects\\NanoDock\\crates\\macos-optical\\shaders\\specular_edge.wgsl",
    size: "8.4 KB",
    modified: "2026/12/20 16:08",
    runCount: 19,
    kind: "code",
    category: "document",
    pinyin: "se wgsl specular edge",
    codeLines: [
      [
        { text: "fn ", tone: "kw" },
        { text: "dual_lobe_glare", tone: "fn" },
        { text: "(uv: " },
        { text: "vec2<f32>", tone: "type" },
        { text: ") -> " },
        { text: "f32", tone: "type" },
        { text: " {" },
      ],
      [
        { text: "  return ", tone: "kw" },
        { text: "smoothstep", tone: "fn" },
        { text: "(" },
        { text: "0.0", tone: "num" },
        { text: ", " },
        { text: "1.0", tone: "num" },
        { text: ", dot(uv, LIGHT_DIR));" },
      ],
      [{ text: "}" }],
    ],
  },
  {
    id: "setup",
    name: "NanoDock-v0.2.6-x64-Setup.exe",
    extension: "exe",
    parentPath: "C:\\Users\\18190\\Downloads",
    fullPath: "C:\\Users\\18190\\Downloads\\NanoDock-v0.2.6-x64-Setup.exe",
    size: "16.8 MB",
    modified: "2026/12/21 20:14",
    runCount: 6,
    kind: "application",
    category: "application",
    pinyin: "nd setup exe azb",
    initials: [0, 4],
    summaryZh: "Inno Setup x64 安装包 · 内置 NanoSearchService 零权限弹窗索引服务 · Authenticode 已签名",
    summaryEn: "Inno Setup x64 installer · Bundles NanoSearchService NTFS USN daemon · Signed binary",
  },
  {
    id: "zip",
    name: "NanoDock-v0.2.6-x64-portable.zip",
    extension: "zip",
    parentPath: "C:\\Users\\18190\\Downloads",
    fullPath: "C:\\Users\\18190\\Downloads\\NanoDock-v0.2.6-x64-portable.zip",
    size: "14.2 MB",
    modified: "2026/12/21 20:11",
    runCount: 11,
    kind: "archive",
    category: "archive",
    pinyin: "nd zip portable ysb",
    initials: [0, 4],
    archiveEntries: [
      { name: "NanoDock.exe", size: "11.8 MB" },
      { name: "nanosearch-svc.exe", size: "1.84 MB" },
      { name: "tray_tap.dll", size: "184 KB" },
      { name: "locales/", size: "4 files", isDir: true },
      { name: "SHA256SUMS.txt", size: "612 B" },
    ],
  },
  {
    id: "dir",
    name: "NanoDock",
    extension: "",
    parentPath: "C:\\projects",
    fullPath: "C:\\projects\\NanoDock",
    size: "--",
    modified: "2026/12/22 08:50",
    runCount: 128,
    kind: "folder",
    category: "folder",
    pinyin: "nd wjj",
    initials: [0, 4],
    summaryZh: "Rust Edition 2024 工作区 · 17 个 crates · rune-mac-shell / website / packaging",
    summaryEn: "Rust Edition 2024 workspace · 17 crates · rune-mac-shell / website / packaging",
  },
  {
    id: "guard",
    name: "explorer_guard.rs",
    extension: "rs",
    parentPath: "C:\\projects\\NanoDock\\crates\\shell-win32\\src",
    fullPath: "C:\\projects\\NanoDock\\crates\\shell-win32\\src\\explorer_guard.rs",
    size: "28.6 KB",
    modified: "2026/12/20 22:15",
    runCount: 27,
    kind: "code",
    category: "document",
    pinyin: "eg rs sh",
    codeLines: [
      [
        { text: "pub struct ", tone: "kw" },
        { text: "ExplorerGuard", tone: "type" },
        { text: " {" },
      ],
      [{ text: "  // Never kills explorer.exe, zero Winlogon edits", tone: "comment" }],
      [
        { text: "  restored: ", },
        { text: "AtomicBool", tone: "type" },
        { text: "," },
      ],
      [{ text: "}" }],
    ],
  },
  {
    id: "shot",
    name: "NanoShot_20261218_171332.png",
    extension: "png",
    parentPath: "C:\\projects\\NanoDock\\src\\images",
    fullPath: "C:\\projects\\NanoDock\\src\\images\\NanoShot_20261218_171332.png",
    size: "210 KB",
    modified: "2026/12/18 17:13",
    runCount: 9,
    kind: "picture",
    category: "picture",
    pinyin: "ns png jt tp",
    imageSrc: "/images/NanoShot_20261218_171332.png",
    imageDims: "2560 × 1440 · sRGB",
    imageNoteZh: "NanoShot DXGI 桌面复制零拷贝截屏",
    imageNoteEn: "Captured natively by NanoShot DXGI Duplication",
  },
  {
    id: "wall-light",
    name: "wallpaper-light.jpg",
    extension: "jpg",
    parentPath: "C:\\projects\\NanoDock\\website\\public\\images",
    fullPath: "C:\\projects\\NanoDock\\website\\public\\images\\wallpaper-light.jpg",
    size: "879 KB",
    modified: "2026/12/22 11:18",
    runCount: 15,
    kind: "picture",
    category: "picture",
    pinyin: "wl jpg bz tp",
    imageSrc: "/images/wallpaper-light.jpg",
    imageDims: "3840 × 2400 · Display P3",
    imageNoteZh: "16:10 冰川高山实景壁纸 · Liquid Glass 折射测试图",
    imageNoteEn: "16:10 Glacial alpine wallpaper · Liquid Glass optics ref",
  },
  {
    id: "wall-dark",
    name: "wallpaper-dark.jpg",
    extension: "jpg",
    parentPath: "C:\\projects\\NanoDock\\website\\public\\images",
    fullPath: "C:\\projects\\NanoDock\\website\\public\\images\\wallpaper-dark.jpg",
    size: "871 KB",
    modified: "2026/12/22 11:18",
    runCount: 12,
    kind: "picture",
    category: "picture",
    pinyin: "wd jpg bz tp",
    imageSrc: "/images/wallpaper-dark.jpg",
    imageDims: "3840 × 2400 · Display P3",
    imageNoteZh: "16:10 极夜星空实景壁纸 · 暗色玻璃材质基准",
    imageNoteEn: "16:10 Night sky alpine wallpaper · Dark Glass reference",
  },
  {
    id: "settings-png",
    name: "NanoDock-settings.png",
    extension: "png",
    parentPath: "C:\\projects\\NanoDock\\src\\images",
    fullPath: "C:\\projects\\NanoDock\\src\\images\\NanoDock-settings.png",
    size: "138 KB",
    modified: "2026/12/18 17:18",
    runCount: 5,
    kind: "picture",
    category: "picture",
    pinyin: "nd png sz tp",
    initials: [0, 4],
    imageSrc: "/images/NanoDock-settings.png",
    imageDims: "1840 × 1260 · sRGB",
    imageNoteZh: "NanoDock 系统设置面板 Liquid Glass 快照",
    imageNoteEn: "NanoDock Settings Liquid Glass snapshot",
  },
];

type SyntaxRecipe = {
  id: string;
  snippet: string;
  descZh: string;
  descEn: string;
};

// Exact 8 recipes from rune-mac-shell/crates/shell-ui/src/search/syntax_popover.rs & strings.rs
const SYNTAX_RECIPES: readonly SyntaxRecipe[] = [
  {
    id: "ext",
    snippet: "ext:rs;toml;md",
    descZh: "按扩展名极速过滤（分号分隔）",
    descEn: "Filter by file extensions (semicolon separated)",
  },
  {
    id: "size",
    snippet: "size:>10mb",
    descZh: "按文件大小范围筛选",
    descEn: "Filter by file size threshold or range",
  },
  {
    id: "dm",
    snippet: "dm:today",
    descZh: "按修改日期筛选（today / last7d）",
    descEn: "Filter by date modified (today / last7d)",
  },
  {
    id: "path",
    snippet: "path:NanoDock\\docs",
    descZh: "按完整目录路径匹配",
    descEn: "Match against full folder path",
  },
  {
    id: "not",
    snippet: "!temp !node_modules",
    descZh: "排除包含指定词元的条目",
    descEn: "Exclude results matching term",
  },
  {
    id: "or",
    snippet: "*.png | *.jpg",
    descZh: "逻辑或：匹配任一条件",
    descEn: "Logical OR between alternatives",
  },
  {
    id: "regex",
    snippet: "regex:^IMG_\\d{4}",
    descZh: "使用正则表达式精确匹配",
    descEn: "Match using regular expression",
  },
  {
    id: "pinyin",
    snippet: "xmjh",
    descZh: "中文拼音首字母直接检索（如 项目计划）",
    descEn: "Match Chinese filenames by pinyin initials",
  },
];

// Exact 8 categories from NanoSearchCategory::ALL in model.rs / filter_chips.rs
const CATEGORY_CHIPS: readonly {
  id: CategoryId;
  labelZh: string;
  labelEn: string;
  defaultBadge: string;
  hideOnSm?: boolean;
}[] = [
  { id: "all", labelZh: "全部", labelEn: "All", defaultBadge: "1.4M" },
  { id: "folder", labelZh: "文件夹", labelEn: "Folders", defaultBadge: "148k" },
  { id: "document", labelZh: "文档", labelEn: "Docs", defaultBadge: "312k" },
  { id: "picture", labelZh: "图片", labelEn: "Images", defaultBadge: "84k" },
  { id: "video", labelZh: "视频", labelEn: "Video", defaultBadge: "3,410", hideOnSm: true },
  { id: "audio", labelZh: "音频", labelEn: "Audio", defaultBadge: "12k", hideOnSm: true },
  { id: "archive", labelZh: "压缩包", labelEn: "Archives", defaultBadge: "6,280" },
  { id: "application", labelZh: "应用", labelEn: "Apps", defaultBadge: "9,140", hideOnSm: true },
];

function computeNameSpans(row: SearchRow, rawQuery: string): HighlightSpan[] {
  const q = rawQuery.trim().toLowerCase();
  if (!q || "ext:".startsWith(q)) return [];
  const spans: HighlightSpan[] = [];
  const lowerName = row.name.toLowerCase();

  const extMatch = q.match(/ext:([a-z0-9;]+)/);
  if (extMatch) {
    const exts = extMatch[1].split(";").filter(Boolean);
    for (const ext of exts) {
      const suffix = `.${ext}`;
      if (lowerName.endsWith(suffix)) {
        spans.push({ start: row.name.length - ext.length, end: row.name.length });
      }
    }
  }

  const cleaned = q.replace(/ext:[a-z0-9;]+/g, "").trim();
  if (cleaned) {
    const tokens = cleaned.split(/\s+/).filter(Boolean);
    for (const tok of tokens) {
      const idx = lowerName.indexOf(tok);
      if (idx >= 0) {
        spans.push({ start: idx, end: idx + tok.length });
      } else if (tok === "nd" && row.initials && row.initials.length >= 2) {
        spans.push({ start: row.initials[0], end: row.initials[0] + 1 });
        spans.push({ start: row.initials[1], end: row.initials[1] + 1 });
      } else if (tok === "n" && row.initials && row.initials.length >= 1) {
        spans.push({ start: row.initials[0], end: row.initials[0] + 1 });
      }
    }
  }

  spans.sort((a, b) => a.start - b.start);
  const merged: HighlightSpan[] = [];
  for (const s of spans) {
    const prev = merged[merged.length - 1];
    if (prev && s.start <= prev.end) {
      prev.end = Math.max(prev.end, s.end);
    } else {
      merged.push({ ...s });
    }
  }
  return merged;
}

function HighlightedText({
  value,
  spans,
  selected,
}: {
  value: string;
  spans: readonly HighlightSpan[];
  selected: boolean;
}) {
  if (spans.length === 0) {
    return <span className="truncate">{value}</span>;
  }

  const parts: { text: string; hi: boolean }[] = [];
  let cursor = 0;
  for (const sp of spans) {
    if (sp.start > cursor) {
      parts.push({ text: value.slice(cursor, sp.start), hi: false });
    }
    parts.push({ text: value.slice(sp.start, sp.end), hi: true });
    cursor = sp.end;
  }
  if (cursor < value.length) {
    parts.push({ text: value.slice(cursor), hi: false });
  }

  return (
    <span className="inline-flex min-w-0 items-center truncate">
      {parts.map((part, idx) =>
        part.hi ? (
          <span
            key={idx}
            className={
              selected
                ? "rounded-[3px] bg-white/[0.28] px-[2px] font-semibold text-white"
                : "rounded-[3px] bg-[#007AFF]/[0.14] px-[2px] font-semibold text-[#0052C4] dark:bg-[#0A84FF]/[0.24] dark:text-[#74C0FF]"
            }
          >
            {part.text}
          </span>
        ) : (
          <span key={idx}>{part.text}</span>
        ),
      )}
    </span>
  );
}

function CategoryChipIcon({ id, className }: { id: CategoryId; className?: string }) {
  switch (id) {
    case "all":
      return <Search className={className} />;
    case "folder":
      return <Folder className={className} />;
    case "document":
      return <FileText className={className} />;
    case "picture":
      return <FileImage className={className} />;
    case "video":
      return <Film className={className} />;
    case "audio":
      return <Music className={className} />;
    case "archive":
      return <Archive className={className} />;
    case "application":
      return <LayoutGrid className={className} />;
  }
}

function RowSemanticIcon({
  kind,
  selected,
  size = "sm",
}: {
  kind: SearchKind;
  selected: boolean;
  size?: "sm" | "lg";
}) {
  const cls = size === "lg" ? "h-7 w-7 shrink-0" : "h-[15px] w-[15px] shrink-0";
  // Exact icon tints from shell-ui/src/colors/search.rs
  const tint = selected
    ? "text-white"
    : kind === "folder"
      ? "text-[#1C92F4] dark:text-[#4AAEFF]"
      : kind === "picture"
        ? "text-[#E11D48] dark:text-[#FB7185]"
        : kind === "archive"
          ? "text-[#D97706] dark:text-[#F59E0B]"
          : kind === "application"
            ? "text-[#2563EB] dark:text-[#60A5FA]"
            : kind === "code"
              ? "text-[#0D9488] dark:text-[#2DD4BF]"
              : "text-[#475569] dark:text-[#94A3B8]";

  switch (kind) {
    case "folder":
      return <Folder className={`${cls} ${tint}`} />;
    case "picture":
      return <FileImage className={`${cls} ${tint}`} />;
    case "archive":
      return <Archive className={`${cls} ${tint}`} />;
    case "application":
      return <LayoutGrid className={`${cls} ${tint}`} />;
    case "code":
      return <FileCode2 className={`${cls} ${tint}`} />;
    default:
      return <FileText className={`${cls} ${tint}`} />;
  }
}

function tokenToneClass(tone?: CodeToken["tone"]): string {
  switch (tone) {
    case "kw":
      return "text-[#7C3AED] dark:text-[#C084FC] font-medium";
    case "fn":
      return "text-[#0066CC] dark:text-[#60A5FA]";
    case "type":
      return "text-[#0D9488] dark:text-[#2DD4BF]";
    case "comment":
      return "text-slate-400 dark:text-slate-500 italic";
    case "num":
      return "text-[#D97706] dark:text-[#FBBF24]";
    case "str":
      return "text-[#16A34A] dark:text-[#4ADE80]";
    default:
      return "text-slate-700 dark:text-slate-200";
  }
}

export function SearchDemo({
  locale,
  externalPaused = false,
  onCycleComplete,
  onProgress,
}: DemoProps) {
  const isZh = locale === "zh";
  const stageRef = useRef<HTMLDivElement | null>(null);
  const elapsed = useDemoTimeline(TOTAL_MS, externalPaused, onCycleComplete, onProgress);
  const cursor = useAnchoredCursor(stageRef, CURSOR_STEPS, elapsed);

  // Act 1: Syntax helper popover open between [?] click (650ms) and [×] click (2880ms)
  const syntaxOpen = elapsed >= 650 && elapsed < 2880;
  const syntaxHoveredRow = syntaxOpen && cursor.hoveredId === "srch-syntax-row-ext";

  // Act 4: Category chip switches to "picture" at 12750ms
  const activeCategory: CategoryId = elapsed >= 12750 ? "picture" : "all";

  // Act 2 & Act 3 query typing state
  const query =
    elapsed >= 3750 && elapsed < 8250
      ? sliceTyped("ext:wgsl liquid", 3750, 12, elapsed)
      : elapsed >= 8500 && elapsed < 12750
        ? sliceTyped("nd", 8500, 6, elapsed)
        : "";

  const isTyping =
    (elapsed >= 3600 && elapsed < 5250) || (elapsed >= 8450 && elapsed < 9100);
  const inputFocused = elapsed >= 3600 && elapsed < 12750;

  const results = ROWS.filter((row) => {
    if (activeCategory !== "all" && row.category !== activeCategory) return false;
    const raw = query.trim().toLowerCase();
    if (!raw || "ext:".startsWith(raw)) return true;
    const extMatch = raw.match(/ext:([a-z0-9;]+)/);
    const cleaned = raw.replace(/ext:[a-z0-9;]*/g, "").trim();
    if (extMatch) {
      const exts = extMatch[1].split(";").filter(Boolean);
      const matchesExt = exts.some((e) => row.extension.toLowerCase().startsWith(e));
      if (!matchesExt) return false;
    }
    if (!cleaned) return true;
    const tokens = cleaned.split(/\s+/).filter(Boolean);
    return tokens.every(
      (tok) =>
        row.name.toLowerCase().includes(tok) ||
        row.parentPath.toLowerCase().includes(tok) ||
        row.pinyin.includes(tok),
    );
  });

  // Determine selected row per Act
  let selectedRow = results[0];
  if (elapsed >= 10100 && elapsed < 12750) {
    selectedRow = results.find((r) => r.id === "zip") ?? results[0];
  } else if (elapsed >= 14650) {
    selectedRow = results.find((r) => r.id === "wall-light") ?? results[0];
  } else if (elapsed >= 12750) {
    selectedRow = results.find((r) => r.id === "shot") ?? results[0];
  }

  // Authentic latency readout matching query complexity
  const latencyText =
    query.startsWith("ext:wgsl") && query.includes("liquid")
      ? "0.6 ms"
      : query === "nd"
        ? "0.5 ms"
        : activeCategory === "picture"
          ? "0.4 ms"
          : "0.7 ms";

  const matchedCountDisplay =
    activeCategory === "picture"
      ? "84,210"
      : query.trim().length === 0
        ? "1,428,910"
        : String(results.length);

  const kindBadgeText = selectedRow
    ? selectedRow.kind === "folder"
      ? isZh
        ? "文件夹"
        : "Folder"
      : `${isZh ? "文件" : "File"} (.${selectedRow.extension.toUpperCase()})`
    : "";

  return (
    <DesktopStageShell
      stageRef={stageRef}
      activeApp="NanoSearch"
      fpsText={latencyText}
      cpuText="USN Live"
      locale={locale}
    >
      <div className="flex flex-1 items-center justify-center p-2.5 sm:p-4 lg:p-5">
        {/* 1:1 NanoSearch Solid Native Window Frame (view.rs + colors/search.rs) */}
        <div className="relative flex h-full max-h-[580px] w-full max-w-[1060px] flex-col overflow-hidden rounded-[14px] border border-black/[0.12] bg-[#f8f9fc] text-slate-900 shadow-[0_28px_72px_-16px_rgba(8,26,58,0.42)] dark:border-white/[0.16] dark:bg-[#1a1b22] dark:text-zinc-100 dark:shadow-[0_32px_80px_-14px_rgba(0,0,0,0.75)]">
          {/* 54pt Unified Top Search Bar (search_bar.rs) */}
          <div className="relative flex h-[48px] shrink-0 items-center justify-between gap-3 border-b border-slate-900/[0.08] bg-[#fafbfe] px-3 dark:border-white/10 dark:bg-[#20222a]">
            {/* Leading Glass Toolbar Island: [◧] Inspector | [?] Syntax | [⚙] Settings */}
            <div className="flex h-[30px] shrink-0 items-center rounded-[9px] border border-slate-900/[0.09] bg-white/75 p-[2px] shadow-[0_1px_2px_rgba(15,23,42,0.06)] dark:border-white/[0.12] dark:bg-white/[0.07]">
              <span
                title={isZh ? "切换右侧详情栏" : "Toggle Inspector Pane"}
                className="flex h-[24px] w-[26px] items-center justify-center rounded-[7px] bg-[#007AFF]/[0.14] text-[#0058CC] dark:bg-[#0A84FF]/[0.26] dark:text-[#78C0FF]"
              >
                <PanelRight className="h-[13.5px] w-[13.5px]" />
              </span>
              <span className="mx-[2px] h-[14px] w-px bg-slate-900/[0.1] dark:bg-white/[0.12]" />
              <span
                data-demo-id="srch-syntax-btn"
                title={isZh ? "搜索语法速查" : "Search Syntax Guide"}
                className={`flex h-[24px] w-[26px] items-center justify-center rounded-[7px] transition-colors ${
                  syntaxOpen
                    ? "bg-[#007AFF] text-white shadow-sm dark:bg-[#0A84FF]"
                    : cursor.hoveredId === "srch-syntax-btn"
                      ? "bg-slate-900/[0.08] text-slate-800 dark:bg-white/[0.14] dark:text-white"
                      : "text-slate-600 dark:text-zinc-300"
                }`}
              >
                <HelpCircle className="h-[13.5px] w-[13.5px]" />
              </span>
              <span className="mx-[2px] h-[14px] w-px bg-slate-900/[0.1] dark:bg-white/[0.12]" />
              <span
                title={isZh ? "NanoSearch 偏好设置" : "NanoSearch Settings"}
                className="flex h-[24px] w-[26px] items-center justify-center rounded-[7px] text-slate-600 dark:text-zinc-300"
              >
                <Settings className="h-[13.5px] w-[13.5px]" />
              </span>
            </div>

            {/* Centered 36pt Rounded Search Capsule (build_search_capsule) */}
            <div
              data-demo-id="srch-input"
              className={`flex h-[34px] min-w-0 flex-1 max-w-[610px] items-center gap-1.5 rounded-[10px] pl-3 pr-1.5 transition-all ${
                inputFocused
                  ? "border-[1.5px] border-[#007AFF]/80 bg-white/95 shadow-[0_0_0_2.5px_rgba(0,122,255,0.12)] dark:border-[#3898FF]/85 dark:bg-white/[0.09] dark:shadow-[0_0_0_2.5px_rgba(56,152,255,0.16)]"
                  : "border border-slate-900/[0.12] bg-white/84 dark:border-white/[0.14] dark:bg-white/[0.085]"
              }`}
            >
              <Search
                className={`h-[14px] w-[14px] shrink-0 ${
                  inputFocused ? "text-[#007AFF] dark:text-[#3898FF]" : "text-slate-400 dark:text-zinc-400"
                }`}
              />

              <div className="min-w-0 flex-1 truncate text-[12.5px] font-medium">
                {query ? (
                  <span className="inline-flex items-center text-slate-900 dark:text-zinc-50">
                    {query}
                    {isTyping ? (
                      <span className="ml-[1px] inline-block h-[14px] w-[1.5px] animate-pulse bg-[#007AFF] dark:bg-[#3898FF]" />
                    ) : null}
                  </span>
                ) : (
                  <span className="text-slate-400 dark:text-zinc-500">
                    {isZh
                      ? "输入文件名、拼音首字母或语法 (ext:rs size:>1mb)..."
                      : "Search files, pinyin initials, or syntax (ext:rs size:>1mb)..."}
                  </span>
                )}
              </div>

              {/* Clear Button (XMARK_CIRCLE_FILL) when query non-empty */}
              {query ? (
                <span
                  data-demo-id="srch-clear"
                  className={`flex h-[20px] w-[20px] shrink-0 items-center justify-center rounded-full transition-colors ${
                    cursor.hoveredId === "srch-clear"
                      ? "bg-slate-900/10 text-slate-600 dark:bg-white/15 dark:text-zinc-200"
                      : "text-slate-400 dark:text-zinc-400"
                  }`}
                >
                  <XCircle className="h-[13px] w-[13px]" />
                </span>
              ) : null}

              {/* Instant Result Count + Millisecond Latency Pill */}
              <span className="hidden shrink-0 items-center gap-1 rounded-[6px] bg-emerald-500/[0.12] px-1.5 py-[2px] font-micro text-[10.5px] font-semibold text-emerald-700 tabular-nums dark:bg-emerald-400/[0.15] dark:text-emerald-300 sm:inline-flex">
                <span>
                  {results.length} {isZh ? "项" : "hits"}
                </span>
                <span className="opacity-50">·</span>
                <span>{latencyText}</span>
              </span>

              {/* Vertical Hairline Divider */}
              <span className="h-[15px] w-px shrink-0 bg-slate-900/[0.1] dark:bg-white/[0.12]" />

              {/* Inline Option Toggle Chips: Aa | 路径/Path | .* (search_bar.rs) */}
              <div className="flex shrink-0 items-center gap-[3px]">
                <span className="flex h-[22px] w-[24px] items-center justify-center rounded-[5px] bg-slate-900/[0.045] font-micro text-[10.5px] font-semibold text-slate-600 dark:bg-white/[0.07] dark:text-zinc-300">
                  Aa
                </span>
                <span className="hidden h-[22px] items-center justify-center rounded-[5px] bg-slate-900/[0.045] px-1.5 text-[10.5px] font-medium text-slate-600 dark:bg-white/[0.07] dark:text-zinc-300 sm:flex">
                  {isZh ? "路径" : "Path"}
                </span>
                <span className="flex h-[22px] w-[24px] items-center justify-center rounded-[5px] bg-slate-900/[0.045] font-micro text-[10.5px] font-semibold text-slate-600 dark:bg-white/[0.07] dark:text-zinc-300">
                  .*
                </span>
              </div>
            </div>

            {/* Windows 11 Top-Right Window Caption Controls (win_controls.rs) */}
            <div className="-mr-3 -mt-3.5 hidden h-[34px] shrink-0 items-center self-start sm:flex">
              <span className="flex h-[34px] w-[38px] items-center justify-center text-slate-600 dark:text-zinc-300">
                <svg width="10" height="10" viewBox="0 0 10 10" fill="none">
                  <path d="M0.8 5h8.4" stroke="currentColor" strokeWidth="1.05" strokeLinecap="round" />
                </svg>
              </span>
              <span className="flex h-[34px] w-[38px] items-center justify-center text-slate-600 dark:text-zinc-300">
                <svg width="9.5" height="9.5" viewBox="0 0 10 10" fill="none">
                  <rect x="1.2" y="1.2" width="7.6" height="7.6" rx="1.1" stroke="currentColor" strokeWidth="1.05" />
                </svg>
              </span>
              <span className="flex h-[34px] w-[38px] items-center justify-center text-slate-600 dark:text-zinc-300">
                <svg width="9.5" height="9.5" viewBox="0 0 10 10" fill="none">
                  <path
                    d="M1.4 1.4L8.6 8.6M8.6 1.4L1.4 8.6"
                    stroke="currentColor"
                    strokeWidth="1.1"
                    strokeLinecap="round"
                  />
                </svg>
              </span>
            </div>
          </div>

          {/* 32pt Category Filter Chips Strip (filter_chips.rs: Alt+1..8) */}
          <div className="flex h-[32px] shrink-0 items-center gap-1.5 overflow-hidden border-b border-slate-900/[0.08] bg-[#f8f9fd]/75 px-3.5 dark:border-white/10 dark:bg-[#1c1e26]/78">
            {CATEGORY_CHIPS.map((chip) => {
              const active = activeCategory === chip.id;
              const hovered = cursor.hoveredId === `srch-chip-${chip.id}`;
              const badge =
                chip.id === "all" && query
                  ? String(results.length)
                  : chip.id === "picture" && active
                    ? "84k"
                    : chip.defaultBadge;

              return (
                <span
                  key={chip.id}
                  data-demo-id={`srch-chip-${chip.id}`}
                  className={`${
                    chip.hideOnSm ? "hidden lg:inline-flex" : "inline-flex"
                  } h-[22px] shrink-0 items-center gap-[5px] rounded-full border px-[8.5px] text-[11px] transition-colors ${
                    active
                      ? "border-[#0066E0]/85 bg-[#007AFF]/92 font-semibold text-white dark:border-[#409CFF]/85 dark:bg-[#0A84FF]/90"
                      : hovered
                        ? "border-slate-900/[0.14] bg-slate-900/[0.08] font-medium text-slate-700 dark:border-white/[0.16] dark:bg-white/[0.12] dark:text-zinc-200"
                        : "border-slate-900/[0.08] bg-slate-900/[0.045] font-medium text-slate-600 dark:border-white/[0.1] dark:bg-white/[0.065] dark:text-zinc-300"
                  }`}
                >
                  <CategoryChipIcon id={chip.id} className="h-[11px] w-[11px] shrink-0" />
                  <span>{isZh ? chip.labelZh : chip.labelEn}</span>
                  <span
                    className={`rounded-full px-[4.5px] py-[0.5px] font-micro text-[9.5px] font-semibold tabular-nums ${
                      active
                        ? "bg-white/25 text-white"
                        : "bg-slate-900/[0.07] text-slate-500 dark:bg-white/[0.1] dark:text-zinc-400"
                    }`}
                  >
                    {badge}
                  </span>
                </span>
              );
            })}
          </div>

          {/* Workspace Split: Virtualized Result Table (left) + 260pt Inspector/Quick Look (right) */}
          <div className="flex min-h-0 flex-1 overflow-hidden">
            {/* Left: Result Table (result_table.rs) */}
            <div className="flex min-w-0 flex-1 flex-col bg-white/95 dark:bg-[#1a1b21]/95">
              {/* 28pt Sticky Sortable Column Header */}
              <div className="flex h-[27px] shrink-0 items-center border-b border-slate-900/[0.08] bg-[#f9fafd]/92 px-2.5 text-[11px] font-medium text-slate-500 dark:border-white/10 dark:bg-[#20222a]/92 dark:text-zinc-400">
                <div className="flex min-w-0 flex-[1.2] items-center justify-between px-2 font-semibold text-slate-800 dark:text-zinc-100">
                  <span className="truncate">{isZh ? "名称" : "Name"}</span>
                  <ArrowDown className="h-[10px] w-[10px] shrink-0 text-[#007AFF] dark:text-[#0A84FF]" />
                </div>
                <span className="h-[13px] w-px shrink-0 bg-slate-900/[0.09] dark:bg-white/10" />
                <div className="hidden min-w-0 flex-1 items-center px-2 sm:flex">
                  <span className="truncate">{isZh ? "路径" : "Path"}</span>
                </div>
                <span className="hidden h-[13px] w-px shrink-0 bg-slate-900/[0.09] dark:bg-white/10 sm:block" />
                <div className="flex w-[68px] shrink-0 items-center justify-end px-2">
                  <span>{isZh ? "大小" : "Size"}</span>
                </div>
                <span className="hidden h-[13px] w-px shrink-0 bg-slate-900/[0.09] dark:bg-white/10 lg:block" />
                <div className="hidden w-[112px] shrink-0 items-center px-2 lg:flex">
                  <span>{isZh ? "修改日期" : "Date Modified"}</span>
                </div>
              </div>

              {/* Virtualized Row List (r=8pt zebra & accent capsules) */}
              <div className="flex-1 overflow-y-auto px-2.5 py-1">
                <div className="space-y-[1px]">
                  {results.map((row, idx) => {
                    const selected = selectedRow?.id === row.id;
                    const hovered = cursor.hoveredId === `srch-row-${row.id}`;
                    const isZebra = idx % 2 === 1;
                    const spans = computeNameSpans(row, query);

                    return (
                      <div
                        key={row.id}
                        data-demo-id={`srch-row-${row.id}`}
                        className={`flex h-[28px] items-center rounded-[8px] transition-colors ${
                          selected
                            ? "bg-[#007AFF]/92 text-white dark:bg-[#0A84FF]/90"
                            : hovered
                              ? "bg-slate-900/[0.06] text-slate-900 dark:bg-white/[0.08] dark:text-zinc-100"
                              : isZebra
                                ? "bg-slate-900/[0.028] text-slate-900 dark:bg-white/[0.036] dark:text-zinc-100"
                                : "text-slate-900 dark:text-zinc-100"
                        }`}
                      >
                        {/* Name Column */}
                        <div className="flex min-w-0 flex-[1.2] items-center gap-[7px] px-2 text-[12px]">
                          <RowSemanticIcon kind={row.kind} selected={selected} />
                          <span
                            className={`min-w-0 flex-1 truncate ${
                              row.kind === "folder" ? "font-semibold" : "font-medium"
                            }`}
                          >
                            <HighlightedText value={row.name} spans={spans} selected={selected} />
                          </span>
                        </div>

                        {/* Path Column */}
                        <div
                          className={`hidden min-w-0 flex-1 truncate px-2 font-micro text-[10.5px] sm:block ${
                            selected ? "text-white/85" : "text-slate-500 dark:text-zinc-400"
                          }`}
                        >
                          {row.parentPath}
                        </div>

                        {/* Size Column */}
                        <div
                          className={`w-[68px] shrink-0 truncate px-2 text-right font-micro text-[10.5px] tabular-nums ${
                            selected ? "text-white/90" : "text-slate-500 dark:text-zinc-400"
                          }`}
                        >
                          {row.size}
                        </div>

                        {/* Modified Date Column */}
                        <div
                          className={`hidden w-[112px] shrink-0 truncate px-2 font-micro text-[10.5px] tabular-nums lg:block ${
                            selected ? "text-white/85" : "text-slate-500 dark:text-zinc-400"
                          }`}
                        >
                          {row.modified}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>

            {/* Right: 260pt Inspector + Quick Look Pane (inspector.rs + quicklook.rs) */}
            <div className="hidden w-[252px] shrink-0 flex-col border-l border-slate-900/[0.09] bg-[#f8f9fd]/88 p-2.5 dark:border-white/10 dark:bg-[#1e2028]/88 md:flex lg:w-[268px]">
              {selectedRow ? (
                <div key={selectedRow.id} className="nano-pop-in flex min-h-0 flex-1 flex-col gap-2">
                  {/* Inspector Header */}
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-semibold text-slate-500 dark:text-zinc-400">
                      {isZh ? "项目详情" : "Details"}
                    </span>
                    <span className="rounded-full bg-[#007AFF]/[0.12] px-2 py-[1px] font-micro text-[9.5px] font-semibold text-[#0058CC] dark:bg-[#0A84FF]/[0.24] dark:text-[#78C0FF]">
                      Quick Look
                    </span>
                  </div>

                  {/* Hero: Real Image Thumbnail OR 56pt Squircle File Badge */}
                  {selectedRow.imageSrc ? (
                    <div className="overflow-hidden rounded-[10px] border border-slate-900/[0.1] bg-slate-950/90 shadow-sm dark:border-white/[0.12]">
                      <div className="relative h-[106px] w-full overflow-hidden">
                        <img
                          src={selectedRow.imageSrc}
                          alt={selectedRow.name}
                          className="h-full w-full object-cover object-center"
                        />
                        {selectedRow.imageDims ? (
                          <span className="absolute bottom-1.5 right-1.5 rounded-md bg-black/65 px-1.5 py-[1px] font-micro text-[9px] font-medium text-white backdrop-blur-sm">
                            {selectedRow.imageDims}
                          </span>
                        ) : null}
                      </div>
                      <div className="border-t border-white/10 bg-white/95 px-2.5 py-1.5 dark:bg-[#242630]">
                        <p className="truncate text-[11.5px] font-semibold text-slate-900 dark:text-zinc-100">
                          {selectedRow.name}
                        </p>
                        <p className="truncate text-[10px] text-slate-500 dark:text-zinc-400">
                          {isZh ? selectedRow.imageNoteZh : selectedRow.imageNoteEn}
                        </p>
                      </div>
                    </div>
                  ) : (
                    <div className="flex flex-col items-center gap-1.5 pt-1 text-center">
                      <div className="flex h-[48px] w-[48px] items-center justify-center rounded-[12px] border border-slate-900/[0.09] bg-white/80 shadow-sm dark:border-white/[0.1] dark:bg-white/[0.06]">
                        <RowSemanticIcon kind={selectedRow.kind} selected={false} size="lg" />
                      </div>
                      <p className="w-full truncate text-[12px] font-semibold text-slate-900 dark:text-zinc-100">
                        {selectedRow.name}
                      </p>
                      <span className="rounded-full bg-slate-900/[0.07] px-2 py-[1px] text-[10px] font-medium text-slate-600 dark:bg-white/[0.1] dark:text-zinc-300">
                        {kindBadgeText}
                      </span>
                    </div>
                  )}

                  {/* Quick Actions (inspector.rs: Open / Reveal / Copy Path / Terminal) */}
                  <div className="flex flex-col gap-1">
                    <div className="flex gap-1">
                      <span className="flex h-[24px] flex-1 items-center justify-center gap-1 rounded-[7px] bg-[#007AFF]/92 text-[10.5px] font-semibold text-white shadow-sm dark:bg-[#0A84FF]/92">
                        <Play className="h-[10px] w-[10px] fill-current" />
                        <span>{isZh ? "打开" : "Open"}</span>
                      </span>
                      <span className="flex h-[24px] flex-1 items-center justify-center gap-1 rounded-[7px] bg-slate-900/[0.06] text-[10.5px] font-medium text-slate-700 dark:bg-white/[0.08] dark:text-zinc-200">
                        <FolderOpen className="h-[10.5px] w-[10.5px]" />
                        <span>{isZh ? "定位" : "Reveal"}</span>
                      </span>
                    </div>
                    <div className="flex gap-1">
                      <span className="flex h-[23px] flex-1 items-center justify-center gap-1 rounded-[7px] bg-slate-900/[0.06] text-[10px] font-medium text-slate-700 dark:bg-white/[0.08] dark:text-zinc-200">
                        <Copy className="h-[10px] w-[10px]" />
                        <span>{isZh ? "复制路径" : "Copy Path"}</span>
                      </span>
                      <span className="flex h-[23px] flex-1 items-center justify-center gap-1 rounded-[7px] bg-slate-900/[0.06] text-[10px] font-medium text-slate-700 dark:bg-white/[0.08] dark:text-zinc-200">
                        <Terminal className="h-[10px] w-[10px]" />
                        <span>{isZh ? "终端打开" : "Terminal"}</span>
                      </span>
                    </div>
                  </div>

                  {/* Quick Look Content Well (Syntax-Colored Code / Archive Tree / Summary) */}
                  {selectedRow.codeLines ? (
                    <div className="overflow-hidden rounded-[9px] border border-slate-900/[0.09] bg-slate-900/[0.045] dark:border-white/[0.1] dark:bg-black/30">
                      <div className="flex items-center justify-between border-b border-slate-900/[0.07] px-2.5 py-1 dark:border-white/[0.08]">
                        <span className="font-micro text-[9.5px] font-medium text-slate-500 dark:text-zinc-400">
                          {isZh ? "代码预览" : "Code Excerpt"}
                        </span>
                        <span className="rounded bg-[#007AFF]/[0.14] px-1.5 py-[0.5px] font-micro text-[9px] font-semibold text-[#0058CC] dark:bg-[#0A84FF]/[0.24] dark:text-[#78C0FF]">
                          {selectedRow.extension.toUpperCase()}
                        </span>
                      </div>
                      <div className="space-y-[1.5px] overflow-x-hidden px-2 py-1.5 font-micro text-[9.5px] leading-[1.45]">
                        {selectedRow.codeLines.map((line, lineIdx) => (
                          <div key={lineIdx} className="flex gap-1.5 truncate">
                            <span className="w-3 shrink-0 select-none text-right text-slate-400/70 tabular-nums">
                              {lineIdx + 1}
                            </span>
                            <span className="truncate">
                              {line.map((tok, tIdx) => (
                                <span key={tIdx} className={tokenToneClass(tok.tone)}>
                                  {tok.text}
                                </span>
                              ))}
                            </span>
                          </div>
                        ))}
                      </div>
                    </div>
                  ) : selectedRow.archiveEntries ? (
                    <div className="overflow-hidden rounded-[9px] border border-slate-900/[0.09] bg-slate-900/[0.045] dark:border-white/[0.1] dark:bg-black/30">
                      <div className="flex items-center justify-between border-b border-slate-900/[0.07] px-2.5 py-1 dark:border-white/[0.08]">
                        <span className="font-micro text-[9.5px] font-medium text-slate-500 dark:text-zinc-400">
                          {isZh ? "压缩包内容 · 5 项" : "Archive · 5 entries"}
                        </span>
                        <span className="rounded bg-amber-500/15 px-1.5 py-[0.5px] font-micro text-[9px] font-semibold text-amber-700 dark:text-amber-300">
                          ZIP
                        </span>
                      </div>
                      <div className="space-y-1 px-2.5 py-1.5 font-micro text-[10px]">
                        {selectedRow.archiveEntries.map((entry) => (
                          <div key={entry.name} className="flex items-center justify-between gap-2">
                            <span className="flex min-w-0 items-center gap-1.5 truncate text-slate-700 dark:text-zinc-200">
                              {entry.isDir ? (
                                <Folder className="h-3 w-3 shrink-0 text-[#1C92F4]" />
                              ) : (
                                <FileText className="h-3 w-3 shrink-0 text-slate-400" />
                              )}
                              <span className="truncate">{entry.name}</span>
                            </span>
                            <span className="shrink-0 text-[9.5px] text-slate-500 tabular-nums dark:text-zinc-400">
                              {entry.size}
                            </span>
                          </div>
                        ))}
                      </div>
                    </div>
                  ) : selectedRow.summaryZh ? (
                    <div className="rounded-[9px] border border-slate-900/[0.09] bg-slate-900/[0.045] px-2.5 py-2 text-[10.5px] leading-relaxed text-slate-600 dark:border-white/[0.1] dark:bg-black/25 dark:text-zinc-300">
                      {isZh ? selectedRow.summaryZh : selectedRow.summaryEn}
                    </div>
                  ) : null}

                  {/* Metadata Key-Value Card (build_inspector_meta_card) */}
                  <div className="mt-auto rounded-[10px] border border-slate-900/[0.09] bg-white/75 p-2 text-[10.5px] dark:border-white/[0.1] dark:bg-white/[0.05]">
                    <div className="flex items-center justify-between py-[2.5px]">
                      <span className="text-slate-500 dark:text-zinc-400">
                        {isZh ? "文件大小" : "Size"}
                      </span>
                      <span className="font-micro font-medium text-slate-800 tabular-nums dark:text-zinc-100">
                        {selectedRow.size}
                      </span>
                    </div>
                    <div className="my-[2px] h-px bg-slate-900/[0.07] dark:bg-white/[0.08]" />
                    <div className="flex items-center justify-between py-[2.5px]">
                      <span className="text-slate-500 dark:text-zinc-400">
                        {isZh ? "修改日期" : "Modified"}
                      </span>
                      <span className="font-micro font-medium text-slate-800 tabular-nums dark:text-zinc-100">
                        {selectedRow.modified}
                      </span>
                    </div>
                    <div className="my-[2px] h-px bg-slate-900/[0.07] dark:bg-white/[0.08]" />
                    <div className="flex items-center justify-between py-[2.5px]">
                      <span className="text-slate-500 dark:text-zinc-400">
                        {isZh ? "打开次数" : "Open Count"}
                      </span>
                      <span className="font-micro font-medium text-slate-800 tabular-nums dark:text-zinc-100">
                        {selectedRow.runCount}
                      </span>
                    </div>
                    <div className="my-[2px] h-px bg-slate-900/[0.07] dark:bg-white/[0.08]" />
                    <div className="pt-[2.5px]">
                      <span className="block text-[9.5px] font-medium text-slate-400 dark:text-zinc-500">
                        {isZh ? "完整路径" : "Full Path"}
                      </span>
                      <span className="mt-0.5 block break-all font-micro text-[9.5px] leading-snug text-slate-600 dark:text-zinc-300">
                        {selectedRow.fullPath}
                      </span>
                    </div>
                  </div>
                </div>
              ) : null}
            </div>
          </div>

          {/* 26pt Bottom Index Health & Telemetry Status Bar (status_bar.rs) */}
          <div className="flex h-[26px] shrink-0 items-center justify-between gap-2 border-t border-slate-900/[0.09] bg-[#f6f7fb]/90 px-3 text-[10.5px] tabular-nums dark:border-white/10 dark:bg-[#1e1f27]/92">
            <div className="flex min-w-0 items-center gap-1.5 text-slate-600 dark:text-zinc-300">
              <span className="relative flex h-[7px] w-[7px] shrink-0">
                <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-[#20A844]/60 dark:bg-[#30D158]/60" />
                <span className="relative inline-flex h-[7px] w-[7px] rounded-full bg-[#20A844] dark:bg-[#30D158]" />
              </span>
              <Zap className="h-[11.5px] w-[11.5px] shrink-0 text-[#20A844] dark:text-[#30D158]" />
              <span className="truncate font-medium">
                {isZh
                  ? "USN 实时同步 · NTFS MFT (3 卷 · 1,428,910 项)"
                  : "USN Live Sync · NTFS MFT (3 vols · 1,428,910 items)"}
              </span>
              <span className="hidden shrink-0 rounded-[4px] border border-slate-900/[0.1] bg-slate-900/[0.05] px-1.5 py-[0.5px] font-micro text-[9.5px] font-semibold text-slate-600 dark:border-white/[0.12] dark:bg-white/[0.08] dark:text-zinc-300 sm:inline">
                NSIDX01
              </span>
            </div>

            <div className="flex shrink-0 items-center gap-2 text-slate-500 dark:text-zinc-400">
              <span className="hidden sm:inline">
                {isZh
                  ? `命中 ${matchedCountDisplay} 项 (${latencyText})`
                  : `Matched ${matchedCountDisplay} items (${latencyText})`}
              </span>
              <span className="hidden h-[11px] w-px bg-slate-900/[0.1] dark:bg-white/[0.12] sm:block" />
              <span
                className={`inline-flex h-[18px] items-center gap-1 rounded-[5px] px-1.5 font-medium ${
                  syntaxOpen
                    ? "bg-[#007AFF]/[0.15] text-[#0058CC] dark:bg-[#0A84FF]/[0.26] dark:text-[#78C0FF]"
                    : "text-slate-600 dark:text-zinc-300"
                }`}
              >
                <HelpCircle className="h-[11px] w-[11px]" />
                <span>{isZh ? "语法" : "Syntax"}</span>
              </span>
            </div>
          </div>

          {/* Floating Liquid Glass DSL Syntax Helper Popover (syntax_popover.rs) */}
          {syntaxOpen ? (
            <div className="nano-pop-in absolute left-3 top-[52px] z-30 w-[356px] max-w-[calc(100%-24px)] rounded-[14px] border border-slate-900/[0.13] bg-[#fcfdff] p-3.5 shadow-[0_22px_54px_-12px_rgba(15,23,42,0.34)] dark:border-white/[0.16] dark:bg-[#242630] dark:shadow-[0_24px_60px_-10px_rgba(0,0,0,0.72)]">
              <div className="flex items-center gap-1.5">
                <HelpCircle className="h-[14px] w-[14px] shrink-0 text-[#007AFF] dark:text-[#3898FF]" />
                <span className="text-[12.5px] font-semibold text-slate-900 dark:text-zinc-50">
                  {isZh ? "搜索语法速查" : "Search Syntax Reference"}
                </span>
                <span className="ml-auto" />
                <span
                  data-demo-id="srch-syntax-close"
                  className={`flex h-[20px] w-[20px] items-center justify-center rounded-full transition-colors ${
                    cursor.hoveredId === "srch-syntax-close"
                      ? "bg-slate-900/[0.1] text-slate-800 dark:bg-white/[0.15] dark:text-white"
                      : "text-slate-400 dark:text-zinc-400"
                  }`}
                >
                  <X className="h-[11px] w-[11px]" />
                </span>
              </div>
              <p className="mt-1 text-[10.5px] text-slate-500 dark:text-zinc-400">
                {isZh ? "点击任意示例即可填入搜索框" : "Click any example to insert into the search bar"}
              </p>
              <div className="my-2 h-px bg-slate-900/[0.08] dark:bg-white/10" />

              <div className="space-y-[2px]">
                {SYNTAX_RECIPES.map((recipe) => {
                  const rowHighlighted = recipe.id === "ext" && syntaxHoveredRow;
                  return (
                    <div
                      key={recipe.id}
                      data-demo-id={`srch-syntax-row-${recipe.id}`}
                      className={`flex h-[26px] items-center gap-2.5 rounded-[7px] px-2 transition-colors ${
                        rowHighlighted
                          ? "bg-[#007AFF]/[0.1] dark:bg-[#0A84FF]/[0.2]"
                          : ""
                      }`}
                    >
                      <span className="inline-flex h-[19px] shrink-0 items-center rounded-[5px] bg-slate-900/[0.06] px-[6px] font-micro text-[10.5px] font-semibold text-[#0052C4] dark:bg-white/[0.09] dark:text-[#78C0FF]">
                        {recipe.snippet}
                      </span>
                      <span className="min-w-0 flex-1 truncate text-[11px] text-slate-600 dark:text-zinc-300">
                        {isZh ? recipe.descZh : recipe.descEn}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : null}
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
