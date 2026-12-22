"use client";

import Link from "next/link";
import { ChevronDown, Download, Terminal } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import type { ReleaseInfo } from "@/lib/releases";
import { SITE } from "@/lib/site";

export function HeroDownloadGroup({
  locale,
  release,
}: {
  locale: Locale;
  release: ReleaseInfo;
}) {
  const isZh = locale === "zh";
  const copy = t(locale);
  const [open, setOpen] = useState(false);
  const [copiedSafe, setCopiedSafe] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return undefined;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const copySafeMode = async () => {
    try {
      await navigator.clipboard.writeText("NanoDock.exe --keep-taskbar");
      setCopiedSafe(true);
      window.setTimeout(() => setCopiedSafe(false), 1800);
    } catch {
      setCopiedSafe(false);
    }
  };

  return (
    <div className="relative z-30 mt-9 flex flex-wrap items-start justify-center gap-3">
      <div ref={menuRef} className="relative z-30 inline-flex flex-col items-center">
        <a
          href={release.setupUrl}
          className="inline-flex h-11 items-center justify-center gap-2 whitespace-nowrap rounded-md bg-ink px-5 text-[14.5px] font-medium tracking-[-0.005em] text-ink-inverse shadow-btn transition-opacity hover:opacity-90"
        >
          <Download className="h-4 w-4" />
          <span>{copy.hero.downloadPrimary}</span>
        </a>

        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          className="mt-2.5 inline-flex cursor-pointer items-center gap-1 text-xs text-ink-muted transition-colors hover:text-ink"
        >
          <span>{copy.hero.downloadAlso}</span>
          <ChevronDown
            className={`h-3.5 w-3.5 transition-transform duration-150 ${
              open ? "rotate-180" : ""
            }`}
          />
        </button>

        {open ? (
          <div className="absolute left-1/2 top-[calc(100%+0.5rem)] z-50 w-72 -translate-x-1/2 rounded-xl border border-[color:var(--line)] bg-surface p-1.5 text-left shadow-shot">
            <a
              href={release.setupUrl}
              onClick={() => setOpen(false)}
              className="flex items-center justify-between rounded-lg px-3 py-2 text-xs font-medium text-ink transition-colors hover:bg-raised"
            >
              <span>{isZh ? "Windows 安装程序（免管理员）" : "Windows Installer (Per-User)"}</span>
              <span className="font-micro text-[11px] text-ink-muted">.exe</span>
            </a>
            <a
              href={release.portableUrl}
              onClick={() => setOpen(false)}
              className="flex items-center justify-between rounded-lg px-3 py-2 text-xs font-medium text-ink transition-colors hover:bg-raised"
            >
              <span>{isZh ? "绿色便携压缩包" : "Portable Archive"}</span>
              <span className="font-micro text-[11px] text-ink-muted">.zip</span>
            </a>
            <a
              href={release.checksumsUrl}
              target="_blank"
              rel="noopener noreferrer"
              onClick={() => setOpen(false)}
              className="flex items-center justify-between rounded-lg px-3 py-2 text-xs font-medium text-ink transition-colors hover:bg-raised"
            >
              <span>{isZh ? "SHA-256 校验清单" : "SHA-256 Checksums"}</span>
              <span className="font-micro text-[11px] text-ink-muted">.txt</span>
            </a>
            <button
              type="button"
              onClick={copySafeMode}
              className="flex w-full items-center justify-between rounded-lg px-3 py-2 text-xs font-medium text-ink transition-colors hover:bg-raised"
            >
              <span className="inline-flex items-center gap-1.5">
                <Terminal className="h-3.5 w-3.5 text-ink-muted" />
                {copiedSafe
                  ? isZh
                    ? "已复制 --keep-taskbar"
                    : "Copied --keep-taskbar"
                  : isZh
                    ? "复制保留原任务栏启动命令"
                    : "Copy safe-mode CLI flag"}
              </span>
              <span className="font-micro text-[11px] text-ink-muted">CLI</span>
            </button>
            <div className="my-1 border-t border-[color:var(--line)]" />
            <Link
              href="/download"
              onClick={() => setOpen(false)}
              className="flex items-center justify-between rounded-lg px-3 py-2 text-xs font-medium text-ink-muted transition-colors hover:bg-raised hover:text-ink"
            >
              <span>{isZh ? "下载页与 Rust 源码构建步骤" : "All downloads & build from source"}</span>
              <span aria-hidden>→</span>
            </Link>
          </div>
        ) : null}
      </div>

      <a
        href={SITE.github}
        target="_blank"
        rel="noopener noreferrer"
        className="inline-flex h-11 items-center gap-2 whitespace-nowrap rounded-md border border-[color:var(--line)] bg-transparent px-5 text-[14.5px] font-medium tracking-[-0.005em] text-ink transition-colors hover:border-ink/30 hover:bg-surface/70"
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden>
          <path d="M12 .5C5.73.5.75 5.48.75 11.76c0 4.97 3.22 9.18 7.69 10.66.56.1.77-.24.77-.54 0-.27-.01-1.16-.02-2.1-3.13.68-3.79-1.33-3.79-1.33-.51-1.3-1.25-1.65-1.25-1.65-1.02-.7.08-.68.08-.68 1.13.08 1.73 1.16 1.73 1.16 1 .1.77 1.77 2.72 1.26.08-.78.39-1.31.71-1.61-2.5-.28-5.13-1.25-5.13-5.57 0-1.23.44-2.24 1.16-3.03-.12-.28-.5-1.43.11-2.98 0 0 .95-.3 3.11 1.16a10.8 10.8 0 0 1 5.66 0c2.16-1.46 3.11-1.16 3.11-1.16.61 1.55.23 2.7.11 2.98.72.79 1.16 1.8 1.16 3.03 0 4.33-2.64 5.28-5.16 5.56.4.35.76 1.03.76 2.08 0 1.5-.01 2.71-.01 3.08 0 .3.2.65.78.54A11.02 11.02 0 0 0 23.25 11.76C23.25 5.48 18.27.5 12 .5Z" />
        </svg>
        <span>{copy.hero.viewGithub}</span>
      </a>
    </div>
  );
}
