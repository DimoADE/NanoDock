import Link from "next/link";
import { Download } from "lucide-react";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import type { ReleaseInfo } from "@/lib/releases";
import { SITE } from "@/lib/site";

export function ClosingCta({
  locale,
  release,
}: {
  locale: Locale;
  release: ReleaseInfo;
}) {
  const isZh = locale === "zh";
  const copy = t(locale);

  return (
    <section className="relative overflow-hidden border-t border-[color:var(--line)] px-4 py-24 md:py-32">
      <div
        className="pointer-events-none absolute inset-x-0 bottom-0 h-[24rem]"
        aria-hidden
        style={{
          background:
            "radial-gradient(ellipse 68% 95% at 50% 100%, rgb(63 108 196 / 0.42) 0%, rgb(63 108 196 / 0.14) 45%, transparent 74%)",
        }}
      />
      <div className="relative z-10 mx-auto max-w-3xl text-center">
        <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl md:text-[2.75rem] md:leading-[1.12]">
          {copy.closing.title}
        </h2>
        <p className="mx-auto mt-4 max-w-2xl text-pretty text-base leading-relaxed text-ink-muted md:text-lg">
          {copy.closing.subtitle}
        </p>

        <div className="mt-8 flex flex-wrap items-center justify-center gap-3">
          <a
            href={release.setupUrl}
            className="inline-flex h-11 items-center gap-2 rounded-lg bg-ink px-5 text-sm font-medium text-ink-inverse shadow-btn transition-opacity hover:opacity-90"
          >
            <Download className="h-4 w-4" />
            <span>
              {isZh
                ? `下载安装版 (${release.tag})`
                : `Download Setup (${release.tag})`}
            </span>
          </a>
          <a
            href={release.portableUrl}
            className="inline-flex h-11 items-center rounded-lg border border-[color:var(--line)] bg-surface px-5 text-sm font-medium text-ink transition-colors hover:bg-raised"
          >
            {isZh ? "绿色便携版 .zip" : "Portable .zip"}
          </a>
          <a
            href={SITE.github}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex h-11 items-center rounded-lg border border-[color:var(--line)] bg-surface px-5 text-sm font-medium text-ink transition-colors hover:bg-raised"
          >
            GitHub
          </a>
        </div>

        <p className="mt-5 text-xs text-ink-muted">
          <Link href="/download" className="underline underline-offset-4 hover:text-ink">
            {copy.closing.allDownloads}
          </Link>
        </p>
      </div>
    </section>
  );
}
