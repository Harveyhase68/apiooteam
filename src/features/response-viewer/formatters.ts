export type ResponseViewMode =
  | "json"
  | "xml"
  | "yaml"
  | "javascript"
  | "markdown"
  | "html"
  | "text"
  | "image"
  | "binary"
  | "hex";

export const ALL_RESPONSE_VIEW_MODES: { id: ResponseViewMode; label: string }[] =
  [
    { id: "json", label: "JSON" },
    { id: "xml", label: "XML" },
    { id: "yaml", label: "YAML" },
    { id: "javascript", label: "JavaScript" },
    { id: "markdown", label: "Markdown" },
    { id: "html", label: "HTML" },
    { id: "text", label: "Text" },
    { id: "image", label: "Image" },
    { id: "binary", label: "Binary" },
    { id: "hex", label: "HEX" },
  ];

/**
 * Automatically selects the best response viewer mode from the HTTP Content-Type header
 * and preview availability.
 */
export function detectResponseViewMode(
  contentType: string | null,
  hasTextPreview: boolean,
): ResponseViewMode {
  const ct = (contentType ?? "").split(";")[0].trim().toLowerCase();

  if (ct.startsWith("image/") && !ct.includes("svg")) return "image";
  if (ct === "image/svg+xml") return "image";
  if (ct.includes("json") || ct.endsWith("+json")) return "json";
  if (ct.includes("html")) return "html";
  if (ct.includes("xml") || ct.endsWith("+xml")) return "xml";
  if (ct.includes("yaml") || ct.includes("yml")) return "yaml";
  if (ct.includes("javascript") || ct.includes("ecmascript")) return "javascript";
  if (ct.includes("markdown")) return "markdown";
  if (
    ct.startsWith("audio/") ||
    ct.startsWith("video/") ||
    ct.includes("octet-stream") ||
    ct.includes("pdf") ||
    ct.includes("zip") ||
    ct.includes("gzip")
  ) {
    return "binary";
  }
  return hasTextPreview ? "text" : "binary";
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function prettyPrintJson(raw: string): string {
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

export function prettyPrintXml(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed.startsWith("<")) return raw;
  try {
    const tokens = trimmed.replace(/>\s*</g, ">\n<").split("\n");
    let indent = 0;
    const lines: string[] = [];
    for (const token of tokens) {
      const line = token.trim();
      if (!line) continue;
      const isClosing = /^<\/[^>]+>$/.test(line);
      const isSelfClosing = /\/>$/.test(line) || /^<\?/.test(line) || /^<!/.test(line);
      const isInlinePair = /^<[^/!?][^>]*>.*<\/[^>]+>$/.test(line);

      if (isClosing) indent = Math.max(0, indent - 1);
      lines.push(`${"  ".repeat(indent)}${line}`);
      if (!isClosing && !isSelfClosing && !isInlinePair && /^<[^/!?]/.test(line)) {
        indent += 1;
      }
    }
    return lines.join("\n");
  } catch {
    return raw;
  }
}

/**
 * Escapes HTML special chars for safe Markdown preview rendering (no script injection).
 */
function escapeHtml(input: string): string {
  return input
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/**
 * Minimal, XSS-safe Markdown-to-HTML renderer for response preview.
 */
export function renderSafeMarkdownHtml(md: string): string {
  const lines = escapeHtml(md).split(/\r?\n/);
  const out: string[] = [];
  let inCode = false;

  for (const line of lines) {
    if (line.startsWith("```")) {
      if (!inCode) {
        out.push("<pre class='md-pre'><code>");
        inCode = true;
      } else {
        out.push("</code></pre>");
        inCode = false;
      }
      continue;
    }
    if (inCode) {
      out.push(`${line}\n`);
      continue;
    }
    if (/^###\s+/.test(line)) {
      out.push(`<h3>${inlineFormat(line.replace(/^###\s+/, ""))}</h3>`);
    } else if (/^##\s+/.test(line)) {
      out.push(`<h2>${inlineFormat(line.replace(/^##\s+/, ""))}</h2>`);
    } else if (/^#\s+/.test(line)) {
      out.push(`<h1>${inlineFormat(line.replace(/^#\s+/, ""))}</h1>`);
    } else if (/^[-*]\s+/.test(line)) {
      out.push(`<li>${inlineFormat(line.replace(/^[-*]\s+/, ""))}</li>`);
    } else if (line.trim() === "") {
      out.push("<br/>");
    } else {
      out.push(`<p>${inlineFormat(line)}</p>`);
    }
  }
  if (inCode) out.push("</code></pre>");
  return out.join("\n");
}

function inlineFormat(line: string): string {
  return line
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\*([^*]+)\*/g, "<em>$1</em>");
}
