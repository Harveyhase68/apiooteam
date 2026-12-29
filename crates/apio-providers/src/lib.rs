//! Concrete StorageProvider implementations for ApiOTeam (all 8 providers:
//! Local FS, NAS, GitHub, GitLab, Google Drive, Microsoft OneDrive, Apple iCloud Drive, Dropbox).

pub mod dropbox;
pub mod github;
pub mod gitlab;
pub mod google_drive;
pub mod icloud_drive;
pub mod local_fs;
pub mod nas;
pub mod oauth;
pub mod onedrive;

#[cfg(test)]
mod cloud_tests;

pub use dropbox::{
    DEFAULT_DROPBOX_API_URL, DEFAULT_DROPBOX_CONTENT_URL, DROPBOX_MAX_SINGLE_UPLOAD_BYTES,
    DropboxConfig, DropboxProvider,
};
pub use github::{DEFAULT_GITHUB_API_URL, GITHUB_MAX_BLOB_BYTES, GitHubConfig, GitHubProvider};
pub use gitlab::{DEFAULT_GITLAB_BASE_URL, GitLabConfig, GitLabProvider};
pub use google_drive::{
    DEFAULT_GDRIVE_API_URL, DEFAULT_GDRIVE_UPLOAD_URL, GoogleDriveConfig, GoogleDriveProvider,
};
pub use icloud_drive::{
    ICloudArtifactKind, ICloudConflictArtifact, ICloudDiagnosticsReport, ICloudDriveConfig,
    ICloudDriveProvider, classify_icloud_artifact, default_icloud_drive_folder,
};
pub use local_fs::{LocalFsConfig, LocalFsProvider};
pub use nas::{NasConfig, NasProvider};
pub use oauth::{
    CloudOAuthProfile, CloudOAuthStatus, CloudOAuthTokenBundle, CloudTokenSource,
    inspect_oauth_token_status, run_oauth2_pkce_flow,
};
pub use onedrive::{
    DEFAULT_GRAPH_API_URL, ONEDRIVE_SIMPLE_UPLOAD_LIMIT, OneDriveConfig, OneDriveProvider,
};

use apio_domain::{SecretRef, SecretScope};
use apio_secrets::SecretStore;
use apio_storage_sqlite::{ProviderKind, StorageProviderRecord};
use apio_sync::{ProviderError, StorageProvider};
use secrecy::ExposeSecret;
use std::sync::Arc;

/// Builds a concrete `StorageProvider` instance from a persisted `StorageProviderRecord`
/// and resolves any credential reference securely through `SecretStore` (OS Keyring).
pub fn build_storage_provider(
    record: &StorageProviderRecord,
    secrets: Arc<dyn SecretStore>,
) -> Result<Arc<dyn StorageProvider>, ProviderError> {
    let raw_secret = if let Some(ref cred_key) = record.credential_ref {
        let sref = SecretRef::new(SecretScope::StorageProvider, cred_key.clone());
        secrets
            .get(&sref)
            .map_err(|e| ProviderError::AuthFailed(format!("failed reading provider secret: {e}")))?
            .map(|s| s.expose_secret().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };

    match record.provider_type {
        ProviderKind::LocalFs => {
            let cfg: LocalFsConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid local_fs config: {e}"),
                })?;
            Ok(Arc::new(LocalFsProvider::new(
                record.id.clone(),
                &cfg.root_path,
            )))
        }
        ProviderKind::Nas => {
            let cfg: NasConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid nas config: {e}"),
                })?;
            Ok(Arc::new(NasProvider::new(
                record.id.clone(),
                &cfg.mount_path,
            )))
        }
        ProviderKind::Github => {
            let cfg: GitHubConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid github config: {e}"),
                })?;
            Ok(Arc::new(GitHubProvider::new(
                record.id.clone(),
                cfg,
                raw_secret,
            )?))
        }
        ProviderKind::Gitlab => {
            let cfg: GitLabConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid gitlab config: {e}"),
                })?;
            Ok(Arc::new(GitLabProvider::new(
                record.id.clone(),
                cfg,
                raw_secret,
            )?))
        }
        ProviderKind::GoogleDrive => {
            let cfg: GoogleDriveConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid google_drive config: {e}"),
                })?;
            let tokens = Arc::new(CloudTokenSource::from_raw_secret(
                &raw_secret,
                record.credential_ref.clone(),
                Some(secrets),
            ));
            Ok(Arc::new(GoogleDriveProvider::new(
                record.id.clone(),
                cfg,
                tokens,
            )?))
        }
        ProviderKind::Onedrive => {
            let cfg: OneDriveConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid onedrive config: {e}"),
                })?;
            let tokens = Arc::new(CloudTokenSource::from_raw_secret(
                &raw_secret,
                record.credential_ref.clone(),
                Some(secrets),
            ));
            Ok(Arc::new(OneDriveProvider::new(
                record.id.clone(),
                cfg,
                tokens,
            )?))
        }
        ProviderKind::Dropbox => {
            let cfg: DropboxConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid dropbox config: {e}"),
                })?;
            let tokens = Arc::new(CloudTokenSource::from_raw_secret(
                &raw_secret,
                record.credential_ref.clone(),
                Some(secrets),
            ));
            Ok(Arc::new(DropboxProvider::new(
                record.id.clone(),
                cfg,
                tokens,
            )?))
        }
        ProviderKind::IcloudDrive => {
            let cfg: ICloudDriveConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: format!("invalid icloud_drive config: {e}"),
                })?;
            Ok(Arc::new(ICloudDriveProvider::new(
                record.id.clone(),
                &cfg.folder_path,
            )))
        }
    }
}

