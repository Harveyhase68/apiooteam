import { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  Edit3,
  Folder,
  FolderOpen,
  MoreHorizontal,
  Plus,
  Search,
  Sliders,
  Trash2,
} from "lucide-react";
import { methodColor, SaveStateDot } from "../../components/SaveStateDot";
import type { TreeOverview } from "../../ipc/types";

export type TreeContextTarget =
  | { kind: "project"; id: string; name: string }
  | { kind: "collection"; id: string; projectId: string; name: string }
  | {
      kind: "request";
      id: string;
      collectionId: string;
      projectId: string;
      name: string;
      hasDraft: boolean;
    };

interface DragPayload {
  kind: "collection" | "request";
  id: string;
  projectId: string;
  collectionId?: string;
}

interface ProjectTreeProps {
  tree: TreeOverview;
  width: number;
  expandedProjects: Record<string, boolean>;
  expandedCollections: Record<string, boolean>;
  selectedProjectId: string | null;
  selectedCollectionId: string | null;
  selectedRequestId: string | null;
  onToggleProject: (id: string) => void;
  onToggleCollection: (id: string) => void;
  onSelectProject: (id: string) => void;
  onSelectCollection: (projectId: string, collectionId: string) => void;
  onOpenRequest: (id: string) => void;
  onCreateCollection: (projectId: string) => void;
  onCreateRequest: (projectId: string, collectionId: string) => void;
  onOpenEntitySettings: (kind: "project" | "collection", id: string) => void;
  onExport: (kind: "project" | "collection" | "request", id: string, name: string) => void;
  onRename: (kind: "project" | "collection" | "request", id: string, newName: string) => void;
  onDuplicate: (kind: "project" | "collection" | "request", id: string, name: string) => void;
  onDelete: (kind: "project" | "collection" | "request", id: string, name: string) => void;
  onSaveRequestAs: (requestId: string) => void;
  onDiscardRequestDraft: (requestId: string) => void;
  onMoveRequest: (requestId: string, targetCollectionId: string) => void;
  onReorderRequests: (collectionId: string, orderedIds: string[]) => void;
  onReorderCollections: (projectId: string, orderedIds: string[]) => void;
}

