import { ShieldCheck, Sparkles } from "lucide-react";
import { CopyCommand } from "@/components/CopyCommand";
import { WidgetsDemo } from "@/components/hero-demos/WidgetsDemo";
import { MarkdownView } from "@/components/MarkdownView";
import { readWorkshopGuideMarkdown, readWorkshopRegistry } from "@/lib/content";
import { getLocale } from "@/lib/locale";

export default async function WorkshopPage() {
  const locale = await getLocale();
  const isZh = locale === "zh";
  const widgets = readWorkshopRegistry();
  const guideMd = readWorkshopGuideMarkdown();

  return (
    <div className="mx-auto max-w-5xl px-4 py-16 md:py-24">
      <div className="max-w-3xl">
        <span className="inline-flex items-center gap-1.5 rounded-md border border-[color:var(--line)] bg-raised px-2.5 py-1 font-micro text-xs text-ink-muted">
          <Sparkles className="h-3.5 w-3.5 text-[color:var(--accent)]" />
          rune-script Sandbox · 100ms Hot Reload
        </span>
        <h1 className="mt-4 text-3xl font-semibold tracking-tight text-ink sm:text-5xl">
          {isZh ? "小组件创意工坊" : "Widget Workshop"}
        </h1>
        <p className="mt-4 text-base leading-relaxed text-ink-muted sm:text-lg">
          {isZh
            ? "纯 Rust rune-script 沙盒运行，单次渲染严格限额 25 万指令与 4 MiB 堆内存。内置 11 款 .rn 桌面小组件，也可复制下方 HTTPS 直链在「小组件库 → 创意工坊」中经安全审阅后一键导入。"
            : "Sandboxed pure-Rust rune-script widgets capped at 250k instructions and 4 MiB heap. Paste any HTTPS link below into NanoDock's Widget Workshop for pre-install security review."}
        </p>
      </div>

      {/* 1:1 High-Fidelity Interactive Widget Gallery Preview */}
      <div className="mt-10 rounded-2xl border border-[color:var(--line)] bg-surface/90 p-1.5 shadow-shot">
        <WidgetsDemo locale={locale} />
      </div>

      {/* Community Registry Cards (Synced directly from docs/widget-workshop/registry.json) */}
      <section className="mt-14">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h2 className="text-2xl font-semibold tracking-tight text-ink">
              {isZh ? "官方精选社区小组件" : "Featured Community Widgets"}
            </h2>
            <p className="mt-1 text-sm text-ink-muted">
              {isZh
                ? "直接同步自仓库 docs/widget-workshop/registry.json，支持一键复制脚本直链导入。"
                : "Synced directly from docs/widget-workshop/registry.json."}
            </p>
          </div>
          <span className="inline-flex items-center gap-1.5 text-xs text-ink-muted">
            <ShieldCheck className="h-4 w-4 text-emerald-500" />
            {isZh ? "安装前强制沙盒编译与域名白名单审阅" : "Mandatory sandbox & domain allowlist review"}
          </span>
        </div>

        <div className="mt-6 grid gap-4 md:grid-cols-3">
          {widgets.map((w) => (
            <div
              key={w.id}
              className="flex flex-col justify-between rounded-2xl border border-[color:var(--line)] bg-surface p-5"
            >
              <div>
                <div className="flex items-center justify-between gap-2">
                  <span className="rounded-md bg-raised px-2 py-0.5 font-micro text-[11px] text-ink-muted">
                    {w.category}
                  </span>
                  <span className="font-micro text-[11px] text-ink-muted">
                    v{w.version}
                  </span>
                </div>
                <h3 className="mt-3 text-base font-semibold text-ink">
                  {isZh ? w.name : w.name_en}
                </h3>
                <p className="mt-1.5 text-sm leading-relaxed text-ink-muted">
                  {isZh ? w.description : w.description_en}
                </p>

                <div className="mt-4 flex flex-wrap gap-1.5">
                  {w.permissions.map((perm) => (
                    <span
                      key={perm}
                      className="rounded border border-[color:var(--line)] bg-raised/60 px-2 py-0.5 font-micro text-[11px] text-ink"
                    >
                      {perm}
                    </span>
                  ))}
                  {w.allow_domains.map((dom) => (
                    <span
                      key={dom}
                      className="rounded border border-[color:var(--accent)]/30 bg-[color:var(--accent)]/10 px-2 py-0.5 font-micro text-[11px] text-[color:var(--accent)]"
                    >
                      {dom}
                    </span>
                  ))}
                </div>
              </div>

              <div className="mt-5 pt-4 border-t border-[color:var(--line)]">
                <CopyCommand compact command={w.script_url} label={isZh ? "HTTPS 导入直链" : "HTTPS Script URL"} />
              </div>
            </div>
          ))}
        </div>
      </section>

      {/* Full DIY Guide rendered from docs/widget-workshop-guide.md */}
      <section
        id="guide"
        className="mt-16 border-t border-[color:var(--line)] pt-14"
      >
        <MarkdownView markdown={guideMd} />
      </section>
    </div>
  );
}
