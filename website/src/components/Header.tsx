import Link from "next/link";
import { Download, LayoutGrid } from "lucide-react";
import { BrandMark } from "@/components/BrandMark";
import { LocaleSwitch } from "@/components/LocaleSwitch";
import { ThemeSwitch } from "@/components/ThemeSwitch";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import { fetchRepoStats, formatStarCount } from "@/lib/releases";
import { SITE } from "@/lib/site";

export async function Header({
  locale,
  releaseTag,
}: {
  locale: Locale;
  releaseTag: string;
}) {
  const copy = t(locale);
  const repoStats = await fetchRepoStats();
  const navItem =
    "inline-flex h-8 items-center px-2.5 text-[13.5px] font-medium tracking-[-0.005em] text-ink-muted transition-colors hover:text-ink";

  return (
    <>
      <div className="border-b border-[color:var(--line)] bg-surface px-4 py-2 text-center text-xs text-ink-muted">
        <Link href="/changelog" className="hover:text-ink">
          <strong className="font-semibold text-ink">NanoDock {releaseTag}</strong> · {copy.notice}
        </Link>
      </div>

      <header className="sticky top-0 z-50 border-b border-[color:var(--line)] bg-void/80 backdrop-blur-xl">
        <div className="mx-auto flex h-16 max-w-[1200px] items-center justify-between gap-4 px-4 sm:px-6">
          <div className="flex items-center gap-7">
            <Link
              href="/"
              className="flex shrink-0 items-center gap-2.5 text-ink transition-opacity hover:opacity-80"
            >
              <BrandMark size={26} />
              <span className="text-[15px] font-semibold tracking-[-0.02em]">
                {SITE.name}
              </span>
            </Link>

            <nav className="hidden items-center gap-0.5 md:flex" aria-label="Primary">
              <Link href="/#hero-stage" className={navItem}>
                {copy.nav.shell}
              </Link>
              <Link href="/#features" className={navItem}>
                {copy.nav.suite}
              </Link>
              <Link href="/docs" className={navItem}>
                {copy.nav.docs}
              </Link>
              <Link href="/changelog" className={navItem}>
                {copy.nav.changelog}
              </Link>
            </nav>
          </div>

          <div className="flex items-center gap-2">
            <div className="hidden items-center gap-0.5 sm:flex">
              <a
                href={SITE.github}
                target="_blank"
                rel="noopener noreferrer"
                aria-label="GitHub"
                className="inline-flex h-8 items-center gap-1.5 rounded-md px-2 text-[13px] font-medium text-ink-muted transition-colors hover:bg-raised hover:text-ink"
              >
                <GitHubIcon />
                {repoStats.stars !== null ? (
                  <span className="tabular-nums text-ink">
                    {formatStarCount(repoStats.stars)}
                  </span>
                ) : (
                  <span className="font-micro text-xs text-ink">{releaseTag}</span>
                )}
              </a>
              <ThemeSwitch />
              <LocaleSwitch locale={locale} />
            </div>

            <div className="flex items-center gap-1 sm:hidden">
              <ThemeSwitch />
              <LocaleSwitch locale={locale} />
            </div>

            <Link
              href="/workshop"
              className="nano-shimmer-link hidden h-8 items-center justify-center gap-1.5 whitespace-nowrap rounded-md bg-surface/60 px-3 text-[13px] font-medium tracking-[-0.005em] text-ink transition-colors hover:bg-raised sm:inline-flex"
            >
              <LayoutGrid className="h-3.5 w-3.5" />
              <span>{copy.nav.workshop}</span>
            </Link>

            <Link
              href="/download"
              className="inline-flex h-8 items-center justify-center gap-1.5 whitespace-nowrap rounded-md bg-ink px-3.5 text-[13px] font-medium tracking-[-0.005em] text-ink-inverse shadow-btn transition-opacity hover:opacity-90"
            >
              <Download className="h-3.5 w-3.5" />
              <span>{copy.nav.download}</span>
            </Link>
          </div>
        </div>

        <nav className="flex gap-1 overflow-x-auto border-t border-[color:var(--line)] px-4 py-2 md:hidden [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          <Link href="/#hero-stage" className="whitespace-nowrap rounded-md px-2.5 py-1 text-xs font-medium text-ink-muted">
            {copy.nav.shell}
          </Link>
          <Link href="/#features" className="whitespace-nowrap rounded-md px-2.5 py-1 text-xs font-medium text-ink-muted">
            {copy.nav.suite}
          </Link>
          <Link href="/workshop" className="whitespace-nowrap rounded-md px-2.5 py-1 text-xs font-medium text-ink-muted">
            {copy.nav.workshop}
          </Link>
          <Link href="/docs" className="whitespace-nowrap rounded-md px-2.5 py-1 text-xs font-medium text-ink-muted">
            {copy.nav.docs}
          </Link>
          <Link href="/changelog" className="whitespace-nowrap rounded-md px-2.5 py-1 text-xs font-medium text-ink-muted">
            {copy.nav.changelog}
          </Link>
        </nav>
      </header>
    </>
  );
}

function GitHubIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden>
      <path d="M12 .5C5.73.5.75 5.48.75 11.76c0 4.97 3.22 9.18 7.69 10.66.56.1.77-.24.77-.54 0-.27-.01-1.16-.02-2.1-3.13.68-3.79-1.33-3.79-1.33-.51-1.3-1.25-1.65-1.25-1.65-1.02-.7.08-.68.08-.68 1.13.08 1.73 1.16 1.73 1.16 1 .1.77 1.77 2.72 1.26.08-.78.39-1.31.71-1.61-2.5-.28-5.13-1.25-5.13-5.57 0-1.23.44-2.24 1.16-3.03-.12-.28-.5-1.43.11-2.98 0 0 .95-.3 3.11 1.16a10.8 10.8 0 0 1 5.66 0c2.16-1.46 3.11-1.16 3.11-1.16.61 1.55.23 2.7.11 2.98.72.79 1.16 1.8 1.16 3.03 0 4.33-2.64 5.28-5.16 5.56.4.35.76 1.03.76 2.08 0 1.5-.01 2.71-.01 3.08 0 .3.2.65.78.54A11.02 11.02 0 0 0 23.25 11.76C23.25 5.48 18.27.5 12 .5Z" />
    </svg>
  );
}