export function ProjectTree({
  tree,
  width,
  expandedProjects,
  expandedCollections,
  selectedProjectId,
  selectedCollectionId,
  selectedRequestId,
  onToggleProject,
  onToggleCollection,
  onSelectProject,
  onSelectCollection,
  onOpenRequest,
  onCreateCollection,
  onCreateRequest,
  onOpenEntitySettings,
  onExport,
  onRename,
  onDuplicate,
  onDelete,
  onSaveRequestAs,
  onDiscardRequestDraft,
  onMoveRequest,
  onReorderRequests,
  onReorderCollections,
}: ProjectTreeProps) {
  const [filter, setFilter] = useState("");
  const [dragItem, setDragItem] = useState<DragPayload | null>(null);
  const [dropHighlightId, setDropHighlightId] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<{
    kind: "project" | "collection" | "request";
    id: string;
    value: string;
  } | null>(null);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    target: TreeContextTarget;
  } | null>(null);

  const normalizedFilter = filter.trim().toLowerCase();

  const submitRename = () => {
    if (!renaming) return;
    const trimmed = renaming.value.trim();
    if (trimmed) {
      onRename(renaming.kind, renaming.id, trimmed);
    }
    setRenaming(null);
  };

  const openMenu = (e: React.MouseEvent, target: TreeContextTarget) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({ x: e.clientX, y: e.clientY, target });
  };

  const handleDropOnCollection = (
    targetProjectId: string,
    targetCollectionId: string,
    projectCollections: { id: string }[],
  ) => {
    setDropHighlightId(null);
    if (!dragItem) return;

    if (dragItem.kind === "request") {
      if (dragItem.collectionId !== targetCollectionId) {
        onMoveRequest(dragItem.id, targetCollectionId);
      }
    } else if (
      dragItem.kind === "collection" &&
      dragItem.projectId === targetProjectId &&
      dragItem.id !== targetCollectionId
    ) {
      const ids = projectCollections.map((c) => c.id);
      const from = ids.indexOf(dragItem.id);
      const to = ids.indexOf(targetCollectionId);
      if (from !== -1 && to !== -1) {
        ids.splice(from, 1);
        ids.splice(to, 0, dragItem.id);
        onReorderCollections(targetProjectId, ids);
      }
    }
    setDragItem(null);
  };

  const handleDropOnRequest = (
    targetCollectionId: string,
    targetRequestId: string,
    collectionRequests: { id: string }[],
  ) => {
    setDropHighlightId(null);
    if (!dragItem || dragItem.kind !== "request") return;

    if (dragItem.collectionId !== targetCollectionId) {
      onMoveRequest(dragItem.id, targetCollectionId);
    } else if (dragItem.id !== targetRequestId) {
      const ids = collectionRequests.map((r) => r.id);
      const from = ids.indexOf(dragItem.id);
      const to = ids.indexOf(targetRequestId);
      if (from !== -1 && to !== -1) {
        ids.splice(from, 1);
        ids.splice(to, 0, dragItem.id);
        onReorderRequests(targetCollectionId, ids);
      }
    }
    setDragItem(null);
  };

  return (
    <aside
      aria-label="Project tree"
      style={{ width }}
      className="flex shrink-0 flex-col border-r border-[var(--border-subtle)] bg-[var(--bg-surface)]"
    >
      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-3 py-2 text-[11px] font-semibold tracking-wider text-[var(--text-muted)] uppercase">
        <span>Projects</span>
        <span>{tree.projects.length}</span>
      </div>

      {/* Tree Filter */}
      <div className="border-b border-[var(--border-subtle)] px-2 py-1.5">
        <div className="flex items-center gap-1.5 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 focus-within:border-[var(--accent)]">
          <Search className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
          <input
            aria-label="Filter projects and requests"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Filter tree..."
            className="w-full bg-transparent text-xs outline-none placeholder:text-[var(--text-muted)]"
          />
        </div>
      </div>

      {/* 3-Level Hierarchy: Project -> Collection -> Request */}
      <div className="flex-1 overflow-y-auto p-1.5">
        {tree.projects.length === 0 ? (
          <div className="px-3 py-8 text-center text-xs text-[var(--text-muted)]">
            No projects yet. Click <strong>+ Project</strong> in the toolbar to
            start locally.
          </div>
        ) : (
          tree.projects.map((project) => {
            const projMatches =
              !normalizedFilter ||
              project.name.toLowerCase().includes(normalizedFilter);
            const matchingCollections = project.collections.filter((col) => {
              if (projMatches) return true;
              if (col.name.toLowerCase().includes(normalizedFilter)) return true;
              return col.requests.some(
                (r) =>
                  r.name.toLowerCase().includes(normalizedFilter) ||
                  r.method.toLowerCase().includes(normalizedFilter),
              );
            });

            if (!projMatches && matchingCollections.length === 0) return null;

            const projOpen =
              normalizedFilter.length > 0 ||
              (expandedProjects[project.id] ?? true);
            const isRenamingProj =
              renaming?.kind === "project" && renaming.id === project.id;

            return (
              <div key={project.id} className="mb-1">
                <div
                  onContextMenu={(e) =>
                    openMenu(e, {
                      kind: "project",
                      id: project.id,
                      name: project.name,
                    })
                  }
                  className={`group flex items-center gap-1 rounded px-1.5 py-1 text-xs font-medium hover:bg-[var(--bg-subtle)] ${
                    selectedProjectId === project.id && !selectedCollectionId
                      ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                      : ""
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => onToggleProject(project.id)}
                    className="rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--bg-hover)]"
                  >
                    {projOpen ? (
                      <ChevronDown className="h-3.5 w-3.5" />
                    ) : (
                      <ChevronRight className="h-3.5 w-3.5" />
                    )}
                  </button>

                  {isRenamingProj ? (
                    <input
                      autoFocus
                      value={renaming.value}
                      onChange={(e) =>
                        setRenaming({ ...renaming, value: e.target.value })
                      }
                      onBlur={submitRename}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") submitRename();
                        if (e.key === "Escape") setRenaming(null);
                      }}
                      className="flex-1 rounded border border-[var(--accent)] bg-[var(--bg-surface)] px-1 py-0.5 text-xs outline-none"
                    />
                  ) : (
                    <button
                      type="button"
                      onClick={() => onSelectProject(project.id)}
                      onDoubleClick={() =>
                        setRenaming({
                          kind: "project",
                          id: project.id,
                          value: project.name,
                        })
                      }
                      className="flex flex-1 items-center gap-1.5 truncate text-left"
                    >
                      <span className="truncate">{project.name}</span>
                    </button>
                  )}

                  <SaveStateDot state={project.save_state} />
                  <button
                    type="button"
                    aria-label={`Project menu for ${project.name}`}
                    onClick={(e) =>
                      openMenu(e, {
                        kind: "project",
                        id: project.id,
                        name: project.name,
                      })
                    }
                    className="rounded p-0.5 opacity-0 hover:bg-[var(--bg-hover)] group-hover:opacity-100"
                  >
                    <MoreHorizontal className="h-3.5 w-3.5" />
                  </button>
                </div>

                {projOpen && (
                  <div className="ml-3 border-l border-[var(--border-subtle)] pl-1.5">
                    {matchingCollections.map((collection) => {
                      const colMatches =
                        projMatches ||
                        collection.name
                          .toLowerCase()
                          .includes(normalizedFilter);
                      const visibleRequests = colMatches
                        ? collection.requests
                        : collection.requests.filter(
                            (r) =>
                              r.name
                                .toLowerCase()
                                .includes(normalizedFilter) ||
                              r.method
                                .toLowerCase()
                                .includes(normalizedFilter),
                          );

                      const colOpen =
                        normalizedFilter.length > 0 ||
                        (expandedCollections[collection.id] ?? true);
                      const isRenamingCol =
                        renaming?.kind === "collection" &&
                        renaming.id === collection.id;

                      return (
                        <div key={collection.id} className="mt-0.5">
                          <div
                            draggable
                            onDragStart={(e) => {
                              e.stopPropagation();
                              setDragItem({
                                kind: "collection",
                                id: collection.id,
                                projectId: project.id,
                              });
                            }}
                            onDragOver={(e) => {
                              e.preventDefault();
                              setDropHighlightId(collection.id);
                            }}
                            onDragLeave={() => setDropHighlightId(null)}
                            onDrop={(e) => {
                              e.preventDefault();
                              handleDropOnCollection(
                                project.id,
                                collection.id,
                                project.collections,
                              );
                            }}
                            onDragEnd={() => {
                              setDragItem(null);
                              setDropHighlightId(null);
                            }}
                            onContextMenu={(e) =>
                              openMenu(e, {
                                kind: "collection",
                                id: collection.id,
                                projectId: project.id,
                                name: collection.name,
                              })
                            }
                            className={`group flex items-center gap-1 rounded px-1.5 py-1 text-xs hover:bg-[var(--bg-subtle)] ${
                              dropHighlightId === collection.id
                                ? "ring-1 ring-[var(--accent)] bg-[var(--accent-soft)]"
                                : selectedCollectionId === collection.id &&
                                    !selectedRequestId
                                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                                  : ""
                            }`}
                          >
                            <button
                              type="button"
                              onClick={() => onToggleCollection(collection.id)}
                              className="rounded p-0.5 text-[var(--text-muted)]"
                            >
                              {colOpen ? (
                                <FolderOpen className="h-3.5 w-3.5" />
                              ) : (
                                <Folder className="h-3.5 w-3.5" />
                              )}
                            </button>

                            {isRenamingCol ? (
                              <input
                                autoFocus
                                value={renaming.value}
                                onChange={(e) =>
                                  setRenaming({
                                    ...renaming,
                                    value: e.target.value,
                                  })
                                }
                                onBlur={submitRename}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") submitRename();
                                  if (e.key === "Escape") setRenaming(null);
                                }}
                                className="flex-1 rounded border border-[var(--accent)] bg-[var(--bg-surface)] px-1 py-0.5 text-xs outline-none"
                              />
                            ) : (
                              <button
                                type="button"
                                onClick={() =>
                                  onSelectCollection(project.id, collection.id)
                                }
                                onDoubleClick={() =>
                                  setRenaming({
                                    kind: "collection",
                                    id: collection.id,
                                    value: collection.name,
                                  })
                                }
                                className="flex-1 truncate text-left"
                              >
                                {collection.name}
                              </button>
                            )}

                            <SaveStateDot state={collection.save_state} />
                            <button
                              type="button"
                              aria-label={`Collection menu for ${collection.name}`}
                              onClick={(e) =>
                                openMenu(e, {
                                  kind: "collection",
                                  id: collection.id,
                                  projectId: project.id,
                                  name: collection.name,
                                })
                              }
                              className="rounded p-0.5 opacity-0 hover:bg-[var(--bg-hover)] group-hover:opacity-100"
                            >
                              <MoreHorizontal className="h-3.5 w-3.5" />
                            </button>
                          </div>

                          {colOpen && (
                            <div className="ml-3 space-y-0.5 pl-1">
                              {visibleRequests.map((req) => {
                                const isRenamingReq =
                                  renaming?.kind === "request" &&
                                  renaming.id === req.id;

                                return (
                                  <div
                                    key={req.id}
                                    draggable={!isRenamingReq}
                                    onMouseDown={(e) => {
                                      if (e.button === 0 && !isRenamingReq) {
                                        onOpenRequest(req.id);
                                      }
                                    }}
                                    onClick={() => {
                                      if (!isRenamingReq) onOpenRequest(req.id);
                                    }}
                                    onDragStart={(e) => {
                                      e.stopPropagation();
                                      e.dataTransfer.effectAllowed = "move";
                                      e.dataTransfer.setData("text/plain", req.id);
                                      setDragItem({
                                        kind: "request",
                                        id: req.id,
                                        projectId: project.id,
                                        collectionId: collection.id,
                                      });
                                    }}
                                    onDragOver={(e) => {
                                      e.preventDefault();
                                      setDropHighlightId(req.id);
                                    }}
                                    onDragLeave={() => setDropHighlightId(null)}
                                    onDrop={(e) => {
                                      e.preventDefault();
                                      e.stopPropagation();
                                      handleDropOnRequest(
                                        collection.id,
                                        req.id,
                                        collection.requests,
                                      );
                                    }}
                                    onDragEnd={() => {
                                      setDragItem(null);
                                      setDropHighlightId(null);
                                    }}
                                    onContextMenu={(e) =>
                                      openMenu(e, {
                                        kind: "request",
                                        id: req.id,
                                        collectionId: collection.id,
                                        projectId: project.id,
                                        name: req.name,
                                        hasDraft: req.save_state === "draft",
                                      })
                                    }
                                    className={`group flex cursor-pointer select-none items-center gap-1 rounded px-1.5 py-1 text-xs hover:bg-[var(--bg-subtle)] ${
                                      dropHighlightId === req.id
                                        ? "border-t-2 border-[var(--accent)]"
                                        : ""
                                    } ${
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

                                    {isRenamingReq ? (
                                      <input
                                        autoFocus
                                        value={renaming.value}
                                        onMouseDown={(e) => e.stopPropagation()}
                                        onClick={(e) => e.stopPropagation()}
                                        onChange={(e) =>
                                          setRenaming({
                                            ...renaming,
                                            value: e.target.value,
                                          })
                                        }
                                        onBlur={submitRename}
                                        onKeyDown={(e) => {
                                          if (e.key === "Enter") submitRename();
                                          if (e.key === "Escape")
                                            setRenaming(null);
                                        }}
                                        className="flex-1 rounded border border-[var(--accent)] bg-[var(--bg-surface)] px-1 py-0.5 text-xs outline-none"
                                      />
                                    ) : (
                                      <button
                                        type="button"
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          onOpenRequest(req.id);
                                        }}
                                        className="flex-1 truncate text-left"
                                      >
                                        {req.name}
                                      </button>
                                    )}

                                    <SaveStateDot state={req.save_state} />
                                    <button
                                      type="button"
                                      aria-label={`Request menu for ${req.name}`}
                                      onMouseDown={(e) => e.stopPropagation()}
                                      onClick={(e) =>
                                        openMenu(e, {
                                          kind: "request",
                                          id: req.id,
                                          collectionId: collection.id,
                                          projectId: project.id,
                                          name: req.name,
                                          hasDraft: req.save_state === "draft",
                                        })
                                      }
                                      className="rounded p-0.5 opacity-0 hover:bg-[var(--bg-hover)] group-hover:opacity-100"
                                    >
                                      <MoreHorizontal className="h-3.5 w-3.5" />
                                    </button>
                                  </div>
                                );
                              })}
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

      {/* Context Menu */}
      {menu && (
        <>
          <div
            className="fixed inset-0 z-40"
            onClick={() => setMenu(null)}
            onContextMenu={(e) => {
              e.preventDefault();
              setMenu(null);
            }}
          />
          <div
            style={{ left: menu.x, top: menu.y }}
            className="fixed z-50 w-52 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 shadow-xl"
          >
            {menu.target.kind === "project" && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    const id = menu.target.id;
                    setMenu(null);
                    onCreateCollection(id);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <Plus className="h-3.5 w-3.5" /> New Collection
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const id = menu.target.id;
                    setMenu(null);
                    onOpenEntitySettings("project", id);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <Sliders className="h-3.5 w-3.5" /> Settings &amp; Variables
                </button>
              </>
            )}

            {menu.target.kind === "collection" && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    const t = menu.target;
                    setMenu(null);
                    if (t.kind === "collection") {
                      onCreateRequest(t.projectId, t.id);
                    }
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <Plus className="h-3.5 w-3.5" /> New Request
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const id = menu.target.id;
                    setMenu(null);
                    onOpenEntitySettings("collection", id);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <Sliders className="h-3.5 w-3.5" /> Settings &amp; Variables
                </button>
              </>
            )}

            {menu.target.kind === "request" && (
              <>
                <button
                  type="button"
                  onClick={() => {
                    const id = menu.target.id;
                    setMenu(null);
                    onSaveRequestAs(id);
                  }}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
                >
                  <Copy className="h-3.5 w-3.5" /> Save As...
                </button>
                {menu.target.hasDraft && (
                  <button
                    type="button"
                    onClick={() => {
                      const id = menu.target.id;
                      setMenu(null);
                      onDiscardRequestDraft(id);
                    }}
                    className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-amber-600 hover:bg-[var(--bg-subtle)]"
                  >
                    Discard Draft
                  </button>
                )}
              </>
            )}

            <div className="my-1 border-t border-[var(--border-subtle)]" />

            <button
              type="button"
              onClick={() => {
                const t = menu.target;
                setMenu(null);
                onExport(t.kind, t.id, t.name);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
            >
              <Copy className="h-3.5 w-3.5" /> Export JSON...
            </button>

            <button
              type="button"
              onClick={() => {
                const t = menu.target;
                setMenu(null);
                setRenaming({ kind: t.kind, id: t.id, value: t.name });
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
            >
              <Edit3 className="h-3.5 w-3.5" /> Rename
            </button>

            <button
              type="button"
              onClick={() => {
                const t = menu.target;
                setMenu(null);
                onDuplicate(t.kind, t.id, t.name);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs hover:bg-[var(--bg-subtle)]"
            >
              <Copy className="h-3.5 w-3.5" /> Duplicate
            </button>

            <div className="my-1 border-t border-[var(--border-subtle)]" />

            <button
              type="button"
              onClick={() => {
                const t = menu.target;
                setMenu(null);
                onDelete(t.kind, t.id, t.name);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-[var(--danger)] hover:bg-[var(--bg-subtle)]"
            >
              <Trash2 className="h-3.5 w-3.5" /> Delete
            </button>
          </div>
        </>
      )}
    </aside>
  );
}
