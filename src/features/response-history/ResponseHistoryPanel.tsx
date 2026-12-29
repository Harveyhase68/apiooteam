import { useRef } from "react";
import {
  Cloud,
  CloudOff,
  Download,
  History,
  PanelBottomClose,
  PanelBottomOpen,
  Star,
  Trash2,
  Upload,
} from "lucide-react";
import type { ResponseRecordDto } from "../../ipc/types";
import { formatBytes } from "../response-viewer/formatters";

interface ResponseHistoryPanelProps {
  requestId: string | null;
  activeResponseId: string | null;
  items: ResponseRecordDto[];
  hasMore: boolean;
  loadingMore: boolean;
  collapsed: boolean;
  height: number;
  onToggleCollapsed: () => void;
  onOpenResponse: (responseId: string) => void;
  onLoadMore: () => void;
  onToggleSync: (response: ResponseRecordDto) => void;
  onExportResponse: (response: ResponseRecordDto) => void;
  onImportResponseJson: (rawJson: string) => void;
  onDeleteResponse: (responseId: string) => void;
}

export function ResponseHistoryPanel({
  requestId,
  activeResponseId,
  items,
  hasMore,
  loadingMore,
  collapsed,
  height,
  onToggleCollapsed,
  onOpenResponse,
  onLoadMore,
  onToggleSync,
  onExportResponse,
  onImportResponseJson,
  onDeleteResponse,
}: ResponseHistoryPanelProps) {
  const importInputRef = useRef<HTMLInputElement | null>(null);

  const handleScroll = (e: React.UIEvent<HTMLDivElement>) => {
    if (!hasMore || loadingMore) return;
    const el = e.currentTarget;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 36) {
      onLoadMore();
    }
  };

  return (
    <section
      aria-label="Response history"
      style={{ height: collapsed ? 32 : height }}
      className="flex shrink-0 flex-col border-t border-[var(--border-subtle)] bg-[var(--bg-surface)]"
    >
      <div className="flex h-8 shrink-0 items-center justify-between border-b border-[var(--border-subtle)] px-3 text-xs">
        <div className="flex items-center gap-2">
          <span className="flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
            <History className="h-3.5 w-3.5" />
            Response History ({items.length}
            {hasMore ? "+" : ""})
          </span>
          {requestId && (
            <>
              <input
                ref={importInputRef}
                type="file"
                accept=".json,application/json"
                className="hidden"
                onChange={async (e) => {
                  const file = e.target.files?.[0];
                  e.target.value = "";
                  if (!file) return;
                  const text = await file.text();
                  onImportResponseJson(text);
                }}
              />
              <button
                type="button"
                onClick={() => importInputRef.current?.click()}
                title="Import an exported ApiOTeam response JSON into this request's history"
                className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-1.5 py-0.5 text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              >
                <Upload className="h-3 w-3" /> Import
              </button>
            </>
          )}
        </div>

        <button
          type="button"
          onClick={onToggleCollapsed}
          title={collapsed ? "Expand history" : "Collapse history"}
          className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
        >
          {collapsed ? (
            <PanelBottomOpen className="h-3.5 w-3.5" />
          ) : (
            <PanelBottomClose className="h-3.5 w-3.5" />
          )}
        </button>
      </div>

      {!collapsed && (
        <div
          onScroll={handleScroll}
          className="min-h-0 flex-1 overflow-y-auto px-3 py-1.5 text-xs"
        >
          {!requestId ? (
            <div className="flex h-full items-center justify-center text-[var(--text-muted)]">
              Open a request to view its local response history.
            </div>
          ) : items.length === 0 ? (
            <div className="flex h-full items-center justify-center text-[var(--text-muted)]">
              No responses recorded for this request yet.
            </div>
          ) : (
            <div className="space-y-1">
              {items.map((item) => {
                const isSelected = item.id === activeResponseId;
                return (
                  <div
                    key={item.id}
                    onClick={() => onOpenResponse(item.id)}
                    className={`group flex cursor-pointer items-center justify-between gap-2 rounded border px-2 py-1 transition-colors ${
                      isSelected
                        ? "border-[var(--accent)] bg-[var(--accent-soft)]"
                        : "border-transparent hover:border-[var(--border-subtle)] hover:bg-[var(--bg-subtle)]"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2 font-mono-tabular">
                      <span
                        className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-bold ${
                          item.status_code >= 200 && item.status_code < 300
                            ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300"
                            : item.status_code >= 400
                              ? "bg-rose-500/15 text-rose-700 dark:text-rose-300"
                              : "bg-sky-500/15 text-sky-700 dark:text-sky-300"
                        }`}
                      >
                        {item.status_code} {item.status_text}
                      </span>
                      <span className="shrink-0">{item.timing.total_ms} ms</span>
                      <span className="shrink-0 text-[var(--text-muted)]">
                        {formatBytes(item.body_size)}
                      </span>
                      {item.is_saved_example && (
                        <span className="flex shrink-0 items-center gap-0.5 rounded bg-amber-500/15 px-1.5 py-0.5 font-sans text-[10px] font-medium text-amber-700 dark:text-amber-300">
                          <Star className="h-2.5 w-2.5 fill-current" />
                          {item.example_name ?? "Example"}
                        </span>
                      )}
                      {item.content_type && (
                        <span className="truncate text-[11px] text-[var(--text-muted)]">
                          {item.content_type.split(";")[0]}
                        </span>
                      )}
                    </div>

                    <div className="flex shrink-0 items-center gap-1">
                      <span className="font-mono-tabular mr-1 text-[11px] text-[var(--text-muted)]">
                        {new Date(item.received_at).toLocaleTimeString()}
                      </span>

                      <button
                        type="button"
                        title={
                          item.sync_enabled
                            ? "Included in project sync (click to keep local only)"
                            : "Local runtime history only (click to include in project sync)"
                        }
                        onClick={(e) => {
                          e.stopPropagation();
                          onToggleSync(item);
                        }}
                        className={`rounded p-1 ${
                          item.sync_enabled
                            ? "text-[var(--accent)] hover:bg-[var(--bg-hover)]"
                            : "text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-hover)] group-hover:opacity-100"
                        }`}
                      >
                        {item.sync_enabled ? (
                          <Cloud className="h-3.5 w-3.5" />
                        ) : (
                          <CloudOff className="h-3.5 w-3.5" />
                        )}
                      </button>

                      <button
                        type="button"
                        title="Export response JSON"
                        onClick={(e) => {
                          e.stopPropagation();
                          onExportResponse(item);
                        }}
                        className="rounded p-1 text-[var(--text-muted)] opacity-0 hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] group-hover:opacity-100"
                      >
                        <Download className="h-3.5 w-3.5" />
                      </button>

                      <button
                        type="button"
                        title="Delete response"
                        onClick={(e) => {
                          e.stopPropagation();
                          onDeleteResponse(item.id);
                        }}
                        className="rounded p-1 text-[var(--text-muted)] opacity-0 hover:bg-rose-500/10 hover:text-[var(--danger)] group-hover:opacity-100"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                );
              })}

              {hasMore && (
                <button
                  type="button"
                  disabled={loadingMore}
                  onClick={onLoadMore}
                  className="mt-1 w-full rounded border border-[var(--border-subtle)] py-1 text-center text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] disabled:opacity-40"
                >
                  {loadingMore ? "Loading older responses..." : "Load older responses..."}
                </button>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
