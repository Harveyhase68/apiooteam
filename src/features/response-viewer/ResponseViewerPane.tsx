import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Bookmark,
  Check,
  Clock,
  Copy,
  Download,
  Eye,
  FileDown,
  Loader2,
  Star,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type { ExecutionOutputDto, KeyboardShortcuts } from "../../ipc/types";
import {
  CodeMirrorEditor,
  type CodeLanguage,
} from "../request-editor/CodeMirrorEditor";
import { HexEditor } from "../request-editor/HexEditor";
import {
  ALL_RESPONSE_VIEW_MODES,
  detectResponseViewMode,
  formatBytes,
  prettyPrintJson,
  prettyPrintXml,
  renderSafeMarkdownHtml,
  type ResponseViewMode,
} from "./formatters";

type ResponseSectionTab = "body" | "headers" | "raw" | "timing";

interface ResponseViewerPaneProps {
  shortcuts: KeyboardShortcuts;
  sending: boolean;
  executionOutput: ExecutionOutputDto | null;
  executionError: string | null;
  onResponseUpdated: () => void;
  onNotify: (msg: string) => void;
}

function statusBadgeColor(code: number): string {
  if (code >= 200 && code < 300)
    return "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300";
  if (code >= 300 && code < 400)
    return "bg-sky-500/15 text-sky-700 dark:text-sky-300";
  if (code >= 400 && code < 500)
    return "bg-amber-500/15 text-amber-700 dark:text-amber-300";
  return "bg-rose-500/15 text-rose-700 dark:text-rose-300";
}

