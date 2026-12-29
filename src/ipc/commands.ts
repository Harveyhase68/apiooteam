import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  CollectionEntity,
  KeyboardShortcuts,
  ProjectEntity,
  RelocationReport,
  RequestDocument,
  RequestEntity,
  SecretRef,
  ThemePreference,
  TreeOverview,
  UiSessionPayload,
  UncommittedDraftSummary,
  UndoRedoState,
} from "./types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

export const api = {
  getAppInfo: (): Promise<AppInfo> => invoke<AppInfo>("get_app_info"),

  getTreeOverview: (): Promise<TreeOverview> =>
    invoke<TreeOverview>("get_tree_overview"),

  // Projects
  createProject: (name: string, description?: string): Promise<ProjectEntity> =>
    invoke<ProjectEntity>("create_project", { name, description }),

  getProject: (projectId: string): Promise<ProjectEntity> =>
    invoke<ProjectEntity>("get_project", { projectId }),

  updateProject: (project: ProjectEntity): Promise<ProjectEntity> =>
    invoke<ProjectEntity>("update_project", { project }),

  renameProject: (projectId: string, newName: string): Promise<ProjectEntity> =>
    invoke<ProjectEntity>("rename_project", { projectId, newName }),

  duplicateProject: (
    projectId: string,
    newName: string,
  ): Promise<ProjectEntity> =>
    invoke<ProjectEntity>("duplicate_project", { projectId, newName }),

  deleteProject: (projectId: string): Promise<number> =>
    invoke<number>("delete_project", { projectId }),

  // Collections
  createCollection: (
    projectId: string,
    name: string,
    description?: string,
  ): Promise<CollectionEntity> =>
    invoke<CollectionEntity>("create_collection", {
      projectId,
      name,
      description,
    }),

  getCollection: (collectionId: string): Promise<CollectionEntity> =>
    invoke<CollectionEntity>("get_collection", { collectionId }),

  updateCollection: (collection: CollectionEntity): Promise<CollectionEntity> =>
    invoke<CollectionEntity>("update_collection", { collection }),

  renameCollection: (
    collectionId: string,
    newName: string,
  ): Promise<CollectionEntity> =>
    invoke<CollectionEntity>("rename_collection", { collectionId, newName }),

  duplicateCollection: (
    collectionId: string,
    newName: string,
  ): Promise<CollectionEntity> =>
    invoke<CollectionEntity>("duplicate_collection", { collectionId, newName }),

  reorderCollections: (
    projectId: string,
    orderedIds: string[],
  ): Promise<void> =>
    invoke<void>("reorder_collections", { projectId, orderedIds }),

  deleteCollection: (collectionId: string): Promise<number> =>
    invoke<number>("delete_collection", { collectionId }),

  // Requests
  createRequest: (
    collectionId: string,
    name: string,
    method?: string,
    url?: string,
  ): Promise<RequestEntity> =>
    invoke<RequestEntity>("create_request", {
      collectionId,
      name,
      method,
      url,
    }),

  getRequestDocument: (requestId: string): Promise<RequestDocument> =>
    invoke<RequestDocument>("get_request_document", { requestId }),

  saveRequestDraft: (request: RequestEntity): Promise<UndoRedoState> =>
    invoke<UndoRedoState>("save_request_draft", { request }),

  commitRequest: (request: RequestEntity): Promise<RequestEntity> =>
    invoke<RequestEntity>("commit_request", { request }),

  saveRequestAs: (
    request: RequestEntity,
    targetCollectionId: string,
    newName: string,
  ): Promise<RequestEntity> =>
    invoke<RequestEntity>("save_request_as", {
      request,
      targetCollectionId,
      newName,
    }),

  renameRequest: (requestId: string, newName: string): Promise<RequestEntity> =>
    invoke<RequestEntity>("rename_request", { requestId, newName }),

  duplicateRequest: (
    requestId: string,
    newName: string,
  ): Promise<RequestEntity> =>
    invoke<RequestEntity>("duplicate_request", { requestId, newName }),

  moveRequest: (
    requestId: string,
    targetCollectionId: string,
  ): Promise<RequestEntity> =>
    invoke<RequestEntity>("move_request", { requestId, targetCollectionId }),

  reorderRequests: (
    collectionId: string,
    orderedIds: string[],
  ): Promise<void> =>
    invoke<void>("reorder_requests", { collectionId, orderedIds }),

  undoRequestDraft: (requestId: string): Promise<RequestDocument> =>
    invoke<RequestDocument>("undo_request_draft", { requestId }),

  redoRequestDraft: (requestId: string): Promise<RequestDocument> =>
    invoke<RequestDocument>("redo_request_draft", { requestId }),

  discardRequestDraft: (requestId: string): Promise<void> =>
    invoke<void>("discard_request_draft", { requestId }),

  listUncommittedDrafts: (): Promise<UncommittedDraftSummary[]> =>
    invoke<UncommittedDraftSummary[]>("list_uncommitted_drafts"),

  commitAllDrafts: (): Promise<number> => invoke<number>("commit_all_drafts"),

  discardAllDrafts: (): Promise<void> => invoke<void>("discard_all_drafts"),

  deleteRequest: (requestId: string): Promise<boolean> =>
    invoke<boolean>("delete_request", { requestId }),

  // OS Keyring secrets
  setSecretValue: (secretRef: SecretRef, value: string): Promise<void> =>
    invoke<void>("set_secret_value", { secretRef, value }),

  hasSecretValue: (secretRef: SecretRef): Promise<boolean> =>
    invoke<boolean>("has_secret_value", { secretRef }),

  deleteSecretValue: (secretRef: SecretRef): Promise<void> =>
    invoke<void>("delete_secret_value", { secretRef }),

  // Database, Settings & Session
  checkpointDatabase: (): Promise<void> => invoke<void>("checkpoint_database"),

  relocateDatabase: (
    newPath: string,
    deleteOld: boolean,
  ): Promise<RelocationReport> =>
    invoke<RelocationReport>("relocate_database", { newPath, deleteOld }),

  setThemePreference: (theme: ThemePreference): Promise<void> =>
    invoke<void>("set_theme_preference", { theme }),

  getKeyboardShortcuts: (): Promise<KeyboardShortcuts> =>
    invoke<KeyboardShortcuts>("get_keyboard_shortcuts"),

  saveKeyboardShortcuts: (shortcuts: KeyboardShortcuts): Promise<void> =>
    invoke<void>("save_keyboard_shortcuts", { shortcuts }),

  getUiSession: (): Promise<UiSessionPayload | null> =>
    invoke<UiSessionPayload | null>("get_ui_session"),

  saveUiSession: (session: UiSessionPayload): Promise<void> =>
    invoke<void>("save_ui_session", { session }),
};
