import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Copy,
  History,
  PanelBottomClose,
  PanelBottomOpen,
  Redo2,
  Save,
  Undo2,
} from "lucide-react";
import { matchesShortcut } from "./shortcuts";
import { api, isTauriRuntime } from "../ipc/commands";
import type {
  HttpMethodDto,
  KeyboardShortcuts,
  RequestEntity,
  ThemePreference,
  UncommittedDraftSummary,
} from "../ipc/types";
import { useUiStore } from "../stores/useUiStore";
import { TopToolbar } from "../features/toolbar/TopToolbar";
import { ProjectTree } from "../features/sidebar/ProjectTree";
import { RequestTabBar } from "../features/tabs/RequestTabBar";
import {
  ConfirmDeleteModal,
  SaveAsModal,
  UnsavedChangesModal,
} from "../features/dialogs/Dialogs";
import { EntitySettingsModal } from "../features/entity-settings/EntitySettingsModal";
import { AppSettingsModal } from "../features/settings/AppSettingsModal";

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
] as const;

function methodToLabel(method: HttpMethodDto): string {
  return method.kind === "custom"
    ? method.value ?? "CUSTOM"
    : method.kind.toUpperCase();
}

function labelToMethod(label: string): HttpMethodDto {
  const upper = label.trim().toUpperCase();
  const lower = upper.toLowerCase();
  if (
    [
      "get",
      "post",
      "put",
      "patch",
      "delete",
      "head",
      "options",
      "trace",
      "connect",
    ].includes(lower)
  ) {
    return { kind: lower as HttpMethodDto["kind"] };
  }
  return { kind: "custom", value: upper || "GET" };
}

