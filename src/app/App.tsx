import { useEffect, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Database,
  Folder,
  FolderOpen,
  History,
  Moon,
  PanelBottomClose,
  PanelBottomOpen,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Save,
  Settings,
  Sun,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../ipc/commands";
import type { EntitySaveState, ThemePreference } from "../ipc/types";
import { useUiStore } from "../stores/useUiStore";

const METHOD_COLORS: Record<string, string> = {
  GET: "text-teal-600 dark:text-teal-400",
  POST: "text-indigo-600 dark:text-indigo-400",
  PUT: "text-amber-600 dark:text-amber-400",
  PATCH: "text-violet-600 dark:text-violet-400",
  DELETE: "text-rose-600 dark:text-rose-400",
};

function methodColor(method: string): string {
  return METHOD_COLORS[method.toUpperCase()] ?? "text-[var(--text-secondary)]";
}

function SaveStateDot({ state }: { state: EntitySaveState }) {
  if (state === "clean") return null;
  if (state === "draft") {
    return (
      <span
        title="Uncommitted local draft (press Ctrl+S to save)"
        className="inline-block h-2 w-2 rounded-full bg-amber-500"
      />
    );
  }
  if (state === "new") {
    return (
      <span
        title="New uncommitted item"
        className="inline-block h-2 w-2 rounded-full bg-teal-500"
      />
    );
  }
  if (state === "pending_sync") {
    return (
      <span
        title="Saved locally, pending manual sync"
        className="inline-block h-2 w-2 rounded-full bg-indigo-500"
      />
    );
  }
  return (
    <span
      title="Unresolved synchronization conflict"
      className="inline-block h-2 w-2 rounded-full bg-rose-500"
    />
  );
}

export function App() {
  const {
    appInfo,
    tree,
    theme,
    sidebarCollapsed,
    historyCollapsed,
    expandedProjects,
    expandedCollections,
    selectedProjectId,
    selectedCollectionId,
    selectedRequestId,
    openTabs,
    activeDocument,
    statusMessage,
    setAppInfo,
    setTree,
    setTheme,
    toggleSidebar,
    toggleHistory,
    toggleProjectExpanded,
    toggleCollectionExpanded,
    selectProject,
    selectCollection,
    openRequestTab,
    setActiveDocument,
    closeTab,
    setStatusMessage,
  } = useUiStore();

  const [creatingKind, setCreatingKind] = useState<
    "project" | "collection" | "request" | null
  >(null);
  const [newItemName, setNewItemName] = useState("");

  // Apply light/dark/system theme class on document root
  useEffect(() => {
    const root = document.documentElement;
    const apply = (pref: ThemePreference) => {
      const dark =
        pref === "dark" ||
        (pref === "system" &&
          typeof window.matchMedia === "function" &&
          window.matchMedia("(prefers-color-scheme: dark)").matches);
      root.classList.toggle("dark", dark);
    };
    apply(theme);
  }, [theme]);

  // Initial load from Rust/SQLite backend when running inside Tauri
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    Promise.all([api.getAppInfo(), api.getTreeOverview()])
      .then(([info, overview]) => {
        if (!active) return;
        setAppInfo(info);
        setTree(overview);
      })
      .catch((err) => {
        if (active) setStatusMessage(`Backend load error: ${String(err)}`);
      });
    return () => {
      active = false;
    };
  }, [setAppInfo, setStatusMessage, setTree]);

  // Global CTRL+S explicit save handler (never auto-syncs remote repos)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (!isTauriRuntime()) return;
        if (activeDocument) {
          api
            .commitRequest(activeDocument.request)
            .then(async (committed) => {
              const refreshed = await api.getRequestDocument(committed.id);
              openRequestTab(refreshed);
              setTree(await api.getTreeOverview());
              setStatusMessage(
                `Saved "${committed.name}" (rev ${committed.revision}) to SQLite.`,
              );
            })
            .catch((err) => setStatusMessage(`Save failed: ${String(err)}`));
        } else {
          api
            .checkpointDatabase()
            .then(() => setStatusMessage("SQLite database checkpoint flushed."))
            .catch((err) => setStatusMessage(`Checkpoint failed: ${String(err)}`));
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeDocument, openRequestTab, setStatusMessage, setTree]);

  const handleCycleTheme = async () => {
    const next: ThemePreference =
      theme === "light" ? "dark" : theme === "dark" ? "system" : "light";
    setTheme(next);
    if (isTauriRuntime()) {
      await api.setThemePreference(next).catch(() => {});
    }
  };

  const handleOpenRequest = async (requestId: string) => {
    if (!isTauriRuntime()) return;
    try {
      const doc = await api.getRequestDocument(requestId);
      openRequestTab(doc);
    } catch (err) {
      setStatusMessage(`Failed to open request: ${String(err)}`);
    }
  };

  const handleCreateSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newItemName.trim();
    if (!trimmed || !creatingKind || !isTauriRuntime()) return;
    try {
      if (creatingKind === "project") {
        const proj = await api.createProject(trimmed);
        selectProject(proj.id);
      } else if (creatingKind === "collection" && selectedProjectId) {
        const col = await api.createCollection(selectedProjectId, trimmed);
        selectCollection(selectedProjectId, col.id);
      } else if (creatingKind === "request" && selectedCollectionId) {
        const req = await api.createRequest(selectedCollectionId, trimmed, "GET", "");
        const doc = await api.getRequestDocument(req.id);
        openRequestTab(doc);
      }
      setTree(await api.getTreeOverview());
      setNewItemName("");
      setCreatingKind(null);
    } catch (err) {
      setStatusMessage(`Create failed: ${String(err)}`);
    }
  };

  const handleDraftUrlChange = (url: string) => {
    if (!activeDocument) return;
    const updated = {
      ...activeDocument,
      has_draft: true,
      save_state: "draft" as const,
      request: { ...activeDocument.request, url },
    };
    setActiveDocument(updated);
    if (isTauriRuntime()) {
      api.saveRequestDraft(updated.request).catch(() => {});
    }
  };

  const activeProject = tree.projects.find((p) => p.id === selectedProjectId);
  const activeCollection = activeProject?.collections.find(
    (c) => c.id === selectedCollectionId,
  );

  return (
    <div className="flex h-screen w-screen flex-col bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* TOP TOOLBAR */}
      <header
        aria-label="Top toolbar"
        className="flex h-10 shrink-0 items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3"
      >
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={toggleSidebar}
            title={sidebarCollapsed ? "Show project tree" : "Hide project tree"}
            className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
          >
            {sidebarCollapsed ? (
              <PanelLeftOpen className="h-4 w-4" />
            ) : (
              <PanelLeftClose className="h-4 w-4" />
            )}
          </button>

          <span className="flex items-center gap-1.5 font-semibold tracking-tight">
            <span className="inline-block h-2.5 w-2.5 rounded-full bg-[var(--accent)]" />
            ApiOTeam
          </span>

          <span className="mx-1 text-[var(--border-strong)]">/</span>

          <nav
            aria-label="Active context"
            className="flex items-center gap-1 text-xs text-[var(--text-secondary)]"
          >
            <span>{activeProject?.name ?? "No Project"}</span>
            {activeCollection && (
              <>
                <span className="text-[var(--text-muted)]">/</span>
                <span>{activeCollection.name}</span>
              </>
            )}
            {activeDocument && (
              <>
                <span className="text-[var(--text-muted)]">/</span>
                <span className="font-medium text-[var(--text-primary)]">
                  {activeDocument.request.name}
                </span>
              </>
            )}
          </nav>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setCreatingKind("project")}
            className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)]"
          >
            <Plus className="h-3.5 w-3.5" /> Project
          </button>
          <button
            type="button"
            disabled={!selectedProjectId}
            onClick={() => setCreatingKind("collection")}
            className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
          >
            <Plus className="h-3.5 w-3.5" /> Collection
          </button>
          <button
            type="button"
            disabled={!selectedCollectionId}
            onClick={() => setCreatingKind("request")}
            className="flex items-center gap-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2 py-1 text-xs font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
          >
            <Plus className="h-3.5 w-3.5" /> Request
          </button>

          <div className="mx-1 h-4 w-px bg-[var(--border-subtle)]" />

          <span
            title="Synchronization is always manual and user-triggered (Phase 6)"
            className="flex items-center gap-1.5 rounded border border-[var(--border-subtle)] px-2 py-1 text-xs text-[var(--text-secondary)]"
          >
            <RefreshCw className="h-3 w-3" />
            Local Only
          </span>

          <button
            type="button"
            onClick={handleCycleTheme}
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
            title="Application Settings"
            aria-label="Settings"
            className="rounded p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
          >
            <Settings className="h-4 w-4" />
          </button>
        </div>
      </header>

      {/* INLINE CREATE BAR (Phase 1 Foundation) */}
      {creatingKind && (
        <form
          onSubmit={handleCreateSubmit}
          className="flex items-center gap-2 border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs"
        >
          <span className="font-medium capitalize">New {creatingKind}:</span>
          <input
            autoFocus
            value={newItemName}
            onChange={(e) => setNewItemName(e.target.value)}
            placeholder={`Enter ${creatingKind} name...`}
            className="w-64 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-xs outline-none focus:border-[var(--accent)]"
          />
          <button
            type="submit"
            className="rounded bg-[var(--accent)] px-2.5 py-1 font-medium text-white hover:bg-[var(--accent-hover)]"
          >
            Create
          </button>
          <button
            type="button"
            onClick={() => {
              setCreatingKind(null);
              setNewItemName("");
            }}
            className="rounded px-2 py-1 text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
          >
            Cancel
          </button>
        </form>
      )}

      {/* BODY: SIDEBAR + MAIN WORKSPACE */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* A. LEFT SIDEBAR — PROJECT TREE */}
        {!sidebarCollapsed && (
          <aside
            aria-label="Project tree"
            className="flex w-64 shrink-0 flex-col border-r border-[var(--border-subtle)] bg-[var(--bg-surface)]"
          >
            <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-3 py-2 text-[11px] font-semibold tracking-wider text-[var(--text-muted)] uppercase">
              <span>Projects</span>
              <span>{tree.projects.length}</span>
            </div>

            <div className="flex-1 overflow-y-auto p-1.5">
              {tree.projects.length === 0 ? (
                <div className="px-2 py-6 text-center text-xs text-[var(--text-muted)]">
                  No projects yet. Create a project in the top toolbar to get
                  started locally.
                </div>
              ) : (
                tree.projects.map((project) => {
                  const projOpen = expandedProjects[project.id] ?? true;
                  return (
                    <div key={project.id} className="mb-1">
                      <button
                        type="button"
                        onClick={() => {
                          selectProject(project.id);
                          toggleProjectExpanded(project.id);
                        }}
                        className={`flex w-full items-center gap-1.5 rounded px-2 py-1 text-left text-xs font-medium hover:bg-[var(--bg-subtle)] ${
                          selectedProjectId === project.id &&
                          !selectedCollectionId
                            ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                            : ""
                        }`}
                      >
                        {projOpen ? (
                          <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                        ) : (
                          <ChevronRight className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                        )}
                        <span className="truncate flex-1">{project.name}</span>
                        <SaveStateDot state={project.save_state} />
                      </button>

                      {projOpen && (
                        <div className="ml-3 border-l border-[var(--border-subtle)] pl-1.5">
                          {project.collections.map((collection) => {
                            const colOpen =
                              expandedCollections[collection.id] ?? true;
                            return (
                              <div key={collection.id} className="mt-0.5">
                                <button
                                  type="button"
                                  onClick={() => {
                                    selectCollection(project.id, collection.id);
                                    toggleCollectionExpanded(collection.id);
                                  }}
                                  className={`flex w-full items-center gap-1.5 rounded px-2 py-1 text-left text-xs hover:bg-[var(--bg-subtle)] ${
                                    selectedCollectionId === collection.id &&
                                    !selectedRequestId
                                      ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                                      : ""
                                  }`}
                                >
                                  {colOpen ? (
                                    <FolderOpen className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                                  ) : (
                                    <Folder className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
                                  )}
                                  <span className="truncate flex-1">
                                    {collection.name}
                                  </span>
                                  <SaveStateDot state={collection.save_state} />
                                </button>

                                {colOpen && (
                                  <div className="ml-3 space-y-0.5 pl-1">
                                    {collection.requests.map((req) => (
                                      <button
                                        key={req.id}
                                        type="button"
                                        onClick={() => handleOpenRequest(req.id)}
                                        className={`flex w-full items-center gap-1.5 rounded px-2 py-1 text-left text-xs hover:bg-[var(--bg-subtle)] ${
                                          selectedRequestId === req.id
                                            ? "bg-[var(--accent-soft)] font-medium text-[var(--accent-text)]"
                                            : ""
                                        }`}
                                      >
                                        <span
                                          className={`font-mono-tabular w-11 shrink-0 text-[10px] font-bold ${methodColor(
                                            req.method,
                                          )}`}
                                        >
                                          {req.method}
                                        </span>
                                        <span className="truncate flex-1">
                                          {req.name}
                                        </span>
                                        <SaveStateDot state={req.save_state} />
                                      </button>
                                    ))}
                                  </div>
                                )}
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </aside>
        )}

        {/* B. MAIN AREA + C. BOTTOM RESPONSE HISTORY */}
        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          {/* REQUEST TABS BAR */}
          <div
            role="tablist"
            aria-label="Open requests"
            className="flex h-9 shrink-0 items-center gap-0.5 overflow-x-auto border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2"
          >
            {openTabs.length === 0 ? (
              <span className="px-2 text-xs text-[var(--text-muted)]">
                No open requests
              </span>
            ) : (
              openTabs.map((tab) => {
                const isActive = tab.requestId === selectedRequestId;
                return (
                  <div
                    key={tab.requestId}
                    role="tab"
                    aria-selected={isActive}
                    onClick={() => handleOpenRequest(tab.requestId)}
                    className={`flex h-7 cursor-pointer items-center gap-1.5 rounded-t border px-2.5 text-xs ${
                      isActive
                        ? "border-[var(--border-subtle)] border-b-transparent bg-[var(--bg-surface)] font-medium text-[var(--text-primary)]"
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
                    <span className="max-w-36 truncate">{tab.title}</span>
                    <button
                      type="button"
                      aria-label={`Close ${tab.title}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        closeTab(tab.requestId);
                      }}
                      className="rounded p-0.5 hover:bg-[var(--bg-hover)]"
                    >
                      <X className="h-3 w-3" />
                    </button>
                  </div>
                );
              })
            )}
          </div>

          {/* B. MAIN REQUEST CANVAS */}
          <main
            aria-label="Request workspace"
            className="flex min-h-0 flex-1 flex-col overflow-hidden bg-[var(--bg-surface)]"
          >
            {activeDocument ? (
              <div className="flex flex-1 flex-col p-4 gap-3 overflow-auto">
                <div className="flex items-center justify-between text-xs text-[var(--text-secondary)]">
                  <span>
                    {activeDocument.project_name} /{" "}
                    {activeDocument.collection_name} /{" "}
                    <strong className="text-[var(--text-primary)]">
                      {activeDocument.request.name}
                    </strong>
                  </span>
                  <span className="flex items-center gap-2 font-mono-tabular">
                    <span>rev {activeDocument.request.revision}</span>
                    <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 uppercase text-[10px]">
                      {activeDocument.save_state}
                    </span>
                  </span>
                </div>

                <div className="flex items-center gap-2">
                  <span className="font-mono-tabular rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs font-bold">
                    {activeDocument.request.method.kind === "custom"
                      ? activeDocument.request.method.value
                      : activeDocument.request.method.kind.toUpperCase()}
                  </span>
                  <input
                    aria-label="Request URL"
                    value={activeDocument.request.url}
                    onChange={(e) => handleDraftUrlChange(e.target.value)}
                    placeholder="https://{{base_url}}/endpoint"
                    className="font-mono-tabular flex-1 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      if (!isTauriRuntime()) return;
                      api
                        .commitRequest(activeDocument.request)
                        .then(async (committed) => {
                          openRequestTab(
                            await api.getRequestDocument(committed.id),
                          );
                          setTree(await api.getTreeOverview());
                          setStatusMessage(
                            `Saved "${committed.name}" (rev ${committed.revision}).`,
                          );
                        })
                        .catch((err) =>
                          setStatusMessage(`Save failed: ${String(err)}`),
                        );
                    }}
                    className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)]"
                  >
                    <Save className="h-3.5 w-3.5" /> Save (Ctrl+S)
                  </button>
                </div>

                <div className="flex-1 rounded border border-dashed border-[var(--border-strong)] bg-[var(--bg-canvas)] p-6 text-xs text-[var(--text-secondary)]">
                  Request tabs (Params, Headers, Auth, Body, Settings) and live
                  HTTP execution are scheduled for Phase 2 &amp; Phase 3. Draft
                  edits to this request are automatically protected in SQLite
                  and committed explicitly on <kbd>Ctrl+S</kbd>.
                </div>
              </div>
            ) : (
              <div className="flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center">
                <h1 className="text-base font-semibold">
                  ApiOTeam — Local-First API Studio
                </h1>
                <p className="max-w-md text-xs text-[var(--text-secondary)]">
                  Select a request from the project tree or create a new
                  Project, Collection, and Request. Everything is stored locally
                  in SQLite with zero accounts required.
                </p>
              </div>
            )}
          </main>

          {/* C. BOTTOM AREA — RESPONSE HISTORY */}
          <section
            aria-label="Response history"
            className={`flex shrink-0 flex-col border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] ${
              historyCollapsed ? "h-8" : "h-40"
            }`}
          >
            <div className="flex h-8 shrink-0 items-center justify-between border-b border-[var(--border-subtle)] px-3 text-xs">
              <span className="flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                <History className="h-3.5 w-3.5" />
                Response History (Latest 10)
              </span>
              <button
                type="button"
                onClick={toggleHistory}
                title={historyCollapsed ? "Expand history" : "Collapse history"}
                className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              >
                {historyCollapsed ? (
                  <PanelBottomOpen className="h-3.5 w-3.5" />
                ) : (
                  <PanelBottomClose className="h-3.5 w-3.5" />
                )}
              </button>
            </div>
            {!historyCollapsed && (
              <div className="flex flex-1 items-center justify-center px-4 text-xs text-[var(--text-muted)]">
                No responses recorded yet. Executed HTTP responses will appear
                here (latest 10 loaded by default, older entries lazy-loaded on
                scroll).
              </div>
            )}
          </section>
        </div>
      </div>

      {/* STATUS BAR */}
      <footer
        aria-label="Status bar"
        className="flex h-6 shrink-0 items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 text-[11px] text-[var(--text-secondary)]"
      >
        <div className="flex items-center gap-3 truncate">
          <span className="flex items-center gap-1 font-mono-tabular truncate">
            <Database className="h-3 w-3 shrink-0" />
            {appInfo?.database_path ?? "SQLite (Desktop Runtime)"}
          </span>
          {appInfo?.is_portable && (
            <span className="rounded bg-[var(--accent-soft)] px-1.5 text-[10px] font-medium text-[var(--accent-text)]">
              Portable
            </span>
          )}
        </div>
        <div className="flex items-center gap-3 shrink-0">
          {statusMessage && (
            <span className="text-[var(--text-primary)]">{statusMessage}</span>
          )}
          <span className="font-mono-tabular">
            v{appInfo?.app_version ?? "0.1.0"}
          </span>
        </div>
      </footer>
    </div>
  );
}
