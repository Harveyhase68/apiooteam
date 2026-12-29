import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  BackupReportDto,
  BlobInfoDto,
  BlobWindowDto,
  CloudOAuthStatusDto,
  CollectionEntity,
  CollisionStrategyDto,
  ConflictPolicyDto,
  ConflictResolutionDto,
  DefaultICloudPathResultDto,
  EffectiveVariableDto,
  ExecutionOutputDto,
  ExportSummaryDto,
  ICloudDiagnosticsReportDto,
  ImportPreflightReportDto,
  ImportSummaryDto,
  KeyboardShortcuts,
  OAuth2TokenStatusDto,
  PkceMethod,
  ProjectEntity,
  ProjectSyncBindingDto,
  ProviderHealthResultDto,
  ProviderKindDto,
  ProviderModeDto,
  RelocationReport,
  RemoteRepositoryManifestDto,
  RequestDocument,
  RequestEntity,
  ResponseExportScopeDto,
  ResponseRecordDto,
  SecretRef,
  StorageProviderRecordDto,
  SyncConflictRecordDto,
  SyncPolicyDto,
  SyncReportDto,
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

  // HTTP Execution & Response History
  executeHttpRequest: (request: RequestEntity): Promise<ExecutionOutputDto> =>
    invoke<ExecutionOutputDto>("execute_http_request", { request }),

  cancelHttpRequest: (requestId: string): Promise<boolean> =>
    invoke<boolean>("cancel_http_request", { requestId }),

  listRequestResponses: (
    requestId: string,
    beforeId?: string | null,
    limit?: number,
  ): Promise<ResponseRecordDto[]> =>
    invoke<ResponseRecordDto[]>("list_request_responses", {
      requestId,
      beforeId: beforeId ?? null,
      limit: limit ?? 10,
    }),

  getResponsePreview: (responseId: string): Promise<ExecutionOutputDto> =>
    invoke<ExecutionOutputDto>("get_response_preview", { responseId }),

  saveResponseAsExample: (
    responseId: string,
    exampleName: string,
    syncEnabled: boolean,
  ): Promise<ResponseRecordDto> =>
    invoke<ResponseRecordDto>("save_response_as_example", {
      responseId,
      exampleName,
      syncEnabled,
    }),

  setResponseSyncEnabled: (
    responseId: string,
    syncEnabled: boolean,
  ): Promise<ResponseRecordDto> =>
    invoke<ResponseRecordDto>("set_response_sync_enabled", {
      responseId,
      syncEnabled,
    }),

  deleteResponse: (responseId: string): Promise<boolean> =>
    invoke<boolean>("delete_response", { responseId }),

  exportResponseJson: (responseId: string): Promise<string> =>
    invoke<string>("export_response_json", { responseId }),

  importResponseJson: (
    requestId: string,
    rawJson: string,
  ): Promise<ResponseRecordDto> =>
    invoke<ResponseRecordDto>("import_response_json", { requestId, rawJson }),

  readBlobBytesCapped: (
    blobId: string,
    maxBytes?: number,
  ): Promise<BlobWindowDto> =>
    invoke<BlobWindowDto>("read_blob_bytes_capped", {
      blobId,
      maxBytes: maxBytes ?? null,
    }),

  // Binary BLOB & HEX Editor
  uploadBinaryBlob: (
    bytes: number[],
    mimeType?: string | null,
    filename?: string | null,
  ): Promise<BlobInfoDto> =>
    invoke<BlobInfoDto>("upload_binary_blob", {
      bytes,
      mimeType: mimeType ?? null,
      filename: filename ?? null,
    }),

  readBlobWindow: (
    blobId: string,
    offset: number,
    len: number,
  ): Promise<BlobWindowDto> =>
    invoke<BlobWindowDto>("read_blob_window", { blobId, offset, len }),

  patchBinaryBlob: (
    blobId: string,
    offset: number,
    bytes: number[],
  ): Promise<BlobInfoDto> =>
    invoke<BlobInfoDto>("patch_binary_blob", { blobId, offset, bytes }),

  // Inline Variable Preview & Popover CRUD
  getEffectiveVariables: (
    projectId: string,
    collectionId: string,
  ): Promise<EffectiveVariableDto[]> =>
    invoke<EffectiveVariableDto[]>("get_effective_variables", {
      projectId,
      collectionId,
    }),

  upsertInlineVariable: (
    scope: "project" | "collection",
    entityId: string,
    name: string,
    value: string,
    isSecret: boolean,
  ): Promise<void> =>
    invoke<void>("upsert_inline_variable", {
      scope,
      entityId,
      name,
      value,
      isSecret,
    }),

  deleteInlineVariable: (
    scope: "project" | "collection",
    entityId: string,
    name: string,
  ): Promise<void> =>
    invoke<void>("delete_inline_variable", { scope, entityId, name }),

  // OAuth 2.0 Flows & Token Cache
  oauth2FetchClientCredentials: (params: {
    tokenUrl: string;
    clientId: string;
    clientSecretRef: SecretRef | null;
    scopes: string[];
    audience: string | null;
    tokenCacheRef: SecretRef;
  }): Promise<OAuth2TokenStatusDto> =>
    invoke<OAuth2TokenStatusDto>("oauth2_fetch_client_credentials", params),

  oauth2StartAuthCodePkce: (params: {
    authUrl: string;
    tokenUrl: string;
    clientId: string;
    clientSecretRef: SecretRef | null;
    scopes: string[];
    usePkce: boolean;
    pkceMethod: PkceMethod;
    audience: string | null;
    tokenCacheRef: SecretRef;
  }): Promise<OAuth2TokenStatusDto> =>
    invoke<OAuth2TokenStatusDto>("oauth2_start_auth_code_pkce", params),

  oauth2GetTokenStatus: (
    tokenCacheRef: SecretRef,
  ): Promise<OAuth2TokenStatusDto> =>
    invoke<OAuth2TokenStatusDto>("oauth2_get_token_status", { tokenCacheRef }),

  oauth2ClearTokenCache: (tokenCacheRef: SecretRef): Promise<void> =>
    invoke<void>("oauth2_clear_token_cache", { tokenCacheRef }),

  // OS Keyring secrets
  setSecretValue: (secretRef: SecretRef, value: string): Promise<void> =>
    invoke<void>("set_secret_value", { secretRef, value }),

  hasSecretValue: (secretRef: SecretRef): Promise<boolean> =>
    invoke<boolean>("has_secret_value", { secretRef }),

  revealSecretValue: (secretRef: SecretRef): Promise<string | null> =>
    invoke<string | null>("reveal_secret_value", { secretRef }),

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

  // Portable JSON Repository Export & Import (Phase 5)
  exportProjectToDir: (
    projectId: string,
    targetDir: string,
    includeResponses: ResponseExportScopeDto,
    compressAssets: boolean,
  ): Promise<ExportSummaryDto> =>
    invoke<ExportSummaryDto>("export_project_to_dir", {
      projectId,
      targetDir,
      includeResponses,
      compressAssets,
    }),

  exportCollectionToDir: (
    collectionId: string,
    targetDir: string,
    includeResponses: ResponseExportScopeDto,
    compressAssets: boolean,
  ): Promise<ExportSummaryDto> =>
    invoke<ExportSummaryDto>("export_collection_to_dir", {
      collectionId,
      targetDir,
      includeResponses,
      compressAssets,
    }),

  exportRequestToDir: (
    requestId: string,
    targetDir: string,
    includeResponses: ResponseExportScopeDto,
    compressAssets: boolean,
  ): Promise<ExportSummaryDto> =>
    invoke<ExportSummaryDto>("export_request_to_dir", {
      requestId,
      targetDir,
      includeResponses,
      compressAssets,
    }),

  inspectImportPath: (sourcePath: string): Promise<ImportPreflightReportDto> =>
    invoke<ImportPreflightReportDto>("inspect_import_path", { sourcePath }),

  executeImportPath: (params: {
    sourcePath: string;
    collisionStrategy: CollisionStrategyDto;
    targetProjectId?: string | null;
    targetCollectionId?: string | null;
  }): Promise<ImportSummaryDto> =>
    invoke<ImportSummaryDto>("execute_import_path", {
      sourcePath: params.sourcePath,
      collisionStrategy: params.collisionStrategy,
      targetProjectId: params.targetProjectId ?? null,
      targetCollectionId: params.targetCollectionId ?? null,
    }),

  // Synchronization, Storage Providers, Backup & Conflict Resolution (Phase 6)
  listStorageProviders: (): Promise<StorageProviderRecordDto[]> =>
    invoke<StorageProviderRecordDto[]>("list_storage_providers"),

  saveStorageProvider: (args: {
    id?: string | null;
    name: string;
    provider_type: ProviderKindDto;
    mode: ProviderModeDto;
    config_json: string;
    secret_token?: string | null;
    is_default: boolean;
  }): Promise<StorageProviderRecordDto> =>
    invoke<StorageProviderRecordDto>("save_storage_provider", { args }),

  deleteStorageProvider: (id: string): Promise<void> =>
    invoke<void>("delete_storage_provider", { id }),

  testStorageProvider: (id: string): Promise<ProviderHealthResultDto> =>
    invoke<ProviderHealthResultDto>("test_storage_provider", { id }),

  listProjectSyncBindings: (): Promise<ProjectSyncBindingDto[]> =>
    invoke<ProjectSyncBindingDto[]>("list_project_sync_bindings"),

  bindProjectToProvider: (args: {
    project_id: string;
    provider_id: string;
    remote_root_path: string;
    sync_responses: boolean;
    sync_policy: SyncPolicyDto;
    conflict_policy: ConflictPolicyDto;
  }): Promise<ProjectSyncBindingDto> =>
    invoke<ProjectSyncBindingDto>("bind_project_to_provider", { args }),

  unbindProjectFromProvider: (projectId: string): Promise<void> =>
    invoke<void>("unbind_project_from_provider", { projectId }),

  listRemoteRepositoryProjects: (
    providerId: string,
    remoteRootPath?: string | null,
  ): Promise<RemoteRepositoryManifestDto | null> =>
    invoke<RemoteRepositoryManifestDto | null>(
      "list_remote_repository_projects",
      { providerId, remoteRootPath: remoteRootPath ?? null },
    ),

  pullRemoteProjectNow: (params: {
    providerId: string;
    projectId: string;
    remoteRootPath?: string | null;
    syncResponses: boolean;
  }): Promise<ProjectSyncBindingDto> =>
    invoke<ProjectSyncBindingDto>("pull_remote_project_now", {
      providerId: params.providerId,
      projectId: params.projectId,
      remoteRootPath: params.remoteRootPath ?? null,
      syncResponses: params.syncResponses,
    }),

  syncProjectNow: (
    projectId: string,
    allowStaleReconciliation = false,
  ): Promise<SyncReportDto> =>
    invoke<SyncReportDto>("sync_project_now", {
      projectId,
      allowStaleReconciliation,
    }),

  backupProjectNow: (params: {
    projectId: string;
    providerId: string;
    remoteRootPath?: string | null;
    includeResponses: ResponseExportScopeDto;
  }): Promise<BackupReportDto> =>
    invoke<BackupReportDto>("backup_project_now", {
      projectId: params.projectId,
      providerId: params.providerId,
      remoteRootPath: params.remoteRootPath ?? null,
      includeResponses: params.includeResponses,
    }),

  listProjectConflicts: (
    projectId?: string | null,
    includeResolved = false,
  ): Promise<SyncConflictRecordDto[]> =>
    invoke<SyncConflictRecordDto[]>("list_project_conflicts", {
      projectId: projectId ?? null,
      includeResolved,
    }),

  resolveSyncConflict: (
    conflictId: string,
    resolution: ConflictResolutionDto,
  ): Promise<SyncConflictRecordDto> =>
    invoke<SyncConflictRecordDto>("resolve_sync_conflict", {
      conflictId,
      resolution,
    }),

  // Cloud Providers OAuth 2.0 PKCE & iCloud Diagnostics (Phase 7)
  defaultICloudDrivePath: (): Promise<DefaultICloudPathResultDto> =>
    invoke<DefaultICloudPathResultDto>("default_icloud_drive_path"),

  startProviderOAuth2Pkce: (
    providerId: string,
  ): Promise<CloudOAuthStatusDto> =>
    invoke<CloudOAuthStatusDto>("start_provider_oauth2_pkce", { providerId }),

  getProviderOAuth2Status: (
    providerId: string,
  ): Promise<CloudOAuthStatusDto> =>
    invoke<CloudOAuthStatusDto>("get_provider_oauth2_status", { providerId }),

  scanICloudConflicts: (
    providerId: string,
  ): Promise<ICloudDiagnosticsReportDto> =>
    invoke<ICloudDiagnosticsReportDto>("scan_icloud_conflicts", { providerId }),
};
