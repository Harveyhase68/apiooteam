// Shared IPC DTO contracts matching `crates/apio-domain` (verified via Rust `ts-rs`).

export type EntitySaveState =
  | "clean"
  | "new"
  | "draft"
  | "pending_sync"
  | "conflicted";

export type ThemePreference = "system" | "light" | "dark";

export interface AppInfo {
  app_version: string;
  database_path: string;
  is_portable: boolean;
  client_id: string;
  theme: ThemePreference;
}

export interface TreeRequestNode {
  id: string;
  collection_id: string;
  project_id: string;
  name: string;
  method: string;
  save_state: EntitySaveState;
  created_at: string;
}

export interface TreeCollectionNode {
  id: string;
  project_id: string;
  name: string;
  save_state: EntitySaveState;
  created_at: string;
  requests: TreeRequestNode[];
}

export interface TreeProjectNode {
  id: string;
  name: string;
  save_state: EntitySaveState;
  created_at: string;
  collections: TreeCollectionNode[];
}

export interface TreeOverview {
  projects: TreeProjectNode[];
}

export interface HttpMethodDto {
  kind:
    | "get"
    | "post"
    | "put"
    | "patch"
    | "delete"
    | "head"
    | "options"
    | "trace"
    | "connect"
    | "custom";
  value?: string;
}

export interface RequestEntity {
  id: string;
  collection_id: string;
  project_id: string;
  name: string;
  description: string;
  sort_order: number;
  method: HttpMethodDto;
  url: string;
  query_params: unknown[];
  headers: unknown[];
  auth: { type: string; [key: string]: unknown };
  body: { type: string; [key: string]: unknown };
  settings: {
    timeout_ms: number | null;
    follow_redirects: boolean | null;
    max_redirects: number | null;
    encode_url: boolean;
    tls_override: unknown | null;
    proxy_override: unknown | null;
  };
  revision: number;
  created_at: string;
  updated_at: string;
  updated_by: string;
  deleted: boolean;
}

export interface RequestDocument {
  request: RequestEntity;
  has_draft: boolean;
  save_state: EntitySaveState;
  project_name: string;
  collection_name: string;
}
