import { BentoCapabilities } from "@/components/BentoCapabilities";
import { ClosingCta } from "@/components/ClosingCta";
import { CommunityStrip } from "@/components/CommunityStrip";
import { CompareTable } from "@/components/CompareTable";
import { FaqList } from "@/components/FaqList";
import { HeroSection } from "@/components/HeroSection";
import { t } from "@/i18n/messages";
import { getLocale } from "@/lib/locale";
import { fetchLatestRelease, fetchRepoStats } from "@/lib/releases";

export default async function HomePage() {
  const [locale, release, repoStats] = await Promise.all([
    getLocale(),
    fetchLatestRelease(),
    fetchRepoStats(),
  ]);
  const copy = t(locale);

  return (
    <>
      <HeroSection locale={locale} release={release} />
      <BentoCapabilities locale={locale} />
      <CompareTable locale={locale} />
      <CommunityStrip locale={locale} stars={repoStats.stars} />
      <FaqList title={copy.faqTitle} items={copy.faq} />
      <ClosingCta locale={locale} release={release} />
    </>
  );
}
