use crate::error::{ProviderError, SyncError};
use crate::lock::{
    DEFAULT_HEARTBEAT_INTERVAL_SECS, DEFAULT_LOCK_TTL_SECS, LockManager,
};
use crate::merge::{
    ThreeWayMerge, merge_collection, merge_project, merge_request, portable_collection_hash,
    portable_project_hash, portable_request_hash, portable_response_hash,
};
use crate::provider::{BatchOp, StorageProvider, WriteCondition};
use apio_domain::{
    BlobId, ClientId, CollectionId, EntityKind, MultipartPart, MultipartValue, ProjectId,
    RepositoryId, Request, RequestBody, RequestId, ResponseRecord, SecretScope, Tombstone,
};
use apio_repo_format::schema::{
    AssetRef, ClientSyncSummary, CollectionFile, ExportAuthConfig, ExportMultipartPart,
    ExportMultipartValue, ExportRequestBody, ExportRequestSettings, FORMAT_VERSION,
    ManifestObjectEntry, ManifestTombstoneEntry, ProjectFile, ProjectManifest,
    ProjectManifestObjects, RepositoryManifest, RepositoryProjectSummary, RequestFile,
    ResponseFile, TombstoneFile,
};
use apio_storage_sqlite::{
    ConflictKind, ConflictPolicy, ProjectSyncBindingRecord, ResponseExportScope, SqliteDatabase,
    SyncConflictRecord, SyncEntityBaselineRecord,
};
use bytes::Bytes;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct SyncOptions {
    pub allow_stale_reconciliation: bool,
    pub tombstone_retention_days: i64,
    pub lock_ttl_secs: i64,
    pub heartbeat_interval_secs: Option<u64>,
    pub compress_assets: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            allow_stale_reconciliation: false,
            tombstone_retention_days: 90,
            lock_ttl_secs: DEFAULT_LOCK_TTL_SECS,
            heartbeat_interval_secs: Some(DEFAULT_HEARTBEAT_INTERVAL_SECS),
            compress_assets: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub project_id: ProjectId,
    pub previous_revision: u64,
    pub new_revision: u64,
    pub global_revision: u64,
    pub pulled_entities: usize,
    pub pushed_entities: usize,
    pub merged_entities: usize,
    pub tombstones_applied: usize,
    pub tombstones_pushed: usize,
    pub tombstones_pruned: usize,
    pub assets_uploaded: usize,
    pub assets_downloaded: usize,
    pub conflicts_detected: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupReport {
    pub project_id: ProjectId,
    pub backup_prefix: String,
    pub files_written: usize,
    pub assets_written: usize,
    pub timestamp: chrono::DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case")]
pub enum ConflictResolution {
    KeepLocal,
    KeepRemote,
    CustomMerged { merged_payload_json: String },
    KeepBoth,
}

pub struct SyncEngine;

impl SyncEngine {
    /// Lists remote projects advertised in `repository.json`.
    pub async fn list_remote_projects(
        provider: &dyn StorageProvider,
        remote_root: &str,
    ) -> Result<Option<RepositoryManifest>, SyncError> {
        let path = join_remote(remote_root, "repository.json");
        let Some((bytes, _)) = provider.read_bytes(&path).await? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// Pulls a remote project from `provider` into a local SQLite DB that does not yet have it,
    /// initializing baselines so subsequent edits participate in 3-way sync cleanly.
    pub async fn pull_remote_project(
        db: &SqliteDatabase,
        provider: Arc<dyn StorageProvider>,
        project_id: ProjectId,
        remote_root: &str,
        sync_responses: bool,
    ) -> Result<ProjectManifest, SyncError> {
        let proj_prefix = join_remote(remote_root, &format!("projects/{project_id}"));
        let manifest_path = join_remote(&proj_prefix, "manifest.json");
        let Some((m_bytes, _)) = provider.read_bytes(&manifest_path).await? else {
            return Err(SyncError::Provider(ProviderError::NotFound {
                path: manifest_path,
            }));
        };
        let manifest: ProjectManifest = serde_json::from_slice(&m_bytes)?;
        let now = Utc::now();

        // 1. Project
        let proj_path = join_remote(&proj_prefix, "project.json");
        let Some((p_bytes, p_meta)) = provider.read_bytes(&proj_path).await? else {
            return Err(SyncError::Provider(ProviderError::NotFound {
                path: proj_path,
            }));
        };
        let proj_file: ProjectFile = serde_json::from_slice(&p_bytes)?;
        let proj_hash = portable_project_hash(&proj_file)?;
        let proj_json = serde_json::to_string_pretty(&proj_file)?;
        let proj_domain = proj_file.clone().into_domain(None);
        db.upsert_imported_project(&proj_domain)?;
        db.upsert_sync_baseline(&SyncEntityBaselineRecord {
            project_id,
            entity_type: EntityKind::Project,
            entity_id: project_id.to_string(),
            base_revision: proj_file.revision,
            base_hash: proj_hash,
            base_payload_json: proj_json,
            remote_etag: p_meta.etag,
            synced_at: now,
        })?;

        // 2. Collections
        for col_id_str in manifest.objects.collections.keys() {
            let col_path = join_remote(&proj_prefix, &format!("collections/{col_id_str}.json"));
            if let Some((c_bytes, c_meta)) = provider.read_bytes(&col_path).await? {
                let col_file: CollectionFile = serde_json::from_slice(&c_bytes)?;
                let col_hash = portable_collection_hash(&col_file)?;
                let col_json = serde_json::to_string_pretty(&col_file)?;
                let col_domain = col_file.clone().into_domain(None, None);
                db.upsert_imported_collection(&col_domain)?;
                db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                    project_id,
                    entity_type: EntityKind::Collection,
                    entity_id: col_id_str.clone(),
                    base_revision: col_file.revision,
                    base_hash: col_hash,
                    base_payload_json: col_json,
                    remote_etag: c_meta.etag,
                    synced_at: now,
                })?;
            }
        }

        // 3. Requests
        let mut downloaded_assets = 0usize;
        for req_id_str in manifest.objects.requests.keys() {
            let req_path = join_remote(&proj_prefix, &format!("requests/{req_id_str}.json"));
            if let Some((r_bytes, r_meta)) = provider.read_bytes(&req_path).await? {
                let req_file: RequestFile = serde_json::from_slice(&r_bytes)?;
                let req_hash = portable_request_hash(&req_file)?;
                let req_json = serde_json::to_string_pretty(&req_file)?;
                let req_domain = request_file_to_domain(
                    db,
                    provider.as_ref(),
                    &proj_prefix,
                    &req_file,
                    &mut downloaded_assets,
                )
                .await?;
                db.upsert_imported_request(&req_domain)?;
                db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                    project_id,
                    entity_type: EntityKind::Request,
                    entity_id: req_id_str.clone(),
                    base_revision: req_file.revision,
                    base_hash: req_hash,
                    base_payload_json: req_json,
                    remote_etag: r_meta.etag,
                    synced_at: now,
                })?;
            }
        }

        // 4. Optional responses
        if sync_responses {
            for resp_id_str in manifest.objects.responses.keys() {
                let resp_path =
                    join_remote(&proj_prefix, &format!("responses/{resp_id_str}.json"));
                if let Some((rb, rm)) = provider.read_bytes(&resp_path).await? {
                    let resp_file: ResponseFile = serde_json::from_slice(&rb)?;
                    let resp_hash = portable_response_hash(&resp_file)?;
                    let resp_json = serde_json::to_string_pretty(&resp_file)?;
                    let resp_domain = response_file_to_domain(
                        db,
                        provider.as_ref(),
                        &proj_prefix,
                        &resp_file,
                        &mut downloaded_assets,
                    )
                    .await?;
                    db.insert_response(&resp_domain, &serde_json::json!({}))?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id,
                        entity_type: EntityKind::Response,
                        entity_id: resp_id_str.clone(),
                        base_revision: resp_file.revision,
                        base_hash: resp_hash,
                        base_payload_json: resp_json,
                        remote_etag: rm.etag,
                        synced_at: now,
                    })?;
                }
            }
        }

        // 5. Tombstones
        for tomb_id_str in manifest.tombstones.keys() {
            let tomb_path = join_remote(&proj_prefix, &format!("tombstones/{tomb_id_str}.json"));
            if let Some((tb, _)) = provider.read_bytes(&tomb_path).await? {
                let tomb_file: TombstoneFile = serde_json::from_slice(&tb)?;
                db.apply_remote_tombstone(&Tombstone {
                    entity_id: tomb_file.entity_id,
                    entity_type: tomb_file.entity_type,
                    project_id: tomb_file.project_id,
                    deleted_at: tomb_file.deleted_at,
                    deleted_by: tomb_file.deleted_by,
                    deleted_revision: tomb_file.deleted_revision,
                })?;
            }
        }

        Ok(manifest)
    }

    /// Executes the full provider-agnostic 10-step two-way synchronization protocol for a Project.
    pub async fn sync_project(
        db: &SqliteDatabase,
        provider: Arc<dyn StorageProvider>,
        binding: &ProjectSyncBindingRecord,
        client_id: ClientId,
        client_label: &str,
        options: &SyncOptions,
    ) -> Result<SyncReport, SyncError> {
        let project_id = binding.project_id;
        let proj_prefix = join_remote(&binding.remote_root_path, &format!("projects/{project_id}"));
        let manifest_path = join_remote(&proj_prefix, "manifest.json");
        let repo_manifest_path = join_remote(&binding.remote_root_path, "repository.json");

        let mut report = SyncReport {
            project_id,
            previous_revision: binding.last_synced_revision,
            new_revision: binding.last_synced_revision,
            global_revision: 0,
            pulled_entities: 0,
            pushed_entities: 0,
            merged_entities: 0,
            tombstones_applied: 0,
            tombstones_pushed: 0,
            tombstones_pruned: 0,
            assets_uploaded: 0,
            assets_downloaded: 0,
            conflicts_detected: 0,
            warnings: Vec::new(),
        };

        // Step 1: Read remote project manifest (+ ETag)
        let remote_manifest_opt: Option<(ProjectManifest, Option<String>)> =
            match provider.read_bytes(&manifest_path).await? {
                Some((bytes, meta)) => Some((serde_json::from_slice(&bytes)?, meta.etag)),
                None => None,
            };

        let remote_manifest_etag = remote_manifest_opt
            .as_ref()
            .and_then(|(_, etag)| etag.clone());

        // Step 2: Check stale-client tombstone horizon guard
        if let Some((ref remote_manifest, _)) = remote_manifest_opt {
            if binding.last_synced_revision > 0
                && binding.last_synced_revision < remote_manifest.tombstone_horizon_revision
                && !options.allow_stale_reconciliation
            {
                return Err(SyncError::StaleClient {
                    local_revision: binding.last_synced_revision,
                    horizon_revision: remote_manifest.tombstone_horizon_revision,
                });
            }
        }

        // Step 3: Load local committed entities, tombstones, baselines, and open conflicts
        let local_project = db.get_project(project_id)?;
        let local_collections = db.list_project_collections(project_id)?;
        let local_requests = db.list_project_requests(project_id)?;
        let local_responses = if binding.sync_responses {
            db.list_responses_for_export(project_id, None, ResponseExportScope::SyncedOnly)?
        } else {
            Vec::new()
        };
        let local_tombstones = db.list_project_tombstones(project_id)?;
        let baselines_vec = db.list_project_baselines(project_id)?;
        let open_conflicts_vec = db.list_sync_conflicts(Some(project_id), false)?;

        let mut baselines: HashMap<(EntityKind, String), SyncEntityBaselineRecord> = baselines_vec
            .into_iter()
            .map(|b| ((b.entity_type, b.entity_id.clone()), b))
            .collect();
        let mut open_conflict_ids: HashSet<(EntityKind, String)> = open_conflicts_vec
            .into_iter()
            .map(|c| (c.entity_type, c.entity_id))
            .collect();

        // Track staged remote writes & deletes to execute inside the project lock
        let mut staged_puts: Vec<(String, Bytes)> = Vec::new();
        let mut staged_deletes: Vec<String> = Vec::new();
        let mut staged_assets: HashMap<String, Bytes> = HashMap::new();
        let mut next_baselines: Vec<SyncEntityBaselineRecord> = Vec::new();
        let mut baselines_to_remove: Vec<(EntityKind, String)> = Vec::new();
        let mut tombstones_to_mark_synced: Vec<Uuid> = Vec::new();

        // Next manifest state (initialized from remote manifest if present)
        let prev_remote_rev = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.project_revision)
            .unwrap_or(0);
        let mut next_manifest_cols: BTreeMap<String, ManifestObjectEntry> = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.objects.collections.clone())
            .unwrap_or_default();
        let mut next_manifest_reqs: BTreeMap<String, ManifestObjectEntry> = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.objects.requests.clone())
            .unwrap_or_default();
        let mut next_manifest_resps: BTreeMap<String, ManifestObjectEntry> = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.objects.responses.clone())
            .unwrap_or_default();
        let mut next_manifest_tombstones: BTreeMap<String, ManifestTombstoneEntry> =
            remote_manifest_opt
                .as_ref()
                .map(|(m, _)| m.tombstones.clone())
                .unwrap_or_default();
        let mut next_clients: BTreeMap<String, ClientSyncSummary> = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.clients.clone())
            .unwrap_or_default();
        let mut next_horizon = remote_manifest_opt
            .as_ref()
            .map(|(m, _)| m.tombstone_horizon_revision)
            .unwrap_or(0);

        // Local tombstones indexed by entity_id
        let local_tomb_map: HashMap<String, Tombstone> = local_tombstones
            .iter()
            .map(|t| (t.entity_id.hyphenated().to_string(), t.clone()))
            .collect();

        // ---------------------------------------------------------------------
        // Step 4A: Sync Project Metadata (projects/<uuid>/project.json)
        // ---------------------------------------------------------------------
        let mut local_proj_file = ProjectFile::from_domain(&local_project, String::new());
        let local_proj_hash = portable_project_hash(&local_proj_file)?;
        local_proj_file.content_hash = local_proj_hash.clone();

        let next_manifest_proj: ManifestObjectEntry;
        let proj_key = (EntityKind::Project, project_id.to_string());
        if open_conflict_ids.contains(&proj_key) {
            next_manifest_proj = remote_manifest_opt
                .as_ref()
                .map(|(m, _)| m.objects.project.clone())
                .unwrap_or(ManifestObjectEntry {
                    revision: local_proj_file.revision,
                    content_hash: local_proj_hash.clone(),
                });
        } else {
            let base_opt = baselines.get(&proj_key);
            let remote_entry_opt = remote_manifest_opt.as_ref().map(|(m, _)| &m.objects.project);

            match (base_opt, remote_entry_opt) {
                (_, None) => {
                    // Initial push of project
                    let json = serde_json::to_vec_pretty(&local_proj_file)?;
                    staged_puts.push((join_remote(&proj_prefix, "project.json"), Bytes::from(json.clone())));
                    next_manifest_proj = ManifestObjectEntry {
                        revision: local_proj_file.revision,
                        content_hash: local_proj_hash.clone(),
                    };
                    next_baselines.push(SyncEntityBaselineRecord {
                        project_id,
                        entity_type: EntityKind::Project,
                        entity_id: project_id.to_string(),
                        base_revision: local_proj_file.revision,
                        base_hash: local_proj_hash,
                        base_payload_json: String::from_utf8_lossy(&json).to_string(),
                        remote_etag: None,
                        synced_at: Utc::now(),
                    });
                    report.pushed_entities += 1;
                }
                (Some(base), Some(remote_entry)) => {
                    let local_changed = local_proj_hash != base.base_hash;
                    let remote_changed = remote_entry.content_hash != base.base_hash;
                    if !local_changed && !remote_changed {
                        next_manifest_proj = remote_entry.clone();
                    } else if local_changed && !remote_changed {
                        let json = serde_json::to_vec_pretty(&local_proj_file)?;
                        staged_puts.push((join_remote(&proj_prefix, "project.json"), Bytes::from(json.clone())));
                        next_manifest_proj = ManifestObjectEntry {
                            revision: local_proj_file.revision,
                            content_hash: local_proj_hash.clone(),
                        };
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Project,
                            entity_id: project_id.to_string(),
                            base_revision: local_proj_file.revision,
                            base_hash: local_proj_hash,
                            base_payload_json: String::from_utf8_lossy(&json).to_string(),
                            remote_etag: None,
                            synced_at: Utc::now(),
                        });
                        report.pushed_entities += 1;
                    } else {
                        // Remote changed: fetch project.json
                        let p_path = join_remote(&proj_prefix, "project.json");
                        let (rb, rmeta) = provider
                            .read_bytes(&p_path)
                            .await?
                            .ok_or_else(|| ProviderError::NotFound { path: p_path })?;
                        let mut remote_file: ProjectFile = serde_json::from_slice(&rb)?;
                        let remote_hash = portable_project_hash(&remote_file)?;
                        remote_file.content_hash = remote_hash.clone();

                        if !local_changed || local_proj_hash == remote_hash {
                            let domain = remote_file.clone().into_domain(None);
                            db.upsert_imported_project(&domain)?;
                            let rjson = serde_json::to_string_pretty(&remote_file)?;
                            next_baselines.push(SyncEntityBaselineRecord {
                                project_id,
                                entity_type: EntityKind::Project,
                                entity_id: project_id.to_string(),
                                base_revision: remote_file.revision,
                                base_hash: remote_hash,
                                base_payload_json: rjson,
                                remote_etag: rmeta.etag,
                                synced_at: Utc::now(),
                            });
                            next_manifest_proj = remote_entry.clone();
                            if !local_changed {
                                report.pulled_entities += 1;
                            }
                        } else {
                            let base_file: Option<ProjectFile> =
                                serde_json::from_str(&base.base_payload_json).ok();
                            match merge_project(
                                base_file.as_ref(),
                                &local_proj_file,
                                &remote_file,
                                client_id,
                            ) {
                                ThreeWayMerge::Merged(merged) => {
                                    let merged_hash = portable_project_hash(&merged)?;
                                    let domain = merged.clone().into_domain(None);
                                    db.upsert_imported_project(&domain)?;
                                    let mjson = serde_json::to_vec_pretty(&merged)?;
                                    staged_puts.push((
                                        join_remote(&proj_prefix, "project.json"),
                                        Bytes::from(mjson.clone()),
                                    ));
                                    next_manifest_proj = ManifestObjectEntry {
                                        revision: merged.revision,
                                        content_hash: merged_hash.clone(),
                                    };
                                    next_baselines.push(SyncEntityBaselineRecord {
                                        project_id,
                                        entity_type: EntityKind::Project,
                                        entity_id: project_id.to_string(),
                                        base_revision: merged.revision,
                                        base_hash: merged_hash,
                                        base_payload_json: String::from_utf8_lossy(&mjson)
                                            .to_string(),
                                        remote_etag: None,
                                        synced_at: Utc::now(),
                                    });
                                    report.merged_entities += 1;
                                    report.pushed_entities += 1;
                                }
                                ThreeWayMerge::Conflict { .. } => {
                                    let conflict = SyncConflictRecord {
                                        id: Uuid::now_v7().hyphenated().to_string(),
                                        project_id,
                                        entity_type: EntityKind::Project,
                                        entity_id: project_id.to_string(),
                                        conflict_kind: ConflictKind::ModifyModify,
                                        base_payload_json: Some(base.base_payload_json.clone()),
                                        local_payload_json: Some(serde_json::to_string_pretty(
                                            &local_proj_file,
                                        )?),
                                        remote_payload_json: Some(serde_json::to_string_pretty(
                                            &remote_file,
                                        )?),
                                        local_revision: Some(local_proj_file.revision),
                                        remote_revision: Some(remote_file.revision),
                                        detected_at: Utc::now(),
                                        resolved: false,
                                        resolution: None,
                                        resolved_at: None,
                                    };
                                    db.upsert_open_sync_conflict(&conflict)?;
                                    open_conflict_ids.insert(proj_key);
                                    next_manifest_proj = remote_entry.clone();
                                    report.conflicts_detected += 1;
                                }
                            }
                        }
                    }
                }
                (None, Some(remote_entry)) => {
                    // Both local and remote exist without baseline
                    let p_path = join_remote(&proj_prefix, "project.json");
                    let (rb, rmeta) = provider
                        .read_bytes(&p_path)
                        .await?
                        .ok_or_else(|| ProviderError::NotFound { path: p_path })?;
                    let remote_file: ProjectFile = serde_json::from_slice(&rb)?;
                    let remote_hash = portable_project_hash(&remote_file)?;
                    if local_proj_hash == remote_hash {
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Project,
                            entity_id: project_id.to_string(),
                            base_revision: remote_file.revision,
                            base_hash: remote_hash,
                            base_payload_json: serde_json::to_string_pretty(&remote_file)?,
                            remote_etag: rmeta.etag,
                            synced_at: Utc::now(),
                        });
                    } else {
                        let conflict = SyncConflictRecord {
                            id: Uuid::now_v7().hyphenated().to_string(),
                            project_id,
                            entity_type: EntityKind::Project,
                            entity_id: project_id.to_string(),
                            conflict_kind: ConflictKind::ModifyModify,
                            base_payload_json: None,
                            local_payload_json: Some(serde_json::to_string_pretty(
                                &local_proj_file,
                            )?),
                            remote_payload_json: Some(serde_json::to_string_pretty(&remote_file)?),
                            local_revision: Some(local_proj_file.revision),
                            remote_revision: Some(remote_file.revision),
                            detected_at: Utc::now(),
                            resolved: false,
                            resolution: None,
                            resolved_at: None,
                        };
                        db.upsert_open_sync_conflict(&conflict)?;
                        open_conflict_ids.insert(proj_key);
                        report.conflicts_detected += 1;
                    }
                    next_manifest_proj = remote_entry.clone();
                }
            }
        }

        // ---------------------------------------------------------------------
        // Step 4B: Sync Collections (projects/<uuid>/collections/<id>.json)
        // ---------------------------------------------------------------------
        let mut local_col_map: HashMap<String, CollectionFile> = HashMap::new();
        for col in &local_collections {
            let mut cf = CollectionFile::from_domain(col, String::new());
            cf.content_hash = portable_collection_hash(&cf)?;
            local_col_map.insert(col.id.to_string(), cf);
        }

        let mut all_col_ids: BTreeMap<String, ()> = BTreeMap::new();
        for id in local_col_map.keys() {
            all_col_ids.insert(id.clone(), ());
        }
        for id in next_manifest_cols.keys() {
            all_col_ids.insert(id.clone(), ());
        }
        for ((k, id), _) in &baselines {
            if *k == EntityKind::Collection {
                all_col_ids.insert(id.clone(), ());
            }
        }
        for (id, t) in &next_manifest_tombstones {
            if t.entity_type == EntityKind::Collection {
                all_col_ids.insert(id.clone(), ());
            }
        }
        for (id, t) in &local_tomb_map {
            if t.entity_type == EntityKind::Collection {
                all_col_ids.insert(id.clone(), ());
            }
        }

        for col_id_str in all_col_ids.keys() {
            let key = (EntityKind::Collection, col_id_str.clone());
            if open_conflict_ids.contains(&key) {
                continue; // Hold back conflicted entity; other entities still sync cleanly
            }

            let base_opt = baselines.get(&key);
            let local_opt = local_col_map.get(col_id_str);
            let local_tomb = local_tomb_map.get(col_id_str);
            let remote_entry_opt = remote_manifest_opt
                .as_ref()
                .and_then(|(m, _)| m.objects.collections.get(col_id_str));
            let remote_tomb_opt = remote_manifest_opt
                .as_ref()
                .and_then(|(m, _)| m.tombstones.get(col_id_str))
                .filter(|t| t.entity_type == EntityKind::Collection);

            let rel_path = join_remote(&proj_prefix, &format!("collections/{col_id_str}.json"));

            match (local_opt, remote_entry_opt, remote_tomb_opt, base_opt) {
                // Local exists, remote absent & not tombstoned -> Push new collection
                (Some(local_cf), None, None, None) => {
                    let json = serde_json::to_vec_pretty(local_cf)?;
                    staged_puts.push((rel_path, Bytes::from(json.clone())));
                    next_manifest_cols.insert(
                        col_id_str.clone(),
                        ManifestObjectEntry {
                            revision: local_cf.revision,
                            content_hash: local_cf.content_hash.clone(),
                        },
                    );
                    next_baselines.push(SyncEntityBaselineRecord {
                        project_id,
                        entity_type: EntityKind::Collection,
                        entity_id: col_id_str.clone(),
                        base_revision: local_cf.revision,
                        base_hash: local_cf.content_hash.clone(),
                        base_payload_json: String::from_utf8_lossy(&json).to_string(),
                        remote_etag: None,
                        synced_at: Utc::now(),
                    });
                    report.pushed_entities += 1;
                }
                // Remote exists, local absent & not locally tombstoned -> Pull new collection
                (None, Some(_), None, None) if local_tomb.is_none() => {
                    if let Some((rb, rm)) = provider.read_bytes(&rel_path).await? {
                        let mut rf: CollectionFile = serde_json::from_slice(&rb)?;
                        rf.content_hash = portable_collection_hash(&rf)?;
                        let dom = rf.clone().into_domain(None, None);
                        db.upsert_imported_collection(&dom)?;
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Collection,
                            entity_id: col_id_str.clone(),
                            base_revision: rf.revision,
                            base_hash: rf.content_hash.clone(),
                            base_payload_json: serde_json::to_string_pretty(&rf)?,
                            remote_etag: rm.etag,
                            synced_at: Utc::now(),
                        });
                        report.pulled_entities += 1;
                    }
                }
                // Remote tombstoned & local still present
                (Some(local_cf), _, Some(rtomb), Some(base)) => {
                    let local_changed = local_cf.content_hash != base.base_hash;
                    if !local_changed {
                        let tomb = fetch_remote_tombstone(
                            provider.as_ref(),
                            &proj_prefix,
                            col_id_str,
                            rtomb,
                            project_id,
                            client_id,
                        )
                        .await?;
                        db.apply_remote_tombstone(&tomb)?;
                        baselines_to_remove.push(key);
                        report.tombstones_applied += 1;
                    } else {
                        // ModifyDelete conflict! Preserve local until user decides.
                        let conflict = SyncConflictRecord {
                            id: Uuid::now_v7().hyphenated().to_string(),
                            project_id,
                            entity_type: EntityKind::Collection,
                            entity_id: col_id_str.clone(),
                            conflict_kind: ConflictKind::ModifyDelete,
                            base_payload_json: Some(base.base_payload_json.clone()),
                            local_payload_json: Some(serde_json::to_string_pretty(local_cf)?),
                            remote_payload_json: None,
                            local_revision: Some(local_cf.revision),
                            remote_revision: Some(rtomb.deleted_revision),
                            detected_at: Utc::now(),
                            resolved: false,
                            resolution: None,
                            resolved_at: None,
                        };
                        db.upsert_open_sync_conflict(&conflict)?;
                        report.conflicts_detected += 1;
                    }
                }
                // Local deleted (tombstoned) & remote still active
                (None, Some(remote_entry), None, Some(base)) => {
                    let remote_changed = remote_entry.content_hash != base.base_hash;
                    if !remote_changed {
                        // Push deletion tombstone!
                        let tomb = local_tomb.cloned().unwrap_or(Tombstone {
                            entity_id: col_id_str.parse().unwrap_or_else(|_| Uuid::now_v7()),
                            entity_type: EntityKind::Collection,
                            project_id: Some(project_id),
                            deleted_at: Utc::now(),
                            deleted_by: client_id,
                            deleted_revision: prev_remote_rev + 1,
                        });
                        stage_tombstone_push(
                            &proj_prefix,
                            &tomb,
                            prev_remote_rev + 1,
                            &rel_path,
                            &mut staged_puts,
                            &mut staged_deletes,
                            &mut next_manifest_tombstones,
                        )?;
                        next_manifest_cols.remove(col_id_str);
                        baselines_to_remove.push(key);
                        tombstones_to_mark_synced.push(tomb.entity_id);
                        report.tombstones_pushed += 1;
                    } else if let Some((rb, _)) = provider.read_bytes(&rel_path).await? {
                        // DeleteModify conflict!
                        let rf: CollectionFile = serde_json::from_slice(&rb)?;
                        let conflict = SyncConflictRecord {
                            id: Uuid::now_v7().hyphenated().to_string(),
                            project_id,
                            entity_type: EntityKind::Collection,
                            entity_id: col_id_str.clone(),
                            conflict_kind: ConflictKind::DeleteModify,
                            base_payload_json: Some(base.base_payload_json.clone()),
                            local_payload_json: None,
                            remote_payload_json: Some(serde_json::to_string_pretty(&rf)?),
                            local_revision: local_tomb.map(|t| t.deleted_revision),
                            remote_revision: Some(rf.revision),
                            detected_at: Utc::now(),
                            resolved: false,
                            resolution: None,
                            resolved_at: None,
                        };
                        db.upsert_open_sync_conflict(&conflict)?;
                        report.conflicts_detected += 1;
                    }
                }
                // Both local and remote active
                (Some(local_cf), Some(remote_entry), None, base_opt) => {
                    let local_changed = base_opt
                        .map(|b| local_cf.content_hash != b.base_hash)
                        .unwrap_or(true);
                    let remote_changed = base_opt
                        .map(|b| remote_entry.content_hash != b.base_hash)
                        .unwrap_or(true);

                    if !local_changed && !remote_changed {
                        // No-op
                    } else if local_changed && !remote_changed {
                        let json = serde_json::to_vec_pretty(local_cf)?;
                        staged_puts.push((rel_path, Bytes::from(json.clone())));
                        next_manifest_cols.insert(
                            col_id_str.clone(),
                            ManifestObjectEntry {
                                revision: local_cf.revision,
                                content_hash: local_cf.content_hash.clone(),
                            },
                        );
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Collection,
                            entity_id: col_id_str.clone(),
                            base_revision: local_cf.revision,
                            base_hash: local_cf.content_hash.clone(),
                            base_payload_json: String::from_utf8_lossy(&json).to_string(),
                            remote_etag: None,
                            synced_at: Utc::now(),
                        });
                        report.pushed_entities += 1;
                    } else if let Some((rb, rm)) = provider.read_bytes(&rel_path).await? {
                        let mut rf: CollectionFile = serde_json::from_slice(&rb)?;
                        rf.content_hash = portable_collection_hash(&rf)?;

                        if !local_changed || local_cf.content_hash == rf.content_hash {
                            let dom = rf.clone().into_domain(None, None);
                            db.upsert_imported_collection(&dom)?;
                            next_baselines.push(SyncEntityBaselineRecord {
                                project_id,
                                entity_type: EntityKind::Collection,
                                entity_id: col_id_str.clone(),
                                base_revision: rf.revision,
                                base_hash: rf.content_hash.clone(),
                                base_payload_json: serde_json::to_string_pretty(&rf)?,
                                remote_etag: rm.etag,
                                synced_at: Utc::now(),
                            });
                            if !local_changed {
                                report.pulled_entities += 1;
                            }
                        } else {
                            let base_cf: Option<CollectionFile> = base_opt
                                .and_then(|b| serde_json::from_str(&b.base_payload_json).ok());
                            match merge_collection(base_cf.as_ref(), local_cf, &rf, client_id) {
                                ThreeWayMerge::Merged(merged) => {
                                    let dom = merged.clone().into_domain(None, None);
                                    db.upsert_imported_collection(&dom)?;
                                    let mjson = serde_json::to_vec_pretty(&merged)?;
                                    staged_puts.push((rel_path, Bytes::from(mjson.clone())));
                                    next_manifest_cols.insert(
                                        col_id_str.clone(),
                                        ManifestObjectEntry {
                                            revision: merged.revision,
                                            content_hash: merged.content_hash.clone(),
                                        },
                                    );
                                    next_baselines.push(SyncEntityBaselineRecord {
                                        project_id,
                                        entity_type: EntityKind::Collection,
                                        entity_id: col_id_str.clone(),
                                        base_revision: merged.revision,
                                        base_hash: merged.content_hash.clone(),
                                        base_payload_json: String::from_utf8_lossy(&mjson)
                                            .to_string(),
                                        remote_etag: None,
                                        synced_at: Utc::now(),
                                    });
                                    report.merged_entities += 1;
                                    report.pushed_entities += 1;
                                }
                                ThreeWayMerge::Conflict { .. } => {
                                    if binding.conflict_policy == ConflictPolicy::KeepBoth {
                                        // Apply remote under original UUID + duplicate local as Conflict Copy
                                        let dom = rf.clone().into_domain(None, None);
                                        db.upsert_imported_collection(&dom)?;
                                        let mut copy_col = local_cf
                                            .clone()
                                            .into_domain(Some(CollectionId::new_v7()), None);
                                        copy_col.name =
                                            format!("{} (Conflict Copy)", copy_col.name);
                                        db.upsert_imported_collection(&copy_col)?;
                                        next_baselines.push(SyncEntityBaselineRecord {
                                            project_id,
                                            entity_type: EntityKind::Collection,
                                            entity_id: col_id_str.clone(),
                                            base_revision: rf.revision,
                                            base_hash: rf.content_hash.clone(),
                                            base_payload_json: serde_json::to_string_pretty(&rf)?,
                                            remote_etag: rm.etag,
                                            synced_at: Utc::now(),
                                        });
                                        report.warnings.push(format!(
                                            "Auto-resolved collection '{}' via Keep Both policy.",
                                            local_cf.name
                                        ));
                                    } else {
                                        let conflict = SyncConflictRecord {
                                            id: Uuid::now_v7().hyphenated().to_string(),
                                            project_id,
                                            entity_type: EntityKind::Collection,
                                            entity_id: col_id_str.clone(),
                                            conflict_kind: ConflictKind::ModifyModify,
                                            base_payload_json: base_opt
                                                .map(|b| b.base_payload_json.clone()),
                                            local_payload_json: Some(serde_json::to_string_pretty(
                                                local_cf,
                                            )?),
                                            remote_payload_json: Some(
                                                serde_json::to_string_pretty(&rf)?,
                                            ),
                                            local_revision: Some(local_cf.revision),
                                            remote_revision: Some(rf.revision),
                                            detected_at: Utc::now(),
                                            resolved: false,
                                            resolution: None,
                                            resolved_at: None,
                                        };
                                        db.upsert_open_sync_conflict(&conflict)?;
                                        report.conflicts_detected += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // ---------------------------------------------------------------------
        // Step 4C: Sync Requests (projects/<uuid>/requests/<id>.json)
        // ---------------------------------------------------------------------
        let mut local_req_map: HashMap<String, RequestFile> = HashMap::new();
        let mut local_req_assets: HashMap<String, Vec<(String, Bytes)>> = HashMap::new();
        for req in &local_requests {
            let (mut rf, assets) =
                build_request_file_and_assets(db, req, options.compress_assets)?;
            rf.content_hash = portable_request_hash(&rf)?;
            local_req_assets.insert(req.id.to_string(), assets);
            local_req_map.insert(req.id.to_string(), rf);
        }

        let mut all_req_ids: BTreeMap<String, ()> = BTreeMap::new();
        for id in local_req_map.keys() {
            all_req_ids.insert(id.clone(), ());
        }
        for id in next_manifest_reqs.keys() {
            all_req_ids.insert(id.clone(), ());
        }
        for ((k, id), _) in &baselines {
            if *k == EntityKind::Request {
                all_req_ids.insert(id.clone(), ());
            }
        }
        for (id, t) in &next_manifest_tombstones {
            if t.entity_type == EntityKind::Request {
                all_req_ids.insert(id.clone(), ());
            }
        }
        for (id, t) in &local_tomb_map {
            if t.entity_type == EntityKind::Request {
                all_req_ids.insert(id.clone(), ());
            }
        }

        for req_id_str in all_req_ids.keys() {
            let key = (EntityKind::Request, req_id_str.clone());
            if open_conflict_ids.contains(&key) {
                continue;
            }

            let base_opt = baselines.get(&key);
            let local_opt = local_req_map.get(req_id_str);
            let local_tomb = local_tomb_map.get(req_id_str);
            let remote_entry_opt = remote_manifest_opt
                .as_ref()
                .and_then(|(m, _)| m.objects.requests.get(req_id_str));
            let remote_tomb_opt = remote_manifest_opt
                .as_ref()
                .and_then(|(m, _)| m.tombstones.get(req_id_str))
                .filter(|t| t.entity_type == EntityKind::Request);

            let rel_path = join_remote(&proj_prefix, &format!("requests/{req_id_str}.json"));

            match (local_opt, remote_entry_opt, remote_tomb_opt, base_opt) {
                // Local new request -> push
                (Some(local_rf), None, None, None) => {
                    let json = serde_json::to_vec_pretty(local_rf)?;
                    staged_puts.push((rel_path, Bytes::from(json.clone())));
                    if let Some(assets) = local_req_assets.get(req_id_str) {
                        for (apath, abytes) in assets {
                            staged_assets
                                .entry(join_remote(&proj_prefix, apath))
                                .or_insert_with(|| abytes.clone());
                        }
                    }
                    next_manifest_reqs.insert(
                        req_id_str.clone(),
                        ManifestObjectEntry {
                            revision: local_rf.revision,
                            content_hash: local_rf.content_hash.clone(),
                        },
                    );
                    next_baselines.push(SyncEntityBaselineRecord {
                        project_id,
                        entity_type: EntityKind::Request,
                        entity_id: req_id_str.clone(),
                        base_revision: local_rf.revision,
                        base_hash: local_rf.content_hash.clone(),
                        base_payload_json: String::from_utf8_lossy(&json).to_string(),
                        remote_etag: None,
                        synced_at: Utc::now(),
                    });
                    report.pushed_entities += 1;
                }
                // Remote new request -> pull
                (None, Some(_), None, None) if local_tomb.is_none() => {
                    if let Some((rb, rm)) = provider.read_bytes(&rel_path).await? {
                        let mut rf: RequestFile = serde_json::from_slice(&rb)?;
                        rf.content_hash = portable_request_hash(&rf)?;
                        let dom = request_file_to_domain(
                            db,
                            provider.as_ref(),
                            &proj_prefix,
                            &rf,
                            &mut report.assets_downloaded,
                        )
                        .await?;
                        db.upsert_imported_request(&dom)?;
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Request,
                            entity_id: req_id_str.clone(),
                            base_revision: rf.revision,
                            base_hash: rf.content_hash.clone(),
                            base_payload_json: serde_json::to_string_pretty(&rf)?,
                            remote_etag: rm.etag,
                            synced_at: Utc::now(),
                        });
                        report.pulled_entities += 1;
                    }
                }
                // Remote tombstoned & local active
                (Some(local_rf), _, Some(rtomb), Some(base)) => {
                    let local_changed = local_rf.content_hash != base.base_hash;
                    if !local_changed {
                        let tomb = fetch_remote_tombstone(
                            provider.as_ref(),
                            &proj_prefix,
                            req_id_str,
                            rtomb,
                            project_id,
                            client_id,
                        )
                        .await?;
                        db.apply_remote_tombstone(&tomb)?;
                        baselines_to_remove.push(key);
                        report.tombstones_applied += 1;
                    } else {
                        let conflict = SyncConflictRecord {
                            id: Uuid::now_v7().hyphenated().to_string(),
                            project_id,
                            entity_type: EntityKind::Request,
                            entity_id: req_id_str.clone(),
                            conflict_kind: ConflictKind::ModifyDelete,
                            base_payload_json: Some(base.base_payload_json.clone()),
                            local_payload_json: Some(serde_json::to_string_pretty(local_rf)?),
                            remote_payload_json: None,
                            local_revision: Some(local_rf.revision),
                            remote_revision: Some(rtomb.deleted_revision),
                            detected_at: Utc::now(),
                            resolved: false,
                            resolution: None,
                            resolved_at: None,
                        };
                        db.upsert_open_sync_conflict(&conflict)?;
                        report.conflicts_detected += 1;
                    }
                }
                // Local deleted (tombstoned) & remote active
                (None, Some(remote_entry), None, Some(base)) => {
                    let remote_changed = remote_entry.content_hash != base.base_hash;
                    if !remote_changed {
                        let tomb = local_tomb.cloned().unwrap_or(Tombstone {
                            entity_id: req_id_str.parse().unwrap_or_else(|_| Uuid::now_v7()),
                            entity_type: EntityKind::Request,
                            project_id: Some(project_id),
                            deleted_at: Utc::now(),
                            deleted_by: client_id,
                            deleted_revision: prev_remote_rev + 1,
                        });
                        stage_tombstone_push(
                            &proj_prefix,
                            &tomb,
                            prev_remote_rev + 1,
                            &rel_path,
                            &mut staged_puts,
                            &mut staged_deletes,
                            &mut next_manifest_tombstones,
                        )?;
                        next_manifest_reqs.remove(req_id_str);
                        baselines_to_remove.push(key);
                        tombstones_to_mark_synced.push(tomb.entity_id);
                        report.tombstones_pushed += 1;
                    } else if let Some((rb, _)) = provider.read_bytes(&rel_path).await? {
                        let rf: RequestFile = serde_json::from_slice(&rb)?;
                        let conflict = SyncConflictRecord {
                            id: Uuid::now_v7().hyphenated().to_string(),
                            project_id,
                            entity_type: EntityKind::Request,
                            entity_id: req_id_str.clone(),
                            conflict_kind: ConflictKind::DeleteModify,
                            base_payload_json: Some(base.base_payload_json.clone()),
                            local_payload_json: None,
                            remote_payload_json: Some(serde_json::to_string_pretty(&rf)?),
                            local_revision: local_tomb.map(|t| t.deleted_revision),
                            remote_revision: Some(rf.revision),
                            detected_at: Utc::now(),
                            resolved: false,
                            resolution: None,
                            resolved_at: None,
                        };
                        db.upsert_open_sync_conflict(&conflict)?;
                        report.conflicts_detected += 1;
                    }
                }
                // Both local and remote active -> 3-way compare & merge
                (Some(local_rf), Some(remote_entry), None, base_opt) => {
                    let local_changed = base_opt
                        .map(|b| local_rf.content_hash != b.base_hash)
                        .unwrap_or(true);
                    let remote_changed = base_opt
                        .map(|b| remote_entry.content_hash != b.base_hash)
                        .unwrap_or(true);

                    if !local_changed && !remote_changed {
                        // No-op
                    } else if local_changed && !remote_changed {
                        let json = serde_json::to_vec_pretty(local_rf)?;
                        staged_puts.push((rel_path, Bytes::from(json.clone())));
                        if let Some(assets) = local_req_assets.get(req_id_str) {
                            for (apath, abytes) in assets {
                                staged_assets
                                    .entry(join_remote(&proj_prefix, apath))
                                    .or_insert_with(|| abytes.clone());
                            }
                        }
                        next_manifest_reqs.insert(
                            req_id_str.clone(),
                            ManifestObjectEntry {
                                revision: local_rf.revision,
                                content_hash: local_rf.content_hash.clone(),
                            },
                        );
                        next_baselines.push(SyncEntityBaselineRecord {
                            project_id,
                            entity_type: EntityKind::Request,
                            entity_id: req_id_str.clone(),
                            base_revision: local_rf.revision,
                            base_hash: local_rf.content_hash.clone(),
                            base_payload_json: String::from_utf8_lossy(&json).to_string(),
                            remote_etag: None,
                            synced_at: Utc::now(),
                        });
                        report.pushed_entities += 1;
                    } else if let Some((rb, rm)) = provider.read_bytes(&rel_path).await? {
                        let mut rf: RequestFile = serde_json::from_slice(&rb)?;
                        rf.content_hash = portable_request_hash(&rf)?;

                        if !local_changed || local_rf.content_hash == rf.content_hash {
                            let dom = request_file_to_domain(
                                db,
                                provider.as_ref(),
                                &proj_prefix,
                                &rf,
                                &mut report.assets_downloaded,
                            )
                            .await?;
                            db.upsert_imported_request(&dom)?;
                            next_baselines.push(SyncEntityBaselineRecord {
                                project_id,
                                entity_type: EntityKind::Request,
                                entity_id: req_id_str.clone(),
                                base_revision: rf.revision,
                                base_hash: rf.content_hash.clone(),
                                base_payload_json: serde_json::to_string_pretty(&rf)?,
                                remote_etag: rm.etag,
                                synced_at: Utc::now(),
                            });
                            if !local_changed {
                                report.pulled_entities += 1;
                            }
                        } else {
                            let base_rf: Option<RequestFile> = base_opt
                                .and_then(|b| serde_json::from_str(&b.base_payload_json).ok());
                            match merge_request(base_rf.as_ref(), local_rf, &rf, client_id) {
                                ThreeWayMerge::Merged(merged) => {
                                    let dom = request_file_to_domain(
                                        db,
                                        provider.as_ref(),
                                        &proj_prefix,
                                        &merged,
                                        &mut report.assets_downloaded,
                                    )
                                    .await?;
                                    db.upsert_imported_request(&dom)?;
                                    let mjson = serde_json::to_vec_pretty(&merged)?;
                                    staged_puts.push((rel_path, Bytes::from(mjson.clone())));
                                    if let Some(assets) = local_req_assets.get(req_id_str) {
                                        for (apath, abytes) in assets {
                                            staged_assets
                                                .entry(join_remote(&proj_prefix, apath))
                                                .or_insert_with(|| abytes.clone());
                                        }
                                    }
                                    next_manifest_reqs.insert(
                                        req_id_str.clone(),
                                        ManifestObjectEntry {
                                            revision: merged.revision,
                                            content_hash: merged.content_hash.clone(),
                                        },
                                    );
                                    next_baselines.push(SyncEntityBaselineRecord {
                                        project_id,
                                        entity_type: EntityKind::Request,
                                        entity_id: req_id_str.clone(),
                                        base_revision: merged.revision,
                                        base_hash: merged.content_hash.clone(),
                                        base_payload_json: String::from_utf8_lossy(&mjson)
                                            .to_string(),
                                        remote_etag: None,
                                        synced_at: Utc::now(),
                                    });
                                    report.merged_entities += 1;
                                    report.pushed_entities += 1;
                                }
                                ThreeWayMerge::Conflict { .. } => {
                                    if binding.conflict_policy == ConflictPolicy::KeepBoth {
                                        let dom = request_file_to_domain(
                                            db,
                                            provider.as_ref(),
                                            &proj_prefix,
                                            &rf,
                                            &mut report.assets_downloaded,
                                        )
                                        .await?;
                                        db.upsert_imported_request(&dom)?;

                                        let mut local_copy = request_file_to_domain(
                                            db,
                                            provider.as_ref(),
                                            &proj_prefix,
                                            local_rf,
                                            &mut report.assets_downloaded,
                                        )
                                        .await?;
                                        local_copy.id = RequestId::new_v7();
                                        local_copy.name =
                                            format!("{} (Conflict Copy)", local_copy.name);
                                        db.upsert_imported_request(&local_copy)?;

                                        next_baselines.push(SyncEntityBaselineRecord {
                                            project_id,
                                            entity_type: EntityKind::Request,
                                            entity_id: req_id_str.clone(),
                                            base_revision: rf.revision,
                                            base_hash: rf.content_hash.clone(),
                                            base_payload_json: serde_json::to_string_pretty(&rf)?,
                                            remote_etag: rm.etag,
                                            synced_at: Utc::now(),
                                        });
                                        report.warnings.push(format!(
                                            "Auto-resolved request '{}' via Keep Both policy.",
                                            local_rf.name
                                        ));
                                    } else {
                                        let conflict = SyncConflictRecord {
                                            id: Uuid::now_v7().hyphenated().to_string(),
                                            project_id,
                                            entity_type: EntityKind::Request,
                                            entity_id: req_id_str.clone(),
                                            conflict_kind: ConflictKind::ModifyModify,
                                            base_payload_json: base_opt
                                                .map(|b| b.base_payload_json.clone()),
                                            local_payload_json: Some(serde_json::to_string_pretty(
                                                local_rf,
                                            )?),
                                            remote_payload_json: Some(
                                                serde_json::to_string_pretty(&rf)?,
                                            ),
                                            local_revision: Some(local_rf.revision),
                                            remote_revision: Some(rf.revision),
                                            detected_at: Utc::now(),
                                            resolved: false,
                                            resolution: None,
                                            resolved_at: None,
                                        };
                                        db.upsert_open_sync_conflict(&conflict)?;
                                        report.conflicts_detected += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // ---------------------------------------------------------------------
        // Step 4D: Optional Response Synchronization (only when sync_responses=true)
        // ---------------------------------------------------------------------
        if binding.sync_responses {
            let max_bytes = provider.capabilities().max_single_upload_bytes;
            for resp in &local_responses {
                let rid = resp.id.to_string();
                let (rf, asset_opt) =
                    build_response_file_and_asset(db, resp, options.compress_assets)?;
                let rhash = portable_response_hash(&rf)?;
                let remote_same = next_manifest_resps
                    .get(&rid)
                    .map(|e| e.content_hash == rhash)
                    .unwrap_or(false);
                if !remote_same {
                    if let (Some(limit), Some((apath, abytes))) = (max_bytes, &asset_opt) {
                        if abytes.len() as u64 > limit {
                            report.warnings.push(format!(
                                "Skipped syncing response {} asset ({} bytes exceeds provider limit of {} bytes).",
                                rid,
                                abytes.len(),
                                limit
                            ));
                            continue;
                        }
                        staged_assets
                            .entry(join_remote(&proj_prefix, apath))
                            .or_insert_with(|| abytes.clone());
                    } else if let Some((apath, abytes)) = asset_opt {
                        staged_assets
                            .entry(join_remote(&proj_prefix, &apath))
                            .or_insert(abytes);
                    }

                    let json = serde_json::to_vec_pretty(&rf)?;
                    staged_puts.push((
                        join_remote(&proj_prefix, &format!("responses/{rid}.json")),
                        Bytes::from(json.clone()),
                    ));
                    next_manifest_resps.insert(
                        rid.clone(),
                        ManifestObjectEntry {
                            revision: rf.revision,
                            content_hash: rhash.clone(),
                        },
                    );
                    next_baselines.push(SyncEntityBaselineRecord {
                        project_id,
                        entity_type: EntityKind::Response,
                        entity_id: rid,
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: String::from_utf8_lossy(&json).to_string(),
                        remote_etag: None,
                        synced_at: Utc::now(),
                    });
                    report.pushed_entities += 1;
                }
            }

            // Pull remotely synced responses not yet present locally
            if let Some((ref rman, _)) = remote_manifest_opt {
                for resp_id_str in rman.objects.responses.keys() {
                    let key = (EntityKind::Response, resp_id_str.clone());
                    if baselines.contains_key(&key) {
                        continue;
                    }
                    let resp_path =
                        join_remote(&proj_prefix, &format!("responses/{resp_id_str}.json"));
                    if let Some((rb, rm)) = provider.read_bytes(&resp_path).await? {
                        let rf: ResponseFile = serde_json::from_slice(&rb)?;
                        let rhash = portable_response_hash(&rf)?;
                        let dom = response_file_to_domain(
                            db,
                            provider.as_ref(),
                            &proj_prefix,
                            &rf,
                            &mut report.assets_downloaded,
                        )
                        .await?;
                        // Only insert if parent request exists locally
                        if db.get_request_document(dom.request_id).is_ok() {
                            let _ = db.insert_response(&dom, &serde_json::json!({}));
                            next_baselines.push(SyncEntityBaselineRecord {
                                project_id,
                                entity_type: EntityKind::Response,
                                entity_id: resp_id_str.clone(),
                                base_revision: rf.revision,
                                base_hash: rhash,
                                base_payload_json: serde_json::to_string_pretty(&rf)?,
                                remote_etag: rm.etag,
                                synced_at: Utc::now(),
                            });
                            report.pulled_entities += 1;
                        }
                    }
                }
            }
        }

        // ---------------------------------------------------------------------
        // Step 5: Push Phase (Under Project Lock) if remote changes are staged
        // ---------------------------------------------------------------------
        let has_remote_writes =
            !staged_puts.is_empty() || !staged_deletes.is_empty() || remote_manifest_opt.is_none();

        let mut final_project_rev = prev_remote_rev;
        let mut final_global_rev = 0u64;

        if has_remote_writes {
            let expected_etag_before_lock = remote_manifest_etag.clone();
            let manifest_path_for_recheck = manifest_path.clone();
            let provider_for_recheck = Arc::clone(&provider);

            let mut lock_handle = LockManager::acquire(
                Arc::clone(&provider),
                project_id,
                &local_project.name,
                client_id,
                client_label,
                options.lock_ttl_secs,
                options.heartbeat_interval_secs,
                move || async move {
                    // Re-check remote manifest state before taking over an expired lock
                    let cur_etag = provider_for_recheck
                        .head(&manifest_path_for_recheck)
                        .await?
                        .and_then(|m| m.etag);
                    if cur_etag != expected_etag_before_lock {
                        return Err(SyncError::ConcurrentRemoteChange);
                    }
                    Ok(())
                },
            )
            .await?;

            // Execute push inside a closure-like block so lock is ALWAYS released afterward!
            let push_result: Result<(u64, u64, usize, usize), SyncError> = async {
                // Re-verify manifest ETag after lock acquisition
                let latest_etag = provider.head(&manifest_path).await?.and_then(|m| m.etag);
                if latest_etag != remote_manifest_etag {
                    return Err(SyncError::ConcurrentRemoteChange);
                }

                let next_rev = prev_remote_rev + 1;
                let now = Utc::now();

                // Register/update this client's sync acknowledgement
                next_clients.insert(
                    client_id.to_string(),
                    ClientSyncSummary {
                        label: Some(client_label.to_string()),
                        last_synced_revision: next_rev,
                        last_seen_at: now,
                    },
                );

                // Conservative tombstone pruning (only older than retention_days AND acked by all clients)
                let min_client_rev = next_clients
                    .values()
                    .map(|c| c.last_synced_revision)
                    .min()
                    .unwrap_or(0);
                let cutoff = now - Duration::days(options.tombstone_retention_days.max(1));
                let mut pruned = 0usize;
                let mut pruned_ids = Vec::new();
                for (tid, entry) in &next_manifest_tombstones {
                    if entry.deleted_at < cutoff && entry.deleted_revision <= min_client_rev {
                        pruned_ids.push((tid.clone(), entry.deleted_revision));
                    }
                }
                for (tid, drev) in pruned_ids {
                    next_manifest_tombstones.remove(&tid);
                    staged_deletes.push(join_remote(&proj_prefix, &format!("tombstones/{tid}.json")));
                    if drev > next_horizon {
                        next_horizon = drev;
                    }
                    pruned += 1;
                }

                let new_proj_manifest = ProjectManifest {
                    format_version: FORMAT_VERSION,
                    project_id,
                    project_revision: next_rev,
                    tombstone_horizon_revision: next_horizon,
                    updated_at: now,
                    updated_by: client_id,
                    objects: ProjectManifestObjects {
                        project: next_manifest_proj.clone(),
                        collections: next_manifest_cols.clone(),
                        requests: next_manifest_reqs.clone(),
                        responses: next_manifest_resps.clone(),
                    },
                    tombstones: next_manifest_tombstones.clone(),
                    clients: next_clients.clone(),
                };
                let manifest_bytes = Bytes::from(serde_json::to_vec_pretty(&new_proj_manifest)?);

                // Check lock still alive before uploading
                if lock_handle.is_lost() {
                    return Err(SyncError::LockLost);
                }

                let mut assets_uploaded = 0usize;

                if provider.capabilities().supports_atomic_batch_commit {
                    // Atomic single-commit push for GitHub / GitLab (ADR-005)
                    let mut ops = Vec::new();
                    for (apath, abytes) in &staged_assets {
                        if provider.head(apath).await?.is_none() {
                            ops.push(BatchOp::Put {
                                path: apath.clone(),
                                data: abytes.clone(),
                            });
                            assets_uploaded += 1;
                        }
                    }
                    for (path, data) in &staged_puts {
                        ops.push(BatchOp::Put {
                            path: path.clone(),
                            data: data.clone(),
                        });
                    }
                    for path in &staged_deletes {
                        ops.push(BatchOp::Delete { path: path.clone() });
                    }
                    ops.push(BatchOp::Put {
                        path: manifest_path.clone(),
                        data: manifest_bytes,
                    });

                    // Include updated root repository.json in the same atomic commit
                    let (repo_manifest, _) = build_updated_repository_manifest(
                        provider.as_ref(),
                        &repo_manifest_path,
                        binding.repository_id,
                        project_id,
                        &local_project.name,
                        next_rev,
                        next_horizon,
                        client_id,
                        client_label,
                    )
                    .await?;
                    let g_rev = repo_manifest.global_revision;
                    ops.push(BatchOp::Put {
                        path: repo_manifest_path.clone(),
                        data: Bytes::from(serde_json::to_vec_pretty(&repo_manifest)?),
                    });

                    if lock_handle.is_lost() {
                        return Err(SyncError::LockLost);
                    }

                    let msg = format!(
                        "ApiOTeam sync: {} (project rev {}, global rev {})",
                        local_project.name, next_rev, g_rev
                    );
                    provider.commit_batch(ops, &msg).await?;
                    Ok((next_rev, g_rev, assets_uploaded, pruned))
                } else {
                    // Non-batch providers: upload assets & entities FIRST, then manifest as atomic commit point!
                    for (apath, abytes) in &staged_assets {
                        if provider.head(apath).await?.is_none() {
                            provider
                                .write_bytes(apath, abytes.clone(), WriteCondition::Unconditional)
                                .await?;
                            assets_uploaded += 1;
                        }
                    }
                    for (path, data) in &staged_puts {
                        provider
                            .write_bytes(path, data.clone(), WriteCondition::Unconditional)
                            .await?;
                    }
                    for path in &staged_deletes {
                        let _ = provider.delete(path, None).await;
                    }

                    if lock_handle.is_lost() {
                        return Err(SyncError::LockLost);
                    }

                    let manifest_cond = match &remote_manifest_etag {
                        Some(etag) => WriteCondition::IfMatch(etag.clone()),
                        None => WriteCondition::IfAbsent,
                    };
                    provider
                        .write_bytes(&manifest_path, manifest_bytes, manifest_cond)
                        .await?;

                    // Update root repository.json with CAS retry (up to 3 attempts)
                    let mut g_rev = next_rev;
                    for attempt in 0..3 {
                        let (repo_manifest, repo_etag) = build_updated_repository_manifest(
                            provider.as_ref(),
                            &repo_manifest_path,
                            binding.repository_id,
                            project_id,
                            &local_project.name,
                            next_rev,
                            next_horizon,
                            client_id,
                            client_label,
                        )
                        .await?;
                        g_rev = repo_manifest.global_revision;
                        let repo_bytes = Bytes::from(serde_json::to_vec_pretty(&repo_manifest)?);
                        let cond = match repo_etag {
                            Some(e) => WriteCondition::IfMatch(e),
                            None => WriteCondition::IfAbsent,
                        };
                        match provider
                            .write_bytes(&repo_manifest_path, repo_bytes, cond)
                            .await
                        {
                            Ok(_) => break,
                            Err(ProviderError::PreconditionFailed { .. })
                            | Err(ProviderError::AlreadyExists { .. })
                                if attempt < 2 =>
                            {
                                continue;
                            }
                            Err(e) => return Err(SyncError::Provider(e)),
                        }
                    }
                    Ok((next_rev, g_rev, assets_uploaded, pruned))
                }
            }
            .await;

            // Always release lock via owner-checked guard!
            let _ = LockManager::release(provider.as_ref(), &mut lock_handle).await;

            let (new_rev, g_rev, assets_up, pruned) = push_result?;
            final_project_rev = new_rev;
            final_global_rev = g_rev;
            report.assets_uploaded = assets_up;
            report.tombstones_pruned = pruned;
        } else if let Some((ref rman, _)) = remote_manifest_opt {
            final_project_rev = rman.project_revision;
            if let Some(repo_man) =
                Self::list_remote_projects(provider.as_ref(), &binding.remote_root_path).await?
            {
                final_global_rev = repo_man.global_revision;
            }
        }

        // Step 6: Persist baselines, synced tombstones, and binding revision in local SQLite
        for b in &next_baselines {
            db.upsert_sync_baseline(b)?;
            baselines.insert((b.entity_type, b.entity_id.clone()), b.clone());
        }
        for (kind, eid) in &baselines_to_remove {
            db.delete_sync_baseline(project_id, *kind, eid)?;
        }
        db.mark_tombstones_synced(&tombstones_to_mark_synced)?;
        db.update_project_sync_status(project_id, Some(final_project_rev), Some(Utc::now()), None)?;

        report.new_revision = final_project_rev;
        report.global_revision = final_global_rev;
        Ok(report)
    }

    /// One-way backup snapshot into `backups/<project-uuid>/<timestamp>/...` without mutating
    /// local SQLite state or running two-way merge.
    pub async fn backup_project(
        db: &SqliteDatabase,
        provider: Arc<dyn StorageProvider>,
        project_id: ProjectId,
        remote_root: &str,
        include_responses: ResponseExportScope,
        compress_assets: bool,
    ) -> Result<BackupReport, SyncError> {
        let now = Utc::now();
        let stamp = now.format("%Y%m%dT%H%M%SZ");
        let backup_prefix = join_remote(remote_root, &format!("backups/{project_id}/{stamp}"));
        let proj_prefix = join_remote(&backup_prefix, &format!("projects/{project_id}"));

        let project = db.get_project(project_id)?;
        let collections = db.list_project_collections(project_id)?;
        let requests = db.list_project_requests(project_id)?;
        let responses = db.list_responses_for_export(project_id, None, include_responses)?;

        let mut ops: Vec<BatchOp> = Vec::new();
        let mut assets: HashMap<String, Bytes> = HashMap::new();

        let mut pf = ProjectFile::from_domain(&project, String::new());
        pf.content_hash = portable_project_hash(&pf)?;
        ops.push(BatchOp::Put {
            path: join_remote(&proj_prefix, "project.json"),
            data: Bytes::from(serde_json::to_vec_pretty(&pf)?),
        });

        for col in &collections {
            let mut cf = CollectionFile::from_domain(col, String::new());
            cf.content_hash = portable_collection_hash(&cf)?;
            ops.push(BatchOp::Put {
                path: join_remote(&proj_prefix, &format!("collections/{}.json", col.id)),
                data: Bytes::from(serde_json::to_vec_pretty(&cf)?),
            });
        }

        for req in &requests {
            let (mut rf, req_assets) = build_request_file_and_assets(db, req, compress_assets)?;
            rf.content_hash = portable_request_hash(&rf)?;
            ops.push(BatchOp::Put {
                path: join_remote(&proj_prefix, &format!("requests/{}.json", req.id)),
                data: Bytes::from(serde_json::to_vec_pretty(&rf)?),
            });
            for (apath, abytes) in req_assets {
                assets
                    .entry(join_remote(&proj_prefix, &apath))
                    .or_insert(abytes);
            }
        }

        for resp in &responses {
            let (rf, asset_opt) = build_response_file_and_asset(db, resp, compress_assets)?;
            ops.push(BatchOp::Put {
                path: join_remote(&proj_prefix, &format!("responses/{}.json", resp.id)),
                data: Bytes::from(serde_json::to_vec_pretty(&rf)?),
            });
            if let Some((apath, abytes)) = asset_opt {
                assets
                    .entry(join_remote(&proj_prefix, &apath))
                    .or_insert(abytes);
            }
        }

        let files_written = ops.len();
        let assets_written = assets.len();

        for (apath, abytes) in assets {
            ops.push(BatchOp::Put {
                path: apath,
                data: abytes,
            });
        }

        if provider.capabilities().supports_atomic_batch_commit {
            let msg = format!("ApiOTeam backup: {} ({stamp})", project.name);
            provider.commit_batch(ops, &msg).await?;
        } else {
            for op in ops {
                if let BatchOp::Put { path, data } = op {
                    provider
                        .write_bytes(&path, data, WriteCondition::Unconditional)
                        .await?;
                }
            }
        }

        Ok(BackupReport {
            project_id,
            backup_prefix,
            files_written,
            assets_written,
            timestamp: now,
        })
    }

    /// Resolves an open `sync_conflicts` record using the user's chosen strategy:
    /// - `KeepLocal`: marks resolved keeping local entity (bumps revision & baseline to remote so next sync pushes local).
    /// - `KeepRemote`: overwrites local entity with `remote_payload_json` (or applies deletion if remote was deleted) & updates baseline.
    /// - `CustomMerged`: parses and applies user-edited JSON payload & bumps revision so next sync pushes it.
    /// - `KeepBoth`: applies remote under original UUID + duplicates local entity with a new UUIDv7 and `" (Conflict Copy)"`.
    pub fn resolve_conflict(
        db: &SqliteDatabase,
        conflict_id: &str,
        resolution: ConflictResolution,
        client_id: ClientId,
    ) -> Result<SyncConflictRecord, SyncError> {
        let conflict = db.get_sync_conflict(conflict_id)?;
        if conflict.resolved {
            return Ok(conflict);
        }

        let now = Utc::now();
        let res_label = match &resolution {
            ConflictResolution::KeepLocal => "keep_local",
            ConflictResolution::KeepRemote => "keep_remote",
            ConflictResolution::CustomMerged { .. } => "custom_merged",
            ConflictResolution::KeepBoth => "keep_both",
        };

        match (conflict.entity_type, resolution) {
            (EntityKind::Project, ConflictResolution::KeepLocal) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: ProjectFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_project_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Project,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
            }
            (EntityKind::Project, ConflictResolution::KeepRemote) => {
                let remote_json = conflict.remote_payload_json.as_deref().ok_or_else(|| {
                    SyncError::InvalidData("conflict has no remote project payload".to_string())
                })?;
                let rf: ProjectFile = serde_json::from_str(remote_json)?;
                let rhash = portable_project_hash(&rf)?;
                db.upsert_imported_project(&rf.clone().into_domain(None))?;
                db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                    project_id: conflict.project_id,
                    entity_type: EntityKind::Project,
                    entity_id: conflict.entity_id.clone(),
                    base_revision: rf.revision,
                    base_hash: rhash,
                    base_payload_json: remote_json.to_string(),
                    remote_etag: None,
                    synced_at: now,
                })?;
            }
            (EntityKind::Project, ConflictResolution::CustomMerged { merged_payload_json }) => {
                let mut mf: ProjectFile = serde_json::from_str(&merged_payload_json)?;
                mf.revision = mf.revision.max(conflict.remote_revision.unwrap_or(0)) + 1;
                mf.updated_at = now;
                mf.updated_by = client_id;
                db.upsert_imported_project(&mf.into_domain(None))?;
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: ProjectFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_project_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Project,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
            }
            (EntityKind::Project, ConflictResolution::KeepBoth) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: ProjectFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_project_hash(&rf)?;
                    db.upsert_imported_project(&rf.clone().into_domain(None))?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Project,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
                if let Some(ref local_json) = conflict.local_payload_json {
                    let lf: ProjectFile = serde_json::from_str(local_json)?;
                    let mut copy = lf.into_domain(Some(ProjectId::new_v7()));
                    copy.name = format!("{} (Conflict Copy)", copy.name);
                    db.upsert_imported_project(&copy)?;
                }
            }

            // Collection conflict resolutions
            (EntityKind::Collection, ConflictResolution::KeepLocal) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: CollectionFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_collection_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Collection,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                } else if conflict.conflict_kind == ConflictKind::ModifyDelete {
                    // Restore local as new copy so deleted UUID is never reused
                    if let Some(ref local_json) = conflict.local_payload_json {
                        let lf: CollectionFile = serde_json::from_str(local_json)?;
                        let mut restored = lf.into_domain(Some(CollectionId::new_v7()), None);
                        restored.name = format!("{} (Restored)", restored.name);
                        db.upsert_imported_collection(&restored)?;
                    }
                    db.delete_sync_baseline(
                        conflict.project_id,
                        EntityKind::Collection,
                        &conflict.entity_id,
                    )?;
                }
            }
            (EntityKind::Collection, ConflictResolution::KeepRemote) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: CollectionFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_collection_hash(&rf)?;
                    db.upsert_imported_collection(&rf.clone().into_domain(None, None))?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Collection,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                } else {
                    // Remote deleted it -> apply tombstone locally
                    db.apply_remote_tombstone(&Tombstone {
                        entity_id: conflict.entity_id.parse().unwrap_or_else(|_| Uuid::now_v7()),
                        entity_type: EntityKind::Collection,
                        project_id: Some(conflict.project_id),
                        deleted_at: now,
                        deleted_by: client_id,
                        deleted_revision: conflict.remote_revision.unwrap_or(1),
                    })?;
                }
            }
            (EntityKind::Collection, ConflictResolution::CustomMerged { merged_payload_json }) => {
                let mut mf: CollectionFile = serde_json::from_str(&merged_payload_json)?;
                mf.revision = mf.revision.max(conflict.remote_revision.unwrap_or(0)) + 1;
                mf.updated_at = now;
                mf.updated_by = client_id;
                db.upsert_imported_collection(&mf.into_domain(None, None))?;
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: CollectionFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_collection_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Collection,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
            }
            (EntityKind::Collection, ConflictResolution::KeepBoth) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: CollectionFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_collection_hash(&rf)?;
                    db.upsert_imported_collection(&rf.clone().into_domain(None, None))?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Collection,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
                if let Some(ref local_json) = conflict.local_payload_json {
                    let lf: CollectionFile = serde_json::from_str(local_json)?;
                    let mut copy = lf.into_domain(Some(CollectionId::new_v7()), None);
                    copy.name = format!("{} (Conflict Copy)", copy.name);
                    db.upsert_imported_collection(&copy)?;
                }
            }

            // Request conflict resolutions
            (EntityKind::Request, ConflictResolution::KeepLocal) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: RequestFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_request_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Request,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                } else if conflict.conflict_kind == ConflictKind::ModifyDelete {
                    // Remote deleted original UUID -> never reuse deleted UUID; save local as restored copy!
                    if let Some(ref local_json) = conflict.local_payload_json {
                        let lf: RequestFile = serde_json::from_str(local_json)?;
                        let mut restored = request_file_to_domain_local_only(lf, Some(RequestId::new_v7()));
                        restored.name = format!("{} (Restored)", restored.name);
                        db.upsert_imported_request(&restored)?;
                    }
                    db.apply_remote_tombstone(&Tombstone {
                        entity_id: conflict.entity_id.parse().unwrap_or_else(|_| Uuid::now_v7()),
                        entity_type: EntityKind::Request,
                        project_id: Some(conflict.project_id),
                        deleted_at: now,
                        deleted_by: client_id,
                        deleted_revision: conflict.remote_revision.unwrap_or(1),
                    })?;
                }
            }
            (EntityKind::Request, ConflictResolution::KeepRemote) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: RequestFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_request_hash(&rf)?;
                    let dom = request_file_to_domain_local_only(rf.clone(), None);
                    db.upsert_imported_request(&dom)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Request,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                } else {
                    db.apply_remote_tombstone(&Tombstone {
                        entity_id: conflict.entity_id.parse().unwrap_or_else(|_| Uuid::now_v7()),
                        entity_type: EntityKind::Request,
                        project_id: Some(conflict.project_id),
                        deleted_at: now,
                        deleted_by: client_id,
                        deleted_revision: conflict.remote_revision.unwrap_or(1),
                    })?;
                }
            }
            (EntityKind::Request, ConflictResolution::CustomMerged { merged_payload_json }) => {
                let mut mf: RequestFile = serde_json::from_str(&merged_payload_json)?;
                mf.revision = mf.revision.max(conflict.remote_revision.unwrap_or(0)) + 1;
                mf.updated_at = now;
                mf.updated_by = client_id;
                let dom = request_file_to_domain_local_only(mf, None);
                db.upsert_imported_request(&dom)?;
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: RequestFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_request_hash(&rf)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Request,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
            }
            (EntityKind::Request, ConflictResolution::KeepBoth) => {
                if let Some(ref remote_json) = conflict.remote_payload_json {
                    let rf: RequestFile = serde_json::from_str(remote_json)?;
                    let rhash = portable_request_hash(&rf)?;
                    let dom = request_file_to_domain_local_only(rf.clone(), None);
                    db.upsert_imported_request(&dom)?;
                    db.upsert_sync_baseline(&SyncEntityBaselineRecord {
                        project_id: conflict.project_id,
                        entity_type: EntityKind::Request,
                        entity_id: conflict.entity_id.clone(),
                        base_revision: rf.revision,
                        base_hash: rhash,
                        base_payload_json: remote_json.clone(),
                        remote_etag: None,
                        synced_at: now,
                    })?;
                }
                if let Some(ref local_json) = conflict.local_payload_json {
                    let lf: RequestFile = serde_json::from_str(local_json)?;
                    let mut copy = request_file_to_domain_local_only(lf, Some(RequestId::new_v7()));
                    copy.name = format!("{} (Conflict Copy)", copy.name);
                    db.upsert_imported_request(&copy)?;
                }
            }

            (EntityKind::Response, _) => {}
        }

        db.mark_sync_conflict_resolved(conflict_id, res_label)?;
        Ok(db.get_sync_conflict(conflict_id)?)
    }
}

