import { marked } from "marked";

const DANGEROUS_CONTAINER_TAGS = [
  "script",
  "style",
  "iframe",
  "object",
  "embed",
  "form",
  "svg",
  "math",
  "template",
  "noscript",
];

const DANGEROUS_VOID_TAGS = [
  "script",
  "style",
  "iframe",
  "object",
  "embed",
  "form",
  "base",
  "meta",
  "link",
  "input",
  "textarea",
  "button",
  "select",
];

function decodeHtmlEntities(input: string): string {
  return input
    .replace(/&#x([0-9a-f]+);?/gi, (_, hex: string) => {
      const code = Number.parseInt(hex, 16);
      return Number.isFinite(code) ? String.fromCodePoint(code) : "";
    })
    .replace(/&#([0-9]+);?/g, (_, dec: string) => {
      const code = Number.parseInt(dec, 10);
      return Number.isFinite(code) ? String.fromCodePoint(code) : "";
    })
    .replace(/&colon;/gi, ":")
    .replace(/&tab;/gi, "\t")
    .replace(/&newline;/gi, "\n")
    .replace(/&amp;/gi, "&");
}

function isDangerousUri(rawUrl: string): boolean {
  const normalized = decodeHtmlEntities(rawUrl)
    .replace(/[\u0000-\u0020\u007f-\u009f]+/g, "")
    .toLowerCase();
  if (
    normalized.startsWith("javascript:") ||
    normalized.startsWith("vbscript:") ||
    normalized.startsWith("file:")
  ) {
    return true;
  }
  if (normalized.startsWith("data:")) {
    return !/^data:image\/(?:png|jpeg|jpg|gif|webp);base64,[a-z0-9+/=]+$/i.test(normalized);
  }
  return false;
}

/**
 * Strict pure-TypeScript HTML sanitizer for rendered Markdown documents.
 * Strips executable/embedding elements (`<script>`, `<style>`, `<iframe>`, `<object>`,
 * `<embed>`, `<form>`, etc.), all inline `on*` event attributes, and dangerous
 * `javascript:` / `vbscript:` / `data:text/html` URIs while preserving standard
 * documentation formatting tags (`h1-h6`, `p`, `a`, `code`, `pre`, `table`, lists, `img`).
 */
export function sanitizeHtml(rawHtml: string): string {
  let clean = rawHtml.replace(/<!--[\s\S]*?-->/g, "");

  // Loop until convergence to prevent nested-tag bypasses such as `<scr<script>ipt>`.
  let prev = "";
  while (clean !== prev) {
    prev = clean;
    for (const tag of DANGEROUS_CONTAINER_TAGS) {
      const containerRe = new RegExp(
        `<${tag}\\b[^>]*>[\\s\\S]*?<\\/${tag}\\s*>`,
        "gi",
      );
      clean = clean.replace(containerRe, "");
    }
    for (const tag of DANGEROUS_VOID_TAGS) {
      const voidRe = new RegExp(`<\\/?${tag}\\b[^>]*>`, "gi");
      clean = clean.replace(voidRe, "");
    }
  }

  // Sanitize attributes on remaining HTML tags without touching text / escaped code blocks.
  clean = clean.replace(/<([a-z][a-z0-9-]*)(\s+[^>]*?)?(\/?)>/gi, (full, tagName: string, attrs?: string, selfClose?: string) => {
    if (!attrs) return full;

    // Strip all inline event handlers (`on*=...`) and `srcdoc` attributes.
    let safeAttrs = attrs.replace(
      /\s+(?:on[a-z0-9_-]+|srcdoc)\s*(?:=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`]+))?/gi,
      "",
    );

    // Strip dangerous URI schemes in URL-bearing attributes.
    safeAttrs = safeAttrs.replace(
      /\s+((?:xlink:)?href|src|action|formaction)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))/gi,
      (match: string, _attrName: string, dq?: string, sq?: string, bare?: string) => {
        const value = dq ?? sq ?? bare ?? "";
        return isDangerousUri(value) ? "" : match;
      },
    );

    return `<${tagName}${safeAttrs}${selfClose ?? ""}>`;
  });

  return clean;
}

export function MarkdownView({ markdown }: { markdown: string }) {
  const html = sanitizeHtml(marked.parse(markdown, { gfm: true, breaks: false }) as string);
  return (
    <article
      className="prose prose-docs max-w-none prose-headings:font-semibold prose-headings:tracking-tight prose-a:text-[color:var(--accent)] prose-pre:text-xs"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