function downloadBlobFile(filename: string, data: BlobPart, mimeType: string) {
  const blob = new Blob([data], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function ResponseViewerPane({
  shortcuts,
  sending,
  executionOutput,
  executionError,
  onResponseUpdated,
  onNotify,
}: ResponseViewerPaneProps) {
  const resp = executionOutput?.response ?? null;
  const detectedMode = useMemo(
    () =>
      resp
        ? detectResponseViewMode(
            resp.content_type,
            executionOutput?.preview_text !== null,
          )
        : "text",
    [resp, executionOutput?.preview_text],
  );

  const [sectionTab, setSectionTab] = useState<ResponseSectionTab>("body");
  const [manualMode, setManualMode] = useState<ResponseViewMode | null>(null);
  const [prettyFormat, setPrettyFormat] = useState(true);
  const [renderPreview, setRenderPreview] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  // Image viewer state
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [imageDims, setImageDims] = useState<{ w: number; h: number } | null>(
    null,
  );
  const [imageZoom, setImageZoom] = useState(100);

  // Save Response as Example inline dialog
  const [saveDialogOpen, setSaveDialogOpen] = useState(false);
  const [exampleName, setExampleName] = useState("");
  const [syncSavedExample, setSyncSavedExample] = useState(false);

  const activeMode = manualMode ?? detectedMode;

  // Reset manual view override when a different response loads
  useEffect(() => {
    setManualMode(null);
    setRenderPreview(false);
    setImageZoom(100);
    setImageDims(null);
    setSaveDialogOpen(false);
  }, [resp?.id]);

  // Load image blob bytes into an object URL when Image mode is active
  useEffect(() => {
    if (activeMode !== "image" || !resp?.body_blob_id || !isTauriRuntime()) {
      setImageUrl(null);
      return;
    }
    let active = true;
    let createdUrl: string | null = null;
    api
      .readBlobBytesCapped(resp.body_blob_id, 16 * 1024 * 1024)
      .then((win) => {
        if (!active) return;
        const mime =
          resp.content_type?.split(";")[0].trim() || "application/octet-stream";
        const blob = new Blob([new Uint8Array(win.bytes)], { type: mime });
        createdUrl = URL.createObjectURL(blob);
        setImageUrl(createdUrl);
      })
      .catch(() => {
        if (active) setImageUrl(null);
      });

    return () => {
      active = false;
      if (createdUrl) URL.revokeObjectURL(createdUrl);
    };
  }, [activeMode, resp?.body_blob_id, resp?.content_type]);

  const displayedText = useMemo(() => {
    const raw = executionOutput?.preview_text ?? "";
    if (!prettyFormat) return raw;
    if (activeMode === "json") return prettyPrintJson(raw);
    if (activeMode === "xml") return prettyPrintXml(raw);
    return raw;
  }, [executionOutput?.preview_text, activeMode, prettyFormat]);

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1500);
    } catch {
      onNotify("Clipboard unavailable.");
    }
  };

  const handleSaveAsExample = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!resp || !isTauriRuntime()) return;
    const trimmed = exampleName.trim() || `${resp.status_code} ${resp.status_text}`;
    try {
      await api.saveResponseAsExample(resp.id, trimmed, syncSavedExample);
      setSaveDialogOpen(false);
      onResponseUpdated();
      onNotify(`Saved response example "${trimmed}".`);
    } catch (err) {
      onNotify(`Failed to save response: ${String(err)}`);
    }
  };

  const handleExportResponseJson = async () => {
    if (!resp || !isTauriRuntime()) return;
    try {
      const json = await api.exportResponseJson(resp.id);
      downloadBlobFile(
        `response-${resp.status_code}-${resp.id.slice(0, 8)}.apioteam-response.json`,
        json,
        "application/json",
      );
      onNotify("Exported response JSON.");
    } catch (err) {
      onNotify(`Export failed: ${String(err)}`);
    }
  };

  const handleDownloadRawBinary = async () => {
    if (!resp?.body_blob_id || !isTauriRuntime()) return;
    try {
      const win = await api.readBlobBytesCapped(
        resp.body_blob_id,
        32 * 1024 * 1024,
      );
      const mime =
        resp.content_type?.split(";")[0].trim() || "application/octet-stream";
      downloadBlobFile(
        `response-body-${resp.id.slice(0, 8)}.bin`,
        new Uint8Array(win.bytes),
        mime,
      );
      onNotify("Downloaded response body.");
    } catch (err) {
      onNotify(`Download failed: ${String(err)}`);
    }
  };

  return (
    <div className="flex min-h-0 flex-col overflow-hidden bg-[var(--bg-surface)]">
      {/* Response Header Strip */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-semibold text-[var(--text-primary)]">
            Response
          </span>
          {resp && (
            <>
              <span
                className={`font-mono-tabular rounded px-1.5 py-0.5 text-[11px] font-bold ${statusBadgeColor(
                  resp.status_code,
                )}`}
              >
                {resp.status_code} {resp.status_text}
              </span>
              <button
                type="button"
                onClick={() => setSectionTab("timing")}
                title="Client-observed total round-trip time (includes network & download; NOT server processing time). Click for breakdown."
                className="font-mono-tabular flex items-center gap-1 rounded px-1 py-0.5 text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
              >
                <Clock className="h-3 w-3" />
                {resp.timing.total_ms} ms
              </button>
              <span className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                {formatBytes(resp.body_size)}
              </span>
              {resp.is_saved_example && (
                <span className="flex items-center gap-1 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-700 dark:text-amber-300">
                  <Star className="h-3 w-3 fill-current" />
                  {resp.example_name ?? "Saved Example"}
                </span>
              )}
            </>
          )}
        </div>

        {resp && (
          <div className="flex items-center gap-1">
            {(
              [
                { id: "body", label: "Body" },
                { id: "headers", label: `Headers (${resp.headers.length})` },
                { id: "raw", label: "Raw Headers" },
                { id: "timing", label: "Timing" },
              ] as const
            ).map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => setSectionTab(t.id)}
                className={`rounded px-2 py-0.5 text-[11px] ${
                  sectionTab === t.id
                    ? "bg-[var(--bg-surface)] font-medium text-[var(--text-primary)] shadow-xs"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
                }`}
              >
                {t.label}
              </button>
            ))}

            <div className="mx-1 h-3.5 w-px bg-[var(--border-strong)]" />

            <button
              type="button"
              onClick={() => {
                setExampleName(
                  resp.example_name ?? `${resp.status_code} ${resp.status_text}`,
                );
                setSyncSavedExample(resp.sync_enabled);
                setSaveDialogOpen((v) => !v);
              }}
              title="Save Response as reusable example"
              className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium hover:bg-[var(--bg-hover)]"
            >
              <Bookmark className="h-3 w-3" /> Save Response
            </button>

            <button
              type="button"
              onClick={handleExportResponseJson}
              title="Export response as portable JSON"
              className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
            >
              <Download className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
      </div>

      {/* Inline Save Response as Example Bar */}
      {saveDialogOpen && resp && (
        <form
          onSubmit={handleSaveAsExample}
          className="flex flex-wrap items-center gap-2 border-b border-[var(--border-subtle)] bg-[var(--accent-soft)] px-3 py-2 text-xs"
        >
          <span className="font-medium text-[var(--accent-text)]">
            Save Example:
          </span>
          <input
            autoFocus
            value={exampleName}
            onChange={(e) => setExampleName(e.target.value)}
            placeholder="Example name (e.g. 200 Success)..."
            className="w-52 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-xs outline-none focus:border-[var(--accent)]"
          />
          <label className="flex items-center gap-1 text-[11px]">
            <input
              type="checkbox"
              checked={syncSavedExample}
              onChange={(e) => setSyncSavedExample(e.target.checked)}
            />
            <span>Include in project sync</span>
          </label>
          <button
            type="submit"
            className="rounded bg-[var(--accent)] px-2.5 py-1 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
          >
            Save
          </button>
          <button
            type="button"
            onClick={() => setSaveDialogOpen(false)}
            className="rounded px-2 py-1 text-xs hover:bg-[var(--bg-hover)]"
          >
            Cancel
          </button>
        </form>
      )}

      {/* Main Viewer Body */}
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden p-3 text-xs">
        {sending ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-2 text-[var(--text-secondary)]">
            <Loader2 className="h-5 w-5 animate-spin text-[var(--accent)]" />
            <span>Executing HTTP request...</span>
          </div>
        ) : executionError ? (
          <div className="rounded border border-rose-500/40 bg-rose-500/10 p-3 text-[var(--danger)]">
            <div className="font-semibold">Request Failed</div>
            <div className="font-mono-tabular mt-1 whitespace-pre-wrap text-[11px]">
              {executionError}
            </div>
          </div>
        ) : !executionOutput || !resp ? (
          <div className="flex flex-1 flex-col items-center justify-center text-center text-[var(--text-muted)]">
            <p>
              Press <strong>Send</strong> (<kbd>{shortcuts.send_request}</kbd>)
              to execute this request.
            </p>
            <p className="mt-1 text-[11px]">
              Responses stream directly into SQLite BLOBs and support Text,
              JSON, XML, YAML, JS, Markdown, HTML, Images, Binary, and HEX
              views.
            </p>
          </div>
        ) : (
          <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden">
            {executionOutput.unresolved_variables.length > 0 && (
              <div className="flex items-center gap-1.5 rounded border border-amber-500/40 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-700 dark:text-amber-300">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                Unresolved variable(s):{" "}
                {executionOutput.unresolved_variables
                  .map((v) => `{{${v}}}`)
                  .join(", ")}
              </div>
            )}

            {/* BODY SECTION */}
            {sectionTab === "body" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden">
                {/* Format Switcher Bar */}
                <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                  <div className="flex items-center gap-1.5">
                    <label className="flex items-center gap-1.5">
                      <span className="text-[var(--text-muted)]">View:</span>
                      <select
                        aria-label="Response view mode"
                        value={activeMode}
                        onChange={(e) =>
                          setManualMode(e.target.value as ResponseViewMode)
                        }
                        className="rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-0.5 text-[11px] font-medium outline-none focus:border-[var(--accent)]"
                      >
                        {ALL_RESPONSE_VIEW_MODES.map((m) => (
                          <option key={m.id} value={m.id}>
                            {m.label}
                            {m.id === detectedMode ? " (auto)" : ""}
                          </option>
                        ))}
                      </select>
                    </label>

                    {(activeMode === "json" || activeMode === "xml") && (
                      <button
                        type="button"
                        onClick={() => setPrettyFormat((v) => !v)}
                        className={`rounded border px-2 py-0.5 ${
                          prettyFormat
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent-text)]"
                            : "border-[var(--border-subtle)] hover:bg-[var(--bg-subtle)]"
                        }`}
                      >
                        {prettyFormat ? "Pretty" : "Raw"}
                      </button>
                    )}

                    {(activeMode === "html" || activeMode === "markdown") && (
                      <button
                        type="button"
                        onClick={() => setRenderPreview((v) => !v)}
                        className={`flex items-center gap-1 rounded border px-2 py-0.5 ${
                          renderPreview
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent-text)]"
                            : "border-[var(--border-subtle)] hover:bg-[var(--bg-subtle)]"
                        }`}
                      >
                        <Eye className="h-3 w-3" />
                        {renderPreview ? "Source" : "Preview"}
                      </button>
                    )}
                  </div>

                  <div className="flex items-center gap-1.5">
                    {resp.content_type && (
                      <span className="font-mono-tabular text-[10px] text-[var(--text-muted)]">
                        {resp.content_type.split(";")[0]}
                      </span>
                    )}
                    {executionOutput.preview_text !== null && (
                      <button
                        type="button"
                        onClick={() => copyText("body", displayedText)}
                        className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-0.5 hover:bg-[var(--bg-subtle)]"
                      >
                        {copiedKey === "body" ? (
                          <Check className="h-3 w-3 text-teal-500" />
                        ) : (
                          <Copy className="h-3 w-3" />
                        )}
                        Copy
                      </button>
                    )}
                  </div>
                </div>

                {executionOutput.preview_truncated &&
                  activeMode !== "hex" &&
                  activeMode !== "binary" &&
                  activeMode !== "image" && (
                    <div className="flex items-center justify-between rounded bg-amber-500/10 px-2.5 py-1 text-[11px] text-amber-700 dark:text-amber-300">
                      <span>
                        Text preview capped at first 512 KiB of{" "}
                        {formatBytes(resp.body_size)} to keep UI responsive.
                      </span>
                      <button
                        type="button"
                        onClick={() => setManualMode("hex")}
                        className="underline font-medium"
                      >
                        Open Streaming HEX
                      </button>
                    </div>
                  )}

                {/* Viewer Content Area */}
                <div className="min-h-0 flex-1 overflow-hidden">
                  {activeMode === "hex" ? (
                    resp.body_blob_id ? (
                      <div className="h-full overflow-y-auto">
                        <HexEditor
                          readOnly
                          blobId={resp.body_blob_id}
                          totalSize={resp.body_size}
                        />
                      </div>
                    ) : (
                      <div className="py-8 text-center text-[var(--text-muted)]">
                        Empty response body (0 bytes).
                      </div>
                    )
                  ) : activeMode === "image" ? (
                    <div className="flex h-full flex-col rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)]">
                      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-2.5 py-1 text-[11px]">
                        <span className="font-mono-tabular text-[var(--text-secondary)]">
                          {resp.content_type ?? "image"} ·{" "}
                          {formatBytes(resp.body_size)}
                          {imageDims ? ` · ${imageDims.w} × ${imageDims.h}px` : ""}
                        </span>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() =>
                              setImageZoom((z) => Math.max(25, z - 25))
                            }
                            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
                          >
                            <ZoomOut className="h-3.5 w-3.5" />
                          </button>
                          <span className="font-mono-tabular w-10 text-center">
                            {imageZoom}%
                          </span>
                          <button
                            type="button"
                            onClick={() =>
                              setImageZoom((z) => Math.min(400, z + 25))
                            }
                            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
                          >
                            <ZoomIn className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>
                      <div className="flex flex-1 items-center justify-center overflow-auto p-4">
                        {imageUrl ? (
                          <img
                            src={imageUrl}
                            alt="HTTP response"
                            style={{
                              transform: `scale(${imageZoom / 100})`,
                              transformOrigin: "center",
                            }}
                            onLoad={(e) => {
                              const img = e.currentTarget;
                              setImageDims({
                                w: img.naturalWidth,
                                h: img.naturalHeight,
                              });
                            }}
                            className="max-h-full max-w-full rounded shadow-sm"
                          />
                        ) : (
                          <span className="text-[var(--text-muted)]">
                            Unable to render image preview. Switch to HEX or
                            Binary view.
                          </span>
                        )}
                      </div>
                    </div>
                  ) : activeMode === "binary" ? (
                    <div className="flex h-full flex-col items-center justify-center gap-3 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-6 text-center">
                      <div className="text-sm font-semibold">
                        Binary Response Payload
                      </div>
                      <div className="space-y-1 font-mono-tabular text-[11px] text-[var(--text-secondary)]">
                        <div>Size: {formatBytes(resp.body_size)}</div>
                        <div>
                          Content-Type:{" "}
                          {resp.content_type ?? "application/octet-stream"}
                        </div>
                        {resp.body_hash && (
                          <div className="break-all">
                            BLAKE3: {resp.body_hash}
                          </div>
                        )}
                      </div>
                      <div className="flex items-center gap-2 pt-1">
                        <button
                          type="button"
                          onClick={handleDownloadRawBinary}
                          disabled={!resp.body_blob_id}
                          className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-3 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                        >
                          <FileDown className="h-3.5 w-3.5" /> Save Body to File
                        </button>
                        <button
                          type="button"
                          onClick={() => setManualMode("hex")}
                          className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)]"
                        >
                          Inspect HEX
                        </button>
                      </div>
                    </div>
                  ) : activeMode === "html" && renderPreview ? (
                    <iframe
                      title="Sandboxed HTML Response Preview"
                      sandbox=""
                      srcDoc={displayedText}
                      className="h-full w-full rounded border border-[var(--border-subtle)] bg-white"
                    />
                  ) : activeMode === "markdown" && renderPreview ? (
                    <div
                      className="h-full overflow-y-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-4 prose prose-sm max-w-none"
                      dangerouslySetInnerHTML={{
                        __html: renderSafeMarkdownHtml(displayedText),
                      }}
                    />
                  ) : executionOutput.preview_text !== null ? (
                    <CodeMirrorEditor
                      readOnly
                      value={displayedText}
                      language={activeMode as CodeLanguage}
                    />
                  ) : (
                    <div className="flex h-full flex-col items-center justify-center gap-2 text-[var(--text-muted)]">
                      <span>
                        {resp.body_size === 0
                          ? "Empty response body (0 bytes)."
                          : "Binary payload — switch to HEX, Image, or Binary view."}
                      </span>
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* PARSED HEADERS SECTION */}
            {sectionTab === "headers" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden">
                <div className="flex justify-end">
                  <button
                    type="button"
                    onClick={() =>
                      copyText(
                        "all-headers",
                        resp.headers.map(([k, v]) => `${k}: ${v}`).join("\n"),
                      )
                    }
                    className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-0.5 text-[11px] hover:bg-[var(--bg-subtle)]"
                  >
                    {copiedKey === "all-headers" ? (
                      <Check className="h-3 w-3 text-teal-500" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                    Copy All Headers
                  </button>
                </div>
                <div className="min-h-0 flex-1 overflow-y-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)]">
                  <table className="w-full text-left font-mono-tabular text-[11px]">
                    <tbody>
                      {resp.headers.map(([k, v], idx) => (
                        <tr
                          key={`${k}-${idx}`}
                          className="group border-b border-[var(--border-subtle)] last:border-b-0 hover:bg-[var(--bg-subtle)]"
                        >
                          <td className="w-48 px-2.5 py-1.5 font-semibold text-[var(--text-secondary)]">
                            {k}
                          </td>
                          <td className="break-all px-2.5 py-1.5">{v}</td>
                          <td className="w-10 px-2 py-1 text-right">
                            <button
                              type="button"
                              title="Copy header value"
                              onClick={() => copyText(`h-${idx}`, `${k}: ${v}`)}
                              className="rounded p-1 opacity-0 hover:bg-[var(--bg-hover)] group-hover:opacity-100"
                            >
                              {copiedKey === `h-${idx}` ? (
                                <Check className="h-3 w-3 text-teal-500" />
                              ) : (
                                <Copy className="h-3 w-3" />
                              )}
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {/* RAW HEADERS SECTION */}
            {sectionTab === "raw" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden">
                <div className="flex justify-end">
                  <button
                    type="button"
                    onClick={() => copyText("raw-h", resp.raw_headers ?? "")}
                    className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-0.5 text-[11px] hover:bg-[var(--bg-subtle)]"
                  >
                    {copiedKey === "raw-h" ? (
                      <Check className="h-3 w-3 text-teal-500" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                    Copy Raw Headers
                  </button>
                </div>
                <pre className="min-h-0 flex-1 overflow-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3 font-mono-tabular text-[11px] whitespace-pre-wrap">
                  {resp.raw_headers ?? "Raw headers unavailable."}
                </pre>
              </div>
            )}

            {/* TIMING BREAKDOWN SECTION */}
            {sectionTab === "timing" && (
              <div className="space-y-3 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-4">
                <div className="flex items-center justify-between">
                  <h3 className="font-semibold text-[var(--text-primary)]">
                    Client-Observed Response Timing
                  </h3>
                  <span className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                    {resp.http_version} · {new Date(resp.received_at).toLocaleString()}
                  </span>
                </div>

                <div className="grid grid-cols-3 gap-3 font-mono-tabular">
                  <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-2.5">
                    <div className="text-[10px] text-[var(--text-muted)] uppercase">
                      Total Round-Trip
                    </div>
                    <div className="mt-1 text-base font-bold">
                      {resp.timing.total_ms} ms
                    </div>
                  </div>
                  <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-2.5">
                    <div className="text-[10px] text-[var(--text-muted)] uppercase">
                      Time To First Byte (Headers)
                    </div>
                    <div className="mt-1 text-base font-bold">
                      {resp.timing.ttfb_ms !== null
                        ? `${resp.timing.ttfb_ms} ms`
                        : "—"}
                    </div>
                  </div>
                  <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-2.5">
                    <div className="text-[10px] text-[var(--text-muted)] uppercase">
                      Body Download Stream
                    </div>
                    <div className="mt-1 text-base font-bold">
                      {resp.timing.download_ms !== null
                        ? `${resp.timing.download_ms} ms`
                        : "—"}
                    </div>
                  </div>
                </div>

                <p className="text-[11px] text-[var(--text-muted)]">
                  Measured on this client from initiating the HTTP request until
                  the complete response body is received. Total duration
                  includes DNS, TCP/TLS handshake, network latency, and body
                  transfer — it is not equivalent to server processing time.
                </p>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
