import { cookies } from "next/headers";

export type Locale = "zh" | "en";

export const LOCALE_COOKIE = "nanodock-locale";
export const THEME_COOKIE = "nanodock-theme";

export async function getLocale(): Promise<Locale> {
  const store = await cookies();
  const val = store.get(LOCALE_COOKIE)?.value;
  return val === "en" ? "en" : "zh";
}

export async function getTheme(): Promise<"light" | "dark"> {
  const store = await cookies();
  const val = store.get(THEME_COOKIE)?.value;
  return val === "dark" ? "dark" : "light";
}
