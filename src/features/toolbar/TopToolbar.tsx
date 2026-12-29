import { useState } from "react";
import {
  ArrowLeftRight,
  ChevronDown,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Save,
  Settings,
  Sun,
} from "lucide-react";
import type {
  RequestDocument,
  ThemePreference,
  TreeOverview,
} from "../../ipc/types";

interface TopToolbarProps {
  tree: TreeOverview;
  selectedProjectId: string | null;
  selectedCollectionId: string | null;
  selectedRequestId: string | null;
  activeDocument: RequestDocument | null;
  sidebarCollapsed: boolean;
  theme: ThemePreference;
  onToggleSidebar: () => void;
  onSelectProject: (projectId: string) => void;
  onSelectCollection: (projectId: string, collectionId: string) => void;
  onSelectRequest: (requestId: string) => void;
  onNewProject: () => void;
  onNewCollection: () => void;
  onNewRequest: () => void;
  onSave: () => void;
  onSaveAs: () => void;
  onDiscardDraft: () => void;
  onOpenImportExport: () => void;
  openConflictCount?: number;
  onOpenSync: () => void;
  onCycleTheme: () => void;
  onOpenSettings: () => void;
}

export function TopToolbar({
  tree,
  selectedProjectId,
  selectedCollectionId,
  selectedRequestId,
  activeDocument,
  sidebarCollapsed,
  theme,
  onToggleSidebar,
  onSelectProject,
  onSelectCollection,
  onSelectRequest,
  onNewProject,
  onNewCollection,
  onNewRequest,
  onSave,
  onSaveAs,
  onDiscardDraft,
  onOpenImportExport,
  openConflictCount = 0,
  onOpenSync,
  onCycleTheme,
  onOpenSettings,
}: TopToolbarProps) {
  const [saveMenuOpen, setSaveMenuOpen] = useState(false);

  const activeProject = tree.projects.find((p) => p.id === selectedProjectId);
  const activeCollection = activeProject?.collections.find(
    (c) => c.id === selectedCollectionId,
  );

  return (
    <header
      aria-label="Top toolbar"
      className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3"
    >
      {/* Left: Sidebar Toggle, Brand & Quick Context Selectors */}
      <div className="flex min-w-0 items-center gap-1.5">
        <button
          type="button"
          onClick={onToggleSidebar}
          title={sidebarCollapsed ? "Show project tree" : "Hide project tree"}
          className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen className="h-4 w-4" />
          ) : (
            <PanelLeftClose className="h-4 w-4" />
          )}
        </button>

        <span className="flex shrink-0 items-center gap-1.5 font-semibold tracking-tight">
          <span className="inline-block h-2.5 w-2.5 rounded-full bg-[var(--accent)]" />
          ApiOTeam
        </span>

        <span className="mx-1 text-[var(--border-strong)]">/</span>

        {/* Quick Project Selector */}
        <select
          aria-label="Select project"
          value={selectedProjectId ?? ""}
          onChange={(e) => {
            if (e.target.value) onSelectProject(e.target.value);
          }}
          className="max-w-36 truncate rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 text-xs outline-none focus:border-[var(--accent)]"
        >
          <option value="">Project...</option>
          {tree.projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>

        {/* Quick Collection Selector */}
        <select
          aria-label="Select collection"
          disabled={!activeProject}
          value={selectedCollectionId ?? ""}
          onChange={(e) => {
            if (activeProject && e.target.value) {
              onSelectCollection(activeProject.id, e.target.value);
            }
          }}
          className="max-w-36 truncate rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 text-xs outline-none focus:border-[var(--accent)] disabled:opacity-40"
        >
          <option value="">Collection...</option>
          {activeProject?.collections.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
        </select>

        {/* Quick Request Selector */}
        <select
          aria-label="Select request"
          disabled={!activeCollection}
          value={selectedRequestId ?? ""}
          onChange={(e) => {
            if (e.target.value) onSelectRequest(e.target.value);
          }}
          className="max-w-44 truncate rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 text-xs outline-none focus:border-[var(--accent)] disabled:opacity-40"
        >
          <option value="">Request...</option>
          {activeCollection?.requests.map((r) => (
            <option key={r.id} value={r.id}>
              [{r.method}] {r.name}
            </option>
          ))}
        </select>
      </div>

      {/* Right: Create Actions, File/Save Menu, Sync Status, Theme & Settings */}
      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          onClick={onNewProject}
          className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)]"
        >
          <Plus className="h-3.5 w-3.5" /> Project
        </button>
        <button
          type="button"
          disabled={!selectedProjectId}
          onClick={onNewCollection}
          className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
        >
          <Plus className="h-3.5 w-3.5" /> Collection
        </button>
        <button
          type="button"
          disabled={!selectedCollectionId}
          onClick={onNewRequest}
          className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
        >
          <Plus className="h-3.5 w-3.5" /> Request
        </button>

        {/* Save / Save As Dropdown */}
        <div className="relative">
          <div className="flex items-center">
            <button
              type="button"
              onClick={onSave}
              title="Save locally to SQLite (Ctrl+S)"
              className="flex items-center gap-1 rounded-l border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)]"
            >
              <Save className="h-3.5 w-3.5" /> Save
            </button>
            <button
              type="button"
              aria-label="Save options"
              onClick={() => setSaveMenuOpen((v) => !v)}
              className="rounded-r border border-l-0 border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-1 py-1 hover:bg-[var(--bg-hover)]"
            >
              <ChevronDown className="h-3.5 w-3.5" />
            </button>
          </div>
          {saveMenuOpen && (
            <>
              <div
                className="fixed inset-0 z-30"
                onClick={() => setSaveMenuOpen(false)}
              />
              <div className="absolute right-0 top-8 z-40 w-48 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 shadow-lg">
                <button
                  type="button"
                  onClick={() => {
                    setSaveMenuOpen(false);
                    onSave();
                  }}
                  className="flex w-full items-center justify-between px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <span>Save (SQLite)</span>
                  <kbd className="text-[10px] text-[var(--text-muted)]">
                    Ctrl+S
                  </kbd>
                </button>
                <button
                  type="button"
                  disabled={!activeDocument}
                  onClick={() => {
                    setSaveMenuOpen(false);
                    onSaveAs();
                  }}
                  className="flex w-full items-center justify-between px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)] disabled:opacity-40"
                >
                  <span>Save As...</span>
                  <kbd className="text-[10px] text-[var(--text-muted)]">
                    Ctrl+Shift+S
                  </kbd>
                </button>
                <div className="my-1 border-t border-[var(--border-subtle)]" />
                <button
                  type="button"
                  disabled={!activeDocument?.has_draft}
                  onClick={() => {
                    setSaveMenuOpen(false);
                    onDiscardDraft();
                  }}
                  className="flex w-full items-center justify-between px-3 py-1.5 text-left text-xs text-[var(--danger)] hover:bg-[var(--bg-subtle)] disabled:opacity-40"
                >
                  <span>Discard Uncommitted Draft</span>
                </button>
              </div>
            </>
          )}
        </div>

        <div className="mx-0.5 h-4 w-px bg-[var(--border-subtle)]" />

        <button
          type="button"
          onClick={onOpenImportExport}
          title="Import or Export portable JSON repositories, collections, and requests"
          aria-label="Import and Export"
          className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)]"
        >
          <ArrowLeftRight className="h-3.5 w-3.5" /> Import / Export
        </button>

        <button
          type="button"
          onClick={onOpenSync}
          aria-label="Synchronization Center"
          title="Synchronization, Storage Providers, Backups & Conflict Resolution (explicit user-triggered sync)"
          className={`flex items-center gap-1.5 rounded border px-2 py-1 text-xs font-medium ${
            openConflictCount > 0
              ? "border-rose-500/50 bg-rose-500/10 text-rose-700 hover:bg-rose-500/20 dark:text-rose-300"
              : "border-[var(--border-subtle)] bg-[var(--bg-subtle)] text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          }`}
        >
          <RefreshCw className="h-3 w-3" />
          {openConflictCount > 0
            ? `Sync (${openConflictCount} conflict${openConflictCount === 1 ? "" : "s"})`
            : "Sync"}
        </button>

        <button
          type="button"
          onClick={onCycleTheme}
          title={`Theme: ${theme}`}
          aria-label="Toggle theme"
          className="rounded p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
        >
          {theme === "dark" ? (
            <Moon className="h-4 w-4" />
          ) : (
            <Sun className="h-4 w-4" />
          )}
        </button>

        <button
          type="button"
          onClick={onOpenSettings}
          title="Application Settings"
          aria-label="Settings"
          className="rounded p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
        >
          <Settings className="h-4 w-4" />
        </button>
      </div>
    </header>
  );
}
