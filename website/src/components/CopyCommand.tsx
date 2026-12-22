"use client";

import { Check, Copy } from "lucide-react";
import { useState } from "react";

export function CopyCommand({
  command,
  label,
  compact = false,
}: {
  command: string;
  label?: string;
  compact?: boolean;
}) {
  const [copied, setCopied] = useState(false);

  const onCopy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div
      className={`flex items-center justify-between gap-3 rounded-lg border border-[color:var(--line)] bg-raised/70 ${
        compact ? "px-3 py-2" : "px-4 py-3"
      }`}
    >
      <div className="min-w-0">
        {label ? (
          <p className="mb-1 text-[11px] font-medium text-ink-muted">{label}</p>
        ) : null}
        <code className="block overflow-x-auto whitespace-nowrap font-micro text-xs text-ink sm:text-[13px]">
          {command}
        </code>
      </div>
      <button
        type="button"
        onClick={onCopy}
        aria-label="Copy command"
        className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-[color:var(--line)] bg-surface px-2.5 text-xs font-medium text-ink transition-colors hover:bg-raised"
      >
        {copied ? (
          <>
            <Check className="h-3.5 w-3.5 text-emerald-500" />
            <span>已复制</span>
          </>
        ) : (
          <>
            <Copy className="h-3.5 w-3.5 text-ink-muted" />
            <span>复制</span>
          </>
        )}
      </button>
    </div>
  );
}
