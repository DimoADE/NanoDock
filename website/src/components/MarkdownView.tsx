import { marked } from "marked";

export function MarkdownView({ markdown }: { markdown: string }) {
  const html = marked.parse(markdown, { gfm: true, breaks: false }) as string;
  return (
    <article
      className="prose prose-docs max-w-none prose-headings:font-semibold prose-headings:tracking-tight prose-a:text-[color:var(--accent)] prose-pre:text-xs"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