// =============================================================================
// Internal Helpers
// =============================================================================

pub fn join_remote(prefix: &str, child: &str) -> String {
    let p = prefix.trim().trim_matches('/');
    let c = child.trim().trim_matches('/');
    if p.is_empty() {
        c.to_string()
    } else if c.is_empty() {
        p.to_string()
    } else {
        format!("{p}/{c}")
    }
}

#[allow(clippy::too_many_arguments)]
async fn build_updated_repository_manifest(
    provider: &dyn StorageProvider,
    repo_manifest_path: &str,
    default_repo_id: RepositoryId,
    project_id: ProjectId,
    project_name: &str,
    project_revision: u64,
    project_horizon: u64,
    client_id: ClientId,
    client_label: &str,
) -> Result<(RepositoryManifest, Option<String>), SyncError> {
    let now = Utc::now();
    let existing = provider.read_bytes(repo_manifest_path).await?;
    let (mut manifest, etag) = match existing {
        Some((bytes, meta)) => (serde_json::from_slice::<RepositoryManifest>(&bytes)?, meta.etag),
        None => (
            RepositoryManifest {
                format_version: FORMAT_VERSION,
                repository_id: default_repo_id,
                global_revision: 0,
                tombstone_horizon_revision: 0,
                updated_at: now,
                projects: Vec::new(),
                clients: BTreeMap::new(),
            },
            None,
        ),
    };

    manifest.global_revision += 1;
    manifest.updated_at = now;
    if project_horizon > manifest.tombstone_horizon_revision {
        manifest.tombstone_horizon_revision = project_horizon;
    }

    if let Some(entry) = manifest.projects.iter_mut().find(|p| p.id == project_id) {
        entry.name = project_name.to_string();
        entry.project_revision = project_revision;
        entry.updated_at = now;
    } else {
        manifest.projects.push(RepositoryProjectSummary {
            id: project_id,
            name: project_name.to_string(),
            project_revision,
            updated_at: now,
        });
    }

    manifest.clients.insert(
        client_id.to_string(),
        ClientSyncSummary {
            label: Some(client_label.to_string()),
            last_synced_revision: manifest.global_revision,
            last_seen_at: now,
        },
    );

    Ok((manifest, etag))
}

