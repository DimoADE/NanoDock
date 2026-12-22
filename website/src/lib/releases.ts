import { SITE } from "@/lib/site";

export type ReleaseAsset = {
  name: string;
  url: string;
  size: number;
};

export type ReleaseInfo = {
  tag: string;
  publishedAt: string;
  htmlUrl: string;
  setupUrl: string;
  portableUrl: string;
  checksumsUrl: string;
  assets: ReleaseAsset[];
};

export type RepoStats = {
  stars: number | null;
  forks: number | null;
};

const FALLBACK_RELEASE: ReleaseInfo = {
  tag: SITE.fallbackVersion,
  publishedAt: "2026-12-21",
  htmlUrl: `${SITE.releasesUrl}/tag/${SITE.fallbackVersion}`,
  setupUrl: SITE.latestSetupUrl,
  portableUrl: SITE.latestPortableUrl,
  checksumsUrl: `${SITE.releasesUrl}/latest/download/SHA256SUMS.txt`,
  assets: [],
};

export async function fetchLatestRelease(): Promise<ReleaseInfo> {
  try {
    const res = await fetch(
      `https://api.github.com/repos/${SITE.repoOwner}/${SITE.repoName}/releases/latest`,
      {
        headers: {
          Accept: "application/vnd.github+json",
          "User-Agent": "NanoDock-Site",
        },
        next: { revalidate: 300 },
      },
    );
    if (!res.ok) return FALLBACK_RELEASE;
    const data = (await res.json()) as {
      tag_name?: string;
      published_at?: string;
      html_url?: string;
      assets?: Array<{
        name?: string;
        browser_download_url?: string;
        size?: number;
      }>;
    };
    const assets: ReleaseAsset[] = (data.assets ?? [])
      .filter((a) => a.name && a.browser_download_url)
      .map((a) => ({
        name: a.name!,
        url: a.browser_download_url!,
        size: a.size ?? 0,
      }));
    const setup = assets.find((a) => /setup\.exe$/i.test(a.name));
    const portable = assets.find((a) => /portable\.zip$/i.test(a.name));
    const checksums = assets.find((a) => /sha256sums/i.test(a.name));

    return {
      tag: data.tag_name || SITE.fallbackVersion,
      publishedAt: (data.published_at || "2026-12-21").slice(0, 10),
      htmlUrl: data.html_url || FALLBACK_RELEASE.htmlUrl,
      setupUrl: setup?.url || SITE.latestSetupUrl,
      portableUrl: portable?.url || SITE.latestPortableUrl,
      checksumsUrl: checksums?.url || FALLBACK_RELEASE.checksumsUrl,
      assets,
    };
  } catch {
    return FALLBACK_RELEASE;
  }
}

export async function fetchRepoStats(): Promise<RepoStats> {
  try {
    const res = await fetch(
      `https://api.github.com/repos/${SITE.repoOwner}/${SITE.repoName}`,
      {
        headers: {
          Accept: "application/vnd.github+json",
          "User-Agent": "NanoDock-Site",
        },
        next: { revalidate: 600 },
      },
    );
    if (!res.ok) return { stars: null, forks: null };
    const data = (await res.json()) as {
      stargazers_count?: number;
      forks_count?: number;
    };
    return {
      stars: typeof data.stargazers_count === "number" ? data.stargazers_count : null,
      forks: typeof data.forks_count === "number" ? data.forks_count : null,
    };
  } catch {
    return { stars: null, forks: null };
  }
}

export function formatStarCount(n: number): string {
  if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, "")}k`;
  return String(n);
}
