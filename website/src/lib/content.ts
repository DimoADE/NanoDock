import fs from "node:fs";
import path from "node:path";

const REPO_ROOT = path.resolve(process.cwd(), "..");

export type WorkshopWidget = {
  id: string;
  name: string;
  name_en: string;
  description: string;
  description_en: string;
  author: string;
  version: string;
  category: string;
  sizes: string[];
  permissions: string[];
  allow_domains: string[];
  script_url: string;
};

function readRepoFile(relPath: string): string | null {
  try {
    const full = path.join(REPO_ROOT, relPath);
    if (!fs.existsSync(full)) return null;
    return fs.readFileSync(full, "utf-8");
  } catch {
    return null;
  }
}

export function readChangelogMarkdown(): string {
  return (
    readRepoFile("CHANGELOG.md") ??
    "# 更新日志 / Changelog\n\n请访问 GitHub Releases 查看完整发布历史。"
  );
}

export function readWorkshopGuideMarkdown(): string {
  return (
    readRepoFile("docs/widget-workshop-guide.md") ??
    "# NanoDock 小组件创意工坊\n\n查看仓库 `docs/widget-workshop-guide.md` 获取最新教程。"
  );
}

export function readWorkshopRegistry(): WorkshopWidget[] {
  const raw = readRepoFile("docs/widget-workshop/registry.json");
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw) as { widgets?: WorkshopWidget[] };
    return Array.isArray(parsed.widgets) ? parsed.widgets : [];
  } catch {
    return [];
  }
}