async fn fetch_remote_tombstone(
    provider: &dyn StorageProvider,
    proj_prefix: &str,
    entity_id_str: &str,
    manifest_entry: &ManifestTombstoneEntry,
    project_id: ProjectId,
    fallback_client: ClientId,
) -> Result<Tombstone, SyncError> {
    let tpath = join_remote(proj_prefix, &format!("tombstones/{entity_id_str}.json"));
    if let Some((tb, _)) = provider.read_bytes(&tpath).await? {
        if let Ok(tf) = serde_json::from_slice::<TombstoneFile>(&tb) {
            return Ok(Tombstone {
                entity_id: tf.entity_id,
                entity_type: tf.entity_type,
                project_id: tf.project_id,
                deleted_at: tf.deleted_at,
                deleted_by: tf.deleted_by,
                deleted_revision: tf.deleted_revision,
            });
        }
    }
    Ok(Tombstone {
        entity_id: entity_id_str.parse().unwrap_or_else(|_| Uuid::now_v7()),
        entity_type: manifest_entry.entity_type,
        project_id: Some(project_id),
        deleted_at: manifest_entry.deleted_at,
        deleted_by: fallback_client,
        deleted_revision: manifest_entry.deleted_revision,
    })
}

fn stage_tombstone_push(
    proj_prefix: &str,
    tomb: &Tombstone,
    next_rev: u64,
    active_entity_path: &str,
    staged_puts: &mut Vec<(String, Bytes)>,
    staged_deletes: &mut Vec<String>,
    next_manifest_tombstones: &mut BTreeMap<String, ManifestTombstoneEntry>,
) -> Result<(), SyncError> {
    let tf = TombstoneFile {
        format_version: FORMAT_VERSION,
        entity_type: tomb.entity_type,
        entity_id: tomb.entity_id,
        project_id: tomb.project_id,
        deleted_at: tomb.deleted_at,
        deleted_by: tomb.deleted_by,
        deleted_revision: next_rev,
    };
    let tid = tomb.entity_id.hyphenated().to_string();
    staged_puts.push((
        join_remote(proj_prefix, &format!("tombstones/{tid}.json")),
        Bytes::from(serde_json::to_vec_pretty(&tf)?),
    ));
    staged_deletes.push(active_entity_path.to_string());
    next_manifest_tombstones.insert(
        tid,
        ManifestTombstoneEntry {
            entity_type: tomb.entity_type,
            deleted_revision: next_rev,
            deleted_at: tomb.deleted_at,
        },
    );
    Ok(())
}

