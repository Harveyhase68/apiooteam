import { create } from "zustand";
import {
  DEFAULT_SHORTCUTS,
  type AppInfo,
  type EntitySaveState,
  type KeyboardShortcuts,
  type RequestDocument,
  type ThemePreference,
  type TreeOverview,
  type UiSessionPayload,
} from "../ipc/types";

export interface OpenTab {
  requestId: string;
  title: string;
  method: string;
  projectName: string;
  collectionName: string;
  saveState: EntitySaveState;
}

interface UiState {
  appInfo: AppInfo | null;
  tree: TreeOverview;
  theme: ThemePreference;
  shortcuts: KeyboardShortcuts;
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  historyCollapsed: boolean;
  historyHeight: number;
  expandedProjects: Record<string, boolean>;
  expandedCollections: Record<string, boolean>;
  selectedProjectId: string | null;
  selectedCollectionId: string | null;
  selectedRequestId: string | null;
  openTabs: OpenTab[];
  activeDocument: RequestDocument | null;
  statusMessage: string | null;

  setAppInfo: (info: AppInfo) => void;
  setTree: (tree: TreeOverview) => void;
  setTheme: (theme: ThemePreference) => void;
  setShortcuts: (shortcuts: KeyboardShortcuts) => void;
  toggleSidebar: () => void;
  setSidebarWidth: (width: number) => void;
  toggleHistory: () => void;
  setHistoryHeight: (height: number) => void;
  toggleProjectExpanded: (projectId: string) => void;
  toggleCollectionExpanded: (collectionId: string) => void;
  selectProject: (projectId: string | null) => void;
  selectCollection: (projectId: string, collectionId: string) => void;
  openRequestTab: (doc: RequestDocument) => void;
  setActiveDocument: (doc: RequestDocument | null) => void;
  closeTab: (requestId: string) => string | null;
  closeOtherTabs: (keepRequestId: string) => void;
  closeAllTabs: () => void;
  reorderTabs: (fromIndex: number, toIndex: number) => void;
  cycleTab: (direction: 1 | -1) => string | null;
  applySessionLayout: (session: UiSessionPayload) => void;
  exportSessionPayload: () => UiSessionPayload;
  setStatusMessage: (msg: string | null) => void;
}

