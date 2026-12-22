import { MarkdownView } from "@/components/MarkdownView";
import { readChangelogMarkdown } from "@/lib/content";
import { getLocale } from "@/lib/locale";
import { fetchLatestRelease } from "@/lib/releases";
import { SITE } from "@/lib/site";

export default async function ChangelogPage() {
  const [locale, release] = await Promise.all([
    getLocale(),
    fetchLatestRelease(),
  ]);
  const isZh = locale === "zh";
  const markdown = readChangelogMarkdown();

  return (
    <div className="mx-auto max-w-4xl px-4 py-16 md:py-24">
      <div className="flex flex-wrap items-end justify-between gap-4 border-b border-[color:var(--line)] pb-8">
        <div>
          <span className="inline-flex items-center rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs text-ink-muted">
            Latest · {release.tag} ({release.publishedAt})
          </span>
          <h1 className="mt-4 text-3xl font-semibold tracking-tight text-ink sm:text-5xl">
            {isZh ? "更新日志" : "Changelog"}
          </h1>
          <p className="mt-3 text-sm text-ink-muted">
            {isZh
              ? "直接同步渲染自仓库根目录 CHANGELOG.md。"
              : "Rendered directly from the repository root CHANGELOG.md."}
          </p>
        </div>

        <a
          href={SITE.releasesUrl}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex h-10 items-center rounded-lg border border-[color:var(--line)] bg-surface px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
        >
          GitHub Releases →
        </a>
      </div>

      <div className="mt-10">
        <MarkdownView markdown={markdown} />
      </div>
    </div>
  );
}
