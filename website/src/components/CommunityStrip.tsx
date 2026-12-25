import Link from "next/link";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import { formatStarCount } from "@/lib/releases";
import { SITE, WORKSPACE_CRATES } from "@/lib/site";

export function CommunityStrip({
  locale,
  stars,
}: {
  locale: Locale;
  stars: number | null;
}) {
  const isZh = locale === "zh";
  const copy = t(locale);

  const stats = [
    {
      value: `${WORKSPACE_CRATES.length} Crates`,
      label: isZh ? "Tier 0..4 微内核纯 Rust 工作区架构" : "Tier 0..4 microkernel Rust workspace",
    },
    {
      value: "0 fps",
      label: isZh ? "桌面静止时自动零功耗休眠" : "Idle GPU sleep when stationary",
    },
    {
      value: "6 + 11",
      label: isZh ? "内置效率套件与沙盒 .rn 小组件" : "Built-in apps & sandboxed widgets",
    },
    {
      value: stars !== null ? `★ ${formatStarCount(stars)}` : "GPL-3.0",
      label:
        stars !== null
          ? isZh
            ? "GitHub 开源社区 Star"
            : "GitHub Stars"
          : isZh
            ? "完全开源，可审计无暗箱"
            : "Open source & auditable",
    },
  ];

  return (
    <section className="border-t border-[color:var(--line)] px-4 py-20 md:py-28">
      <div className="mx-auto max-w-6xl">
        <div className="mx-auto flex max-w-3xl flex-col items-center text-center">
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl md:text-[2.75rem] md:leading-[1.12]">
            {copy.community.title}
          </h2>
          <p className="mt-4 max-w-2xl text-base leading-relaxed text-ink-muted md:text-lg">
            {copy.community.subtitle}
          </p>
          <div className="mt-6 flex flex-wrap justify-center gap-3">
            <a
              href={SITE.github}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex h-10 items-center rounded-lg border border-[color:var(--line)] bg-surface px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
            >
              GitHub
            </a>
            <Link
              href="/workshop"
              className="inline-flex h-10 items-center rounded-lg border border-[color:var(--line)] bg-surface px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
            >
              {isZh ? "探索小组件创意工坊 →" : "Explore Widget Workshop →"}
            </Link>
            <Link
              href="/changelog"
              className="inline-flex h-10 items-center rounded-lg border border-[color:var(--line)] bg-surface px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
            >
              {isZh ? "查看更新日志 →" : "Read Changelog →"}
            </Link>
          </div>
        </div>

        <dl className="mt-10 grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          {stats.map((stat) => (
            <div
              key={stat.label}
              className="rounded-2xl border border-[color:var(--line)] bg-surface p-6"
            >
              <dt className="text-xs text-ink-muted">{stat.label}</dt>
              <dd className="mt-2 font-micro text-2xl font-semibold tracking-tight text-ink tabular-nums md:text-3xl">
                {stat.value}
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </section>
  );
}