fn serialize_blob_asset(
    db: &SqliteDatabase,
    blob_id: BlobId,
    compress: bool,
) -> Result<(AssetRef, Bytes), SyncError> {
    let (meta, raw) = db.read_blob_all(blob_id)?;
    let (payload, compression, ext) = if compress && raw.len() >= 256 {
        let compressed = zstd::bulk::compress(&raw, 3)
            .map_err(|e| SyncError::Compression(e.to_string()))?;
        if compressed.len() < raw.len() {
            (compressed, "zstd".to_string(), "bin.zst")
        } else {
            (raw.clone(), "none".to_string(), "bin")
        }
    } else {
        (raw.clone(), "none".to_string(), "bin")
    };
    let prefix = &meta.blake3_hash[..2.min(meta.blake3_hash.len())];
    let rel_path = format!("assets/{prefix}/{}.{ext}", meta.blake3_hash);
    let stored_size = payload.len() as u64;
    Ok((
        AssetRef {
            path: rel_path,
            blake3: meta.blake3_hash,
            sha256: meta.sha256_hash,
            compression,
            byte_length: meta.total_size,
            stored_size,
            mime_type: meta.mime_type,
            filename: meta.original_filename,
        },
        Bytes::from(payload),
    ))
}

async fn download_asset_into_sqlite(
    db: &SqliteDatabase,
    provider: &dyn StorageProvider,
    proj_prefix: &str,
    asset: &AssetRef,
    downloaded_count: &mut usize,
) -> Result<BlobId, SyncError> {
    let full_path = join_remote(proj_prefix, &asset.path);
    let (bytes, _) = provider
        .read_bytes(&full_path)
        .await?
        .ok_or_else(|| ProviderError::NotFound {
            path: full_path.clone(),
        })?;
    *downloaded_count += 1;

    let raw = if asset.compression == "zstd" {
        zstd::stream::decode_all(&bytes[..])
            .map_err(|e| SyncError::Compression(e.to_string()))?
    } else {
        bytes.to_vec()
    };

    let actual = blake3::hash(&raw).to_hex().to_string();
    if actual != asset.blake3 {
        return Err(SyncError::AssetIntegrityMismatch {
            path: full_path,
            expected: asset.blake3.clone(),
            actual,
        });
    }

    let meta = db.write_blob(
        &raw[..],
        asset.mime_type.as_deref(),
        asset.filename.as_deref(),
    )?;
    Ok(meta.id)
}

