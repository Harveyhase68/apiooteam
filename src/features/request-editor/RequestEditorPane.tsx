import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Copy,
  Download,
  FileUp,
  Loader2,
  Plus,
  Redo2,
  Save,
  Send,
  Sparkles,
  Square,
  Trash2,
  Undo2,
  Upload,
} from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type {
  EffectiveVariableDto,
  ExecutionOutputDto,
  HeaderItem,
  HttpMethodDto,
  KeyValueItem,
  KeyboardShortcuts,
  MultipartPartDto,
  RawBodyFormat,
  RequestBodyDto,
  RequestDocument,
  RequestEntity,
} from "../../ipc/types";
import {
  extractVariableNames,
  VariablePopover,
} from "../variables/VariablePopover";
import { CodeMirrorEditor, type CodeLanguage } from "./CodeMirrorEditor";
import { AuthEditor } from "./AuthEditor";
import { HexEditor } from "./HexEditor";

const STANDARD_METHODS = [
  "GET",
  "POST",
  "PUT",
  "PATCH",
  "DELETE",
  "HEAD",
  "OPTIONS",
  "TRACE",
  "CONNECT",
  "CUSTOM",
] as const;

type RequestSubTab = "params" | "headers" | "auth" | "body" | "settings";
type ResponseSubTab = "body" | "headers" | "raw";

interface RequestEditorPaneProps {
  document: RequestDocument;
  shortcuts: KeyboardShortcuts;
  sending: boolean;
  executionOutput: ExecutionOutputDto | null;
  executionError: string | null;
  onDraftChange: (next: RequestEntity) => void;
  onSave: () => void;
  onSaveAs: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onSend: () => void;
  onCancelSend: () => void;
  onNotify: (msg: string) => void;
}