/// Builds the OAuth 2.0 PKCE profile for cloud providers supporting interactive OAuth sign-in.
pub fn oauth_profile_for_record(
    record: &StorageProviderRecord,
) -> Result<CloudOAuthProfile, ProviderError> {
    match record.provider_type {
        ProviderKind::GoogleDrive => {
            let cfg: GoogleDriveConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: e.to_string(),
                })?;
            Ok(cfg.oauth_profile())
        }
        ProviderKind::Onedrive => {
            let cfg: OneDriveConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: e.to_string(),
                })?;
            Ok(cfg.oauth_profile())
        }
        ProviderKind::Dropbox => {
            let cfg: DropboxConfig = serde_json::from_str(&record.config_json)
                .map_err(|e| ProviderError::InvalidPath {
                    path: record.name.clone(),
                    reason: e.to_string(),
                })?;
            Ok(cfg.oauth_profile())
        }
        _ => Err(ProviderError::UnsupportedOperation),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apio_domain::{
        ClientId, HeaderItem, HttpMethod, RepositoryId,
    };
    use apio_storage_sqlite::{
        ConflictKind, ConflictPolicy, ProjectSyncBindingRecord, SqliteDatabase, SyncPolicy,
    };
    use apio_sync::{
        ConflictResolution, LockManager, SyncEngine, SyncError, SyncLockPayload, SyncOptions,
        WriteCondition,
    };
    use bytes::Bytes;
    use chrono::{Duration, Utc};
    use tempfile::TempDir;
    use uuid::Uuid;

    fn make_binding(project_id: apio_domain::ProjectId, repo_id: RepositoryId) -> ProjectSyncBindingRecord {
        ProjectSyncBindingRecord {
            project_id,
            provider_id: "fs-shared".to_string(),
            repository_id: repo_id,
            remote_root_path: String::new(),
            last_synced_revision: 0,
            last_synced_at: None,
            sync_responses: false,
            sync_policy: SyncPolicy::Manual,
            conflict_policy: ConflictPolicy::Prompt,
            last_error: None,
        }
    }

    #[tokio::test]
    async fn multi_client_disjoint_merge_conflict_preservation_tombstones_locks_and_backup() {
        let tmp = TempDir::new().unwrap();
        let db_a = SqliteDatabase::open(tmp.path().join("client_a.db")).unwrap();
        let db_b = SqliteDatabase::open(tmp.path().join("client_b.db")).unwrap();
        let shared_dir = tmp.path().join("shared_repo");

        let provider: Arc<dyn StorageProvider> =
            Arc::new(LocalFsProvider::new("fs-shared", &shared_dir));
        provider.health_check().await.unwrap();

        let client_a = ClientId::new_v7();
        let client_b = ClientId::new_v7();
        let repo_id = RepositoryId::new_v7();

        // Register provider rows in both DBs for foreign key constraints
        let prov_row = StorageProviderRecord {
            id: "fs-shared".to_string(),
            name: "Shared FS".to_string(),
            provider_type: ProviderKind::LocalFs,
            mode: apio_storage_sqlite::ProviderMode::Sync,
            config_json: serde_json::json!({ "root_path": shared_dir }).to_string(),
            credential_ref: None,
            is_default: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        db_a.upsert_storage_provider(&prov_row).unwrap();
        db_b.upsert_storage_provider(&prov_row).unwrap();

        // 1. Client A creates Project + Collection + 2 Requests + 1 scratch Request (deleted before sync -> NO tombstone!)
        let proj = db_a.create_project("Billing API", "", client_a).unwrap();
        let col = db_a.create_collection(proj.id, "Invoices", "", client_a).unwrap();
        let req1 = db_a
            .create_request(col.id, "Get Invoice", HttpMethod::Get, "https://api.example.com/v1/invoices", client_a)
            .unwrap();
        let req2 = db_a
            .create_request(col.id, "Delete Me Later", HttpMethod::Delete, "https://api.example.com/v1/old", client_a)
            .unwrap();
        let scratch = db_a
            .create_request(col.id, "Scratch Test", HttpMethod::Get, "https://localhost:9999", client_a)
            .unwrap();
        let scratch_created_tombstone = db_a.delete_request(scratch.id, client_a).unwrap();
        assert!(!scratch_created_tombstone, "never-synced scratch request must NOT create a tombstone!");

        // Bind & initial sync from Client A
        let mut binding_a = make_binding(proj.id, repo_id);
        db_a.upsert_project_sync_binding(&binding_a).unwrap();
        let opts = SyncOptions {
            heartbeat_interval_secs: None,
            ..SyncOptions::default()
        };
        let r1 = SyncEngine::sync_project(&db_a, Arc::clone(&provider), &binding_a, client_a, "Client-A", &opts)
            .await
            .unwrap();
        assert_eq!(r1.new_revision, 1);
        assert_eq!(r1.global_revision, 1);
        assert_eq!(r1.conflicts_detected, 0);
        binding_a = db_a.get_project_sync_binding(proj.id).unwrap().unwrap();

        // 2. Client B pulls remote project into its clean SQLite DB
        let pulled_manifest = SyncEngine::pull_remote_project(&db_b, Arc::clone(&provider), proj.id, "", false)
            .await
            .unwrap();
        assert_eq!(pulled_manifest.project_revision, 1);
        let mut binding_b = make_binding(proj.id, repo_id);
        binding_b.last_synced_revision = pulled_manifest.project_revision;
        db_b.upsert_project_sync_binding(&binding_b).unwrap();

        // 3. Disjoint concurrent edits on req1:
        //    Client A changes URL; Client B adds a custom header.
        let mut doc_a = db_a.get_request_document(req1.id).unwrap().request;
        doc_a.url = "https://api.example.com/v2/invoices".to_string();
        db_a.commit_request(doc_a, client_a).unwrap();

        let mut doc_b = db_b.get_request_document(req1.id).unwrap().request;
        doc_b.headers.push(HeaderItem {
            id: Uuid::now_v7(),
            name: "X-Custom-Client-B".to_string(),
            value: "hello-b".to_string(),
            enabled: true,
            is_default: false,
            description: None,
        });
        db_b.commit_request(doc_b, client_b).unwrap();

        // Client A syncs first (rev 2)
        SyncEngine::sync_project(&db_a, Arc::clone(&provider), &binding_a, client_a, "Client-A", &opts)
            .await
            .unwrap();
        binding_a = db_a.get_project_sync_binding(proj.id).unwrap().unwrap();
        assert_eq!(binding_a.last_synced_revision, 2);

        // Client B syncs -> MUST auto-merge disjoint fields cleanly (rev 3, 0 conflicts!)
        let r_b_merge = SyncEngine::sync_project(&db_b, Arc::clone(&provider), &binding_b, client_b, "Client-B", &opts)
            .await
            .unwrap();
        assert_eq!(r_b_merge.conflicts_detected, 0);
        assert_eq!(r_b_merge.merged_entities, 1);
        assert_eq!(r_b_merge.new_revision, 3);
        binding_b = db_b.get_project_sync_binding(proj.id).unwrap().unwrap();

        // Verify Client B now has BOTH Client A's v2 URL AND Client B's custom header!
        let merged_b = db_b.get_request_document(req1.id).unwrap().request;
        assert_eq!(merged_b.url, "https://api.example.com/v2/invoices");
        assert!(merged_b.headers.iter().any(|h| h.name == "X-Custom-Client-B"));

        // Client A pulls merged revision 3
        SyncEngine::sync_project(&db_a, Arc::clone(&provider), &binding_a, client_a, "Client-A", &opts)
            .await
            .unwrap();
        binding_a = db_a.get_project_sync_binding(proj.id).unwrap().unwrap();
        assert_eq!(binding_a.last_synced_revision, 3);

        // 4. Conflicting concurrent edits on req1.url:
        //    Client A sets URL to /v3-alpha, Client B sets URL to /v3-beta.
        let mut a_conf = db_a.get_request_document(req1.id).unwrap().request;
        a_conf.url = "https://api.example.com/v3-alpha".to_string();
        db_a.commit_request(a_conf, client_a).unwrap();

        let mut b_conf = db_b.get_request_document(req1.id).unwrap().request;
        b_conf.url = "https://api.example.com/v3-beta".to_string();
        db_b.commit_request(b_conf, client_b).unwrap();

        // Client A pushes /v3-alpha (rev 4)
        SyncEngine::sync_project(&db_a, Arc::clone(&provider), &binding_a, client_a, "Client-A", &opts)
            .await
            .unwrap();
        binding_a = db_a.get_project_sync_binding(proj.id).unwrap().unwrap();

        // Client B syncs -> MUST NOT overwrite; MUST record ModifyModify conflict!
        let r_conf = SyncEngine::sync_project(&db_b, Arc::clone(&provider), &binding_b, client_b, "Client-B", &opts)
            .await
            .unwrap();
        assert_eq!(r_conf.conflicts_detected, 1);
        let open_conflicts = db_b.list_sync_conflicts(Some(proj.id), false).unwrap();
        assert_eq!(open_conflicts.len(), 1);
        assert_eq!(open_conflicts[0].conflict_kind, ConflictKind::ModifyModify);
        assert!(open_conflicts[0].base_payload_json.is_some());
        assert!(open_conflicts[0].local_payload_json.is_some());
        assert!(open_conflicts[0].remote_payload_json.is_some());

        // Resolve conflict via KeepBoth -> remote stays on original UUID, local saved as Conflict Copy
        SyncEngine::resolve_conflict(&db_b, &open_conflicts[0].id, ConflictResolution::KeepBoth, client_b)
            .unwrap();
        assert_eq!(db_b.count_open_conflicts(Some(proj.id)).unwrap(), 0);
        let reqs_b = db_b.list_project_requests(proj.id).unwrap();
        assert!(reqs_b.iter().any(|r| r.id == req1.id && r.url == "https://api.example.com/v3-alpha"));
        assert!(reqs_b.iter().any(|r| r.name.ends_with("(Conflict Copy)") && r.url == "https://api.example.com/v3-beta"));

        // 5. Offline deletion propagation via tombstones:
        //    Client A deletes synced req2 -> generates tombstone -> syncs -> Client B pulls & deletes req2!
        let created_tombstone = db_a.delete_request(req2.id, client_a).unwrap();
        assert!(created_tombstone, "previously synced request must generate a tombstone on delete!");
        let r_del = SyncEngine::sync_project(&db_a, Arc::clone(&provider), &binding_a, client_a, "Client-A", &opts)
            .await
            .unwrap();
        assert_eq!(r_del.tombstones_pushed, 1);

        binding_b = db_b.get_project_sync_binding(proj.id).unwrap().unwrap();
        let r_b_del = SyncEngine::sync_project(&db_b, Arc::clone(&provider), &binding_b, client_b, "Client-B", &opts)
            .await
            .unwrap();
        assert_eq!(r_b_del.tombstones_applied, 1);
        assert!(db_b.get_request_document(req2.id).is_err());

        // 6. Active Lock blocks concurrent writer; Expired Lock triggers takeover safely!
        let mut active_lock = LockManager::acquire(
            Arc::clone(&provider),
            proj.id,
            "Billing API",
            client_a,
            "Client-A",
            300,
            None,
            || async { Ok(()) },
        )
        .await
        .unwrap();

        let blocked = LockManager::acquire(
            Arc::clone(&provider),
            proj.id,
            "Billing API",
            client_b,
            "Client-B",
            300,
            None,
            || async { Ok(()) },
        )
        .await;
        assert!(matches!(blocked, Err(SyncError::LockedByOther { .. })));

        LockManager::release(provider.as_ref(), &mut active_lock).await.unwrap();

        // Simulate crashed writer leaving an expired lock (expired 120s ago)
        let expired_lock = SyncLockPayload {
            format_version: 1,
            id: Uuid::now_v7(),
            project_id: proj.id,
            project_name: "Billing API".to_string(),
            client_id: client_a,
            client_label: "Crashed-Client".to_string(),
            operation: "synchronization".to_string(),
            started_at: Utc::now() - Duration::minutes(10),
            heartbeat_at: Utc::now() - Duration::minutes(10),
            expires_at: Utc::now() - Duration::minutes(2),
        };
        provider
            .write_lock_bytes(
                proj.id,
                Bytes::from(serde_json::to_vec_pretty(&expired_lock).unwrap()),
                WriteCondition::IfAbsent,
            )
            .await
            .unwrap();

        let recheck_called = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let recheck_flag = Arc::clone(&recheck_called);
        let mut taken_over = LockManager::acquire(
            Arc::clone(&provider),
            proj.id,
            "Billing API",
            client_b,
            "Client-B",
            300,
            None,
            move || {
                recheck_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                async { Ok(()) }
            },
        )
        .await
        .unwrap();
        assert!(recheck_called.load(std::sync::atomic::Ordering::SeqCst));
        LockManager::release(provider.as_ref(), &mut taken_over).await.unwrap();

        // 7. Backup-only snapshot mode (must not mutate local DB)
        let backup = SyncEngine::backup_project(
            &db_a,
            Arc::clone(&provider),
            proj.id,
            "",
            apio_storage_sqlite::ResponseExportScope::None,
            true,
        )
        .await
        .unwrap();
        assert!(backup.files_written >= 3);
        assert!(backup.backup_prefix.starts_with("backups/"));
    }

    #[tokio::test]
    async fn nas_provider_enforces_readback_verification_and_stale_horizon_guard() {
        let tmp = TempDir::new().unwrap();
        let nas_dir = tmp.path().join("nas_share");
        let nas: Arc<dyn StorageProvider> = Arc::new(NasProvider::new("nas-1", &nas_dir));
        nas.health_check().await.unwrap();

        // Conditional write & ETag CAS
        let m1 = nas
            .write_bytes("test.json", Bytes::from_static(b"{\"v\":1}"), WriteCondition::IfAbsent)
            .await
            .unwrap();
        let dup = nas
            .write_bytes("test.json", Bytes::from_static(b"{\"v\":2}"), WriteCondition::IfAbsent)
            .await;
        assert!(matches!(dup, Err(ProviderError::AlreadyExists { .. })));

        let wrong = nas
            .write_bytes("test.json", Bytes::from_static(b"{\"v\":2}"), WriteCondition::IfMatch("wrong".into()))
            .await;
        assert!(matches!(wrong, Err(ProviderError::PreconditionFailed { .. })));

        let m2 = nas
            .write_bytes("test.json", Bytes::from_static(b"{\"v\":2}"), WriteCondition::IfMatch(m1.etag.unwrap()))
            .await
            .unwrap();
        nas.delete("test.json", m2.etag.as_deref()).await.unwrap();
        assert!(nas.head("test.json").await.unwrap().is_none());

        // Stale-client horizon guard test
        let db = SqliteDatabase::open(tmp.path().join("stale.db")).unwrap();
        let cid = ClientId::new_v7();
        let proj = db.create_project("Stale Test", "", cid).unwrap();
        let prov_row = StorageProviderRecord {
            id: "nas-1".to_string(),
            name: "NAS".to_string(),
            provider_type: ProviderKind::Nas,
            mode: apio_storage_sqlite::ProviderMode::Sync,
            config_json: serde_json::json!({ "mount_path": nas_dir }).to_string(),
            credential_ref: None,
            is_default: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        db.upsert_storage_provider(&prov_row).unwrap();
        let mut binding = ProjectSyncBindingRecord {
            project_id: proj.id,
            provider_id: "nas-1".to_string(),
            repository_id: RepositoryId::new_v7(),
            remote_root_path: String::new(),
            last_synced_revision: 0,
            last_synced_at: None,
            sync_responses: false,
            sync_policy: SyncPolicy::Manual,
            conflict_policy: ConflictPolicy::Prompt,
            last_error: None,
        };
        db.upsert_project_sync_binding(&binding).unwrap();

        let opts = SyncOptions {
            heartbeat_interval_secs: None,
            ..SyncOptions::default()
        };
        SyncEngine::sync_project(&db, Arc::clone(&nas), &binding, cid, "C1", &opts)
            .await
            .unwrap();

        // Advance remote tombstone_horizon_revision past client's last_synced_revision (1 -> 5)
        let manifest_path = format!("projects/{}/manifest.json", proj.id);
        let (mbytes, _) = nas.read_bytes(&manifest_path).await.unwrap().unwrap();
        let mut man: apio_repo_format::ProjectManifest = serde_json::from_slice(&mbytes).unwrap();
        man.tombstone_horizon_revision = 5;
        man.project_revision = 6;
        nas.write_bytes(
            &manifest_path,
            Bytes::from(serde_json::to_vec_pretty(&man).unwrap()),
            WriteCondition::Unconditional,
        )
        .await
        .unwrap();

        binding = db.get_project_sync_binding(proj.id).unwrap().unwrap();
        let stale_err = SyncEngine::sync_project(&db, Arc::clone(&nas), &binding, cid, "C1", &opts).await;
        assert!(matches!(
            stale_err,
            Err(SyncError::StaleClient {
                local_revision: 1,
                horizon_revision: 5
            })
        ));
    }
}