fn build_request_file_and_assets(
    db: &SqliteDatabase,
    req: &Request,
    compress_assets: bool,
) -> Result<(RequestFile, Vec<(String, Bytes)>), SyncError> {
    let mut assets = Vec::new();
    let export_body = match &req.body {
        RequestBody::None => ExportRequestBody::None,
        RequestBody::Raw {
            format,
            content,
            content_type_override,
        } => ExportRequestBody::Raw {
            format: *format,
            content: content.clone(),
            content_type_override: content_type_override.clone(),
        },
        RequestBody::Binary {
            blob_id,
            content_type,
            ..
        } => {
            let (aref, abytes) = serialize_blob_asset(db, *blob_id, compress_assets)?;
            assets.push((aref.path.clone(), abytes));
            ExportRequestBody::Binary {
                content_type: content_type.clone(),
                asset: aref,
            }
        }
        RequestBody::FormUrlEncoded { entries } => ExportRequestBody::FormUrlEncoded {
            entries: entries.clone(),
        },
        RequestBody::MultipartFormData { parts } => {
            let mut eparts = Vec::with_capacity(parts.len());
            for p in parts {
                let ev = match &p.value {
                    MultipartValue::Text { value } => ExportMultipartValue::Text {
                        value: value.clone(),
                    },
                    MultipartValue::Binary { blob_id, .. } => {
                        let (aref, abytes) = serialize_blob_asset(db, *blob_id, compress_assets)?;
                        assets.push((aref.path.clone(), abytes));
                        ExportMultipartValue::Binary { asset: aref }
                    }
                };
                eparts.push(ExportMultipartPart {
                    id: p.id,
                    name: p.name.clone(),
                    enabled: p.enabled,
                    content_type: p.content_type.clone(),
                    value: ev,
                });
            }
            ExportRequestBody::MultipartFormData { parts: eparts }
        }
    };

    let rf = RequestFile {
        format_version: FORMAT_VERSION,
        entity_type: EntityKind::Request,
        id: req.id,
        project_id: req.project_id,
        collection_id: req.collection_id,
        revision: req.meta.revision,
        content_hash: String::new(),
        created_at: req.meta.created_at,
        updated_at: req.meta.updated_at,
        updated_by: req.meta.updated_by,
        deleted: req.meta.deleted,
        name: req.name.clone(),
        description: req.description.clone(),
        sort_order: req.sort_order,
        method: req.method.clone(),
        url: req.url.clone(),
        query_params: req.query_params.clone(),
        headers: req.headers.clone(),
        auth: ExportAuthConfig::from_domain(&req.auth),
        body: export_body,
        settings: ExportRequestSettings::from(&req.settings),
    };
    Ok((rf, assets))
}