function genId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `id-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

function methodSelectValue(method: HttpMethodDto): string {
  return method.kind === "custom" ? "CUSTOM" : method.kind.toUpperCase();
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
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

function detectResponseLanguage(contentType: string | null): CodeLanguage {
  const ct = (contentType ?? "").toLowerCase();
  if (ct.includes("json")) return "json";
  if (ct.includes("xml")) return "xml";
  if (ct.includes("html")) return "html";
  if (ct.includes("javascript")) return "javascript";
  if (ct.includes("markdown")) return "markdown";
  return "text";
}

export function RequestEditorPane({
  document: doc,
  shortcuts,
  sending,
  executionOutput,
  executionError,
  onDraftChange,
  onSave,
  onSaveAs,
  onUndo,
  onRedo,
  onSend,
  onCancelSend,
  onNotify,
}: RequestEditorPaneProps) {
  const req = doc.request;
  const [subTab, setSubTab] = useState<RequestSubTab>("params");
  const [respTab, setRespTab] = useState<ResponseSubTab>("body");
  const [variables, setVariables] = useState<EffectiveVariableDto[]>([]);
  const [varPopover, setVarPopover] = useState<{
    name: string;
    x: number;
    y: number;
  } | null>(null);
  const [headerImportOpen, setHeaderImportOpen] = useState(false);
  const [headerImportText, setHeaderImportText] = useState("");
  const [dragOverBinary, setDragOverBinary] = useState(false);
  const binaryInputRef = useRef<HTMLInputElement | null>(null);

  const loadVariables = () => {
    if (!isTauriRuntime()) return;
    api
      .getEffectiveVariables(req.project_id, req.collection_id)
      .then(setVariables)
      .catch(() => {});
  };

  useEffect(() => {
    loadVariables();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [req.project_id, req.collection_id, req.id]);

  const varMap = useMemo(
    () => new Map(variables.map((v) => [v.name, v])),
    [variables],
  );

  const urlVars = useMemo(() => extractVariableNames(req.url), [req.url]);

  const handleMethodSelect = (value: string) => {
    if (value === "CUSTOM") {
      onDraftChange({
        ...req,
        method: {
          kind: "custom",
          value: req.method.kind === "custom" ? req.method.value ?? "PURGE" : "PURGE",
        },
      });
    } else {
      onDraftChange({
        ...req,
        method: { kind: value.toLowerCase() as HttpMethodDto["kind"] },
      });
    }
  };

  const handleBinaryFileUpload = async (file: File) => {
    if (!isTauriRuntime()) return;
    try {
      const buf = await file.arrayBuffer();
      const info = await api.uploadBinaryBlob(
        Array.from(new Uint8Array(buf)),
        file.type || "application/octet-stream",
        file.name,
      );
      onDraftChange({
        ...req,
        body: {
          type: "binary",
          blob_id: info.blob_id,
          filename: info.filename,
          content_type: info.mime_type ?? "application/octet-stream",
          byte_length: info.total_size,
          blake3_hash: info.blake3_hash,
        },
      });
      onNotify(`Loaded binary file "${file.name}" (${formatBytes(info.total_size)}) into SQLite BLOB.`);
    } catch (err) {
      onNotify(`Binary upload failed: ${String(err)}`);
    }
  };

  const handleAddDefaultHeaders = () => {
    const defaults: HeaderItem[] = [
      {
        id: genId(),
        name: "Accept",
        value: "*/*",
        enabled: true,
        is_default: true,
        description: "Default Accept header",
      },
      {
        id: genId(),
        name: "User-Agent",
        value: "ApiOTeam/0.1",
        enabled: true,
        is_default: true,
        description: "Default User-Agent header",
      },
    ];
    const existingLower = new Set(req.headers.map((h) => h.name.toLowerCase()));
    const toAdd = defaults.filter((d) => !existingLower.has(d.name.toLowerCase()));
    if (toAdd.length > 0) {
      onDraftChange({ ...req, headers: [...req.headers, ...toAdd] });
    }
  };

  const handleImportHeaders = () => {
    const lines = headerImportText.trim();
    if (!lines) return;
    let parsed: HeaderItem[] = [];
    try {
      const jsonVal = JSON.parse(lines);
      if (Array.isArray(jsonVal)) {
        parsed = jsonVal.map((item) => ({
          id: genId(),
          name: String(item.name ?? item.key ?? ""),
          value: String(item.value ?? ""),
          enabled: item.enabled !== false,
          is_default: false,
          description: null,
        }));
      } else if (typeof jsonVal === "object" && jsonVal !== null) {
        parsed = Object.entries(jsonVal).map(([name, value]) => ({
          id: genId(),
          name,
          value: String(value),
          enabled: true,
          is_default: false,
          description: null,
        }));
      }
    } catch {
      parsed = lines
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter((l) => l.includes(":"))
        .map((l) => {
          const idx = l.indexOf(":");
          return {
            id: genId(),
            name: l.slice(0, idx).trim(),
            value: l.slice(idx + 1).trim(),
            enabled: true,
            is_default: false,
            description: null,
          };
        });
    }
    if (parsed.length > 0) {
      onDraftChange({ ...req, headers: [...req.headers, ...parsed] });
      onNotify(`Imported ${parsed.length} header(s).`);
    }
    setHeaderImportText("");
    setHeaderImportOpen(false);
  };

  const handleExportHeaders = async () => {
    const raw = req.headers
      .filter((h) => h.enabled && h.name.trim())
      .map((h) => `${h.name}: ${h.value}`)
      .join("\n");
    try {
      await navigator.clipboard.writeText(raw);
      onNotify("Copied enabled headers to clipboard.");
    } catch {
      onNotify("Clipboard unavailable.");
    }
  };

  const formattedPreview = useMemo(() => {
    const text = executionOutput?.preview_text;
    if (!text) return "";
    const lang = detectResponseLanguage(
      executionOutput?.response.content_type ?? null,
    );
    if (lang === "json") {
      try {
        return JSON.stringify(JSON.parse(text), null, 2);
      } catch {
        return text;
      }
    }
    return text;
  }, [executionOutput]);

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Top Request Header: Breadcrumb + Name + Undo/Redo + Rev/State */}
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-4 py-2 text-xs text-[var(--text-secondary)]">
        <div className="flex min-w-0 items-center gap-1.5 truncate">
          <span className="truncate">{doc.project_name}</span>
          <span className="text-[var(--text-muted)]">/</span>
          <span className="truncate">{doc.collection_name}</span>
          <span className="text-[var(--text-muted)]">/</span>
          <input
            aria-label="Request name"
            value={req.name}
            onChange={(e) => onDraftChange({ ...req, name: e.target.value })}
            className="min-w-32 rounded border border-transparent bg-transparent px-1 py-0.5 font-semibold text-[var(--text-primary)] outline-none hover:border-[var(--border-subtle)] focus:border-[var(--accent)] focus:bg-[var(--bg-canvas)]"
          />
        </div>

        <div className="flex shrink-0 items-center gap-1.5 font-mono-tabular">
          <button
            type="button"
            disabled={!doc.can_undo}
            onClick={onUndo}
            title={`Undo (${shortcuts.undo})`}
            className="rounded border border-[var(--border-subtle)] p-1 hover:bg-[var(--bg-subtle)] disabled:opacity-35"
          >
            <Undo2 className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={!doc.can_redo}
            onClick={onRedo}
            title={`Redo (${shortcuts.redo})`}
            className="rounded border border-[var(--border-subtle)] p-1 hover:bg-[var(--bg-subtle)] disabled:opacity-35"
          >
            <Redo2 className="h-3.5 w-3.5" />
          </button>
          <span className="ml-1 text-[11px] text-[var(--text-muted)]">
            rev {req.revision}
          </span>
          <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] uppercase">
            {doc.save_state}
          </span>
        </div>
      </div>

      {/* URL Bar + Send / Cancel + Save */}
      <div className="shrink-0 space-y-1.5 border-b border-[var(--border-subtle)] px-4 py-2.5">
        <div className="flex items-center gap-2">
          <select
            aria-label="HTTP Method"
            value={methodSelectValue(req.method)}
            onChange={(e) => handleMethodSelect(e.target.value)}
            className="font-mono-tabular rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1.5 text-xs font-bold outline-none focus:border-[var(--accent)]"
          >
            {STANDARD_METHODS.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>

          {req.method.kind === "custom" && (
            <input
              aria-label="Custom HTTP Method"
              value={req.method.value ?? ""}
              onChange={(e) =>
                onDraftChange({
                  ...req,
                  method: { kind: "custom", value: e.target.value.toUpperCase() },
                })
              }
              placeholder="CUSTOM"
              className="font-mono-tabular w-24 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 text-xs font-bold uppercase outline-none focus:border-[var(--accent)]"
            />
          )}

          <input
            aria-label="Request URL"
            value={req.url}
            onChange={(e) => onDraftChange({ ...req, url: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                onSend();
              }
            }}
            placeholder="https://{{base_url}}/v1/endpoint"
            className="font-mono-tabular flex-1 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
          />

          {sending ? (
            <button
              type="button"
              onClick={onCancelSend}
              className="flex items-center gap-1.5 rounded bg-rose-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-rose-700"
            >
              <Square className="h-3.5 w-3.5" /> Cancel
            </button>
          ) : (
            <button
              type="button"
              onClick={onSend}
              title={`Send Request (${shortcuts.send_request})`}
              className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-4 py-1.5 text-xs font-semibold text-white hover:bg-[var(--accent-hover)]"
            >
              <Send className="h-3.5 w-3.5" /> Send
            </button>
          )}

          <button
            type="button"
            onClick={onSave}
            title={`Save locally to SQLite (${shortcuts.save})`}
            className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)]"
          >
            <Save className="h-3.5 w-3.5" /> Save
          </button>

          <button
            type="button"
            onClick={onSaveAs}
            title={`Save copy (${shortcuts.save_as})`}
            className="rounded border border-[var(--border-subtle)] p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
          >
            <Copy className="h-3.5 w-3.5" />
          </button>
        </div>

        {/* Interactive {{variable}} pills detected in URL (hover preview + click popover!) */}
        {urlVars.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
            <span className="text-[var(--text-muted)]">URL variables:</span>
            {urlVars.map((name) => {
              const info = varMap.get(name);
              return (
                <button
                  key={name}
                  type="button"
                  title={
                    info
                      ? `${info.scope === "collection" ? "Collection" : "Project"}${
                          info.overrides_project ? " (overrides Project)" : ""
                        }: ${info.is_secret ? "••••••" : info.value ?? ""} — Click to edit`
                      : `Unresolved variable "{{${name}}}" — Click to create`
                  }
                  onClick={(e) =>
                    setVarPopover({ name, x: e.clientX, y: e.clientY })
                  }
                  className={`font-mono-tabular rounded px-1.5 py-0.5 text-[11px] font-medium transition-colors ${
                    info
                      ? "bg-[var(--accent-soft)] text-[var(--accent-text)] hover:brightness-95"
                      : "border border-dashed border-amber-500 bg-amber-500/10 text-amber-600 dark:text-amber-400"
                  }`}
                >
                  {`{{${name}}}`}
                  {info && !info.is_secret && info.value ? (
                    <span className="ml-1 opacity-75">
                      = {info.value.slice(0, 28)}
                      {info.value.length > 28 ? "…" : ""}
                    </span>
                  ) : info?.is_secret ? (
                    <span className="ml-1 opacity-75">= ••••••</span>
                  ) : (
                    <span className="ml-1 opacity-75">(undefined)</span>
                  )}
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* Main Split: Left = Request Config Tabs, Right = Live Response Preview */}
      <div className="grid min-h-0 flex-1 grid-cols-1 divide-y divide-[var(--border-subtle)] overflow-hidden lg:grid-cols-2 lg:divide-x lg:divide-y-0">
        {/* LEFT: REQUEST EDITOR */}
        <div className="flex min-h-0 flex-col overflow-hidden">
          <div className="flex shrink-0 items-center gap-1 border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 pt-1 text-xs">
            {(
              [
                {
                  id: "params",
                  label: "Params",
                  count: req.query_params.filter((p) => p.enabled && p.key).length,
                },
                {
                  id: "headers",
                  label: "Headers",
                  count: req.headers.filter((h) => h.enabled && h.name).length,
                },
                {
                  id: "auth",
                  label: "Auth",
                  count: req.auth.type !== "none" ? 1 : 0,
                },
                {
                  id: "body",
                  label: "Body",
                  count: req.body.type !== "none" ? 1 : 0,
                },
                { id: "settings", label: "Settings", count: 0 },
              ] as const
            ).map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => setSubTab(t.id)}
                className={`flex items-center gap-1 rounded-t border-b-2 px-3 py-1.5 font-medium transition-colors ${
                  subTab === t.id
                    ? "border-[var(--accent)] text-[var(--text-primary)]"
                    : "border-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                <span>{t.label}</span>
                {t.count > 0 && (
                  <span className="rounded-full bg-[var(--accent-soft)] px-1.5 text-[10px] text-[var(--accent-text)]">
                    {t.count}
                  </span>
                )}
              </button>
            ))}
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto">
            {/* PARAMS TAB */}
            {subTab === "params" && (
              <div className="space-y-2 p-3 text-xs">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] text-[var(--text-muted)]">
                    Query parameters appended at execution time (supports{" "}
                    <code>{"{{variables}}"}</code>).
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      onDraftChange({
                        ...req,
                        query_params: [
                          ...req.query_params,
                          {
                            id: genId(),
                            key: "",
                            value: "",
                            enabled: true,
                            description: null,
                          },
                        ],
                      })
                    }
                    className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2 py-1 text-xs hover:bg-[var(--bg-hover)]"
                  >
                    <Plus className="h-3.5 w-3.5" /> Add Param
                  </button>
                </div>

                {req.query_params.length === 0 ? (
                  <div className="rounded border border-dashed border-[var(--border-subtle)] py-8 text-center text-[11px] text-[var(--text-muted)]">
                    No query parameters configured.
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    {req.query_params.map((param) => (
                      <div key={param.id} className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={param.enabled}
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              query_params: req.query_params.map((p) =>
                                p.id === param.id
                                  ? { ...p, enabled: e.target.checked }
                                  : p,
                              ),
                            })
                          }
                        />
                        <input
                          value={param.key}
                          placeholder="key"
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              query_params: req.query_params.map((p) =>
                                p.id === param.id
                                  ? { ...p, key: e.target.value }
                                  : p,
                              ),
                            })
                          }
                          className="font-mono-tabular w-40 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                        />
                        <input
                          value={param.value}
                          placeholder="value or {{var}}"
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              query_params: req.query_params.map((p) =>
                                p.id === param.id
                                  ? { ...p, value: e.target.value }
                                  : p,
                              ),
                            })
                          }
                          className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                        />
                        <button
                          type="button"
                          onClick={() =>
                            onDraftChange({
                              ...req,
                              query_params: req.query_params.filter(
                                (p) => p.id !== param.id,
                              ),
                            })
                          }
                          className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--danger)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* HEADERS TAB */}
            {subTab === "headers" && (
              <div className="space-y-2 p-3 text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-[11px] text-[var(--text-muted)]">
                    Duplicate headers allowed where HTTP permits.
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={handleAddDefaultHeaders}
                      className="rounded border border-[var(--border-subtle)] px-2 py-1 text-[11px] hover:bg-[var(--bg-subtle)]"
                    >
                      + Defaults
                    </button>
                    <button
                      type="button"
                      onClick={() => setHeaderImportOpen((v) => !v)}
                      className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-1 text-[11px] hover:bg-[var(--bg-subtle)]"
                    >
                      <Upload className="h-3 w-3" /> Import
                    </button>
                    <button
                      type="button"
                      onClick={handleExportHeaders}
                      className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-1 text-[11px] hover:bg-[var(--bg-subtle)]"
                    >
                      <Download className="h-3 w-3" /> Export
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        onDraftChange({
                          ...req,
                          headers: [
                            ...req.headers,
                            {
                              id: genId(),
                              name: "",
                              value: "",
                              enabled: true,
                              is_default: false,
                              description: null,
                            },
                          ],
                        })
                      }
                      className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2 py-1 text-xs hover:bg-[var(--bg-hover)]"
                    >
                      <Plus className="h-3.5 w-3.5" /> Add Header
                    </button>
                  </div>
                </div>

                {headerImportOpen && (
                  <div className="space-y-2 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] p-2.5">
                    <textarea
                      rows={4}
                      value={headerImportText}
                      onChange={(e) => setHeaderImportText(e.target.value)}
                      placeholder={"Paste raw headers (Key: Value per line) or JSON object..."}
                      className="font-mono-tabular w-full rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-2 text-xs outline-none"
                    />
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => setHeaderImportOpen(false)}
                        className="rounded px-2 py-1 text-xs hover:bg-[var(--bg-subtle)]"
                      >
                        Cancel
                      </button>
                      <button
                        type="button"
                        onClick={handleImportHeaders}
                        className="rounded bg-[var(--accent)] px-2.5 py-1 text-xs font-medium text-white"
                      >
                        Import Headers
                      </button>
                    </div>
                  </div>
                )}

                {req.headers.length === 0 ? (
                  <div className="rounded border border-dashed border-[var(--border-subtle)] py-8 text-center text-[11px] text-[var(--text-muted)]">
                    No headers configured. Click <strong>+ Add Header</strong> or{" "}
                    <strong>+ Defaults</strong>.
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    {req.headers.map((h) => (
                      <div key={h.id} className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={h.enabled}
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              headers: req.headers.map((x) =>
                                x.id === h.id
                                  ? { ...x, enabled: e.target.checked }
                                  : x,
                              ),
                            })
                          }
                        />
                        <input
                          value={h.name}
                          placeholder="Header-Name"
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              headers: req.headers.map((x) =>
                                x.id === h.id
                                  ? { ...x, name: e.target.value }
                                  : x,
                              ),
                            })
                          }
                          className="font-mono-tabular w-44 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                        />
                        <input
                          value={h.value}
                          placeholder="value or {{variable}}"
                          onChange={(e) =>
                            onDraftChange({
                              ...req,
                              headers: req.headers.map((x) =>
                                x.id === h.id
                                  ? { ...x, value: e.target.value }
                                  : x,
                              ),
                            })
                          }
                          className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                        />
                        {h.is_default && (
                          <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] text-[var(--text-muted)]">
                            default
                          </span>
                        )}
                        <button
                          type="button"
                          onClick={() =>
                            onDraftChange({
                              ...req,
                              headers: req.headers.filter((x) => x.id !== h.id),
                            })
                          }
                          className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--danger)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* AUTH TAB */}
            {subTab === "auth" && (
              <AuthEditor
                requestId={req.id}
                auth={req.auth}
                onChange={(auth) => onDraftChange({ ...req, auth })}
                onNotify={onNotify}
              />
            )}

            {/* BODY TAB */}
            {subTab === "body" && (
              <div className="flex h-full flex-col gap-2.5 p-3 text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {(
                      [
                        { id: "none", label: "None" },
                        { id: "json", label: "JSON" },
                        { id: "xml", label: "XML" },
                        { id: "text", label: "Text" },
                        { id: "raw", label: "Raw" },
                        { id: "form_url_encoded", label: "Form URL" },
                        { id: "multipart_form_data", label: "Multipart" },
                        { id: "binary", label: "Binary / HEX" },
                      ] as const
                    ).map((opt) => {
                      const active =
                        (opt.id === "none" && req.body.type === "none") ||
                        (opt.id === "form_url_encoded" &&
                          req.body.type === "form_url_encoded") ||
                        (opt.id === "multipart_form_data" &&
                          req.body.type === "multipart_form_data") ||
                        (opt.id === "binary" && req.body.type === "binary") ||
                        (req.body.type === "raw" && req.body.format === opt.id);

                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => {
                            let nextBody: RequestBodyDto;
                            if (opt.id === "none") {
                              nextBody = { type: "none" };
                            } else if (
                              opt.id === "json" ||
                              opt.id === "xml" ||
                              opt.id === "text" ||
                              opt.id === "raw"
                            ) {
                              const prevContent =
                                req.body.type === "raw" ? req.body.content : "";
                              nextBody = {
                                type: "raw",
                                format: opt.id as RawBodyFormat,
                                content: prevContent,
                                content_type_override: null,
                              };
                            } else if (opt.id === "form_url_encoded") {
                              nextBody = {
                                type: "form_url_encoded",
                                entries:
                                  req.body.type === "form_url_encoded"
                                    ? req.body.entries
                                    : [],
                              };
                            } else if (opt.id === "multipart_form_data") {
                              nextBody = {
                                type: "multipart_form_data",
                                parts:
                                  req.body.type === "multipart_form_data"
                                    ? req.body.parts
                                    : [],
                              };
                            } else {
                              nextBody =
                                req.body.type === "binary"
                                  ? req.body
                                  : {
                                      type: "binary",
                                      blob_id: "",
                                      filename: null,
                                      content_type: "application/octet-stream",
                                      byte_length: 0,
                                      blake3_hash: "",
                                    };
                            }
                            onDraftChange({ ...req, body: nextBody });
                          }}
                          className={`rounded border px-2 py-1 text-[11px] font-medium ${
                            active
                              ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent-text)]"
                              : "border-[var(--border-subtle)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-subtle)]"
                          }`}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>

                  {req.body.type === "raw" && req.body.format === "json" && (
                    <button
                      type="button"
                      onClick={() => {
                        if (req.body.type !== "raw") return;
                        try {
                          const pretty = JSON.stringify(
                            JSON.parse(req.body.content),
                            null,
                            2,
                          );
                          onDraftChange({
                            ...req,
                            body: { ...req.body, content: pretty },
                          });
                        } catch {
                          onNotify("JSON contains syntax errors or unquoted templates.");
                        }
                      }}
                      className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2 py-1 text-[11px] hover:bg-[var(--bg-subtle)]"
                    >
                      <Sparkles className="h-3 w-3" /> Prettify
                    </button>
                  )}
                </div>

                {req.body.type === "none" && (
                  <div className="py-8 text-center text-[11px] text-[var(--text-muted)]">
                    This request has no body.
                  </div>
                )}

                {req.body.type === "raw" && (
                  <div className="min-h-[220px] flex-1">
                    <CodeMirrorEditor
                      value={req.body.content}
                      language={
                        req.body.format === "json"
                          ? "json"
                          : req.body.format === "xml"
                            ? "xml"
                            : "text"
                      }
                      variables={variables}
                      placeholder={
                        req.body.format === "json"
                          ? '{\n  "token": "{{api_token}}"\n}'
                          : "Enter request body (supports {{variables}})..."
                      }
                      onChange={(content) =>
                        onDraftChange({
                          ...req,
                          body: {
                            type: "raw",
                            format:
                              req.body.type === "raw" ? req.body.format : "raw",
                            content,
                            content_type_override:
                              req.body.type === "raw"
                                ? req.body.content_type_override
                                : null,
                          },
                        })
                      }
                      onVariableClick={(name, x, y) =>
                        setVarPopover({ name, x, y })
                      }
                    />
                  </div>
                )}

                {req.body.type === "form_url_encoded" && (
                  <div className="space-y-2">
                    <button
                      type="button"
                      onClick={() => {
                        if (req.body.type !== "form_url_encoded") return;
                        const next: KeyValueItem[] = [
                          ...req.body.entries,
                          {
                            id: genId(),
                            key: "",
                            value: "",
                            enabled: true,
                            description: null,
                          },
                        ];
                        onDraftChange({
                          ...req,
                          body: { type: "form_url_encoded", entries: next },
                        });
                      }}
                      className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2 py-1 text-xs"
                    >
                      <Plus className="h-3.5 w-3.5" /> Add Field
                    </button>
                    {req.body.entries.map((entry) => (
                      <div key={entry.id} className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={entry.enabled}
                          onChange={(e) => {
                            if (req.body.type !== "form_url_encoded") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "form_url_encoded",
                                entries: req.body.entries.map((x) =>
                                  x.id === entry.id
                                    ? { ...x, enabled: e.target.checked }
                                    : x,
                                ),
                              },
                            });
                          }}
                        />
                        <input
                          value={entry.key}
                          placeholder="field"
                          onChange={(e) => {
                            if (req.body.type !== "form_url_encoded") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "form_url_encoded",
                                entries: req.body.entries.map((x) =>
                                  x.id === entry.id
                                    ? { ...x, key: e.target.value }
                                    : x,
                                ),
                              },
                            });
                          }}
                          className="font-mono-tabular w-40 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1"
                        />
                        <input
                          value={entry.value}
                          placeholder="value"
                          onChange={(e) => {
                            if (req.body.type !== "form_url_encoded") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "form_url_encoded",
                                entries: req.body.entries.map((x) =>
                                  x.id === entry.id
                                    ? { ...x, value: e.target.value }
                                    : x,
                                ),
                              },
                            });
                          }}
                          className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1"
                        />
                        <button
                          type="button"
                          onClick={() => {
                            if (req.body.type !== "form_url_encoded") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "form_url_encoded",
                                entries: req.body.entries.filter(
                                  (x) => x.id !== entry.id,
                                ),
                              },
                            });
                          }}
                          className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--danger)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                {req.body.type === "multipart_form_data" && (
                  <div className="space-y-2">
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          if (req.body.type !== "multipart_form_data") return;
                          const part: MultipartPartDto = {
                            id: genId(),
                            name: "",
                            enabled: true,
                            content_type: null,
                            value: { kind: "text", value: "" },
                          };
                          onDraftChange({
                            ...req,
                            body: {
                              type: "multipart_form_data",
                              parts: [...req.body.parts, part],
                            },
                          });
                        }}
                        className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2 py-1 text-xs"
                      >
                        <Plus className="h-3.5 w-3.5" /> Add Text Field
                      </button>
                      <label className="flex cursor-pointer items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2 py-1 text-xs hover:bg-[var(--bg-hover)]">
                        <FileUp className="h-3.5 w-3.5" /> Add File Part
                        <input
                          type="file"
                          className="hidden"
                          onChange={async (e) => {
                            const file = e.target.files?.[0];
                            if (
                              !file ||
                              !isTauriRuntime() ||
                              req.body.type !== "multipart_form_data"
                            )
                              return;
                            const buf = await file.arrayBuffer();
                            const info = await api.uploadBinaryBlob(
                              Array.from(new Uint8Array(buf)),
                              file.type || "application/octet-stream",
                              file.name,
                            );
                            const part: MultipartPartDto = {
                              id: genId(),
                              name: "file",
                              enabled: true,
                              content_type:
                                info.mime_type ?? "application/octet-stream",
                              value: {
                                kind: "binary",
                                blob_id: info.blob_id,
                                filename: file.name,
                                byte_length: info.total_size,
                                blake3_hash: info.blake3_hash,
                              },
                            };
                            onDraftChange({
                              ...req,
                              body: {
                                type: "multipart_form_data",
                                parts: [...req.body.parts, part],
                              },
                            });
                          }}
                        />
                      </label>
                    </div>

                    {req.body.parts.map((part) => (
                      <div key={part.id} className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={part.enabled}
                          onChange={(e) => {
                            if (req.body.type !== "multipart_form_data") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "multipart_form_data",
                                parts: req.body.parts.map((p) =>
                                  p.id === part.id
                                    ? { ...p, enabled: e.target.checked }
                                    : p,
                                ),
                              },
                            });
                          }}
                        />
                        <input
                          value={part.name}
                          placeholder="name"
                          onChange={(e) => {
                            if (req.body.type !== "multipart_form_data") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "multipart_form_data",
                                parts: req.body.parts.map((p) =>
                                  p.id === part.id
                                    ? { ...p, name: e.target.value }
                                    : p,
                                ),
                              },
                            });
                          }}
                          className="font-mono-tabular w-36 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1"
                        />
                        {part.value.kind === "text" ? (
                          <input
                            value={part.value.value}
                            placeholder="text value"
                            onChange={(e) => {
                              if (req.body.type !== "multipart_form_data")
                                return;
                              onDraftChange({
                                ...req,
                                body: {
                                  type: "multipart_form_data",
                                  parts: req.body.parts.map((p) =>
                                    p.id === part.id
                                      ? {
                                          ...p,
                                          value: {
                                            kind: "text",
                                            value: e.target.value,
                                          },
                                        }
                                      : p,
                                  ),
                                },
                              });
                            }}
                            className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1"
                          />
                        ) : (
                          <span className="font-mono-tabular flex-1 truncate rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-[11px]">
                            FILE: {part.value.filename} (
                            {formatBytes(part.value.byte_length)})
                          </span>
                        )}
                        <button
                          type="button"
                          onClick={() => {
                            if (req.body.type !== "multipart_form_data") return;
                            onDraftChange({
                              ...req,
                              body: {
                                type: "multipart_form_data",
                                parts: req.body.parts.filter(
                                  (p) => p.id !== part.id,
                                ),
                              },
                            });
                          }}
                          className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--danger)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                {req.body.type === "binary" && (
                  <div
                    onDragOver={(e) => {
                      e.preventDefault();
                      setDragOverBinary(true);
                    }}
                    onDragLeave={() => setDragOverBinary(false)}
                    onDrop={(e) => {
                      e.preventDefault();
                      setDragOverBinary(false);
                      const file = e.dataTransfer.files?.[0];
                      if (file) handleBinaryFileUpload(file);
                    }}
                    onPaste={(e) => {
                      const file = e.clipboardData.files?.[0];
                      if (file) {
                        e.preventDefault();
                        handleBinaryFileUpload(file);
                      }
                    }}
                    className="space-y-3"
                  >
                    <div
                      className={`flex flex-wrap items-center justify-between gap-2 rounded border border-dashed p-3 ${
                        dragOverBinary
                          ? "border-[var(--accent)] bg-[var(--accent-soft)]"
                          : "border-[var(--border-strong)] bg-[var(--bg-canvas)]"
                      }`}
                    >
                      <div className="text-[11px]">
                        <div className="font-medium text-[var(--text-primary)]">
                          {req.body.blob_id
                            ? `${req.body.filename ?? "binary.bin"} (${formatBytes(req.body.byte_length)})`
                            : "Drop a binary file here, paste from clipboard, or browse"}
                        </div>
                        <div className="text-[var(--text-muted)]">
                          Stored directly inside SQLite chunked BLOBs (no external files).
                        </div>
                      </div>
                      <div className="flex items-center gap-2">
                        <input
                          ref={binaryInputRef}
                          type="file"
                          className="hidden"
                          onChange={(e) => {
                            const f = e.target.files?.[0];
                            if (f) handleBinaryFileUpload(f);
                          }}
                        />
                        <button
                          type="button"
                          onClick={() => binaryInputRef.current?.click()}
                          className="flex items-center gap-1 rounded bg-[var(--accent)] px-2.5 py-1 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
                        >
                          <FileUp className="h-3.5 w-3.5" /> Select File
                        </button>
                      </div>
                    </div>

                    {req.body.blob_id && (
                      <HexEditor
                        blobId={req.body.blob_id}
                        totalSize={req.body.byte_length}
                        onPatched={(updated) => {
                          if (req.body.type !== "binary") return;
                          onDraftChange({
                            ...req,
                            body: {
                              ...req.body,
                              blob_id: updated.blob_id,
                              byte_length: updated.total_size,
                              blake3_hash: updated.blake3_hash,
                            },
                          });
                          onNotify("Patched binary BLOB byte in SQLite.");
                        }}
                      />
                    )}
                  </div>
                )}
              </div>
            )}

            {/* SETTINGS TAB */}
            {subTab === "settings" && (
              <div className="max-w-lg space-y-4 p-3 text-xs">
                <div className="grid grid-cols-2 gap-3">
                  <label className="block">
                    <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                      Timeout Override (ms)
                    </span>
                    <input
                      type="number"
                      min={100}
                      value={req.settings.timeout_ms ?? ""}
                      placeholder="Inherit (30000)"
                      onChange={(e) =>
                        onDraftChange({
                          ...req,
                          settings: {
                            ...req.settings,
                            timeout_ms: e.target.value
                              ? Number(e.target.value)
                              : null,
                          },
                        })
                      }
                      className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                      Max Redirects
                    </span>
                    <input
                      type="number"
                      min={0}
                      value={req.settings.max_redirects ?? ""}
                      placeholder="10"
                      onChange={(e) =>
                        onDraftChange({
                          ...req,
                          settings: {
                            ...req.settings,
                            max_redirects: e.target.value
                              ? Number(e.target.value)
                              : null,
                          },
                        })
                      }
                      className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
                    />
                  </label>
                </div>

                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={req.settings.encode_url}
                    onChange={(e) =>
                      onDraftChange({
                        ...req,
                        settings: {
                          ...req.settings,
                          encode_url: e.target.checked,
                        },
                      })
                    }
                  />
                  <span>Automatically URL-encode query parameters</span>
                </label>

                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={req.settings.follow_redirects ?? true}
                    onChange={(e) =>
                      onDraftChange({
                        ...req,
                        settings: {
                          ...req.settings,
                          follow_redirects: e.target.checked,
                        },
                      })
                    }
                  />
                  <span>Follow HTTP redirects</span>
                </label>

                <div className="space-y-2 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                  <h4 className="font-semibold">TLS &amp; Proxy Overrides</h4>
                  <label className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={
                        req.settings.tls_override?.verify_certificates ?? true
                      }
                      onChange={(e) =>
                        onDraftChange({
                          ...req,
                          settings: {
                            ...req.settings,
                            tls_override: {
                              verify_certificates: e.target.checked,
                              custom_ca_pem_path:
                                req.settings.tls_override?.custom_ca_pem_path ??
                                null,
                              client_cert_pem_path:
                                req.settings.tls_override
                                  ?.client_cert_pem_path ?? null,
                              client_key_ref:
                                req.settings.tls_override?.client_key_ref ??
                                null,
                            },
                          },
                        })
                      }
                    />
                    <span>Verify TLS certificates</span>
                  </label>

                  {req.settings.tls_override &&
                    !req.settings.tls_override.verify_certificates && (
                      <div className="flex items-center gap-1.5 rounded bg-amber-500/15 p-2 text-[11px] text-amber-700 dark:text-amber-300">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                        TLS verification disabled for this request (dev only).
                      </div>
                    )}

                  <label className="block pt-1">
                    <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                      Proxy Mode
                    </span>
                    <select
                      value={req.settings.proxy_override?.mode ?? "system"}
                      onChange={(e) =>
                        onDraftChange({
                          ...req,
                          settings: {
                            ...req.settings,
                            proxy_override: {
                              mode: e.target.value as
                                | "system"
                                | "direct"
                                | "custom",
                              url: req.settings.proxy_override?.url ?? null,
                              auth_ref:
                                req.settings.proxy_override?.auth_ref ?? null,
                              no_proxy:
                                req.settings.proxy_override?.no_proxy ?? [],
                            },
                          },
                        })
                      }
                      className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1"
                    >
                      <option value="system">System Proxy</option>
                      <option value="direct">Direct (No Proxy)</option>
                      <option value="custom">Custom Proxy URL</option>
                    </select>
                  </label>

                  {req.settings.proxy_override?.mode === "custom" && (
                    <input
                      value={req.settings.proxy_override.url ?? ""}
                      placeholder="http://127.0.0.1:8080"
                      onChange={(e) =>
                        onDraftChange({
                          ...req,
                          settings: {
                            ...req.settings,
                            proxy_override: {
                              ...req.settings.proxy_override!,
                              url: e.target.value || null,
                            },
                          },
                        })
                      }
                      className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                    />
                  )}
                </div>
              </div>
            )}
          </div>
        </div>

        {/* RIGHT: LIVE RESPONSE PREVIEW PANE */}
        <div className="flex min-h-0 flex-col overflow-hidden bg-[var(--bg-surface)]">
          <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs">
            <div className="flex items-center gap-2">
              <span className="font-semibold text-[var(--text-primary)]">
                Response
              </span>
              {executionOutput && (
                <>
                  <span
                    className={`font-mono-tabular rounded px-1.5 py-0.5 text-[11px] font-bold ${statusBadgeColor(
                      executionOutput.response.status_code,
                    )}`}
                  >
                    {executionOutput.response.status_code}{" "}
                    {executionOutput.response.status_text}
                  </span>
                  <span
                    title="Total client-observed round-trip time (includes network & download — not solely server processing time)"
                    className="font-mono-tabular text-[11px] text-[var(--text-secondary)]"
                  >
                    {executionOutput.response.timing.total_ms} ms
                    {executionOutput.response.timing.ttfb_ms !== null
                      ? ` (TTFB ${executionOutput.response.timing.ttfb_ms} ms)`
                      : ""}
                  </span>
                  <span className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                    {formatBytes(executionOutput.response.body_size)}
                  </span>
                </>
              )}
            </div>

            {executionOutput && (
              <div className="flex items-center gap-1">
                {(["body", "headers", "raw"] as const).map((t) => (
                  <button
                    key={t}
                    type="button"
                    onClick={() => setRespTab(t)}
                    className={`rounded px-2 py-0.5 text-[11px] capitalize ${
                      respTab === t
                        ? "bg-[var(--bg-surface)] font-medium text-[var(--text-primary)] shadow-xs"
                        : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
                    }`}
                  >
                    {t === "headers"
                      ? `Headers (${executionOutput.response.headers.length})`
                      : t}
                  </button>
                ))}
              </div>
            )}
          </div>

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
            ) : !executionOutput ? (
              <div className="flex flex-1 flex-col items-center justify-center text-center text-[var(--text-muted)]">
                <p>
                  Press <strong>Send</strong> (<kbd>{shortcuts.send_request}</kbd>)
                  to execute this request.
                </p>
                <p className="mt-1 text-[11px]">
                  Responses stream directly into local SQLite BLOBs and appear
                  in Response History below.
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

                {respTab === "body" && (
                  <div className="min-h-0 flex-1 overflow-hidden">
                    {executionOutput.preview_text !== null ? (
                      <div className="flex h-full flex-col gap-1">
                        {executionOutput.preview_truncated && (
                          <div className="rounded bg-amber-500/10 px-2 py-1 text-[11px] text-amber-600">
                            Preview truncated to first 512 KiB (full{" "}
                            {formatBytes(executionOutput.response.body_size)}{" "}
                            stored safely in SQLite BLOB).
                          </div>
                        )}
                        <div className="min-h-0 flex-1">
                          <CodeMirrorEditor
                            readOnly
                            value={formattedPreview}
                            language={detectResponseLanguage(
                              executionOutput.response.content_type,
                            )}
                          />
                        </div>
                      </div>
                    ) : executionOutput.response.body_blob_id ? (
                      <HexEditor
                        readOnly
                        blobId={executionOutput.response.body_blob_id}
                        totalSize={executionOutput.response.body_size}
                      />
                    ) : (
                      <div className="py-8 text-center text-[var(--text-muted)]">
                        Empty response body (0 bytes).
                      </div>
                    )}
                  </div>
                )}

                {respTab === "headers" && (
                  <div className="min-h-0 flex-1 overflow-y-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)]">
                    <table className="w-full text-left font-mono-tabular text-[11px]">
                      <tbody>
                        {executionOutput.response.headers.map(([k, v], idx) => (
                          <tr
                            key={`${k}-${idx}`}
                            className="border-b border-[var(--border-subtle)] last:border-b-0"
                          >
                            <td className="w-48 px-2.5 py-1.5 font-semibold text-[var(--text-secondary)]">
                              {k}
                            </td>
                            <td className="break-all px-2.5 py-1.5">{v}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}

                {respTab === "raw" && (
                  <pre className="min-h-0 flex-1 overflow-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-2.5 font-mono-tabular text-[11px] whitespace-pre-wrap">
                    {executionOutput.response.raw_headers ?? ""}
                  </pre>
                )}
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Inline {{variable}} Editor Popover */}
      {varPopover && (
        <VariablePopover
          variableName={varPopover.name}
          existing={varMap.get(varPopover.name)}
          projectId={req.project_id}
          collectionId={req.collection_id}
          anchorX={varPopover.x}
          anchorY={varPopover.y}
          onUpdated={() => {
            loadVariables();
            onNotify(`Updated variable "{{${varPopover.name}}}".`);
          }}
          onClose={() => setVarPopover(null)}
        />
      )}
    </div>
  );
}
