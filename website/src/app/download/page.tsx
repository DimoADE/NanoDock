import Link from "next/link";
import { Download, Package, ShieldCheck, Terminal } from "lucide-react";
import { CopyCommand } from "@/components/CopyCommand";
import { SafeCliBuilder } from "@/components/SafeCliBuilder";
import { getLocale } from "@/lib/locale";
import { fetchLatestRelease } from "@/lib/releases";
import { SITE } from "@/lib/site";

export default async function DownloadPage() {
  const [locale, release] = await Promise.all([
    getLocale(),
    fetchLatestRelease(),
  ]);
  const isZh = locale === "zh";

  return (
    <div className="mx-auto max-w-5xl px-4 py-16 md:py-24">
      <div className="max-w-3xl">
        <span className="inline-flex items-center rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs text-ink-muted">
          Windows 11 x64 (22H2–25H2 · DirectX 12) · {release.tag}
        </span>
        <h1 className="mt-4 text-3xl font-semibold tracking-tight text-ink sm:text-5xl">
          {isZh ? "下载 NanoDock" : "Download NanoDock"}
        </h1>
        <p className="mt-4 text-base leading-relaxed text-ink-muted sm:text-lg">
          {isZh
            ? "预编译版本可直接运行，无需安装 Rust 或 Visual Studio。内置后台检查 GitHub Releases、SHA-256 校验与一键静默升级。"
            : "Prebuilt binaries run out of the box with no Rust or Visual Studio required. Includes SHA-256 verified silent auto-updates."}
        </p>
      </div>

      {/* Primary Download Cards */}
      <div className="mt-10 grid gap-5 md:grid-cols-2">
        <div className="flex flex-col justify-between rounded-2xl border border-[color:var(--line)] bg-surface p-6">
          <div>
            <div className="flex items-center justify-between gap-3">
              <span className="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-raised text-ink">
                <Download className="h-5 w-5" />
              </span>
              <span className="rounded-full bg-[color:var(--accent)]/12 px-2.5 py-0.5 font-micro text-xs font-medium text-[color:var(--accent)]">
                {isZh ? "推荐" : "Recommended"}
              </span>
            </div>
            <h2 className="mt-4 text-xl font-semibold text-ink">
              {isZh ? "Windows 安装程序" : "Windows Installer"}
            </h2>
            <p className="mt-2 text-sm leading-relaxed text-ink-muted">
              {isZh
                ? "支持中英双语安装向导、免管理员每用户安装、开始菜单「保留原任务栏安全模式」快捷方式、可选开机自启与标准卸载。"
                : "Bilingual setup wizard, per-user non-admin install, safe-mode taskbar shortcut, optional autostart, and clean uninstall."}
            </p>
          </div>
          <div className="mt-6 flex flex-wrap items-center gap-3">
            <a
              href={release.setupUrl}
              className="inline-flex h-10 items-center gap-2 rounded-lg bg-ink px-4 text-sm font-medium text-ink-inverse shadow-btn transition-opacity hover:opacity-90"
            >
              <Download className="h-4 w-4" />
              <span>NanoDock-x64-Setup.exe</span>
            </a>
            <a
              href={release.checksumsUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="font-micro text-xs text-ink-muted underline underline-offset-4 hover:text-ink"
            >
              SHA256SUMS.txt
            </a>
          </div>
        </div>

        <div className="flex flex-col justify-between rounded-2xl border border-[color:var(--line)] bg-surface p-6">
          <div>
            <span className="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-raised text-ink">
              <Package className="h-5 w-5" />
            </span>
            <h2 className="mt-4 text-xl font-semibold text-ink">
              {isZh ? "绿色便携压缩包" : "Portable Zip Archive"}
            </h2>
            <p className="mt-2 text-sm leading-relaxed text-ink-muted">
              {isZh
                ? "解压至任意目录即可运行 NanoDock.exe，同目录附带 tray_tap.dll、README、CHANGELOG.md 与 GPL-3.0 LICENSE，同样支持内置热更新。"
                : "Extract anywhere and launch NanoDock.exe with bundled tray_tap.dll, README, CHANGELOG.md, and GPL-3.0 LICENSE."}
            </p>
          </div>
          <div className="mt-6 flex flex-wrap items-center gap-3">
            <a
              href={release.portableUrl}
              className="inline-flex h-10 items-center gap-2 rounded-lg border border-[color:var(--line)] bg-raised/60 px-4 text-sm font-medium text-ink transition-colors hover:bg-raised"
            >
              <Package className="h-4 w-4" />
              <span>NanoDock-x64-portable.zip</span>
            </a>
            <a
              href={SITE.releasesUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="font-micro text-xs text-ink-muted underline underline-offset-4 hover:text-ink"
            >
              {isZh ? "历史版本" : "All releases"}
            </a>
          </div>
        </div>
      </div>

      {/* Safety Notice */}
      <div className="mt-8 rounded-2xl border border-[color:var(--line)] bg-raised/50 p-6">
        <div className="flex items-start gap-3">
          <ShieldCheck className="mt-0.5 h-5 w-5 shrink-0 text-[color:var(--accent)]" />
          <div className="space-y-1.5 text-sm text-ink-muted">
            <p className="font-semibold text-ink">
              {isZh ? "安全体验提示与 SmartScreen 说明" : "Safety Guarantees & SmartScreen"}
            </p>
            <p>
              {isZh
                ? `任意时刻按下 ${SITE.emergencyHotkey} 即可立即还原 Windows 原生任务栏、桌面图标与通知状态并安全退出。因开源项目未购买商业代码签名证书，首次运行若弹出 SmartScreen 提示，点击「更多信息 → 仍要运行」即可。`
                : `Press ${SITE.emergencyHotkey} anytime to immediately restore the native Windows taskbar, desktop icons, and notification state. On first launch, if SmartScreen appears for unsigned open-source binaries, click More info → Run anyway.`}
            </p>
          </div>
        </div>
      </div>

      {/* Interactive Safe CLI Builder */}
      <div className="mt-8">
        <SafeCliBuilder locale={locale} />
      </div>

      {/* Build From Source */}
      <section className="mt-12 border-t border-[color:var(--line)] pt-12">
        <div className="flex items-center gap-2.5">
          <Terminal className="h-5 w-5 text-[color:var(--accent)]" />
          <h2 className="text-2xl font-semibold tracking-tight text-ink">
            {isZh ? "从源码构建（Rust Edition 2024）" : "Build from Source (Rust Edition 2024)"}
          </h2>
        </div>
        <p className="mt-2 text-sm text-ink-muted">
          {isZh
            ? "需要 Rust 1.85+、Visual Studio Build Tools（C++ 桌面开发 / MSVC）与 Windows 11 SDK。"
            : "Requires Rust 1.85+, Visual Studio Build Tools (MSVC), and the Windows 11 SDK."}
        </p>

        <div className="mt-5 space-y-3">
          <CopyCommand
            label={isZh ? "1. 克隆仓库（含 Rune 子模块）" : "1. Clone repository with submodules"}
            command={`git clone --recursive ${SITE.github}.git`}
          />
          <CopyCommand
            label={isZh ? "2. 准备 Rune 子模块与本地性能补丁" : "2. Prepare Rune submodule & performance patch"}
            command="cd NanoDock\rune-mac-shell && powershell -ExecutionPolicy Bypass -File scripts\prepare-rune-submodule.ps1 -InitSubmodules"
          />
          <CopyCommand
            label={isZh ? "3. 编译 Release 主程序（自动内嵌 tray_tap.dll）" : "3. Build Release binary"}
            command="cargo build --release -p shell-app"
          />
        </div>

        <p className="mt-5 text-sm text-ink-muted">
          <Link href="/changelog" className="underline underline-offset-4 hover:text-ink">
            {isZh ? "查看最新更新日志 →" : "Read latest changelog →"}
          </Link>
        </p>
      </section>
    </div>
  );
}