async fn request_file_to_domain(
    db: &SqliteDatabase,
    provider: &dyn StorageProvider,
    proj_prefix: &str,
    rf: &RequestFile,
    downloaded_assets: &mut usize,
) -> Result<Request, SyncError> {
    let body = match &rf.body {
        ExportRequestBody::None => RequestBody::None,
        ExportRequestBody::Raw {
            format,
            content,
            content_type_override,
        } => RequestBody::Raw {
            format: *format,
            content: content.clone(),
            content_type_override: content_type_override.clone(),
        },
        ExportRequestBody::Binary {
            content_type,
            asset,
        } => {
            let blob_id = download_asset_into_sqlite(
                db,
                provider,
                proj_prefix,
                asset,
                downloaded_assets,
            )
            .await?;
            RequestBody::Binary {
                blob_id,
                filename: asset.filename.clone(),
                content_type: content_type.clone(),
                byte_length: asset.byte_length,
                blake3_hash: asset.blake3.clone(),
            }
        }
        ExportRequestBody::FormUrlEncoded { entries } => RequestBody::FormUrlEncoded {
            entries: entries.clone(),
        },
        ExportRequestBody::MultipartFormData { parts } => {
            let mut dparts = Vec::with_capacity(parts.len());
            for p in parts {
                let dv = match &p.value {
                    ExportMultipartValue::Text { value } => MultipartValue::Text {
                        value: value.clone(),
                    },
                    ExportMultipartValue::Binary { asset } => {
                        let blob_id = download_asset_into_sqlite(
                            db,
                            provider,
                            proj_prefix,
                            asset,
                            downloaded_assets,
                        )
                        .await?;
                        MultipartValue::Binary {
                            blob_id,
                            filename: asset
                                .filename
                                .clone()
                                .unwrap_or_else(|| "upload.bin".to_string()),
                            byte_length: asset.byte_length,
                            blake3_hash: asset.blake3.clone(),
                        }
                    }
                };
                dparts.push(MultipartPart {
                    id: p.id,
                    name: p.name.clone(),
                    enabled: p.enabled,
                    content_type: p.content_type.clone(),
                    value: dv,
                });
            }
            RequestBody::MultipartFormData { parts: dparts }
        }
    };

    let id_str = rf.id.to_string();
    Ok(Request {
        id: rf.id,
        project_id: rf.project_id,
        collection_id: rf.collection_id,
        name: rf.name.clone(),
        description: rf.description.clone(),
        sort_order: rf.sort_order,
        method: rf.method.clone(),
        url: rf.url.clone(),
        query_params: rf.query_params.clone(),
        headers: rf.headers.clone(),
        auth: rf.auth.clone().into_domain(SecretScope::RequestAuth, &id_str),
        body,
        settings: rf.settings.clone().into(),
        meta: apio_domain::EntityMeta {
            revision: rf.revision,
            created_at: rf.created_at,
            updated_at: rf.updated_at,
            updated_by: rf.updated_by,
            deleted: rf.deleted,
        },
    })
}

