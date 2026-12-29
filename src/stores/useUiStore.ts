import { create } from "zustand";
import type {
  AppInfo,
  RequestDocument,
  ThemePreference,
  TreeOverview,
} from "../ipc/types";

export interface OpenTab {
  requestId: string;
  title: string;
  method: string;
  projectName: string;
  collectionName: string;
}

interface UiState {
  appInfo: AppInfo | null;
  tree: TreeOverview;
  theme: ThemePreference;
  sidebarCollapsed: boolean;
  historyCollapsed: boolean;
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
  toggleSidebar: () => void;
  toggleHistory: () => void;
  toggleProjectExpanded: (projectId: string) => void;
  toggleCollectionExpanded: (collectionId: string) => void;
  selectProject: (projectId: string | null) => void;
  selectCollection: (projectId: string, collectionId: string) => void;
  openRequestTab: (doc: RequestDocument) => void;
  setActiveDocument: (doc: RequestDocument | null) => void;
  closeTab: (requestId: string) => void;
  setStatusMessage: (msg: string | null) => void;
}

export const useUiStore = create<UiState>((set) => ({
  appInfo: null,
  tree: { projects: [] },
  theme: "system",
  sidebarCollapsed: false,
  historyCollapsed: false,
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
      for (const proj of tree.projects) {
        if (!(proj.id in expandedProjects)) expandedProjects[proj.id] = true;
        for (const col of proj.collections) {
          if (!(col.id in expandedCollections)) expandedCollections[col.id] = true;
        }
      }
      return { tree, expandedProjects, expandedCollections };
    }),

  setTheme: (theme) => set({ theme }),
  toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
  toggleHistory: () => set((s) => ({ historyCollapsed: !s.historyCollapsed })),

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
      const openTabs = exists
        ? s.openTabs.map((t) =>
            t.requestId === doc.request.id
              ? {
                  ...t,
                  title: doc.request.name,
                  method,
                  projectName: doc.project_name,
                  collectionName: doc.collection_name,
                }
              : t,
          )
        : [
            ...s.openTabs,
            {
              requestId: doc.request.id,
              title: doc.request.name,
              method,
              projectName: doc.project_name,
              collectionName: doc.collection_name,
            },
          ];
      return {
        openTabs,
        activeDocument: doc,
        selectedProjectId: doc.request.project_id,
        selectedCollectionId: doc.request.collection_id,
        selectedRequestId: doc.request.id,
      };
    }),

  setActiveDocument: (activeDocument) => set({ activeDocument }),

  closeTab: (requestId) =>
    set((s) => {
      const nextTabs = s.openTabs.filter((t) => t.requestId !== requestId);
      const closingActive = s.selectedRequestId === requestId;
      const fallback = nextTabs[nextTabs.length - 1] ?? null;
      return {
        openTabs: nextTabs,
        selectedRequestId: closingActive
          ? fallback?.requestId ?? null
          : s.selectedRequestId,
        activeDocument: closingActive ? null : s.activeDocument,
      };
    }),

  setStatusMessage: (statusMessage) => set({ statusMessage }),
}));
