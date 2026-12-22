import Link from "next/link";
import { ArrowRight } from "lucide-react";
import { HeroDownloadGroup } from "@/components/HeroDownloadGroup";
import { HeroShowcaseStage } from "@/components/HeroShowcaseStage";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import type { ReleaseInfo } from "@/lib/releases";

export function HeroSection({
  locale,
  release,
}: {
  locale: Locale;
  release: ReleaseInfo;
}) {
  const copy = t(locale);

  return (
    <section className="relative overflow-x-clip px-4 pb-20 pt-14 md:pb-28 md:pt-24">
      <div className="product-glow" aria-hidden />
      <div className="relative z-30 mx-auto flex max-w-[1200px] flex-col items-center text-center">
        {/* Announcement Pill */}
        <Link
          href="/changelog"
          className="group mb-7 inline-flex max-w-full items-center gap-2.5 whitespace-nowrap rounded-full border border-[color:var(--line)] bg-surface/80 py-1 pl-1 pr-3.5 text-[13.5px] text-ink-muted backdrop-blur transition-colors hover:border-ink/25 hover:bg-surface hover:text-ink"
        >
          <span className="shrink-0 rounded-full bg-[color:var(--accent)]/12 px-2.5 py-0.5 font-micro text-[12px] font-medium text-[color:var(--accent)]">
            {release.tag}
          </span>
          <span className="min-w-0 truncate">
            <span className="sm:hidden">{copy.hero.pillShort}</span>
            <span className="max-sm:hidden">{copy.hero.pillBody}</span>
          </span>
          <ArrowRight className="h-3.5 w-3.5 shrink-0 text-ink-muted transition-transform group-hover:translate-x-0.5 group-hover:text-ink" />
        </Link>

        {/* Monumental Display Headline */}
        <h1 className="hero-display max-w-5xl text-balance text-ink">
          {copy.hero.title}
        </h1>

        {/* Crisp Lede Subtitle */}
        <p className="hero-lede mt-6 max-w-[46rem] text-balance text-ink-muted">
          {copy.hero.subtitle}
        </p>

        {/* Primary Download + Dropdown + GitHub */}
        <HeroDownloadGroup locale={locale} release={release} />
      </div>

      {/* Extra-Wide 7-Tab 1:1 High-Fidelity Interactive Showcase Stage */}
      <HeroShowcaseStage locale={locale} />
    </section>
  );
}
