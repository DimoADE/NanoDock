import { marked } from "marked";

const DANGEROUS_CONTAINER_TAGS = new Set([
  "script",
  "style",
  "iframe",
  "object",
  "form",
  "svg",
  "math",
  "template",
  "noscript",
  "title",
  "textarea",
  "xmp",
]);

const RAWTEXT_DANGEROUS_TAGS = new Set([
  "script",
  "style",
  "textarea",
  "title",
  "xmp",
]);

const FOREIGN_SELF_CLOSING_DANGEROUS_TAGS = new Set(["svg", "math"]);

const ALLOWED_TAGS = new Set([
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "p",
  "br",
  "hr",
  "blockquote",
  "pre",
  "code",
  "em",
  "strong",
  "b",
  "i",
  "u",
  "s",
  "del",
  "ins",
  "mark",
  "small",
  "sub",
  "sup",
  "kbd",
  "samp",
  "var",
  "abbr",
  "cite",
  "q",
  "dfn",
  "time",
  "ul",
  "ol",
  "li",
  "dl",
  "dt",
  "dd",
  "table",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "th",
  "td",
  "caption",
  "colgroup",
  "col",
  "a",
  "img",
  "figure",
  "figcaption",
  "details",
  "summary",
  "div",
  "span",
  "section",
  "article",
  "aside",
  "header",
  "footer",
  "nav",
  "main",
  "picture",
]);

const VOID_ALLOWED_TAGS = new Set(["br", "hr", "img", "col"]);

const URL_ATTRS = new Set([
  "href",
  "src",
  "cite",
  "action",
  "formaction",
  "xlink:href",
  "poster",
  "background",
]);

const GLOBAL_ALLOWED_ATTRS = new Set([
  "class",
  "id",
  "title",
  "dir",
  "lang",
  "role",
  "aria-label",
  "aria-hidden",
  "aria-describedby",
  "aria-labelledby",
]);

const TAG_ALLOWED_ATTRS: Record<string, ReadonlySet<string>> = {
  a: new Set(["href", "target", "rel", "download"]),
  img: new Set(["src", "alt", "width", "height", "loading", "decoding"]),
  th: new Set(["align", "colspan", "rowspan", "scope", "headers"]),
  td: new Set(["align", "colspan", "rowspan", "scope", "headers"]),
  col: new Set(["span"]),
  colgroup: new Set(["span"]),
  ol: new Set(["start", "type", "reversed"]),
  li: new Set(["value"]),
  details: new Set(["open"]),
  time: new Set(["datetime"]),
  blockquote: new Set(["cite"]),
  q: new Set(["cite"]),
  del: new Set(["cite", "datetime"]),
  ins: new Set(["cite", "datetime"]),
};

const NAMED_ENTITIES: Record<string, string> = {
  colon: ":",
  tab: "\t",
  newline: "\n",
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
};

interface ParsedAttr {
  name: string;
  value: string;
  hasValue: boolean;
}

type ScannedToken =
  | { kind: "skip"; nextIndex: number }
  | { kind: "literal_lt"; nextIndex: number }
  | { kind: "malformed"; text: string; nextIndex: number }
  | { kind: "close"; tagName: string; nextIndex: number }
  | {
      kind: "open";
      tagName: string;
      attrs: ParsedAttr[];
      selfClosing: boolean;
      closed: boolean;
      nextIndex: number;
    };

function isAsciiWhitespace(code: number): boolean {
  return (
    code === 0x20 ||
    code === 0x09 ||
    code === 0x0a ||
    code === 0x0d ||
    code === 0x0c
  );
}

function isAsciiAlpha(code: number): boolean {
  return (code >= 0x41 && code <= 0x5a) || (code >= 0x61 && code <= 0x7a);
}

function isTagNameChar(code: number): boolean {
  return (
    isAsciiAlpha(code) ||
    (code >= 0x30 && code <= 0x39) ||
    code === 0x2d || // '-'
    code === 0x3a // ':'
  );
}

