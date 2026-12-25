import Link from "next/link";
import { SafeCliBuilder } from "@/components/SafeCliBuilder";
import { getLocale } from "@/lib/locale";
import { CLI_FLAGS, SITE, WORKSPACE_CRATES } from "@/lib/site";

export default async function DocsPage() {
  const locale = await getLocale();
  const isZh = locale === "zh";

  return (
    <div className="mx-auto max-w-5xl px-4 py-16 md:py-24">
      <div className="max-w-3xl">
        <span className="inline-flex items-center rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs text-ink-muted">
          Documentation · Architecture & Safety
        </span>
        <h1 className="mt-4 text-3xl font-semibold tracking-tight text-ink sm:text-5xl">
          {isZh ? "文档与技术架构" : "Documentation & Architecture"}
        </h1>
        <p className="mt-4 text-base leading-relaxed text-ink-muted sm:text-lg">
          {isZh
            ? `涵盖全局快捷键、命令行安全启动参数、ExplorerGuard 无损桌面守护机制、本地配置文件路径与 ${WORKSPACE_CRATES.length} 个 Rust Crate 的 Tier 0..4 微内核架构划分。`
            : `Global hotkeys, safe CLI startup flags, ExplorerGuard reversible desktop integration, local data paths, and the ${WORKSPACE_CRATES.length}-crate Tier 0..4 microkernel workspace.`}
        </p>
      </div>

      {/* Hotkeys & Local Storage */}
      <section className="mt-12 grid gap-4 md:grid-cols-2">
        <div className="rounded-2xl border border-[color:var(--line)] bg-surface p-6">
          <h2 className="text-lg font-semibold text-ink">
            {isZh ? "全局快捷键" : "Global Hotkeys"}
          </h2>
          <dl className="mt-4 space-y-3 text-sm">
            <div className="flex items-center justify-between gap-4 border-b border-[color:var(--line)] pb-3">
              <dt className="text-ink-muted">
                {isZh ? "唤起 / 关闭 Spotlight 聚焦搜索" : "Toggle Spotlight Search"}
              </dt>
              <dd className="rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs font-medium text-ink">
                {SITE.spotlightHotkey}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-4">
              <dt className="text-ink-muted">
                {isZh ? "紧急还原原生任务栏并安全退出" : "Emergency Restore & Safe Exit"}
              </dt>
              <dd className="rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs font-medium text-ink">
                {SITE.emergencyHotkey}
              </dd>
            </div>
          </dl>
        </div>

        <div className="rounded-2xl border border-[color:var(--line)] bg-surface p-6">
          <h2 className="text-lg font-semibold text-ink">
            {isZh ? "本地配置与存储路径" : "Local Config & Storage"}
          </h2>
          <dl className="mt-4 space-y-3 text-sm">
            <div className="border-b border-[color:var(--line)] pb-3">
              <dt className="text-xs text-ink-muted">
                {isZh ? "统一持久化配置（桌面壳 + 六大套件）" : "Unified settings file"}
              </dt>
              <dd className="mt-1 font-micro text-xs text-ink break-all">
                {SITE.settingsPath}
              </dd>
            </div>
            <div>
              <dt className="text-xs text-ink-muted">
                {isZh ? "DIY 桌面小组件脚本目录（保存即 100ms 热重载）" : "DIY .rn widget scripts (100ms hot-reload)"}
              </dt>
              <dd className="mt-1 font-micro text-xs text-ink break-all">
                {SITE.widgetsPath}
              </dd>
            </div>
          </dl>
        </div>
      </section>

      {/* Safe Launch CLI Builder + Table */}
      <section className="mt-12">
        <SafeCliBuilder locale={locale} />

        <div className="mt-6 overflow-x-auto rounded-2xl border border-[color:var(--line)] bg-surface">
          <table className="w-full min-w-[560px] border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-[color:var(--line)] bg-raised/50">
                <th className="w-56 px-5 py-3.5 font-medium text-ink-muted">
                  {isZh ? "命令行参数" : "Flag"}
                </th>
                <th className="px-5 py-3.5 font-medium text-ink-muted">
                  {isZh ? "作用说明" : "Description"}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[color:var(--line)]">
              {CLI_FLAGS.map((item) => (
                <tr key={item.flag}>
                  <td className="px-5 py-3.5 font-micro text-xs text-ink">
                    {item.flag}
                  </td>
                  <td className="px-5 py-3.5 text-ink-muted">
                    {isZh ? item.descZh : item.descEn}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      {/* Workspace Architecture */}
      <section id="architecture" className="mt-16 border-t border-[color:var(--line)] pt-14">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h2 className="text-2xl font-semibold tracking-tight text-ink sm:text-3xl">
              {isZh
                ? `${WORKSPACE_CRATES.length} Crate 纯 Rust 微内核工作区架构`
                : `${WORKSPACE_CRATES.length}-Crate Pure-Rust Microkernel Workspace`}
            </h2>
            <p className="mt-2 text-sm text-ink-muted">
              {isZh
                ? "全部源码位于 rune-mac-shell/crates/，采用 Tier 0..4 无环微内核 + 9 个可选垂直功能箱（支持 Full / Lite 双形态构建），视图层 shell-ui 强制执行 #![forbid(unsafe_code)] 与零 Win32/wgpu 直接依赖。"
                : "Located under rune-mac-shell/crates/ as an acyclic Tier 0..4 microkernel + 9 optional vertical feature crates (Full/Lite builds), with #![forbid(unsafe_code)] and zero Win32/wgpu deps on shell-ui."}
            </p>
          </div>
          <Link
            href="/workshop"
            className="text-sm font-medium text-ink underline-offset-4 hover:underline"
          >
            {isZh ? "阅读小组件开发教程 →" : "Widget Workshop Guide →"}
          </Link>
        </div>

        <div className="mt-6 overflow-x-auto rounded-2xl border border-[color:var(--line)] bg-surface">
          <table className="w-full min-w-[600px] border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-[color:var(--line)] bg-raised/50">
                <th className="w-48 px-5 py-3.5 font-medium text-ink-muted">Crate</th>
                <th className="px-5 py-3.5 font-medium text-ink-muted">
                  {isZh ? "职责" : "Responsibility"}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[color:var(--line)]">
              {WORKSPACE_CRATES.map((crate) => (
                <tr key={crate.name} className="hover:bg-raised/30">
                  <td className="px-5 py-3.5 font-micro text-xs font-medium text-ink">
                    {crate.name}
                  </td>
                  <td className="px-5 py-3.5 text-ink-muted">
                    {isZh ? crate.roleZh : crate.roleEn}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
}