fn request_file_to_domain_local_only(
    rf: RequestFile,
    override_id: Option<RequestId>,
) -> Request {
    let id = override_id.unwrap_or(rf.id);
    let id_str = id.to_string();
    let body = match rf.body {
        ExportRequestBody::None => RequestBody::None,
        ExportRequestBody::Raw {
            format,
            content,
            content_type_override,
        } => RequestBody::Raw {
            format,
            content,
            content_type_override,
        },
        ExportRequestBody::FormUrlEncoded { entries } => RequestBody::FormUrlEncoded { entries },
        ExportRequestBody::Binary { .. } | ExportRequestBody::MultipartFormData { .. } => {
            RequestBody::None
        }
    };
    Request {
        id,
        project_id: rf.project_id,
        collection_id: rf.collection_id,
        name: rf.name,
        description: rf.description,
        sort_order: rf.sort_order,
        method: rf.method,
        url: rf.url,
        query_params: rf.query_params,
        headers: rf.headers,
        auth: rf.auth.into_domain(SecretScope::RequestAuth, &id_str),
        body,
        settings: rf.settings.into(),
        meta: apio_domain::EntityMeta {
            revision: rf.revision,
            created_at: rf.created_at,
            updated_at: rf.updated_at,
            updated_by: rf.updated_by,
            deleted: rf.deleted,
        },
    }
}