function safeFromCodePoint(code: number): string {
  if (
    !Number.isSafeInteger(code) ||
    code < 0 ||
    code > 0x10ffff ||
    (code >= 0xd800 && code <= 0xdfff)
  ) {
    return "";
  }
  return String.fromCodePoint(code);
}

function decodeHtmlEntities(input: string): string {
  return input.replace(
    /&(?:#x([0-9a-f]+)|#([0-9]+)|(colon|tab|newline|amp|lt|gt|quot|apos));?/gi,
    (match, hex?: string, dec?: string, named?: string) => {
      if (hex !== undefined) {
        return safeFromCodePoint(Number.parseInt(hex, 16));
      }
      if (dec !== undefined) {
        return safeFromCodePoint(Number.parseInt(dec, 10));
      }
      if (named !== undefined) {
        return NAMED_ENTITIES[named.toLowerCase()] ?? match;
      }
      return match;
    },
  );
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
    return !/^data:image\/(?:png|jpeg|jpg|gif|webp);base64,[a-z0-9+/=]+$/i.test(
      normalized,
    );
  }
  return false;
}

function isAllowedAttribute(tagName: string, attrName: string): boolean {
  if (
    attrName.startsWith("on") ||
    attrName === "srcdoc" ||
    attrName === "style"
  ) {
    return false;
  }
  if (GLOBAL_ALLOWED_ATTRS.has(attrName)) {
    return true;
  }
  return TAG_ALLOWED_ATTRS[tagName]?.has(attrName) ?? false;
}