export function App() {
  const {
    appInfo,
    tree,
    theme,
    shortcuts,
    sidebarCollapsed,
    sidebarWidth,
    historyCollapsed,
    historyHeight,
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
    setShortcuts,
    toggleSidebar,
    setSidebarWidth,
    toggleHistory,
    setHistoryHeight,
    toggleProjectExpanded,
    toggleCollectionExpanded,
    selectProject,
    selectCollection,
    openRequestTab,
    setActiveDocument,
    closeTab,
    closeOtherTabs,
    closeAllTabs,
    reorderTabs,
    cycleTab,
    applySessionLayout,
    exportSessionPayload,
    setStatusMessage,
  } = useUiStore();

  const [creatingKind, setCreatingKind] = useState<
    "project" | "collection" | "request" | null
  >(null);
  const [creatingTargetId, setCreatingTargetId] = useState<string | null>(null);
  const [newItemName, setNewItemName] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [entitySettings, setEntitySettings] = useState<{
    kind: "project" | "collection";
    id: string;
  } | null>(null);
  const [saveAsRequest, setSaveAsRequest] = useState<RequestEntity | null>(
    null,
  );
  const [deleteTarget, setDeleteTarget] = useState<{
    kind: "project" | "collection" | "request";
    id: string;
    name: string;
  } | null>(null);
  const [unsavedPrompt, setUnsavedPrompt] = useState<{
    title: string;
    drafts: UncommittedDraftSummary[];
    action: "close_tab" | "close_window";
    tabRequestId?: string;
  } | null>(null);

  const draftTimerRef = useRef<number | null>(null);
  const allowWindowCloseRef = useRef(false);
  const sessionHydratedRef = useRef(false);

  const refreshTree = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setTree(await api.getTreeOverview());
  }, [setTree]);

  const handleOpenRequest = useCallback(
    async (requestId: string) => {
      if (!isTauriRuntime()) return;
      try {
        const doc = await api.getRequestDocument(requestId);
        openRequestTab(doc);
      } catch (err) {
        setStatusMessage(`Failed to open request: ${String(err)}`);
      }
    },
    [openRequestTab, setStatusMessage],
  );

  // Theme application
  useEffect(() => {
    const root = document.documentElement;
    const dark =
      theme === "dark" ||
      (theme === "system" &&
        typeof window.matchMedia === "function" &&
        window.matchMedia("(prefers-color-scheme: dark)").matches);
    root.classList.toggle("dark", dark);
  }, [theme]);

  // Initial backend hydration: app info, shortcuts, tree, and persisted UI session (open tabs + layout)
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    (async () => {
      try {
        const [info, overview, savedShortcuts, session] = await Promise.all([
          api.getAppInfo(),
          api.getTreeOverview(),
          api.getKeyboardShortcuts(),
          api.getUiSession(),
        ]);
        if (!active) return;
        setAppInfo(info);
        setShortcuts(savedShortcuts);
        setTree(overview);

        if (session) {
          applySessionLayout(session);
          for (const tabId of session.openTabIds ?? []) {
            try {
              const doc = await api.getRequestDocument(tabId);
              if (active) openRequestTab(doc);
            } catch {
              // Skip deleted tabs gracefully
            }
          }
          if (session.activeRequestId) {
            try {
              const doc = await api.getRequestDocument(session.activeRequestId);
              if (active) openRequestTab(doc);
            } catch {
              // Ignore if active tab no longer exists
            }
          }
        }
        sessionHydratedRef.current = true;
      } catch (err) {
        if (active) setStatusMessage(`Backend load error: ${String(err)}`);
      }
    })();
    return () => {
      active = false;
    };
  }, [
    applySessionLayout,
    openRequestTab,
    setAppInfo,
    setShortcuts,
    setStatusMessage,
    setTree,
  ]);

  // Persist open tabs & panel sizes to SQLite ui_session_state
  useEffect(() => {
    if (!isTauriRuntime() || !sessionHydratedRef.current) return;
    const timer = window.setTimeout(() => {
      api.saveUiSession(exportSessionPayload()).catch(() => {});
    }, 300);
    return () => window.clearTimeout(timer);
  }, [
    openTabs,
    selectedRequestId,
    sidebarWidth,
    historyHeight,
    sidebarCollapsed,
    historyCollapsed,
    exportSessionPayload,
  ]);

  // Intercept desktop window close when uncommitted drafts exist (never silently discard!)
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    getCurrentWindow()
      .onCloseRequested(async (event) => {
        if (allowWindowCloseRef.current) return;
        try {
          const drafts = await api.listUncommittedDrafts();
          if (drafts.length > 0) {
            event.preventDefault();
            setUnsavedPrompt({
              title: "Uncommitted Changes Before Closing ApiOTeam",
              drafts,
              action: "close_window",
            });
          }
        } catch {
          // Allow close if backend check unavailable
        }
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  // Explicit Save (CTRL+S) — commits active request to SQLite only; never auto-syncs
  const handleExplicitSave = useCallback(async () => {
    if (!isTauriRuntime()) return;
    if (draftTimerRef.current) {
      window.clearTimeout(draftTimerRef.current);
      draftTimerRef.current = null;
    }
    if (activeDocument) {
      try {
        const committed = await api.commitRequest(activeDocument.request);
        const refreshed = await api.getRequestDocument(committed.id);
        openRequestTab(refreshed);
        await refreshTree();
        setStatusMessage(
          `Saved "${committed.name}" (rev ${committed.revision}) to SQLite.`,
        );
      } catch (err) {
        setStatusMessage(`Save failed: ${String(err)}`);
      }
    } else {
      try {
        await api.checkpointDatabase();
        setStatusMessage("SQLite database WAL checkpoint flushed.");
      } catch (err) {
        setStatusMessage(`Checkpoint failed: ${String(err)}`);
      }
    }
  }, [activeDocument, openRequestTab, refreshTree, setStatusMessage]);

  const handleUndo = useCallback(async () => {
    if (!isTauriRuntime() || !activeDocument?.can_undo) return;
    try {
      const updated = await api.undoRequestDraft(activeDocument.request.id);
      setActiveDocument(updated);
      await refreshTree();
    } catch (err) {
      setStatusMessage(`Undo failed: ${String(err)}`);
    }
  }, [activeDocument, refreshTree, setActiveDocument, setStatusMessage]);

  const handleRedo = useCallback(async () => {
    if (!isTauriRuntime() || !activeDocument?.can_redo) return;
    try {
      const updated = await api.redoRequestDraft(activeDocument.request.id);
      setActiveDocument(updated);
      await refreshTree();
    } catch (err) {
      setStatusMessage(`Redo failed: ${String(err)}`);
    }
  }, [activeDocument, refreshTree, setActiveDocument, setStatusMessage]);

  const handleRequestCloseTab = useCallback(
    async (requestId: string) => {
      const tab = openTabs.find((t) => t.requestId === requestId);
      if (isTauriRuntime() && tab?.saveState === "draft") {
        setUnsavedPrompt({
          title: `Uncommitted Draft in "${tab.title}"`,
          drafts: [
            {
              entity_type: "request",
              entity_id: tab.requestId,
              name: tab.title,
              project_id: selectedProjectId ?? "",
              project_name: tab.projectName,
              updated_at: new Date().toISOString(),
            },
          ],
          action: "close_tab",
          tabRequestId: requestId,
        });
        return;
      }
      const nextId = closeTab(requestId);
      if (nextId && isTauriRuntime()) {
        await handleOpenRequest(nextId);
      }
    },
    [closeTab, handleOpenRequest, openTabs, selectedProjectId],
  );

  // Configurable global keyboard shortcut engine
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (matchesShortcut(e, shortcuts.save_as)) {
        e.preventDefault();
        if (activeDocument) setSaveAsRequest(activeDocument.request);
        return;
      }
      if (matchesShortcut(e, shortcuts.save)) {
        e.preventDefault();
        handleExplicitSave();
        return;
      }
      if (matchesShortcut(e, shortcuts.new_project)) {
        e.preventDefault();
        setCreatingTargetId(null);
        setCreatingKind("project");
        return;
      }
      if (matchesShortcut(e, shortcuts.new_collection)) {
        e.preventDefault();
        if (selectedProjectId) {
          setCreatingTargetId(selectedProjectId);
          setCreatingKind("collection");
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.new_request)) {
        e.preventDefault();
        if (selectedCollectionId) {
          setCreatingTargetId(selectedCollectionId);
          setCreatingKind("request");
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.close_tab)) {
        e.preventDefault();
        if (selectedRequestId) handleRequestCloseTab(selectedRequestId);
        return;
      }
      if (matchesShortcut(e, shortcuts.next_tab)) {
        e.preventDefault();
        const nextId = cycleTab(1);
        if (nextId) handleOpenRequest(nextId);
        return;
      }
      if (matchesShortcut(e, shortcuts.prev_tab)) {
        e.preventDefault();
        const prevId = cycleTab(-1);
        if (prevId) handleOpenRequest(prevId);
        return;
      }
      if (matchesShortcut(e, shortcuts.toggle_history)) {
        e.preventDefault();
        toggleHistory();
        return;
      }
      if (matchesShortcut(e, shortcuts.open_settings)) {
        e.preventDefault();
        setSettingsOpen(true);
        return;
      }
      // Only intercept global Undo/Redo when focus is not inside a modal input
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (!settingsOpen && !entitySettings && tag !== "TEXTAREA") {
        if (matchesShortcut(e, shortcuts.redo)) {
          if (activeDocument?.can_redo) {
            e.preventDefault();
            handleRedo();
          }
          return;
        }
        if (matchesShortcut(e, shortcuts.undo)) {
          if (activeDocument?.can_undo) {
            e.preventDefault();
            handleUndo();
          }
          return;
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeDocument,
    cycleTab,
    entitySettings,
    handleExplicitSave,
    handleOpenRequest,
    handleRedo,
    handleRequestCloseTab,
    handleUndo,
    selectedCollectionId,
    selectedProjectId,
    selectedRequestId,
    settingsOpen,
    shortcuts,
    toggleHistory,
  ]);

  const scheduleDraftSave = (nextRequest: RequestEntity) => {
    if (!activeDocument) return;
    setActiveDocument({
      ...activeDocument,
      has_draft: true,
      save_state: "draft",
      can_undo: true,
      request: nextRequest,
    });
    if (!isTauriRuntime()) return;
    if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
    draftTimerRef.current = window.setTimeout(async () => {
      try {
        const undoState = await api.saveRequestDraft(nextRequest);
        const current = useUiStore.getState().activeDocument;
        if (current && current.request.id === nextRequest.id) {
          setActiveDocument({
            ...current,
            can_undo: undoState.can_undo,
            can_redo: undoState.can_redo,
          });
        }
        await refreshTree();
      } catch {
        // Ignore transient draft errors
      }
    }, 250);
  };

  const handleCreateSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newItemName.trim();
    if (!trimmed || !creatingKind || !isTauriRuntime()) return;
    try {
      if (creatingKind === "project") {
        const proj = await api.createProject(trimmed);
        selectProject(proj.id);
      } else if (creatingKind === "collection") {
        const pid = creatingTargetId ?? selectedProjectId;
        if (pid) {
          const col = await api.createCollection(pid, trimmed);
          selectCollection(pid, col.id);
        }
      } else if (creatingKind === "request") {
        const cid = creatingTargetId ?? selectedCollectionId;
        if (cid) {
          const req = await api.createRequest(cid, trimmed, "GET", "");
          const doc = await api.getRequestDocument(req.id);
          openRequestTab(doc);
        }
      }
      await refreshTree();
      setNewItemName("");
      setCreatingKind(null);
      setCreatingTargetId(null);
    } catch (err) {
      setStatusMessage(`Create failed: ${String(err)}`);
    }
  };

  const handleCycleTheme = async () => {
    const next: ThemePreference =
      theme === "light" ? "dark" : theme === "dark" ? "system" : "light";
    setTheme(next);
    if (isTauriRuntime()) {
      await api.setThemePreference(next).catch(() => {});
    }
  };

  const handleChangeTheme = async (next: ThemePreference) => {
    setTheme(next);
    if (isTauriRuntime()) {
      await api.setThemePreference(next).catch(() => {});
    }
  };

  const handleSaveShortcuts = async (next: KeyboardShortcuts) => {
    setShortcuts(next);
    if (isTauriRuntime()) {
      await api.saveKeyboardShortcuts(next).catch(() => {});
      setStatusMessage("Keyboard shortcuts updated.");
    }
  };

  // Resizable Left Sidebar drag handle
  const startSidebarResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = sidebarWidth;
    const onMove = (ev: MouseEvent) => {
      setSidebarWidth(startWidth + (ev.clientX - startX));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  // Resizable Bottom History drag handle
  const startHistoryResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startHeight = historyHeight;
    const onMove = (ev: MouseEvent) => {
      setHistoryHeight(startHeight - (ev.clientY - startY));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  return (
    <div className="flex h-screen w-screen flex-col bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* TOP TOOLBAR */}
      <TopToolbar
        tree={tree}
        selectedProjectId={selectedProjectId}
        selectedCollectionId={selectedCollectionId}
        selectedRequestId={selectedRequestId}
        activeDocument={activeDocument}
        sidebarCollapsed={sidebarCollapsed}
        theme={theme}
        onToggleSidebar={toggleSidebar}
        onSelectProject={(pid) => selectProject(pid)}
        onSelectCollection={(pid, cid) => selectCollection(pid, cid)}
        onSelectRequest={handleOpenRequest}
        onNewProject={() => {
          setCreatingTargetId(null);
          setCreatingKind("project");
        }}
        onNewCollection={() => {
          if (!selectedProjectId) return;
          setCreatingTargetId(selectedProjectId);
          setCreatingKind("collection");
        }}
        onNewRequest={() => {
          if (!selectedCollectionId) return;
          setCreatingTargetId(selectedCollectionId);
          setCreatingKind("request");
        }}
        onSave={handleExplicitSave}
        onSaveAs={() => {
          if (activeDocument) setSaveAsRequest(activeDocument.request);
        }}
        onDiscardDraft={async () => {
          if (!activeDocument || !isTauriRuntime()) return;
          await api.discardRequestDraft(activeDocument.request.id);
          const reverted = await api.getRequestDocument(
            activeDocument.request.id,
          );
          openRequestTab(reverted);
          await refreshTree();
          setStatusMessage("Reverted to last committed revision.");
        }}
        onCycleTheme={handleCycleTheme}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      {/* INLINE CREATE BAR */}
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
              setCreatingTargetId(null);
              setNewItemName("");
            }}
            className="rounded px-2 py-1 text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
          >
            Cancel
          </button>
        </form>
      )}

      {/* BODY: SIDEBAR + RESIZE HANDLE + MAIN WORKSPACE */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {!sidebarCollapsed && (
          <>
            <ProjectTree
              tree={tree}
              width={sidebarWidth}
              expandedProjects={expandedProjects}
              expandedCollections={expandedCollections}
              selectedProjectId={selectedProjectId}
              selectedCollectionId={selectedCollectionId}
              selectedRequestId={selectedRequestId}
              onToggleProject={toggleProjectExpanded}
              onToggleCollection={toggleCollectionExpanded}
              onSelectProject={(id) => selectProject(id)}
              onSelectCollection={(pid, cid) => selectCollection(pid, cid)}
              onOpenRequest={handleOpenRequest}
              onCreateCollection={(pid) => {
                selectProject(pid);
                setCreatingTargetId(pid);
                setCreatingKind("collection");
              }}
              onCreateRequest={(pid, cid) => {
                selectCollection(pid, cid);
                setCreatingTargetId(cid);
                setCreatingKind("request");
              }}
              onOpenEntitySettings={(kind, id) =>
                setEntitySettings({ kind, id })
              }
              onRename={async (kind, id, newName) => {
                if (!isTauriRuntime()) return;
                try {
                  if (kind === "project") await api.renameProject(id, newName);
                  else if (kind === "collection")
                    await api.renameCollection(id, newName);
                  else await api.renameRequest(id, newName);
                  await refreshTree();
                  if (activeDocument) {
                    const refreshed = await api.getRequestDocument(
                      activeDocument.request.id,
                    );
                    openRequestTab(refreshed);
                  }
                  setStatusMessage(`Renamed ${kind} to "${newName}".`);
                } catch (err) {
                  setStatusMessage(`Rename failed: ${String(err)}`);
                }
              }}
              onDuplicate={async (kind, id, name) => {
                if (!isTauriRuntime()) return;
                try {
                  const copyName = `${name} (Copy)`;
                  if (kind === "project") {
                    const p = await api.duplicateProject(id, copyName);
                    selectProject(p.id);
                  } else if (kind === "collection") {
                    const c = await api.duplicateCollection(id, copyName);
                    selectCollection(c.project_id, c.id);
                  } else {
                    const r = await api.duplicateRequest(id, copyName);
                    openRequestTab(await api.getRequestDocument(r.id));
                  }
                  await refreshTree();
                  setStatusMessage(`Duplicated ${kind} as "${copyName}".`);
                } catch (err) {
                  setStatusMessage(`Duplicate failed: ${String(err)}`);
                }
              }}
              onDelete={(kind, id, name) =>
                setDeleteTarget({ kind, id, name })
              }
              onSaveRequestAs={async (requestId) => {
                if (!isTauriRuntime()) return;
                const doc = await api.getRequestDocument(requestId);
                setSaveAsRequest(doc.request);
              }}
              onDiscardRequestDraft={async (requestId) => {
                if (!isTauriRuntime()) return;
                await api.discardRequestDraft(requestId);
                await refreshTree();
                if (activeDocument?.request.id === requestId) {
                  openRequestTab(await api.getRequestDocument(requestId));
                }
                setStatusMessage("Uncommitted draft discarded.");
              }}
              onMoveRequest={async (requestId, targetCollectionId) => {
                if (!isTauriRuntime()) return;
                try {
                  await api.moveRequest(requestId, targetCollectionId);
                  await refreshTree();
                  if (activeDocument?.request.id === requestId) {
                    openRequestTab(await api.getRequestDocument(requestId));
                  }
                  setStatusMessage("Moved request (UUIDv7 preserved).");
                } catch (err) {
                  setStatusMessage(`Move failed: ${String(err)}`);
                }
              }}
              onReorderRequests={async (collectionId, orderedIds) => {
                if (!isTauriRuntime()) return;
                await api.reorderRequests(collectionId, orderedIds);
                await refreshTree();
              }}
              onReorderCollections={async (projectId, orderedIds) => {
                if (!isTauriRuntime()) return;
                await api.reorderCollections(projectId, orderedIds);
                await refreshTree();
              }}
            />

            {/* Vertical Resize Handle */}
            <div
              role="separator"
              aria-orientation="vertical"
              onMouseDown={startSidebarResize}
              className="w-1 shrink-0 cursor-col-resize bg-transparent transition-colors hover:bg-[var(--accent)]"
            />
          </>
        )}

        {/* B. MAIN AREA + C. BOTTOM RESPONSE HISTORY */}
        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          <RequestTabBar
            tabs={openTabs}
            activeRequestId={selectedRequestId}
            onSelectTab={handleOpenRequest}
            onRequestCloseTab={handleRequestCloseTab}
            onCloseOtherTabs={(keepId) => closeOtherTabs(keepId)}
            onCloseAllTabs={() => closeAllTabs()}
            onReorderTabs={reorderTabs}
          />

          {/* B. MAIN REQUEST CANVAS */}
          <main
            aria-label="Request workspace"
            className="flex min-h-0 flex-1 flex-col overflow-hidden bg-[var(--bg-surface)]"
          >
            {activeDocument ? (
              <div className="flex flex-1 flex-col gap-3 overflow-auto p-4">
                <div className="flex items-center justify-between gap-2 text-xs text-[var(--text-secondary)]">
                  <div className="flex items-center gap-1.5 truncate">
                    <span>{activeDocument.project_name}</span>
                    <span className="text-[var(--text-muted)]">/</span>
                    <span>{activeDocument.collection_name}</span>
                    <span className="text-[var(--text-muted)]">/</span>
                    <input
                      aria-label="Request name"
                      value={activeDocument.request.name}
                      onChange={(e) =>
                        scheduleDraftSave({
                          ...activeDocument.request,
                          name: e.target.value,
                        })
                      }
                      className="rounded border border-transparent bg-transparent px-1 py-0.5 font-semibold text-[var(--text-primary)] outline-none hover:border-[var(--border-subtle)] focus:border-[var(--accent)] focus:bg-[var(--bg-canvas)]"
                    />
                  </div>

                  <div className="flex shrink-0 items-center gap-1.5 font-mono-tabular">
                    <button
                      type="button"
                      disabled={!activeDocument.can_undo}
                      onClick={handleUndo}
                      title={`Undo (${shortcuts.undo})`}
                      className="rounded border border-[var(--border-subtle)] p-1 hover:bg-[var(--bg-subtle)] disabled:opacity-35"
                    >
                      <Undo2 className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={!activeDocument.can_redo}
                      onClick={handleRedo}
                      title={`Redo (${shortcuts.redo})`}
                      className="rounded border border-[var(--border-subtle)] p-1 hover:bg-[var(--bg-subtle)] disabled:opacity-35"
                    >
                      <Redo2 className="h-3.5 w-3.5" />
                    </button>
                    <span className="ml-1 text-[11px] text-[var(--text-muted)]">
                      rev {activeDocument.request.revision}
                    </span>
                    <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] uppercase">
                      {activeDocument.save_state}
                    </span>
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <select
                    aria-label="HTTP Method"
                    value={methodToLabel(activeDocument.request.method)}
                    onChange={(e) =>
                      scheduleDraftSave({
                        ...activeDocument.request,
                        method: labelToMethod(e.target.value),
                      })
                    }
                    className="font-mono-tabular rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1.5 text-xs font-bold outline-none focus:border-[var(--accent)]"
                  >
                    {STANDARD_METHODS.map((m) => (
                      <option key={m} value={m}>
                        {m}
                      </option>
                    ))}
                  </select>

                  <input
                    aria-label="Request URL"
                    value={activeDocument.request.url}
                    onChange={(e) =>
                      scheduleDraftSave({
                        ...activeDocument.request,
                        url: e.target.value,
                      })
                    }
                    placeholder="https://{{base_url}}/endpoint"
                    className="font-mono-tabular flex-1 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
                  />

                  <button
                    type="button"
                    onClick={handleExplicitSave}
                    className="flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)]"
                  >
                    <Save className="h-3.5 w-3.5" /> Save
                  </button>

                  <button
                    type="button"
                    onClick={() => setSaveAsRequest(activeDocument.request)}
                    className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2.5 py-1.5 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                  >
                    <Copy className="h-3.5 w-3.5" /> Save As
                  </button>
                </div>

                <div className="flex-1 rounded border border-dashed border-[var(--border-strong)] bg-[var(--bg-canvas)] p-6 text-xs text-[var(--text-secondary)]">
                  <p className="font-medium text-[var(--text-primary)]">
                    Phase 2 Project Management Ready
                  </p>
                  <p className="mt-1">
                    Project &amp; Collection variables, drag-and-drop ordering,
                    context menus, Undo/Redo, multi-tab session persistence,
                    Save As, and lossless SQLite relocation are active. Full
                    HTTP execution, Params, Headers, Auth (Basic / Bearer / JWT
                    / OAuth 1.0 / OAuth 2.0 PKCE), CodeMirror 6{" "}
                    <code>{"{{variable}}"}</code> popovers, and Binary/HEX body
                    editors land in <strong>Phase 3</strong>.
                  </p>
                </div>
              </div>
            ) : (
              <div className="flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center">
                <h1 className="text-base font-semibold">
                  ApiOTeam — Local-First API Studio
                </h1>
                <p className="max-w-md text-xs text-[var(--text-secondary)]">
                  Select a request from the project tree or right-click any
                  Project or Collection to manage variables, rename, duplicate,
                  or create requests. Everything is stored locally in SQLite.
                </p>
              </div>
            )}
          </main>

          {/* Horizontal Resize Handle above Response History */}
          {!historyCollapsed && (
            <div
              role="separator"
              aria-orientation="horizontal"
              onMouseDown={startHistoryResize}
              className="h-1 shrink-0 cursor-row-resize bg-transparent transition-colors hover:bg-[var(--accent)]"
            />
          )}

          {/* C. BOTTOM AREA — RESPONSE HISTORY */}
          <section
            aria-label="Response history"
            style={{ height: historyCollapsed ? 32 : historyHeight }}
            className="flex shrink-0 flex-col border-t border-[var(--border-subtle)] bg-[var(--bg-surface)]"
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
                scroll in Phase 4).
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
          <button
            type="button"
            onClick={() => setSettingsOpen(true)}
            title="Click to configure SQLite database location"
            className="font-mono-tabular truncate hover:text-[var(--text-primary)]"
          >
            DB: {appInfo?.database_path ?? "SQLite (Desktop Runtime)"}
          </button>
          {appInfo?.is_portable && (
            <span className="rounded bg-[var(--accent-soft)] px-1.5 text-[10px] font-medium text-[var(--accent-text)]">
              Portable
            </span>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-3">
          {statusMessage && (
            <span className="text-[var(--text-primary)]">{statusMessage}</span>
          )}
          <span className="font-mono-tabular">
            v{appInfo?.app_version ?? "0.1.0"}
          </span>
        </div>
      </footer>

      {/* MODALS */}
      {saveAsRequest && (
        <SaveAsModal
          tree={tree}
          initialName={saveAsRequest.name}
          initialCollectionId={saveAsRequest.collection_id}
          onCancel={() => setSaveAsRequest(null)}
          onConfirm={async (targetCollectionId, newName) => {
            if (!isTauriRuntime()) return;
            try {
              const created = await api.saveRequestAs(
                saveAsRequest,
                targetCollectionId,
                newName,
              );
              await refreshTree();
              openRequestTab(await api.getRequestDocument(created.id));
              setSaveAsRequest(null);
              setStatusMessage(`Saved copy "${created.name}" to SQLite.`);
            } catch (err) {
              setStatusMessage(`Save As failed: ${String(err)}`);
            }
          }}
        />
      )}

      {deleteTarget && (
        <ConfirmDeleteModal
          kind={deleteTarget.kind}
          name={deleteTarget.name}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={async () => {
            if (!isTauriRuntime()) return;
            const target = deleteTarget;
            setDeleteTarget(null);
            try {
              if (target.kind === "project") {
                await api.deleteProject(target.id);
              } else if (target.kind === "collection") {
                await api.deleteCollection(target.id);
              } else {
                await api.deleteRequest(target.id);
                closeTab(target.id);
              }
              await refreshTree();
              setStatusMessage(`Deleted ${target.kind} "${target.name}".`);
            } catch (err) {
              setStatusMessage(`Delete failed: ${String(err)}`);
            }
          }}
        />
      )}

      {unsavedPrompt && (
        <UnsavedChangesModal
          title={unsavedPrompt.title}
          drafts={unsavedPrompt.drafts}
          onCancel={() => setUnsavedPrompt(null)}
          onSaveAndContinue={async () => {
            const prompt = unsavedPrompt;
            setUnsavedPrompt(null);
            if (!isTauriRuntime()) return;
            if (prompt.action === "close_tab" && prompt.tabRequestId) {
              const doc = await api.getRequestDocument(prompt.tabRequestId);
              await api.commitRequest(doc.request);
              await refreshTree();
              const nextId = closeTab(prompt.tabRequestId);
              if (nextId) await handleOpenRequest(nextId);
            } else {
              await api.commitAllDrafts();
              allowWindowCloseRef.current = true;
              await getCurrentWindow().close();
            }
          }}
          onKeepDraftsAndContinue={async () => {
            const prompt = unsavedPrompt;
            setUnsavedPrompt(null);
            if (prompt.action === "close_tab" && prompt.tabRequestId) {
              const nextId = closeTab(prompt.tabRequestId);
              if (nextId && isTauriRuntime()) await handleOpenRequest(nextId);
            } else if (isTauriRuntime()) {
              allowWindowCloseRef.current = true;
              await getCurrentWindow().close();
            }
          }}
          onDiscardAndContinue={async () => {
            const prompt = unsavedPrompt;
            setUnsavedPrompt(null);
            if (!isTauriRuntime()) return;
            if (prompt.action === "close_tab" && prompt.tabRequestId) {
              await api.discardRequestDraft(prompt.tabRequestId);
              await refreshTree();
              const nextId = closeTab(prompt.tabRequestId);
              if (nextId) await handleOpenRequest(nextId);
            } else {
              await api.discardAllDrafts();
              allowWindowCloseRef.current = true;
              await getCurrentWindow().close();
            }
          }}
        />
      )}

      {entitySettings && (
        <EntitySettingsModal
          kind={entitySettings.kind}
          entityId={entitySettings.id}
          onClose={() => setEntitySettings(null)}
          onSaved={async (msg) => {
            await refreshTree();
            if (activeDocument) {
              openRequestTab(
                await api.getRequestDocument(activeDocument.request.id),
              );
            }
            setStatusMessage(msg);
          }}
        />
      )}

      {settingsOpen && (
        <AppSettingsModal
          appInfo={appInfo}
          theme={theme}
          shortcuts={shortcuts}
          onChangeTheme={handleChangeTheme}
          onSaveShortcuts={handleSaveShortcuts}
          onDatabaseRelocated={(info, summary) => {
            setAppInfo(info);
            setStatusMessage(summary);
          }}
          onClose={() => setSettingsOpen(false)}
        />
      )}
    </div>
  );
}
