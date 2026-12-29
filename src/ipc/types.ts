// Shared IPC DTO contracts matching `crates/apio-domain` and `crates/apio-http`.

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

export interface EffectiveVariableDto {
  name: string;
  scope: "collection" | "project";
  overrides_project: boolean;
  is_secret: boolean;
  value: string | null;
  has_secret: boolean;
}

export interface KeyValueItem {
  id: string;
  key: string;
  value: string;
  enabled: boolean;
  description: string | null;
}

export interface HeaderItem {
  id: string;
  name: string;
  value: string;
  enabled: boolean;
  is_default: boolean;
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
  default_headers: HeaderItem[];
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
  default_auth: AuthConfigDto | null;
  default_headers: HeaderItem[];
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

export type JwtAlgorithm =
  | "hs256"
  | "hs384"
  | "hs512"
  | "rs256"
  | "rs384"
  | "rs512"
  | "es256"
  | "es384";

export type OAuth1SignatureMethod = "hmac_sha1" | "hmac_sha256" | "plaintext";

export type OAuth2GrantType =
  | "authorization_code_pkce"
  | "authorization_code"
  | "client_credentials"
  | "refresh_token";

export type PkceMethod = "s256" | "plain";

export type AuthConfigDto =
  | { type: "none" }
  | { type: "inherit_from_collection" }
  | {
      type: "api_key";
      key_name: string;
      placement: "header" | "query";
      value_ref: SecretRef;
    }
  | {
      type: "basic";
      username: string;
      password_ref: SecretRef;
    }
  | {
      type: "bearer";
      token_ref: SecretRef;
      prefix: string | null;
    }
  | {
      type: "jwt_bearer";
      algorithm: JwtAlgorithm;
      payload_json: string;
      headers_json: string | null;
      secret_or_private_key_ref: SecretRef;
      secret_is_base64: boolean;
      add_to: "header" | "query";
      header_prefix: string;
    }
  | {
      type: "o_auth1";
      signature_method: OAuth1SignatureMethod;
      consumer_key: string;
      consumer_secret_ref: SecretRef;
      access_token: string | null;
      token_secret_ref: SecretRef | null;
      callback_url: string | null;
      realm: string | null;
      add_params_to_header: boolean;
    }
  | {
      type: "o_auth2";
      grant_type: OAuth2GrantType;
      auth_url: string | null;
      token_url: string;
      client_id: string;
      client_secret_ref: SecretRef | null;
      redirect_uri: string | null;
      scopes: string[];
      use_pkce: boolean;
      pkce_method: PkceMethod;
      audience: string | null;
      token_cache_ref: SecretRef;
      header_prefix: string;
    };

export type RawBodyFormat = "raw" | "json" | "xml" | "text";

export type MultipartValueDto =
  | { kind: "text"; value: string }
  | {
      kind: "binary";
      blob_id: string;
      filename: string;
      byte_length: number;
      blake3_hash: string;
    };

export interface MultipartPartDto {
  id: string;
  name: string;
  enabled: boolean;
  content_type: string | null;
  value: MultipartValueDto;
}

export type RequestBodyDto =
  | { type: "none" }
  | {
      type: "raw";
      format: RawBodyFormat;
      content: string;
      content_type_override: string | null;
    }
  | {
      type: "binary";
      blob_id: string;
      filename: string | null;
      content_type: string;
      byte_length: number;
      blake3_hash: string;
    }
  | {
      type: "form_url_encoded";
      entries: KeyValueItem[];
    }
  | {
      type: "multipart_form_data";
      parts: MultipartPartDto[];
    };

export interface RequestSettingsDto {
  timeout_ms: number | null;
  follow_redirects: boolean | null;
  max_redirects: number | null;
  encode_url: boolean;
  tls_override: TlsSettingsDto | null;
  proxy_override: ProxySettingsDto | null;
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
  query_params: KeyValueItem[];
  headers: HeaderItem[];
  auth: AuthConfigDto;
  body: RequestBodyDto;
  settings: RequestSettingsDto;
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

export interface ResponseTimingDto {
  dns_ms: number | null;
  ttfb_ms: number | null;
  download_ms: number | null;
  total_ms: number;
}

export interface ResponseRecordDto {
  id: string;
  request_id: string;
  project_id: string;
  status_code: number;
  status_text: string;
  http_version: string;
  headers: [string, string][];
  raw_headers: string | null;
  content_type: string | null;
  body_size: number;
  body_hash: string | null;
  body_blob_id: string | null;
  timing: ResponseTimingDto;
  received_at: string;
  is_saved_example: boolean;
  example_name: string | null;
  sync_enabled: boolean;
  revision: number;
}

export interface ExecutionOutputDto {
  response: ResponseRecordDto;
  preview_text: string | null;
  preview_truncated: boolean;
  unresolved_variables: string[];
}

export interface BlobInfoDto {
  blob_id: string;
  total_size: number;
  blake3_hash: string;
  mime_type: string | null;
  filename: string | null;
}

export interface BlobWindowDto {
  blob_id: string;
  total_size: number;
  offset: number;
  bytes: number[];
}

export interface OAuth2TokenStatusDto {
  has_token: boolean;
  is_expired: boolean;
  expires_at: string | null;
  scope: string | null;
  has_refresh_token: boolean;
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

export type ResponseExportScopeDto =
  | "none"
  | "saved_examples_only"
  | "synced_only"
  | "all";

export interface ExportSummaryDto {
  target_dir: string;
  format_version: number;
  projects_exported: number;
  collections_exported: number;
  requests_exported: number;
  responses_exported: number;
  assets_exported: number;
  tombstones_exported: number;
}

export type ImportScopeDto = "repository" | "project" | "collection" | "request";

export type CollisionStrategyDto = "skip" | "import_as_copy" | "overwrite";

export type ImportCollisionDto =
  | {
      kind: "duplicate_active";
      entity_type: EntityKind;
      entity_id: string;
      incoming_name: string;
      existing_name: string;
      incoming_revision: number;
      existing_revision: number;
    }
  | {
      kind: "deleted_tombstone";
      entity_type: EntityKind;
      entity_id: string;
      incoming_name: string;
      deleted_at: string;
    };

export interface ImportPreflightReportDto {
  scope: ImportScopeDto;
  format_version: number;
  projects_count: number;
  collections_count: number;
  requests_count: number;
  responses_count: number;
  tombstones_count: number;
  collisions: ImportCollisionDto[];
  warnings: string[];
}

export interface ImportSummaryDto {
  scope: ImportScopeDto;
  projects_imported: number;
  collections_imported: number;
  requests_imported: number;
  responses_imported: number;
  tombstones_imported: number;
  skipped_count: number;
  remapped_uuids: number;
}

// =============================================================================
// Phase 6: Synchronization Engine, Storage Providers & Conflicts
// =============================================================================

export type ProviderKindDto =
  | "local_fs"
  | "nas"
  | "github"
  | "gitlab"
  | "google_drive"
  | "onedrive"
  | "icloud_drive"
  | "dropbox";

export type ProviderModeDto = "sync" | "backup_only" | "manual_only";
export type SyncPolicyDto = "manual" | "on_save" | "periodic";
export type ConflictPolicyDto = "prompt" | "keep_both";
export type LockGuaranteeDto =
  | "strong_exclusive"
  | "optimistic_cas"
  | "best_effort_eventual";

export interface ProviderCapabilitiesDto {
  provider_name: string;
  lock_guarantee: LockGuaranteeDto;
  supports_create_if_absent: boolean;
  supports_conditional_update: boolean;
  supports_atomic_batch_commit: boolean;
  supports_streaming_io: boolean;
  max_single_upload_bytes: number | null;
  limitation_notes: string;
}

export interface StorageProviderRecordDto {
  id: string;
  name: string;
  provider_type: ProviderKindDto;
  mode: ProviderModeDto;
  config_json: string;
  credential_ref: string | null;
  is_default: boolean;
  created_at: string;
  updated_at: string;
}

export interface ProviderHealthResultDto {
  ok: boolean;
  capabilities: ProviderCapabilitiesDto;
  message: string;
}

export interface ProjectSyncBindingDto {
  project_id: string;
  provider_id: string;
  repository_id: string;
  remote_root_path: string;
  last_synced_revision: number;
  last_synced_at: string | null;
  sync_responses: boolean;
  sync_policy: SyncPolicyDto;
  conflict_policy: ConflictPolicyDto;
  last_error: string | null;
}

export interface RemoteRepositoryProjectSummaryDto {
  id: string;
  name: string;
  project_revision: number;
  updated_at: string;
}

export interface RemoteRepositoryManifestDto {
  format_version: number;
  repository_id: string;
  global_revision: number;
  tombstone_horizon_revision: number;
  updated_at: string;
  projects: RemoteRepositoryProjectSummaryDto[];
}

export interface SyncReportDto {
  project_id: string;
  previous_revision: number;
  new_revision: number;
  global_revision: number;
  pulled_entities: number;
  pushed_entities: number;
  merged_entities: number;
  tombstones_applied: number;
  tombstones_pushed: number;
  tombstones_pruned: number;
  assets_uploaded: number;
  assets_downloaded: number;
  conflicts_detected: number;
  warnings: string[];
}

export interface BackupReportDto {
  project_id: string;
  backup_prefix: string;
  files_written: number;
  assets_written: number;
  timestamp: string;
}

export type ConflictKindDto =
  | "modify_modify"
  | "modify_delete"
  | "delete_modify"
  | "duplicate_uuid_import";

export interface SyncConflictRecordDto {
  id: string;
  project_id: string;
  entity_type: EntityKind;
  entity_id: string;
  conflict_kind: ConflictKindDto;
  base_payload_json: string | null;
  local_payload_json: string | null;
  remote_payload_json: string | null;
  local_revision: number | null;
  remote_revision: number | null;
  detected_at: string;
  resolved: boolean;
  resolution: string | null;
  resolved_at: string | null;
}

export type ConflictResolutionDto =
  | { strategy: "keep_local" }
  | { strategy: "keep_remote" }
  | { strategy: "custom_merged"; merged_payload_json: string }
  | { strategy: "keep_both" };

// =============================================================================
// Phase 7: Cloud Providers OAuth 2.0 PKCE & iCloud Drive Diagnostics
// =============================================================================

export interface CloudOAuthStatusDto {
  has_token: boolean;
  has_refresh_token: boolean;
  expires_at: string | null;
  is_expired: boolean;
}

export interface DefaultICloudPathResultDto {
  default_path: string | null;
  platform_supported: boolean;
  platform_notice: string;
}

export interface ICloudConflictArtifactDto {
  relative_path: string;
  kind: "conflict_copy" | "evicted_placeholder";
  suggested_original_name: string | null;
}

export interface ICloudDiagnosticsReportDto {
  folder_path: string;
  platform_supported: boolean;
  platform_notice: string;
  conflict_copies: ICloudConflictArtifactDto[];
  evicted_placeholders: ICloudConflictArtifactDto[];
}


