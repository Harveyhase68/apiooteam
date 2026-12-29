import { describe, expect, it } from "vitest";
import {
  detectResponseViewMode,
  formatBytes,
  prettyPrintJson,
  prettyPrintXml,
  renderSafeMarkdownHtml,
} from "./formatters";

describe("Response Viewer Formatters & Auto-Detection", () => {
  it("detects response view modes from Content-Type headers", () => {
    expect(detectResponseViewMode("application/json; charset=utf-8", true)).toBe("json");
    expect(detectResponseViewMode("application/problem+json", true)).toBe("json");
    expect(detectResponseViewMode("application/xml", true)).toBe("xml");
    expect(detectResponseViewMode("application/x-yaml", true)).toBe("yaml");
    expect(detectResponseViewMode("text/javascript", true)).toBe("javascript");
    expect(detectResponseViewMode("text/markdown", true)).toBe("markdown");
    expect(detectResponseViewMode("text/html; charset=utf-8", true)).toBe("html");
    expect(detectResponseViewMode("image/png", false)).toBe("image");
    expect(detectResponseViewMode("application/octet-stream", false)).toBe("binary");
    expect(detectResponseViewMode("text/plain", true)).toBe("text");
  });

  it("pretty-prints valid JSON and XML safely", () => {
    expect(prettyPrintJson('{"a":1,"b":[2,3]}')).toContain('\n  "a": 1');
    expect(prettyPrintXml("<root><item>ok</item></root>")).toBe(
      "<root>\n  <item>ok</item>\n</root>",
    );
  });

  it("escapes HTML in Markdown preview to prevent XSS", () => {
    const html = renderSafeMarkdownHtml("# Title\n\n<script>alert(1)</script>");
    expect(html).toContain("<h1>Title</h1>");
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
  });

  it("formats byte sizes cleanly across units", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 KB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3.00 MB");
  });
});
