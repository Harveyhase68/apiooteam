import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { matchesShortcut } from "./shortcuts";
import { api, isTauriRuntime } from "../ipc/commands";
import type {
  ExecutionOutputDto,
  KeyboardShortcuts,
  RequestEntity,
  ResponseRecordDto,
  ThemePreference,
  UncommittedDraftSummary,
} from "../ipc/types";
import { useUiStore } from "../stores/useUiStore";
import { TopToolbar } from "../features/toolbar/TopToolbar";
import { ProjectTree } from "../features/sidebar/ProjectTree";
import { RequestTabBar } from "../features/tabs/RequestTabBar";
import { RequestEditorPane } from "../features/request-editor/RequestEditorPane";
import { ResponseHistoryPanel } from "../features/response-history/ResponseHistoryPanel";
import {
  ConfirmDeleteModal,
  SaveAsModal,
  UnsavedChangesModal,
} from "../features/dialogs/Dialogs";
import { EntitySettingsModal } from "../features/entity-settings/EntitySettingsModal";
import { AppSettingsModal } from "../features/settings/AppSettingsModal";
import {
  ImportExportModal,
  type InitialExportTarget,
} from "../features/import-export/ImportExportModal";
import { SyncCenterModal } from "../features/sync/SyncCenterModal";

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
  const [syncCenterOpen, setSyncCenterOpen] = useState(false);
  const [openConflictCount, setOpenConflictCount] = useState(0);
  const [importExportModal, setImportExportModal] = useState<{
    mode: "export" | "import";
    target?: InitialExportTarget | null;
  } | null>(null);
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

  // Per-request HTTP execution & history state
  const [sendingByRequest, setSendingByRequest] = useState<
    Record<string, boolean>
  >({});
  const [responseByRequest, setResponseByRequest] = useState<
    Record<string, ExecutionOutputDto | null>
  >({});
  const [errorByRequest, setErrorByRequest] = useState<
    Record<string, string | null>
  >({});
  const [historyItems, setHistoryItems] = useState<ResponseRecordDto[]>([]);
  const [historyHasMore, setHistoryHasMore] = useState(false);
  const [historyLoadingMore, setHistoryLoadingMore] = useState(false);

  const draftTimerRef = useRef<number | null>(null);
  const allowWindowCloseRef = useRef(false);
  const sessionHydratedRef = useRef(false);
  const openSeqRef = useRef(0);
  const recentOpenRef = useRef<{ id: string; ts: number }>({ id: "", ts: 0 });

  const refreshTree = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const [overview, openConfs] = await Promise.all([
      api.getTreeOverview(),
      api.listProjectConflicts(null, false).catch(() => []),
    ]);
    setTree(overview);
    setOpenConflictCount(openConfs.length);
  }, [setTree]);

  const loadHistory = useCallback(async (requestId: string) => {
    if (!isTauriRuntime()) return;
    try {
      const items = await api.listRequestResponses(requestId, null, 10);
      setHistoryItems(items);
      setHistoryHasMore(items.length === 10);
    } catch {
      setHistoryItems([]);
      setHistoryHasMore(false);
    }
  }, []);

  const handleOpenRequest = useCallback(
    async (requestId: string) => {
      const now = Date.now();
      if (
        recentOpenRef.current.id === requestId &&
        now - recentOpenRef.current.ts < 250
      ) {
        return;
      }
      recentOpenRef.current = { id: requestId, ts: now };

      if (!isTauriRuntime()) return;
      const seq = ++openSeqRef.current;
      try {
        const doc = await api.getRequestDocument(requestId);
        if (openSeqRef.current !== seq) return;
        openRequestTab(doc);
        loadHistory(requestId);
      } catch (err) {
        if (openSeqRef.current !== seq) return;
        setStatusMessage(`Failed to open request: ${String(err)}`);
      }
    },
    [loadHistory, openRequestTab, setStatusMessage],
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

  // Initial backend hydration: app info, shortcuts, tree, and persisted UI session
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    (async () => {
      try {
        const [info, overview, savedShortcuts, session, openConfs] =
          await Promise.all([
            api.getAppInfo(),
            api.getTreeOverview(),
            api.getKeyboardShortcuts(),
            api.getUiSession(),
            api.listProjectConflicts(null, false).catch(() => []),
          ]);
        if (!active) return;
        setAppInfo(info);
        setShortcuts(savedShortcuts);
        setTree(overview);
        setOpenConflictCount(openConfs.length);

        if (session) {
          applySessionLayout(session);
          for (const tabId of session.openTabIds ?? []) {
            try {
              const doc = await api.getRequestDocument(tabId);
              if (active) openRequestTab(doc);
            } catch {
              // Skip deleted tabs
            }
          }
          if (session.activeRequestId) {
            try {
              const doc = await api.getRequestDocument(session.activeRequestId);
              if (active) {
                openRequestTab(doc);
                loadHistory(session.activeRequestId);
              }
            } catch {
              // Ignore if active tab was deleted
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
    loadHistory,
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

  // Intercept desktop window close when uncommitted drafts exist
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
          // Allow close if check unavailable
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

  // Send active HTTP Request (executes current draft directly without forcing commit or sync)
  const handleSendActiveRequest = useCallback(async () => {
    if (!activeDocument || !isTauriRuntime()) return;
    const req = activeDocument.request;
    setSendingByRequest((s) => ({ ...s, [req.id]: true }));
    setErrorByRequest((e) => ({ ...e, [req.id]: null }));
    try {
      const output = await api.executeHttpRequest(req);
      setResponseByRequest((r) => ({ ...r, [req.id]: output }));
      await loadHistory(req.id);
      setStatusMessage(
        `${output.response.status_code} ${output.response.status_text} · ${output.response.timing.total_ms} ms`,
      );
    } catch (err) {
      setErrorByRequest((e) => ({ ...e, [req.id]: String(err) }));
      setStatusMessage(`HTTP error: ${String(err)}`);
    } finally {
      setSendingByRequest((s) => ({ ...s, [req.id]: false }));
    }
  }, [activeDocument, loadHistory, setStatusMessage]);

  const handleCancelActiveRequest = useCallback(async () => {
    if (!activeDocument || !isTauriRuntime()) return;
    await api.cancelHttpRequest(activeDocument.request.id).catch(() => {});
  }, [activeDocument]);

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
      } else if (!nextId) {
        setHistoryItems([]);
      }
    },
    [closeTab, handleOpenRequest, openTabs, selectedProjectId],
  );

  // Configurable global keyboard shortcut engine
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (matchesShortcut(e, shortcuts.send_request)) {
        e.preventDefault();
        handleSendActiveRequest();
        return;
      }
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

      const targetEl = e.target as HTMLElement | null;
      const inCodeMirror = Boolean(targetEl?.closest?.(".cm-editor"));
      if (
        !settingsOpen &&
        !entitySettings &&
        !inCodeMirror &&
        targetEl?.tagName !== "TEXTAREA"
      ) {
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
    handleSendActiveRequest,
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
          loadHistory(req.id);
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

  const startSidebarResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = sidebarWidth;
    const onMove = (ev: MouseEvent) =>
      setSidebarWidth(startWidth + (ev.clientX - startX));
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const startHistoryResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startHeight = historyHeight;
    const onMove = (ev: MouseEvent) =>
      setHistoryHeight(startHeight - (ev.clientY - startY));
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const activeReqId = activeDocument?.request.id ?? null;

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
        onOpenImportExport={() =>
          setImportExportModal({ mode: "export", target: null })
        }
        openConflictCount={openConflictCount}
        onOpenSync={() => setSyncCenterOpen(true)}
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

      {/* BODY: SIDEBAR + MAIN WORKSPACE */}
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
              onExport={(kind, id, name) =>
                setImportExportModal({
                  mode: "export",
                  target: { kind, id, name },
                })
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
            onCloseAllTabs={() => {
              closeAllTabs();
              setHistoryItems([]);
            }}
            onReorderTabs={reorderTabs}
          />

          <main
            aria-label="Request workspace"
            className="flex min-h-0 flex-1 flex-col overflow-hidden bg-[var(--bg-surface)]"
          >
            {activeDocument ? (
              <RequestEditorPane
                document={activeDocument}
                shortcuts={shortcuts}
                sending={Boolean(activeReqId && sendingByRequest[activeReqId])}
                executionOutput={
                  activeReqId ? (responseByRequest[activeReqId] ?? null) : null
                }
                executionError={
                  activeReqId ? (errorByRequest[activeReqId] ?? null) : null
                }
                onDraftChange={scheduleDraftSave}
                onSave={handleExplicitSave}
                onSaveAs={() => setSaveAsRequest(activeDocument.request)}
                onUndo={handleUndo}
                onRedo={handleRedo}
                onSend={handleSendActiveRequest}
                onCancelSend={handleCancelActiveRequest}
                onResponseUpdated={async () => {
                  if (!activeReqId || !isTauriRuntime()) return;
                  await loadHistory(activeReqId);
                  const currentRespId =
                    responseByRequest[activeReqId]?.response.id;
                  if (currentRespId) {
                    const refreshed =
                      await api.getResponsePreview(currentRespId);
                    setResponseByRequest((r) => ({
                      ...r,
                      [activeReqId]: refreshed,
                    }));
                  }
                }}
                onNotify={setStatusMessage}
              />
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

          {!historyCollapsed && (
            <div
              role="separator"
              aria-orientation="horizontal"
              onMouseDown={startHistoryResize}
              className="h-1 shrink-0 cursor-row-resize bg-transparent transition-colors hover:bg-[var(--accent)]"
            />
          )}

          {/* C. BOTTOM AREA — RESPONSE HISTORY */}
          <ResponseHistoryPanel
            requestId={activeReqId}
            activeResponseId={
              activeReqId
                ? (responseByRequest[activeReqId]?.response.id ?? null)
                : null
            }
            items={historyItems}
            hasMore={historyHasMore}
            loadingMore={historyLoadingMore}
            collapsed={historyCollapsed}
            height={historyHeight}
            onToggleCollapsed={toggleHistory}
            onOpenResponse={async (responseId) => {
              if (!isTauriRuntime() || !activeReqId) return;
              try {
                const preview = await api.getResponsePreview(responseId);
                setResponseByRequest((r) => ({
                  ...r,
                  [activeReqId]: preview,
                }));
              } catch (err) {
                setStatusMessage(`Failed to open response: ${String(err)}`);
              }
            }}
            onLoadMore={async () => {
              if (!isTauriRuntime() || !activeReqId || historyLoadingMore)
                return;
              setHistoryLoadingMore(true);
              try {
                const oldest = historyItems[historyItems.length - 1];
                const more = await api.listRequestResponses(
                  activeReqId,
                  oldest?.id ?? null,
                  10,
                );
                setHistoryItems((prev) => [...prev, ...more]);
                setHistoryHasMore(more.length === 10);
              } finally {
                setHistoryLoadingMore(false);
              }
            }}
            onToggleSync={async (item) => {
              if (!isTauriRuntime() || !activeReqId) return;
              try {
                const updated = await api.setResponseSyncEnabled(
                  item.id,
                  !item.sync_enabled,
                );
                setHistoryItems((prev) =>
                  prev.map((x) => (x.id === item.id ? updated : x)),
                );
                setStatusMessage(
                  updated.sync_enabled
                    ? "Response marked for optional project synchronization."
                    : "Response kept in local runtime history only.",
                );
              } catch (err) {
                setStatusMessage(`Failed to update sync flag: ${String(err)}`);
              }
            }}
            onExportResponse={async (item) => {
              if (!isTauriRuntime()) return;
              try {
                const json = await api.exportResponseJson(item.id);
                const blob = new Blob([json], { type: "application/json" });
                const url = URL.createObjectURL(blob);
                const a = document.createElement("a");
                a.href = url;
                a.download = `response-${item.status_code}-${item.id.slice(0, 8)}.apioteam-response.json`;
                a.click();
                setTimeout(() => URL.revokeObjectURL(url), 1000);
                setStatusMessage("Exported response JSON.");
              } catch (err) {
                setStatusMessage(`Export failed: ${String(err)}`);
              }
            }}
            onImportResponseJson={async (rawJson) => {
              if (!isTauriRuntime() || !activeReqId) return;
              try {
                const imported = await api.importResponseJson(
                  activeReqId,
                  rawJson,
                );
                await loadHistory(activeReqId);
                const preview = await api.getResponsePreview(imported.id);
                setResponseByRequest((r) => ({
                  ...r,
                  [activeReqId]: preview,
                }));
                setStatusMessage("Imported response into local history.");
              } catch (err) {
                setStatusMessage(`Import failed: ${String(err)}`);
              }
            }}
            onDeleteResponse={async (responseId) => {
              if (!isTauriRuntime() || !activeReqId) return;
              try {
                await api.deleteResponse(responseId);
                setHistoryItems((prev) =>
                  prev.filter((x) => x.id !== responseId),
                );
                if (responseByRequest[activeReqId]?.response.id === responseId) {
                  setResponseByRequest((r) => ({ ...r, [activeReqId]: null }));
                }
                setStatusMessage("Deleted response from history.");
              } catch (err) {
                setStatusMessage(`Delete failed: ${String(err)}`);
              }
            }}
          />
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

      {importExportModal && (
        <ImportExportModal
          tree={tree}
          initialMode={importExportModal.mode}
          initialExportTarget={importExportModal.target}
          onImported={async (summary) => {
            await refreshTree();
            if (activeDocument) {
              try {
                openRequestTab(
                  await api.getRequestDocument(activeDocument.request.id),
                );
              } catch {
                // Active document unchanged or deleted
              }
            }
            setStatusMessage(
              `Imported ${summary.projects_imported} project(s), ${summary.collections_imported} collection(s), ${summary.requests_imported} request(s), ${summary.responses_imported} response(s)` +
                (summary.skipped_count > 0
                  ? ` (${summary.skipped_count} skipped)`
                  : "") +
                ".",
            );
          }}
          onClose={() => setImportExportModal(null)}
        />
      )}
      {syncCenterOpen && (
        <SyncCenterModal
          tree={tree}
          selectedProjectId={selectedProjectId}
          initialTab={openConflictCount > 0 ? "conflicts" : "sync"}
          onSynced={async (msg) => {
            await refreshTree();
            if (activeDocument) {
              try {
                openRequestTab(
                  await api.getRequestDocument(activeDocument.request.id),
                );
              } catch {
                // Active request may have been tombstoned by remote sync
              }
            }
            setStatusMessage(msg);
          }}
          onClose={() => setSyncCenterOpen(false)}
        />
      )}
    </div>
  );
}
