use crate::AppState;
use apio_domain::{ProjectId, RepositoryId, SecretRef, SecretScope};
use apio_providers::{
    CloudOAuthStatus, ICloudDiagnosticsReport, ICloudDriveConfig, ICloudDriveProvider,
    build_storage_provider, default_icloud_drive_folder, inspect_oauth_token_status,
    oauth_profile_for_record, run_oauth2_pkce_flow,
};
use apio_repo_format::RepositoryManifest;
use apio_storage_sqlite::{
    ConflictPolicy, ProjectSyncBindingRecord, ProviderKind, ProviderMode, ResponseExportScope,
    StorageProviderRecord, SyncConflictRecord, SyncPolicy,
};
use apio_sync::{
    BackupReport, ConflictResolution, ProviderCapabilities, SyncEngine, SyncOptions, SyncReport,
};
use chrono::Utc;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::State;
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize)]
pub struct SaveStorageProviderArgs {
    pub id: Option<String>,
    pub name: String,
    pub provider_type: ProviderKind,
    pub mode: ProviderMode,
    pub config_json: String,
    /// Optional PAT / OAuth token stored exclusively in OS Keyring (never in SQLite).
    pub secret_token: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderHealthResult {
    pub ok: bool,
    pub capabilities: ProviderCapabilities,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BindProjectArgs {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub remote_root_path: String,
    pub sync_responses: bool,
    pub sync_policy: SyncPolicy,
    pub conflict_policy: ConflictPolicy,
}

#[tauri::command]
pub fn list_storage_providers(
    state: State<'_, AppState>,
) -> Result<Vec<StorageProviderRecord>, String> {
    state
        .db
        .list_storage_providers()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_storage_provider(
    state: State<'_, AppState>,
    args: SaveStorageProviderArgs,
) -> Result<StorageProviderRecord, String> {
    let now = Utc::now();
    let id = args
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| Uuid::now_v7().hyphenated().to_string());

    let existing = state.db.get_storage_provider(&id).ok();
    let mut credential_ref = existing.as_ref().and_then(|r| r.credential_ref.clone());

    if let Some(token) = args.secret_token {
        let trimmed = token.trim();
        if !trimmed.is_empty() {
            let key = format!("provider:{id}:token");
            let sref = SecretRef::new(SecretScope::StorageProvider, key.clone());
            state
                .secrets
                .set(&sref, SecretString::new(trimmed.to_string().into_boxed_str()))
                .map_err(|e| format!("Failed saving provider credential to OS Keyring: {e}"))?;
            credential_ref = Some(key);
        }
    }

    let record = StorageProviderRecord {
        id,
        name: args.name.trim().to_string(),
        provider_type: args.provider_type,
        mode: args.mode,
        config_json: args.config_json,
        credential_ref,
        is_default: args.is_default,
        created_at: existing.map(|r| r.created_at).unwrap_or(now),
        updated_at: now,
    };

    state
        .db
        .upsert_storage_provider(&record)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_storage_provider(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let existing = state.db.get_storage_provider(&id).ok();
    state
        .db
        .delete_storage_provider(&id)
        .map_err(|e| e.to_string())?;
    if let Some(cred_key) = existing.and_then(|r| r.credential_ref) {
        let sref = SecretRef::new(SecretScope::StorageProvider, cred_key);
        let _ = state.secrets.delete(&sref);
    }
    Ok(())
}

#[tauri::command]
pub async fn test_storage_provider(
    state: State<'_, AppState>,
    id: String,
) -> Result<ProviderHealthResult, String> {
    let record = state
        .db
        .get_storage_provider(&id)
        .map_err(|e| e.to_string())?;
    let provider =
        build_storage_provider(&record, Arc::clone(&state.secrets)).map_err(|e| e.to_string())?;
    let capabilities = provider.capabilities();
    match provider.health_check().await {
        Ok(()) => Ok(ProviderHealthResult {
            ok: true,
            capabilities,
            message: "Connection verified successfully.".to_string(),
        }),
        Err(e) => Ok(ProviderHealthResult {
            ok: false,
            capabilities,
            message: e.to_string(),
        }),
    }
}

#[tauri::command]
pub fn list_project_sync_bindings(
    state: State<'_, AppState>,
) -> Result<Vec<ProjectSyncBindingRecord>, String> {
    state
        .db
        .list_project_sync_bindings()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn bind_project_to_provider(
    state: State<'_, AppState>,
    args: BindProjectArgs,
) -> Result<ProjectSyncBindingRecord, String> {
    // Verify provider exists
    let _ = state
        .db
        .get_storage_provider(&args.provider_id)
        .map_err(|e| e.to_string())?;

    let existing = state
        .db
        .get_project_sync_binding(args.project_id)
        .map_err(|e| e.to_string())?;

    let same_target = existing
        .as_ref()
        .map(|b| b.provider_id == args.provider_id && b.remote_root_path == args.remote_root_path)
        .unwrap_or(false);

    let binding = ProjectSyncBindingRecord {
        project_id: args.project_id,
        provider_id: args.provider_id,
        repository_id: existing
            .as_ref()
            .filter(|_| same_target)
            .map(|b| b.repository_id)
            .unwrap_or_else(RepositoryId::new_v7),
        remote_root_path: args.remote_root_path.trim().to_string(),
        last_synced_revision: if same_target {
            existing.as_ref().map(|b| b.last_synced_revision).unwrap_or(0)
        } else {
            0
        },
        last_synced_at: if same_target {
            existing.as_ref().and_then(|b| b.last_synced_at)
        } else {
            None
        },
        sync_responses: args.sync_responses,
        sync_policy: args.sync_policy,
        conflict_policy: args.conflict_policy,
        last_error: None,
    };

    state
        .db
        .upsert_project_sync_binding(&binding)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn unbind_project_from_provider(
    state: State<'_, AppState>,
    project_id: ProjectId,
) -> Result<(), String> {
    state
        .db
        .delete_project_sync_binding(project_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_remote_repository_projects(
    state: State<'_, AppState>,
    provider_id: String,
    remote_root_path: Option<String>,
) -> Result<Option<RepositoryManifest>, String> {
    let record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    let provider =
        build_storage_provider(&record, Arc::clone(&state.secrets)).map_err(|e| e.to_string())?;
    SyncEngine::list_remote_projects(
        provider.as_ref(),
        remote_root_path.as_deref().unwrap_or(""),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pull_remote_project_now(
    state: State<'_, AppState>,
    provider_id: String,
    project_id: ProjectId,
    remote_root_path: Option<String>,
    sync_responses: bool,
) -> Result<ProjectSyncBindingRecord, String> {
    let record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    let provider =
        build_storage_provider(&record, Arc::clone(&state.secrets)).map_err(|e| e.to_string())?;
    let root = remote_root_path.unwrap_or_default();

    let repo_id = SyncEngine::list_remote_projects(provider.as_ref(), &root)
        .await
        .ok()
        .flatten()
        .map(|m| m.repository_id)
        .unwrap_or_else(RepositoryId::new_v7);

    let manifest = SyncEngine::pull_remote_project(
        &state.db,
        provider,
        project_id,
        &root,
        sync_responses,
    )
    .await
    .map_err(|e| e.to_string())?;

    let binding = ProjectSyncBindingRecord {
        project_id,
        provider_id,
        repository_id: repo_id,
        remote_root_path: root,
        last_synced_revision: manifest.project_revision,
        last_synced_at: Some(Utc::now()),
        sync_responses,
        sync_policy: SyncPolicy::Manual,
        conflict_policy: ConflictPolicy::Prompt,
        last_error: None,
    };

    state
        .db
        .upsert_project_sync_binding(&binding)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_project_now(
    state: State<'_, AppState>,
    project_id: ProjectId,
    allow_stale_reconciliation: Option<bool>,
) -> Result<SyncReport, String> {
    let binding = state
        .db
        .get_project_sync_binding(project_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Project is not bound to a storage provider yet.".to_string())?;

    let provider_record = state
        .db
        .get_storage_provider(&binding.provider_id)
        .map_err(|e| e.to_string())?;

    if provider_record.mode == ProviderMode::BackupOnly {
        return Err(
            "Provider is configured in Backup-Only mode. Use 'Run Backup Now' instead of two-way Sync."
                .to_string(),
        );
    }

    let provider = build_storage_provider(&provider_record, Arc::clone(&state.secrets))
        .map_err(|e| e.to_string())?;

    let client_label = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "ApiOTeam-Desktop".to_string());

    let options = SyncOptions {
        allow_stale_reconciliation: allow_stale_reconciliation.unwrap_or(false),
        ..SyncOptions::default()
    };

    match SyncEngine::sync_project(
        &state.db,
        provider,
        &binding,
        state.client_id,
        &client_label,
        &options,
    )
    .await
    {
        Ok(report) => Ok(report),
        Err(err) => {
            let msg = err.to_string();
            let _ = state
                .db
                .update_project_sync_status(project_id, None, None, Some(msg.clone()));
            Err(msg)
        }
    }
}

#[tauri::command]
pub async fn backup_project_now(
    state: State<'_, AppState>,
    project_id: ProjectId,
    provider_id: String,
    remote_root_path: Option<String>,
    include_responses: Option<String>,
) -> Result<BackupReport, String> {
    let record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    let provider =
        build_storage_provider(&record, Arc::clone(&state.secrets)).map_err(|e| e.to_string())?;

    let scope = match include_responses.as_deref() {
        Some("saved_examples_only") => ResponseExportScope::SavedExamplesOnly,
        Some("synced_only") => ResponseExportScope::SyncedOnly,
        Some("all") => ResponseExportScope::All,
        _ => ResponseExportScope::None,
    };

    SyncEngine::backup_project(
        &state.db,
        provider,
        project_id,
        remote_root_path.as_deref().unwrap_or(""),
        scope,
        true,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_project_conflicts(
    state: State<'_, AppState>,
    project_id: Option<ProjectId>,
    include_resolved: Option<bool>,
) -> Result<Vec<SyncConflictRecord>, String> {
    state
        .db
        .list_sync_conflicts(project_id, include_resolved.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn resolve_sync_conflict(
    state: State<'_, AppState>,
    conflict_id: String,
    resolution: ConflictResolution,
) -> Result<SyncConflictRecord, String> {
    SyncEngine::resolve_conflict(&state.db, &conflict_id, resolution, state.client_id)
        .map_err(|e| e.to_string())
}

// =============================================================================
// Phase 7: Cloud Provider OAuth 2.0 PKCE & iCloud Drive Diagnostics
// =============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct DefaultICloudPathResult {
    pub default_path: Option<String>,
    pub platform_supported: bool,
    pub platform_notice: String,
}

#[tauri::command]
pub fn default_icloud_drive_path() -> DefaultICloudPathResult {
    let (default_path, platform_supported, platform_notice) = default_icloud_drive_folder();
    DefaultICloudPathResult {
        default_path,
        platform_supported,
        platform_notice,
    }
}

#[tauri::command]
pub async fn start_provider_oauth2_pkce(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<CloudOAuthStatus, String> {
    let mut record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    let profile = oauth_profile_for_record(&record).map_err(|e| e.to_string())?;
    let key = record
        .credential_ref
        .clone()
        .unwrap_or_else(|| format!("provider:{}:token", record.id));

    let status = run_oauth2_pkce_flow(profile, &key, state.secrets.as_ref())
        .await
        .map_err(|e| e.to_string())?;

    if record.credential_ref.as_deref() != Some(key.as_str()) {
        record.credential_ref = Some(key);
        record.updated_at = Utc::now();
        state
            .db
            .upsert_storage_provider(&record)
            .map_err(|e| e.to_string())?;
    }

    Ok(status)
}

#[tauri::command]
pub fn get_provider_oauth2_status(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<CloudOAuthStatus, String> {
    let record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    let Some(ref key) = record.credential_ref else {
        return Ok(CloudOAuthStatus {
            has_token: false,
            has_refresh_token: false,
            expires_at: None,
            is_expired: false,
        });
    };
    inspect_oauth_token_status(key, state.secrets.as_ref()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn scan_icloud_conflicts(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<ICloudDiagnosticsReport, String> {
    let record = state
        .db
        .get_storage_provider(&provider_id)
        .map_err(|e| e.to_string())?;
    if record.provider_type != ProviderKind::IcloudDrive {
        return Err("Provider is not an Apple iCloud Drive provider.".to_string());
    }
    let cfg: ICloudDriveConfig = serde_json::from_str(&record.config_json)
        .map_err(|e| format!("Invalid iCloud Drive config: {e}"))?;
    let provider = ICloudDriveProvider::new(record.id, &cfg.folder_path);
    provider.scan_diagnostics().map_err(|e| e.to_string())
}