fn build_response_file_and_asset(
    db: &SqliteDatabase,
    resp: &ResponseRecord,
    compress_assets: bool,
) -> Result<(ResponseFile, Option<(String, Bytes)>), SyncError> {
    let (body_asset, asset_bytes) = if let Some(blob_id) = resp.body_blob_id {
        let (aref, abytes) = serialize_blob_asset(db, blob_id, compress_assets)?;
        let path = aref.path.clone();
        (Some(aref), Some((path, abytes)))
    } else {
        (None, None)
    };
    let rf = ResponseFile {
        format_version: FORMAT_VERSION,
        entity_type: EntityKind::Response,
        id: resp.id,
        request_id: resp.request_id,
        project_id: resp.project_id,
        revision: resp.meta.revision,
        status_code: resp.status_code,
        status_text: resp.status_text.clone(),
        http_version: resp.http_version.clone(),
        headers: resp.headers.clone(),
        raw_headers: resp.raw_headers.clone(),
        content_type: resp.content_type.clone(),
        body_size: resp.body_size,
        body_hash: resp.body_hash.clone(),
        body_asset,
        timing: resp.timing.clone(),
        received_at: resp.received_at,
        is_saved_example: resp.is_saved_example,
        example_name: resp.example_name.clone(),
        sync_enabled: resp.sync_enabled,
        updated_at: resp.meta.updated_at,
        updated_by: resp.meta.updated_by,
    };
    Ok((rf, asset_bytes))
}

async fn response_file_to_domain(
    db: &SqliteDatabase,
    provider: &dyn StorageProvider,
    proj_prefix: &str,
    rf: &ResponseFile,
    downloaded_assets: &mut usize,
) -> Result<ResponseRecord, SyncError> {
    let body_blob_id = if let Some(ref asset) = rf.body_asset {
        Some(
            download_asset_into_sqlite(db, provider, proj_prefix, asset, downloaded_assets)
                .await?,
        )
    } else {
        None
    };

    Ok(ResponseRecord {
        id: rf.id,
        request_id: rf.request_id,
        project_id: rf.project_id,
        status_code: rf.status_code,
        status_text: rf.status_text.clone(),
        http_version: rf.http_version.clone(),
        headers: rf.headers.clone(),
        raw_headers: rf.raw_headers.clone(),
        content_type: rf.content_type.clone(),
        body_size: rf.body_size,
        body_hash: rf.body_hash.clone(),
        body_blob_id,
        timing: rf.timing.clone(),
        received_at: rf.received_at,
        is_saved_example: rf.is_saved_example,
        example_name: rf.example_name.clone(),
        sync_enabled: rf.sync_enabled,
        meta: apio_domain::EntityMeta {
            revision: rf.revision,
            created_at: rf.received_at,
            updated_at: rf.updated_at,
            updated_by: rf.updated_by,
            deleted: false,
        },
    })
}