function escapeAttrValue(value: string): string {
  return value
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function scanTag(html: string, start: number): ScannedToken {
  const len = html.length;
  if (start + 1 >= len) {
    return { kind: "literal_lt", nextIndex: len };
  }

  // HTML comment: <!-- ... -->
  if (html.startsWith("<!--", start)) {
    const end = html.indexOf("-->", start + 4);
    return { kind: "skip", nextIndex: end === -1 ? len : end + 3 };
  }

  const nextCode = html.charCodeAt(start + 1);

  // Declarations / CDATA / Processing instructions: <! ... > or <? ... >
  if (nextCode === 0x21 || nextCode === 0x3f) {
    const end = html.indexOf(">", start + 2);
    return { kind: "skip", nextIndex: end === -1 ? len : end + 1 };
  }

  // Closing tag: </tagName ... >
  if (nextCode === 0x2f) {
    let i = start + 2;
    if (i >= len || !isAsciiAlpha(html.charCodeAt(i))) {
      const end = html.indexOf(">", i);
      return { kind: "skip", nextIndex: end === -1 ? len : end + 1 };
    }
    const nameStart = i;
    while (i < len && isTagNameChar(html.charCodeAt(i))) {
      i++;
    }
    const tagName = html.slice(nameStart, i).toLowerCase();
    const end = html.indexOf(">", i);
    return {
      kind: "close",
      tagName,
      nextIndex: end === -1 ? len : end + 1,
    };
  }

  // Not a tag start
  if (!isAsciiAlpha(nextCode)) {
    return { kind: "literal_lt", nextIndex: start + 1 };
  }

  // Opening tag: <tagName ... >
  let i = start + 1;
  const nameStart = i;
  while (i < len && isTagNameChar(html.charCodeAt(i))) {
    i++;
  }
  const tagName = html.slice(nameStart, i).toLowerCase();
  const attrs: ParsedAttr[] = [];
  let selfClosing = false;
  let closed = false;

  while (i < len) {
    let ch = html.charCodeAt(i);

    // Skip whitespace and '/' attribute separators.
    while (i < len && (isAsciiWhitespace(ch) || ch === 0x2f)) {
      if (ch === 0x2f && i + 1 < len && html.charCodeAt(i + 1) === 0x3e) {
        selfClosing = true;
      }
      i++;
      if (i < len) {
        ch = html.charCodeAt(i);
      }
    }
    if (i >= len) {
      break;
    }

    if (ch === 0x3e) {
      // '>'
      closed = true;
      i++;
      break;
    }

    if (ch === 0x3c) {
      // Malformed unclosed '<' inside tag header (e.g. `<scr<script>ipt>`):
      // escape leading '<' so fragments can never re-assemble into a live tag.
      return {
        kind: "malformed",
        text: `&lt;${html.slice(start + 1, i)}`,
        nextIndex: i,
      };
    }

    // Parse attribute name.
    const attrStart = i;
    while (i < len) {
      const c = html.charCodeAt(i);
      if (
        isAsciiWhitespace(c) ||
        c === 0x3d || // '='
        c === 0x2f || // '/'
        c === 0x3e || // '>'
        c === 0x3c // '<'
      ) {
        break;
      }
      i++;
    }

    if (i === attrStart) {
      // Unexpected delimiter such as a stray '='; advance to avoid stalling.
      i++;
      continue;
    }

    const attrName = html.slice(attrStart, i).toLowerCase();
    selfClosing = false;

    while (i < len && isAsciiWhitespace(html.charCodeAt(i))) {
      i++;
    }

    let hasValue = false;
    let value = "";
    if (i < len && html.charCodeAt(i) === 0x3d) {
      hasValue = true;
      i++; // consume '='
      while (i < len && isAsciiWhitespace(html.charCodeAt(i))) {
        i++;
      }
      if (i < len) {
        const quote = html.charCodeAt(i);
        if (quote === 0x22 || quote === 0x27) {
          // Double- or single-quoted attribute value: safely consumes '>' and '/'.
          i++;
          const valStart = i;
          while (i < len && html.charCodeAt(i) !== quote) {
            i++;
          }
          value = html.slice(valStart, i);
          if (i < len && html.charCodeAt(i) === quote) {
            i++;
          }
        } else {
          // Unquoted attribute value. Preserve '/' inside explicit http(s):// or // URLs,
          // while treating '/' as an attribute boundary elsewhere (blocking `<img/src=x/onerror=...>`).
          const valStart = i;
          const restLower = html.slice(i, i + 8).toLowerCase();
          const allowSlashInUnquoted =
            restLower.startsWith("https://") ||
            restLower.startsWith("http://") ||
            restLower.startsWith("//");
          while (i < len) {
            const c = html.charCodeAt(i);
            if (
              isAsciiWhitespace(c) ||
              c === 0x3e ||
              c === 0x3c ||
              (!allowSlashInUnquoted && c === 0x2f)
            ) {
              break;
            }
            i++;
          }
          value = html.slice(valStart, i);
        }
      }
    }

    attrs.push({ name: attrName, value, hasValue });
  }

  return {
    kind: "open",
    tagName,
    attrs,
    selfClosing,
    closed,
    nextIndex: i,
  };
}

function skipRawtextDangerousContainer(
  html: string,
  start: number,
  tagName: string,
): number {
  const len = html.length;
  const tagLen = tagName.length;
  let i = start;
  while (i < len) {
    const lt = html.indexOf("<", i);
    if (lt === -1) {
      return len;
    }
    if (
      lt + 2 + tagLen <= len &&
      html.charCodeAt(lt + 1) === 0x2f &&
      html.slice(lt + 2, lt + 2 + tagLen).toLowerCase() === tagName
    ) {
      const afterName = lt + 2 + tagLen;
      if (afterName >= len) {
        return len;
      }
      const boundary = html.charCodeAt(afterName);
      if (
        boundary === 0x3e ||
        boundary === 0x2f ||
        isAsciiWhitespace(boundary)
      ) {
        const end = html.indexOf(">", afterName);
        return end === -1 ? len : end + 1;
      }
    }
    i = lt + 1;
  }
  return len;
}

function skipNestedDangerousContainer(
  html: string,
  start: number,
  tagName: string,
): number {
  const len = html.length;
  let pos = start;
  let depth = 1;
  while (pos < len && depth > 0) {
    const lt = html.indexOf("<", pos);
    if (lt === -1) {
      return len;
    }
    const token = scanTag(html, lt);
    pos = token.nextIndex;
    if (token.kind === "open" && token.tagName === tagName) {
      if (
        !(token.selfClosing && FOREIGN_SELF_CLOSING_DANGEROUS_TAGS.has(tagName))
      ) {
        depth++;
      }
    } else if (token.kind === "close" && token.tagName === tagName) {
      depth--;
    }
  }
  return pos;
}

function serializeSafeOpenTag(
  tagName: string,
  attrs: ParsedAttr[],
  selfClosing: boolean,
): string {
  let out = `<${tagName}`;
  const seen = new Set<string>();
  for (const attr of attrs) {
    if (seen.has(attr.name) || !isAllowedAttribute(tagName, attr.name)) {
      continue;
    }
    if (URL_ATTRS.has(attr.name) && isDangerousUri(attr.value)) {
      continue;
    }
    if (tagName === "a" && attr.name === "target") {
      const targetVal = attr.value.trim().toLowerCase();
      if (targetVal !== "_blank" && targetVal !== "_self") {
        continue;
      }
    }
    seen.add(attr.name);
    if (attr.hasValue) {
      out += ` ${attr.name}="${escapeAttrValue(attr.value)}"`;
    } else {
      out += ` ${attr.name}`;
    }
  }
  if (selfClosing && VOID_ALLOWED_TAGS.has(tagName)) {
    out += " />";
  } else {
    out += ">";
  }
  return out;
}

/**
 * Strict pure-TypeScript character-level HTML lexical state machine sanitizer for rendered
 * Markdown documents. Strips dangerous/executable containers (`<script>`, `<style>`, `<iframe>`,
 * `<object>`, `<embed>`, `<form>`, `<svg>`, `<math>`, `<template>`, `<noscript>`, etc. — even
 * when unclosed or self-closing), all inline `on*` event attributes, `/` attribute separator
 * bypasses, quoted `>` truncation bypasses, and dangerous `javascript:` / `vbscript:` / `file:` /
 * `data:text/html` URIs while preserving standard GFM documentation formatting tags.
 */
export function sanitizeHtml(rawHtml: string): string {
  const len = rawHtml.length;
  let out = "";
  let pos = 0;

  while (pos < len) {
    const lt = rawHtml.indexOf("<", pos);
    if (lt === -1) {
      out += rawHtml.slice(pos);
      break;
    }
    if (lt > pos) {
      out += rawHtml.slice(pos, lt);
    }

    const token = scanTag(rawHtml, lt);
    pos = token.nextIndex;

    switch (token.kind) {
      case "skip":
        break;
      case "literal_lt":
        out += "&lt;";
        break;
      case "malformed":
        out += token.text;
        break;
      case "close":
        if (ALLOWED_TAGS.has(token.tagName) && !VOID_ALLOWED_TAGS.has(token.tagName)) {
          out += `</${token.tagName}>`;
        }
        break;
      case "open":
        if (DANGEROUS_CONTAINER_TAGS.has(token.tagName)) {
          const skipBody =
            token.closed &&
            !(
              token.selfClosing &&
              FOREIGN_SELF_CLOSING_DANGEROUS_TAGS.has(token.tagName)
            );
          if (skipBody) {
            pos = RAWTEXT_DANGEROUS_TAGS.has(token.tagName)
              ? skipRawtextDangerousContainer(rawHtml, pos, token.tagName)
              : skipNestedDangerousContainer(rawHtml, pos, token.tagName);
          }
          break;
        }
        if (token.closed && ALLOWED_TAGS.has(token.tagName)) {
          out += serializeSafeOpenTag(
            token.tagName,
            token.attrs,
            token.selfClosing,
          );
        }
        break;
    }
  }

  return out;
}

export function MarkdownView({ markdown }: { markdown: string }) {
  const html = sanitizeHtml(
    marked.parse(markdown, { gfm: true, breaks: false }) as string,
  );
  return (
    <article
      className="prose prose-docs max-w-none prose-headings:font-semibold prose-headings:tracking-tight prose-a:text-[color:var(--accent)] prose-pre:text-xs"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
