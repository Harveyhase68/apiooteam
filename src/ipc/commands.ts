import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  RequestDocument,
  RequestEntity,
  ThemePreference,
  TreeOverview,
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

  createProject: (name: string, description?: string) =>
    invoke<{ id: string; name: string }>("create_project", {
      name,
      description,
    }),

  createCollection: (projectId: string, name: string, description?: string) =>
    invoke<{ id: string; project_id: string; name: string }>(
      "create_collection",
      {
        projectId,
        name,
        description,
      },
    ),

  createRequest: (
    collectionId: string,
    name: string,
    method?: string,
    url?: string,
  ) =>
    invoke<RequestEntity>("create_request", {
      collectionId,
      name,
      method,
      url,
    }),

  getRequestDocument: (requestId: string): Promise<RequestDocument> =>
    invoke<RequestDocument>("get_request_document", { requestId }),

  saveRequestDraft: (request: RequestEntity): Promise<void> =>
    invoke<void>("save_request_draft", { request }),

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

  discardRequestDraft: (requestId: string): Promise<void> =>
    invoke<void>("discard_request_draft", { requestId }),

  deleteProject: (projectId: string): Promise<number> =>
    invoke<number>("delete_project", { projectId }),

  deleteCollection: (collectionId: string): Promise<number> =>
    invoke<number>("delete_collection", { collectionId }),

  deleteRequest: (requestId: string): Promise<boolean> =>
    invoke<boolean>("delete_request", { requestId }),

  checkpointDatabase: (): Promise<void> => invoke<void>("checkpoint_database"),

  setThemePreference: (theme: ThemePreference): Promise<void> =>
    invoke<void>("set_theme_preference", { theme }),
};
