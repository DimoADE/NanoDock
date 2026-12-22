import Link from "next/link";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";

type CellState =
  | { kind: "yes"; labelZh?: string; labelEn?: string }
  | { kind: "partial"; labelZh: string; labelEn: string }
  | { kind: "no"; labelZh?: string; labelEn?: string };

type CompareRow = {
  capabilityZh: string;
  capabilityEn: string;
  nanodock: CellState;
  others: CellState;
};

const ROWS: readonly CompareRow[] = [
  {
    capabilityZh: "DirectComposition HostBackdrop + wgpu DX12 原生液态玻璃管线",
    capabilityEn: "Native DirectComposition HostBackdrop + wgpu DX12 Liquid Glass pipeline",
    nanodock: { kind: "yes" },
    others: { kind: "partial", labelZh: "多为静态贴图或 WebView 模糊", labelEn: "Static blur or WebView" },
  },
  {
    capabilityZh: "临界阻尼物理弹簧动效 + 静止画面 0 fps 零功耗休眠",
    capabilityEn: "Critically damped spring physics with automatic 0 fps idle sleep",
    nanodock: { kind: "yes" },
    others: { kind: "partial", labelZh: "常驻后台持续消耗 GPU", labelEn: "Continuous redraws" },
  },
  {
    capabilityZh: "ExplorerGuard 无损守护：绝不结束 explorer.exe，快捷键秒还原",
    capabilityEn: "Lossless ExplorerGuard: never kills explorer.exe, instant hotkey restore",
    nanodock: { kind: "yes" },
    others: { kind: "no", labelZh: "常需注入或替换系统 Shell", labelEn: "Shell replacement / hooks" },
  },
  {
    capabilityZh: "原生内置六大效率套件（文件 / 搜索 / 监控 / 截图 OCR / 压缩 / 卸载）",
    capabilityEn: "6 built-in native apps (Files, Search, Monitor, Shot OCR, Archive, AppManager)",
    nanodock: { kind: "yes" },
    others: { kind: "no", labelZh: "需分别安装 6 套割裂工具", labelEn: "6 separate mismatched tools" },
  },
  {
    capabilityZh: "纯 Rust rune-script 沙盒小组件 + 100ms 保存热重载创意工坊",
    capabilityEn: "Sandboxed rune-script desktop widgets with 100ms hot-reload Workshop",
    nanodock: { kind: "yes" },
    others: { kind: "partial", labelZh: "多依赖 JS/HTML 或无沙盒", labelEn: "Unsandboxed or web widgets" },
  },
  {
    capabilityZh: "Per-Monitor DPI v2、负坐标副屏与 DWMWA_CLOAK 无闪烁跨屏迁移",
    capabilityEn: "Per-Monitor DPI v2, negative-coordinate displays & flicker-free DWMWA_CLOAK",
    nanodock: { kind: "yes" },
    others: { kind: "partial", labelZh: "混合 DPI 易闪烁错位", labelEn: "Mixed-DPI glitches" },
  },
  {
    capabilityZh: "遵循 Windows「降低透明度」与「减弱动态效果」系统无障碍设置",
    capabilityEn: "Honors Windows Reduce Transparency and Reduced Motion accessibility settings",
    nanodock: { kind: "yes" },
    others: { kind: "partial", labelZh: "有限支持", labelEn: "Limited" },
  },
  {
    capabilityZh: "GNU GPL-3.0 完全开源、SHA-256 校验与免管理员安装 / 便携运行",
    capabilityEn: "Fully open source (GPL-3.0), SHA-256 checksums, per-user or portable zip",
    nanodock: { kind: "yes" },
    others: { kind: "no", labelZh: "多数闭源收费", labelEn: "Mostly closed source" },
  },
];

function CheckIcon() {
  return (
    <span
      className="inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/15 text-emerald-500"
      aria-hidden
    >
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.8">
        <path d="M20 6 9 17l-5-5" />
      </svg>
    </span>
  );
}

function CrossIcon() {
  return (
    <span
      className="inline-flex h-5 w-5 items-center justify-center rounded-full bg-raised text-ink-muted"
      aria-hidden
    >
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4">
        <path d="M5 12h14" />
      </svg>
    </span>
  );
}

function renderCell(cell: CellState, isZh: boolean) {
  if (cell.kind === "yes") {
    const label = isZh ? cell.labelZh : cell.labelEn;
    return (
      <span className="inline-flex items-center gap-2 font-medium text-ink">
        <CheckIcon />
        {label ? <span className="text-xs">{label}</span> : null}
      </span>
    );
  }
  if (cell.kind === "partial") {
    return (
      <span className="inline-flex items-center rounded-md bg-raised px-2 py-0.5 text-xs text-ink-muted">
        {isZh ? cell.labelZh : cell.labelEn}
      </span>
    );
  }
  const label = isZh ? cell.labelZh : cell.labelEn;
  return (
    <span className="inline-flex items-center gap-2 text-xs text-ink-muted">
      <CrossIcon />
      {label ? <span>{label}</span> : null}
    </span>
  );
}

export function CompareTable({ locale }: { locale: Locale }) {
  const isZh = locale === "zh";
  const copy = t(locale);

  return (
    <section
      id="compare"
      className="border-t border-[color:var(--line)] px-4 py-20 md:py-28"
    >
      <div className="mx-auto max-w-6xl">
        <div className="mx-auto flex max-w-3xl flex-col items-center text-center">
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl md:text-[2.75rem] md:leading-[1.12]">
            {copy.compare.title}
          </h2>
          <p className="mt-4 max-w-2xl text-base leading-relaxed text-ink-muted md:text-lg">
            {copy.compare.subtitle}
          </p>
          <div className="mt-6">
            <Link
              href="/docs"
              className="inline-flex h-10 shrink-0 items-center rounded-lg border border-[color:var(--line)] bg-surface px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
            >
              {copy.compare.fullDocs}
            </Link>
          </div>
        </div>

        <div className="mt-10 overflow-x-auto rounded-2xl border border-[color:var(--line)] bg-surface">
          <table className="w-full min-w-[640px] border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-[color:var(--line)] bg-raised/50">
                <th className="px-5 py-4 font-medium text-ink-muted">
                  {isZh ? "核心维度" : "Capability"}
                </th>
                <th className="w-40 px-5 py-4 font-semibold text-ink">
                  NanoDock
                </th>
                <th className="w-60 px-5 py-4 font-medium text-ink-muted">
                  {isZh ? "传统美化插件 / Electron 组合" : "Shell mods & Electron stacks"}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[color:var(--line)]">
              {ROWS.map((row) => (
                <tr key={row.capabilityEn} className="transition-colors hover:bg-raised/30">
                  <td className="px-5 py-4 text-ink">
                    {isZh ? row.capabilityZh : row.capabilityEn}
                  </td>
                  <td className="px-5 py-4">{renderCell(row.nanodock, isZh)}</td>
                  <td className="px-5 py-4">{renderCell(row.others, isZh)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </section>
  );
}
