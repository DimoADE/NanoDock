import Link from "next/link";
import { BrandMark } from "@/components/BrandMark";
import { t } from "@/i18n/messages";
import type { Locale } from "@/lib/locale";
import { SITE, WORKSPACE_CRATES } from "@/lib/site";

export function Footer({ locale }: { locale: Locale }) {
  const copy = t(locale);
  const isZh = locale === "zh";

  return (
    <footer className="border-t border-[color:var(--line)] bg-void">
      <div className="mx-auto grid max-w-6xl gap-10 px-4 py-16 sm:grid-cols-2 lg:grid-cols-4">
        <div>
          <p className="flex items-center gap-2 font-semibold text-ink">
            <BrandMark size={24} />
            {SITE.name}
          </p>
          <p className="mt-3 text-sm leading-relaxed text-ink-muted">
            {copy.footer.tagline}
          </p>
          <p className="mt-3 font-micro text-xs text-ink-muted">
            Windows 11 x64 · Rust Edition 2024 · DX12
          </p>
        </div>

        <div>
          <p className="text-sm font-medium text-ink">{copy.footer.product}</p>
          <ul className="mt-3 space-y-2 text-sm text-ink-muted">
            <li>
              <Link href="/download" className="hover:text-ink">
                {copy.nav.download}
              </Link>
            </li>
            <li>
              <Link href="/#hero-stage" className="hover:text-ink">
                {isZh ? "Liquid Glass 桌面壳" : "Liquid Glass Shell"}
              </Link>
            </li>
            <li>
              <Link href="/#features" className="hover:text-ink">
                {isZh ? "核心架构与原生能力" : "Core Architecture"}
              </Link>
            </li>
            <li>
              <Link href="/workshop" className="hover:text-ink">
                {copy.nav.workshop}
              </Link>
            </li>
          </ul>
        </div>

        <div>
          <p className="text-sm font-medium text-ink">{copy.footer.docs}</p>
          <ul className="mt-3 space-y-2 text-sm text-ink-muted">
            <li>
              <Link href="/docs" className="hover:text-ink">
                {isZh ? "快速上手与快捷键" : "Quickstart & Hotkeys"}
              </Link>
            </li>
            <li>
              <Link href="/docs#architecture" className="hover:text-ink">
                {isZh
                  ? `${WORKSPACE_CRATES.length} Crate 工作区架构`
                  : `${WORKSPACE_CRATES.length}-Crate Architecture`}
              </Link>
            </li>
            <li>
              <Link href="/workshop#guide" className="hover:text-ink">
                {isZh ? "小组件 DIY 开发教程" : "Widget DIY Tutorial"}
              </Link>
            </li>
            <li>
              <Link href="/changelog" className="hover:text-ink">
                {copy.nav.changelog}
              </Link>
            </li>
          </ul>
        </div>

        <div>
          <p className="text-sm font-medium text-ink">{copy.footer.community}</p>
          <ul className="mt-3 space-y-2 text-sm text-ink-muted">
            <li>
              <a
                href={SITE.github}
                target="_blank"
                rel="noopener noreferrer"
                className="hover:text-ink"
              >
                GitHub
              </a>
            </li>
            <li>
              <a
                href={SITE.releasesUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="hover:text-ink"
              >
                GitHub Releases
              </a>
            </li>
            <li>
              <a
                href={SITE.issuesUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="hover:text-ink"
              >
                {isZh ? "问题反馈 (Issues)" : "Report Issues"}
              </a>
            </li>
            <li>
              <a
                href={SITE.licenseUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="hover:text-ink"
              >
                GNU GPL-3.0
              </a>
            </li>
            <li>
              <a
                href={SITE.noticesUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="hover:text-ink"
              >
                {isZh ? "第三方开源致谢" : "Third-Party Notices"}
              </a>
            </li>
          </ul>
        </div>
      </div>

      <p className="border-t border-[color:var(--line)] px-4 py-6 text-center text-xs text-ink-muted">
        {copy.footer.disclaimer}
      </p>
    </footer>
  );
}