export const useUiStore = create<UiState>((set, get) => ({
  appInfo: null,
  tree: { projects: [] },
  theme: "system",
  shortcuts: DEFAULT_SHORTCUTS,
  sidebarCollapsed: false,
  sidebarWidth: 268,
  historyCollapsed: false,
  historyHeight: 168,
  expandedProjects: {},
  expandedCollections: {},
  selectedProjectId: null,
  selectedCollectionId: null,
  selectedRequestId: null,
  openTabs: [],
  activeDocument: null,
  statusMessage: null,

  setAppInfo: (appInfo) => set({ appInfo, theme: appInfo.theme }),

  setTree: (tree) =>
    set((state) => {
      const expandedProjects = { ...state.expandedProjects };
      const expandedCollections = { ...state.expandedCollections };
      const reqMeta = new Map<
        string,
        {
          name: string;
          method: string;
          saveState: EntitySaveState;
          projectName: string;
          collectionName: string;
        }
      >();

      for (const proj of tree.projects) {
        if (!(proj.id in expandedProjects)) expandedProjects[proj.id] = true;
        for (const col of proj.collections) {
          if (!(col.id in expandedCollections))
            expandedCollections[col.id] = true;
          for (const req of col.requests) {
            reqMeta.set(req.id, {
              name: req.name,
              method: req.method,
              saveState: req.save_state,
              projectName: proj.name,
              collectionName: col.name,
            });
          }
        }
      }

      // Sync open tab labels & drop tabs whose requests were deleted
      const openTabs = state.openTabs
        .filter((t) => reqMeta.has(t.requestId))
        .map((t) => {
          const meta = reqMeta.get(t.requestId)!;
          return {
            ...t,
            title: meta.name,
            method: meta.method,
            saveState: meta.saveState,
            projectName: meta.projectName,
            collectionName: meta.collectionName,
          };
        });

      const activeStillExists =
        state.selectedRequestId && reqMeta.has(state.selectedRequestId);

      return {
        tree,
        expandedProjects,
        expandedCollections,
        openTabs,
        selectedRequestId: activeStillExists
          ? state.selectedRequestId
          : openTabs[openTabs.length - 1]?.requestId ?? null,
        activeDocument: activeStillExists ? state.activeDocument : null,
      };
    }),

  setTheme: (theme) => set({ theme }),
  setShortcuts: (shortcuts) => set({ shortcuts }),
  toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
  setSidebarWidth: (width) =>
    set({ sidebarWidth: Math.max(200, Math.min(480, Math.round(width))) }),
  toggleHistory: () => set((s) => ({ historyCollapsed: !s.historyCollapsed })),
  setHistoryHeight: (height) =>
    set({ historyHeight: Math.max(96, Math.min(420, Math.round(height))) }),

  toggleProjectExpanded: (projectId) =>
    set((s) => ({
      expandedProjects: {
        ...s.expandedProjects,
        [projectId]: !s.expandedProjects[projectId],
      },
    })),

  toggleCollectionExpanded: (collectionId) =>
    set((s) => ({
      expandedCollections: {
        ...s.expandedCollections,
        [collectionId]: !s.expandedCollections[collectionId],
      },
    })),

  selectProject: (projectId) =>
    set({ selectedProjectId: projectId, selectedCollectionId: null }),

  selectCollection: (projectId, collectionId) =>
    set({ selectedProjectId: projectId, selectedCollectionId: collectionId }),

  openRequestTab: (doc) =>
    set((s) => {
      const method =
        doc.request.method.kind === "custom"
          ? doc.request.method.value ?? "CUSTOM"
          : doc.request.method.kind.toUpperCase();
      const exists = s.openTabs.some((t) => t.requestId === doc.request.id);
      const tabEntry: OpenTab = {
        requestId: doc.request.id,
        title: doc.request.name,
        method,
        projectName: doc.project_name,
        collectionName: doc.collection_name,
        saveState: doc.save_state,
      };
      const openTabs = exists
        ? s.openTabs.map((t) => (t.requestId === doc.request.id ? tabEntry : t))
        : [...s.openTabs, tabEntry];

      return {
        openTabs,
        activeDocument: doc,
        selectedProjectId: doc.request.project_id,
        selectedCollectionId: doc.request.collection_id,
        selectedRequestId: doc.request.id,
      };
    }),

  setActiveDocument: (activeDocument) =>
    set((s) => {
      if (!activeDocument) return { activeDocument: null };
      const method =
        activeDocument.request.method.kind === "custom"
          ? activeDocument.request.method.value ?? "CUSTOM"
          : activeDocument.request.method.kind.toUpperCase();
      const openTabs = s.openTabs.map((t) =>
        t.requestId === activeDocument.request.id
          ? {
              ...t,
              title: activeDocument.request.name,
              method,
              saveState: activeDocument.save_state,
            }
          : t,
      );
      return { activeDocument, openTabs };
    }),

  closeTab: (requestId) => {
    const s = get();
    const idx = s.openTabs.findIndex((t) => t.requestId === requestId);
    const nextTabs = s.openTabs.filter((t) => t.requestId !== requestId);
    const closingActive = s.selectedRequestId === requestId;
    const nextActive = closingActive
      ? nextTabs[Math.min(idx, nextTabs.length - 1)]?.requestId ?? null
      : s.selectedRequestId;

    set({
      openTabs: nextTabs,
      selectedRequestId: nextActive,
      activeDocument: closingActive ? null : s.activeDocument,
    });
    return nextActive;
  },

  closeOtherTabs: (keepRequestId) =>
    set((s) => ({
      openTabs: s.openTabs.filter((t) => t.requestId === keepRequestId),
      selectedRequestId: keepRequestId,
    })),

  closeAllTabs: () =>
    set({
      openTabs: [],
      selectedRequestId: null,
      activeDocument: null,
    }),

  reorderTabs: (fromIndex, toIndex) =>
    set((s) => {
      if (
        fromIndex === toIndex ||
        fromIndex < 0 ||
        toIndex < 0 ||
        fromIndex >= s.openTabs.length ||
        toIndex >= s.openTabs.length
      ) {
        return s;
      }
      const next = [...s.openTabs];
      const [moved] = next.splice(fromIndex, 1);
      next.splice(toIndex, 0, moved);
      return { openTabs: next };
    }),

  cycleTab: (direction) => {
    const { openTabs, selectedRequestId } = get();
    if (openTabs.length <= 1) return null;
    const idx = openTabs.findIndex((t) => t.requestId === selectedRequestId);
    const current = idx === -1 ? 0 : idx;
    const nextIdx = (current + direction + openTabs.length) % openTabs.length;
    return openTabs[nextIdx].requestId;
  },

  applySessionLayout: (session) =>
    set({
      sidebarWidth: Math.max(200, Math.min(480, session.sidebarWidth || 268)),
      historyHeight: Math.max(96, Math.min(420, session.historyHeight || 168)),
      sidebarCollapsed: Boolean(session.sidebarCollapsed),
      historyCollapsed: Boolean(session.historyCollapsed),
    }),

  exportSessionPayload: () => {
    const s = get();
    return {
      openTabIds: s.openTabs.map((t) => t.requestId),
      activeRequestId: s.selectedRequestId,
      sidebarWidth: s.sidebarWidth,
      historyHeight: s.historyHeight,
      sidebarCollapsed: s.sidebarCollapsed,
      historyCollapsed: s.historyCollapsed,
    };
  },

  setStatusMessage: (statusMessage) => set({ statusMessage }),
}));
