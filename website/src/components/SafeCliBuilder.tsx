"use client";

import { useState } from "react";
import { CopyCommand } from "@/components/CopyCommand";
import type { Locale } from "@/lib/locale";
import { CLI_FLAGS } from "@/lib/site";

export function SafeCliBuilder({ locale }: { locale: Locale }) {
  const isZh = locale === "zh";
  const [selected, setSelected] = useState<string[]>(["--keep-taskbar"]);

  const toggle = (flag: string) => {
    setSelected((prev) =>
      prev.includes(flag) ? prev.filter((f) => f !== flag) : [...prev, flag],
    );
  };

  const cmd =
    "NanoDock.exe" + (selected.length > 0 ? ` ${selected.join(" ")}` : "");

  return (
    <div className="rounded-2xl border border-[color:var(--line)] bg-surface p-6">
      <h3 className="text-lg font-semibold text-ink">
        {isZh ? "安全启动参数组合器" : "Safe Launch CLI Builder"}
      </h3>
      <p className="mt-1.5 text-sm text-ink-muted">
        {isZh
          ? "按需勾选启动开关，例如保留原任务栏并排体验或启用 100% 零 DLL 模式，一键复制运行。"
          : "Toggle startup flags such as keeping the native taskbar or zero-DLL tray mode, then copy the command."}
      </p>

      <div className="mt-4 flex flex-wrap gap-2">
        {CLI_FLAGS.map((item) => {
          const on = selected.includes(item.flag);
          return (
            <button
              key={item.flag}
              type="button"
              onClick={() => toggle(item.flag)}
              title={isZh ? item.descZh : item.descEn}
              className={`rounded-md border px-2.5 py-1.5 font-micro text-xs transition-colors ${
                on
                  ? "border-[color:var(--accent)] bg-[color:var(--accent)] text-white"
                  : "border-[color:var(--line)] bg-raised/60 text-ink-muted hover:text-ink"
              }`}
            >
              {item.flag}
            </button>
          );
        })}
      </div>

      <div className="mt-4">
        <CopyCommand command={cmd} />
      </div>

      {selected.length > 0 ? (
        <ul className="mt-4 space-y-1.5 text-xs text-ink-muted">
          {CLI_FLAGS.filter((f) => selected.includes(f.flag)).map((f) => (
            <li key={f.flag}>
              <code className="font-micro text-ink">{f.flag}</code> —{" "}
              {isZh ? f.descZh : f.descEn}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
