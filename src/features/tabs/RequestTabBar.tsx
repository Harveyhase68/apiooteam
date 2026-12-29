import { useState } from "react";
import { X } from "lucide-react";
import { methodColor, SaveStateDot } from "../../components/SaveStateDot";
import type { OpenTab } from "../../stores/useUiStore";

interface RequestTabBarProps {
  tabs: OpenTab[];
  activeRequestId: string | null;
  onSelectTab: (requestId: string) => void;
  onRequestCloseTab: (requestId: string) => void;
  onCloseOtherTabs: (keepRequestId: string) => void;
  onCloseAllTabs: () => void;
  onReorderTabs: (fromIndex: number, toIndex: number) => void;
}

export function RequestTabBar({
  tabs,
  activeRequestId,
  onSelectTab,
  onRequestCloseTab,
  onCloseOtherTabs,
  onCloseAllTabs,
  onReorderTabs,
}: RequestTabBarProps) {
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    requestId: string;
  } | null>(null);

  return (
    <div
      role="tablist"
      aria-label="Open requests"
      className="relative flex h-9 shrink-0 items-end gap-0.5 overflow-x-auto border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 pt-1"
    >
      {tabs.length === 0 ? (
        <span className="self-center px-2 pb-1 text-xs text-[var(--text-muted)]">
          No open requests — select one from the project tree
        </span>
      ) : (
        tabs.map((tab, index) => {
          const isActive = tab.requestId === activeRequestId;
          return (
            <div
              key={tab.requestId}
              role="tab"
              draggable
              aria-selected={isActive}
              title={`${tab.projectName} / ${tab.collectionName} / ${tab.title}`}
              onClick={() => onSelectTab(tab.requestId)}
              onAuxClick={(e) => {
                if (e.button === 1) {
                  e.preventDefault();
                  onRequestCloseTab(tab.requestId);
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                setContextMenu({
                  x: e.clientX,
                  y: e.clientY,
                  requestId: tab.requestId,
                });
              }}
              onDragStart={() => setDragIndex(index)}
              onDragOver={(e) => {
                e.preventDefault();
              }}
              onDrop={(e) => {
                e.preventDefault();
                if (dragIndex !== null && dragIndex !== index) {
                  onReorderTabs(dragIndex, index);
                }
                setDragIndex(null);
              }}
              onDragEnd={() => setDragIndex(null)}
              className={`group flex h-8 cursor-pointer items-center gap-1.5 rounded-t border px-2.5 text-xs transition-colors ${
                isActive
                  ? "border-[var(--border-subtle)] border-b-[var(--bg-surface)] bg-[var(--bg-surface)] font-medium text-[var(--text-primary)]"
                  : "border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
              }`}
            >
              <span
                className={`font-mono-tabular text-[10px] font-bold ${methodColor(
                  tab.method,
                )}`}
              >
                {tab.method}
              </span>
              <span className="max-w-40 truncate">{tab.title}</span>
              <SaveStateDot state={tab.saveState} />
              <button
                type="button"
                aria-label={`Close ${tab.title}`}
                onClick={(e) => {
                  e.stopPropagation();
                  onRequestCloseTab(tab.requestId);
                }}
                className="rounded p-0.5 opacity-60 hover:bg-[var(--bg-hover)] hover:opacity-100"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          );
        })
      )}

      {contextMenu && (
        <>
          <div
            className="fixed inset-0 z-40"
            onClick={() => setContextMenu(null)}
          />
          <div
            style={{ left: contextMenu.x, top: contextMenu.y }}
            className="fixed z-50 w-40 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 shadow-lg"
          >
            <button
              type="button"
              onClick={() => {
                const id = contextMenu.requestId;
                setContextMenu(null);
                onRequestCloseTab(id);
              }}
              className="block w-full px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
            >
              Close Tab
            </button>
            <button
              type="button"
              onClick={() => {
                const id = contextMenu.requestId;
                setContextMenu(null);
                onCloseOtherTabs(id);
              }}
              className="block w-full px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
            >
              Close Other Tabs
            </button>
            <button
              type="button"
              onClick={() => {
                setContextMenu(null);
                onCloseAllTabs();
              }}
              className="block w-full px-3 py-1.5 text-left text-xs text-[var(--danger)] hover:bg-[var(--bg-subtle)]"
            >
              Close All Tabs
            </button>
          </div>
        </>
      )}
    </div>
  );
}
