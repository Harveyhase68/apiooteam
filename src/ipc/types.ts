// Shared IPC DTO contracts matching `crates/apio-domain`.

export type EntityKind = "project" | "collection" | "request" | "response";

export type EntitySaveState =
  | "clean"
  | "new"
  | "draft"
  | "pending_sync"
  | "conflicted";

export type ThemePreference = "system" | "light" | "dark";

export type SecretScope =
  | "project_variable"
  | "collection_variable"
  | "request_auth"
  | "collection_auth"
  | "storage_provider"
  | "tls_client_cert"
  | "proxy_auth";

export interface SecretRef {
  scope: SecretScope;
  key: string;
}

export interface VariableDto {
  id: string;
  name: string;
  enabled: boolean;
  is_secret: boolean;
  value: string | null;
  secret_ref: SecretRef | null;
  description: string | null;
}

export interface TlsSettingsDto {
  verify_certificates: boolean;
  custom_ca_pem_path: string | null;
  client_cert_pem_path: string | null;
  client_key_ref: SecretRef | null;
}

export interface ProxySettingsDto {
  mode: "system" | "direct" | "custom";
  url: string | null;
  auth_ref: SecretRef | null;
  no_proxy: string[];
}

export interface ProjectSettingsDto {
  default_headers: unknown[];
  default_timeout_ms: number | null;
  follow_redirects: boolean | null;
  max_redirects: number | null;
  tls: TlsSettingsDto;
  proxy: ProxySettingsDto;
}

export interface ProjectEntity {
  id: string;
  name: string;
  description: string;
  variables: VariableDto[];
  settings: ProjectSettingsDto;
  revision: number;
  created_at: string;
  updated_at: string;
  updated_by: string;
  deleted: boolean;
}

export interface CollectionSettingsDto {
  default_auth: unknown | null;
  default_headers: unknown[];
  tls_override: TlsSettingsDto | null;
}

export interface CollectionEntity {
  id: string;
  project_id: string;
  name: string;
  description: string;
  sort_order: number;
  variables: VariableDto[];
  settings: CollectionSettingsDto;
  revision: number;
  created_at: string;
  updated_at: string;
  updated_by: string;
  deleted: boolean;
}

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
  can_undo: boolean;
  can_redo: boolean;
}

export interface UndoRedoState {
  can_undo: boolean;
  can_redo: boolean;
}

export interface UncommittedDraftSummary {
  entity_type: EntityKind;
  entity_id: string;
  name: string;
  project_id: string;
  project_name: string;
  updated_at: string;
}

export interface KeyboardShortcuts {
  new_project: string;
  new_collection: string;
  new_request: string;
  save: string;
  save_as: string;
  next_tab: string;
  prev_tab: string;
  close_tab: string;
  send_request: string;
  undo: string;
  redo: string;
  toggle_history: string;
  open_settings: string;
}

export const DEFAULT_SHORTCUTS: KeyboardShortcuts = {
  new_project: "Ctrl+Shift+P",
  new_collection: "Ctrl+Shift+N",
  new_request: "Ctrl+N",
  save: "Ctrl+S",
  save_as: "Ctrl+Shift+S",
  next_tab: "Ctrl+Tab",
  prev_tab: "Ctrl+Shift+Tab",
  close_tab: "Ctrl+W",
  send_request: "Ctrl+Enter",
  undo: "Ctrl+Z",
  redo: "Ctrl+Shift+Z",
  toggle_history: "Ctrl+J",
  open_settings: "Ctrl+,",
};

export interface RelocationReport {
  old_path: string;
  new_path: string;
  verified_projects: number;
  verified_collections: number;
  verified_requests: number;
  verified_blobs: number;
}

export interface UiSessionPayload {
  openTabIds: string[];
  activeRequestId: string | null;
  sidebarWidth: number;
  historyHeight: number;
  sidebarCollapsed: boolean;
  historyCollapsed: boolean;
}
