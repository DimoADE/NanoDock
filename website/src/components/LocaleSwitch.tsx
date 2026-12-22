"use client";

import { useRouter } from "next/navigation";
import type { Locale } from "@/lib/locale";

export function LocaleSwitch({ locale }: { locale: Locale }) {
  const router = useRouter();
  const nextLocale: Locale = locale === "zh" ? "en" : "zh";

  const handleToggle = () => {
    document.cookie = `nanodock-locale=${nextLocale}; path=/; max-age=31536000; samesite=lax`;
    router.refresh();
  };

  return (
    <button
      type="button"
      onClick={handleToggle}
      aria-label={locale === "zh" ? "Switch to English" : "切换为简体中文"}
      className="inline-flex h-8 items-center justify-center rounded-md px-2 font-micro text-xs font-medium text-ink-muted transition-colors hover:bg-raised hover:text-ink"
    >
      {locale === "zh" ? "EN" : "中文"}
    </button>
  );
}
