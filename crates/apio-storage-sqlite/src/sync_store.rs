use crate::db::SqliteDatabase;
use crate::error::StorageError;
use apio_domain::{EntityKind, ProjectId, RepositoryId, Tombstone};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    LocalFs,
    Nas,
    Github,
    Gitlab,
    GoogleDrive,
    Onedrive,
    IcloudDrive,
    Dropbox,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalFs => "local_fs",
            Self::Nas => "nas",
            Self::Github => "github",
            Self::Gitlab => "gitlab",
            Self::GoogleDrive => "google_drive",
            Self::Onedrive => "onedrive",
            Self::IcloudDrive => "icloud_drive",
            Self::Dropbox => "dropbox",
        }
    }

    pub fn from_db(s: &str) -> Result<Self, StorageError> {
        match s {
            "local_fs" => Ok(Self::LocalFs),
            "nas" => Ok(Self::Nas),
            "github" => Ok(Self::Github),
            "gitlab" => Ok(Self::Gitlab),
            "google_drive" => Ok(Self::GoogleDrive),
            "onedrive" => Ok(Self::Onedrive),
            "icloud_drive" => Ok(Self::IcloudDrive),
            "dropbox" => Ok(Self::Dropbox),
            other => Err(StorageError::InvalidData(format!(
                "unknown provider_type: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderMode {
    Sync,
    BackupOnly,
    ManualOnly,
}

impl ProviderMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::BackupOnly => "backup_only",
            Self::ManualOnly => "manual_only",
        }
    }

    pub fn from_db(s: &str) -> Result<Self, StorageError> {
        match s {
            "sync" => Ok(Self::Sync),
            "backup_only" => Ok(Self::BackupOnly),
            "manual_only" => Ok(Self::ManualOnly),
            other => Err(StorageError::InvalidData(format!(
                "unknown provider mode: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPolicy {
    Manual,
    OnSave,
    Periodic,
}

impl SyncPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::OnSave => "on_save",
            Self::Periodic => "periodic",
        }
    }

    pub fn from_db(s: &str) -> Result<Self, StorageError> {
        match s {
            "manual" => Ok(Self::Manual),
            "on_save" => Ok(Self::OnSave),
            "periodic" => Ok(Self::Periodic),
            other => Err(StorageError::InvalidData(format!(
                "unknown sync_policy: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    Prompt,
    KeepBoth,
}

impl ConflictPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::KeepBoth => "keep_both",
        }
    }

    pub fn from_db(s: &str) -> Result<Self, StorageError> {
        match s {
            "prompt" => Ok(Self::Prompt),
            "keep_both" => Ok(Self::KeepBoth),
            other => Err(StorageError::InvalidData(format!(
                "unknown conflict_policy: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    ModifyModify,
    ModifyDelete,
    DeleteModify,
    DuplicateUuidImport,
}

impl ConflictKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ModifyModify => "modify_modify",
            Self::ModifyDelete => "modify_delete",
            Self::DeleteModify => "delete_modify",
            Self::DuplicateUuidImport => "duplicate_uuid_import",
        }
    }

    pub fn from_db(s: &str) -> Result<Self, StorageError> {
        match s {
            "modify_modify" => Ok(Self::ModifyModify),
            "modify_delete" => Ok(Self::ModifyDelete),
            "delete_modify" => Ok(Self::DeleteModify),
            "duplicate_uuid_import" => Ok(Self::DuplicateUuidImport),
            other => Err(StorageError::InvalidData(format!(
                "unknown conflict_kind: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageProviderRecord {
    pub id: String,
    pub name: String,
    pub provider_type: ProviderKind,
    pub mode: ProviderMode,
    pub config_json: String,
    pub credential_ref: Option<String>,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSyncBindingRecord {
    pub project_id: ProjectId,
    pub provider_id: String,
    pub repository_id: RepositoryId,
    pub remote_root_path: String,
    pub last_synced_revision: u64,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub sync_responses: bool,
    pub sync_policy: SyncPolicy,
    pub conflict_policy: ConflictPolicy,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncEntityBaselineRecord {
    pub project_id: ProjectId,
    pub entity_type: EntityKind,
    pub entity_id: String,
    pub base_revision: u64,
    pub base_hash: String,
    pub base_payload_json: String,
    pub remote_etag: Option<String>,
    pub synced_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConflictRecord {
    pub id: String,
    pub project_id: ProjectId,
    pub entity_type: EntityKind,
    pub entity_id: String,
    pub conflict_kind: ConflictKind,
    pub base_payload_json: Option<String>,
    pub local_payload_json: Option<String>,
    pub remote_payload_json: Option<String>,
    pub local_revision: Option<u64>,
    pub remote_revision: Option<u64>,
    pub detected_at: DateTime<Utc>,
    pub resolved: bool,
    pub resolution: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
}

fn entity_kind_str(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Project => "project",
        EntityKind::Collection => "collection",
        EntityKind::Request => "request",
        EntityKind::Response => "response",
    }
}

fn entity_kind_from_db(s: &str) -> Result<EntityKind, StorageError> {
    match s {
        "project" => Ok(EntityKind::Project),
        "collection" => Ok(EntityKind::Collection),
        "request" => Ok(EntityKind::Request),
        "response" => Ok(EntityKind::Response),
        other => Err(StorageError::InvalidData(format!(
            "unknown entity_type: {other}"
        ))),
    }
}

impl SqliteDatabase {
    // -------------------------------------------------------------------------
    // Storage Providers CRUD
    // -------------------------------------------------------------------------

    pub fn list_storage_providers(&self) -> Result<Vec<StorageProviderRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, provider_type, mode, config_json, credential_ref,
                        is_default, created_at, updated_at
                 FROM storage_providers
                 ORDER BY is_default DESC, created_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, name, ptype, mode, cfg, cred, is_def, cat, uat) = row?;
                out.push(StorageProviderRecord {
                    id,
                    name,
                    provider_type: ProviderKind::from_db(&ptype)?,
                    mode: ProviderMode::from_db(&mode)?,
                    config_json: cfg,
                    credential_ref: cred,
                    is_default: is_def != 0,
                    created_at: DateTime::parse_from_rfc3339(&cat)?.with_timezone(&Utc),
                    updated_at: DateTime::parse_from_rfc3339(&uat)?.with_timezone(&Utc),
                });
            }
            Ok(out)
        })
    }

    pub fn get_storage_provider(&self, id: &str) -> Result<StorageProviderRecord, StorageError> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT id, name, provider_type, mode, config_json, credential_ref,
                            is_default, created_at, updated_at
                     FROM storage_providers
                     WHERE id = ?1",
                    params![id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, i64>(6)?,
                            r.get::<_, String>(7)?,
                            r.get::<_, String>(8)?,
                        ))
                    },
                )
                .optional()?;

            let Some((id, name, ptype, mode, cfg, cred, is_def, cat, uat)) = row else {
                return Err(StorageError::NotFound {
                    entity_type: "storage_provider",
                    id: id.to_string(),
                });
            };

            Ok(StorageProviderRecord {
                id,
                name,
                provider_type: ProviderKind::from_db(&ptype)?,
                mode: ProviderMode::from_db(&mode)?,
                config_json: cfg,
                credential_ref: cred,
                is_default: is_def != 0,
                created_at: DateTime::parse_from_rfc3339(&cat)?.with_timezone(&Utc),
                updated_at: DateTime::parse_from_rfc3339(&uat)?.with_timezone(&Utc),
            })
        })
    }

    pub fn upsert_storage_provider(
        &self,
        record: &StorageProviderRecord,
    ) -> Result<StorageProviderRecord, StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            if record.is_default {
                tx.execute("UPDATE storage_providers SET is_default = 0", [])?;
            }
            tx.execute(
                "INSERT INTO storage_providers (
                    id, name, provider_type, mode, config_json, credential_ref,
                    is_default, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    provider_type = excluded.provider_type,
                    mode = excluded.mode,
                    config_json = excluded.config_json,
                    credential_ref = excluded.credential_ref,
                    is_default = excluded.is_default,
                    updated_at = excluded.updated_at",
                params![
                    record.id,
                    record.name,
                    record.provider_type.as_str(),
                    record.mode.as_str(),
                    record.config_json,
                    record.credential_ref,
                    i32::from(record.is_default),
                    record.created_at.to_rfc3339(),
                    record.updated_at.to_rfc3339(),
                ],
            )?;
            tx.commit()?;
            Ok(record.clone())
        })
    }

    pub fn delete_storage_provider(&self, id: &str) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let bound_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM project_sync_bindings WHERE provider_id = ?1",
                params![id],
                |r| r.get(0),
            )?;
            if bound_count > 0 {
                return Err(StorageError::InvalidData(format!(
                    "Cannot delete storage provider while {bound_count} project(s) are still bound to it. Unbind them first."
                )));
            }
            conn.execute("DELETE FROM storage_providers WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    // -------------------------------------------------------------------------
    // Project Sync Bindings CRUD
    // -------------------------------------------------------------------------

    pub fn list_project_sync_bindings(
        &self,
    ) -> Result<Vec<ProjectSyncBindingRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT project_id, provider_id, repository_id, remote_root_path,
                        last_synced_revision, last_synced_at, sync_responses,
                        sync_policy, conflict_policy, last_error
                 FROM project_sync_bindings
                 ORDER BY project_id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (pid, provid, repoid, root, rev, synced_at, sync_resp, spol, cpol, err) = row?;
                out.push(ProjectSyncBindingRecord {
                    project_id: pid.parse()?,
                    provider_id: provid,
                    repository_id: repoid.parse()?,
                    remote_root_path: root,
                    last_synced_revision: rev as u64,
                    last_synced_at: match synced_at {
                        Some(ts) => Some(DateTime::parse_from_rfc3339(&ts)?.with_timezone(&Utc)),
                        None => None,
                    },
                    sync_responses: sync_resp != 0,
                    sync_policy: SyncPolicy::from_db(&spol)?,
                    conflict_policy: ConflictPolicy::from_db(&cpol)?,
                    last_error: err,
                });
            }
            Ok(out)
        })
    }

    pub fn get_project_sync_binding(
        &self,
        project_id: ProjectId,
    ) -> Result<Option<ProjectSyncBindingRecord>, StorageError> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT project_id, provider_id, repository_id, remote_root_path,
                            last_synced_revision, last_synced_at, sync_responses,
                            sync_policy, conflict_policy, last_error
                     FROM project_sync_bindings
                     WHERE project_id = ?1",
                    params![project_id.to_string()],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, i64>(6)?,
                            r.get::<_, String>(7)?,
                            r.get::<_, String>(8)?,
                            r.get::<_, Option<String>>(9)?,
                        ))
                    },
                )
                .optional()?;

            match row {
                None => Ok(None),
                Some((pid, provid, repoid, root, rev, synced_at, sync_resp, spol, cpol, err)) => {
                    Ok(Some(ProjectSyncBindingRecord {
                        project_id: pid.parse()?,
                        provider_id: provid,
                        repository_id: repoid.parse()?,
                        remote_root_path: root,
                        last_synced_revision: rev as u64,
                        last_synced_at: match synced_at {
                            Some(ts) => {
                                Some(DateTime::parse_from_rfc3339(&ts)?.with_timezone(&Utc))
                            }
                            None => None,
                        },
                        sync_responses: sync_resp != 0,
                        sync_policy: SyncPolicy::from_db(&spol)?,
                        conflict_policy: ConflictPolicy::from_db(&cpol)?,
                        last_error: err,
                    }))
                }
            }
        })
    }

    pub fn upsert_project_sync_binding(
        &self,
        binding: &ProjectSyncBindingRecord,
    ) -> Result<ProjectSyncBindingRecord, StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO project_sync_bindings (
                    project_id, provider_id, repository_id, remote_root_path,
                    last_synced_revision, last_synced_at, sync_responses,
                    sync_policy, conflict_policy, last_error
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(project_id) DO UPDATE SET
                    provider_id = excluded.provider_id,
                    repository_id = excluded.repository_id,
                    remote_root_path = excluded.remote_root_path,
                    last_synced_revision = excluded.last_synced_revision,
                    last_synced_at = excluded.last_synced_at,
                    sync_responses = excluded.sync_responses,
                    sync_policy = excluded.sync_policy,
                    conflict_policy = excluded.conflict_policy,
                    last_error = excluded.last_error",
                params![
                    binding.project_id.to_string(),
                    binding.provider_id,
                    binding.repository_id.to_string(),
                    binding.remote_root_path,
                    binding.last_synced_revision as i64,
                    binding.last_synced_at.map(|t| t.to_rfc3339()),
                    i32::from(binding.sync_responses),
                    binding.sync_policy.as_str(),
                    binding.conflict_policy.as_str(),
                    binding.last_error,
                ],
            )?;
            Ok(binding.clone())
        })
    }

    pub fn delete_project_sync_binding(&self, project_id: ProjectId) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM project_sync_bindings WHERE project_id = ?1",
                params![project_id.to_string()],
            )?;
            tx.execute(
                "DELETE FROM sync_entity_baselines WHERE project_id = ?1",
                params![project_id.to_string()],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn update_project_sync_status(
        &self,
        project_id: ProjectId,
        last_synced_revision: Option<u64>,
        last_synced_at: Option<DateTime<Utc>>,
        last_error: Option<String>,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            if let Some(rev) = last_synced_revision {
                conn.execute(
                    "UPDATE project_sync_bindings
                     SET last_synced_revision = ?2,
                         last_synced_at = ?3,
                         last_error = ?4
                     WHERE project_id = ?1",
                    params![
                        project_id.to_string(),
                        rev as i64,
                        last_synced_at.map(|t| t.to_rfc3339()),
                        last_error,
                    ],
                )?;
            } else {
                conn.execute(
                    "UPDATE project_sync_bindings
                     SET last_error = ?2
                     WHERE project_id = ?1",
                    params![project_id.to_string(), last_error],
                )?;
            }
            Ok(())
        })
    }

    // -------------------------------------------------------------------------
    // Sync Entity Baselines
    // -------------------------------------------------------------------------

    pub fn list_project_baselines(
        &self,
        project_id: ProjectId,
    ) -> Result<Vec<SyncEntityBaselineRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT project_id, entity_type, entity_id, base_revision, base_hash,
                        base_payload_json, remote_etag, synced_at
                 FROM sync_entity_baselines
                 WHERE project_id = ?1",
            )?;
            let rows = stmt.query_map(params![project_id.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (pid, etype, eid, brev, bhash, payload, etag, sat) = row?;
                out.push(SyncEntityBaselineRecord {
                    project_id: pid.parse()?,
                    entity_type: entity_kind_from_db(&etype)?,
                    entity_id: eid,
                    base_revision: brev as u64,
                    base_hash: bhash,
                    base_payload_json: payload,
                    remote_etag: etag,
                    synced_at: DateTime::parse_from_rfc3339(&sat)?.with_timezone(&Utc),
                });
            }
            Ok(out)
        })
    }

    pub fn upsert_sync_baseline(
        &self,
        baseline: &SyncEntityBaselineRecord,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO sync_entity_baselines (
                    project_id, entity_type, entity_id, base_revision, base_hash,
                    base_payload_json, remote_etag, synced_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(project_id, entity_type, entity_id) DO UPDATE SET
                    base_revision = excluded.base_revision,
                    base_hash = excluded.base_hash,
                    base_payload_json = excluded.base_payload_json,
                    remote_etag = excluded.remote_etag,
                    synced_at = excluded.synced_at",
                params![
                    baseline.project_id.to_string(),
                    entity_kind_str(baseline.entity_type),
                    baseline.entity_id,
                    baseline.base_revision as i64,
                    baseline.base_hash,
                    baseline.base_payload_json,
                    baseline.remote_etag,
                    baseline.synced_at.to_rfc3339(),
                ],
            )?;
            Ok(())
        })
    }

    pub fn delete_sync_baseline(
        &self,
        project_id: ProjectId,
        entity_type: EntityKind,
        entity_id: &str,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM sync_entity_baselines
                 WHERE project_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                params![project_id.to_string(), entity_kind_str(entity_type), entity_id],
            )?;
            Ok(())
        })
    }

    // -------------------------------------------------------------------------
    // Sync Conflicts
    // -------------------------------------------------------------------------

    pub fn list_sync_conflicts(
        &self,
        project_id: Option<ProjectId>,
        include_resolved: bool,
    ) -> Result<Vec<SyncConflictRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut sql = String::from(
                "SELECT id, project_id, entity_type, entity_id, conflict_kind,
                        base_payload_json, local_payload_json, remote_payload_json,
                        local_revision, remote_revision, detected_at, resolved,
                        resolution, resolved_at
                 FROM sync_conflicts WHERE 1=1",
            );
            if project_id.is_some() {
                sql.push_str(" AND project_id = ?1");
            }
            if !include_resolved {
                sql.push_str(" AND resolved = 0");
            }
            sql.push_str(" ORDER BY detected_at DESC, id DESC");

            let mut stmt = conn.prepare(&sql)?;
            let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<_> {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<i64>>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                ))
            };

            let raw_rows = if let Some(pid) = project_id {
                stmt.query_map(params![pid.to_string()], map_row)?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                stmt.query_map([], map_row)?
                    .collect::<Result<Vec<_>, _>>()?
            };

            let mut out = Vec::with_capacity(raw_rows.len());
            for (
                id,
                pid,
                etype,
                eid,
                ckind,
                base_json,
                local_json,
                remote_json,
                lrev,
                rrev,
                detected,
                resolved,
                resolution,
                resolved_at,
            ) in raw_rows
            {
                out.push(SyncConflictRecord {
                    id,
                    project_id: pid.parse()?,
                    entity_type: entity_kind_from_db(&etype)?,
                    entity_id: eid,
                    conflict_kind: ConflictKind::from_db(&ckind)?,
                    base_payload_json: base_json,
                    local_payload_json: local_json,
                    remote_payload_json: remote_json,
                    local_revision: lrev.map(|v| v as u64),
                    remote_revision: rrev.map(|v| v as u64),
                    detected_at: DateTime::parse_from_rfc3339(&detected)?.with_timezone(&Utc),
                    resolved: resolved != 0,
                    resolution,
                    resolved_at: match resolved_at {
                        Some(ts) => Some(DateTime::parse_from_rfc3339(&ts)?.with_timezone(&Utc)),
                        None => None,
                    },
                });
            }
            Ok(out)
        })
    }

    pub fn get_sync_conflict(&self, conflict_id: &str) -> Result<SyncConflictRecord, StorageError> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT id, project_id, entity_type, entity_id, conflict_kind,
                            base_payload_json, local_payload_json, remote_payload_json,
                            local_revision, remote_revision, detected_at, resolved,
                            resolution, resolved_at
                     FROM sync_conflicts WHERE id = ?1",
                    params![conflict_id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, Option<String>>(6)?,
                            r.get::<_, Option<String>>(7)?,
                            r.get::<_, Option<i64>>(8)?,
                            r.get::<_, Option<i64>>(9)?,
                            r.get::<_, String>(10)?,
                            r.get::<_, i64>(11)?,
                            r.get::<_, Option<String>>(12)?,
                            r.get::<_, Option<String>>(13)?,
                        ))
                    },
                )
                .optional()?;

            let Some((
                id,
                pid,
                etype,
                eid,
                ckind,
                base_json,
                local_json,
                remote_json,
                lrev,
                rrev,
                detected,
                resolved,
                resolution,
                resolved_at,
            )) = row
            else {
                return Err(StorageError::NotFound {
                    entity_type: "sync_conflict",
                    id: conflict_id.to_string(),
                });
            };

            Ok(SyncConflictRecord {
                id,
                project_id: pid.parse()?,
                entity_type: entity_kind_from_db(&etype)?,
                entity_id: eid,
                conflict_kind: ConflictKind::from_db(&ckind)?,
                base_payload_json: base_json,
                local_payload_json: local_json,
                remote_payload_json: remote_json,
                local_revision: lrev.map(|v| v as u64),
                remote_revision: rrev.map(|v| v as u64),
                detected_at: DateTime::parse_from_rfc3339(&detected)?.with_timezone(&Utc),
                resolved: resolved != 0,
                resolution,
                resolved_at: match resolved_at {
                    Some(ts) => Some(DateTime::parse_from_rfc3339(&ts)?.with_timezone(&Utc)),
                    None => None,
                },
            })
        })
    }

    /// Inserts or refreshes an unresolved conflict for `(project_id, entity_type, entity_id)`.
    pub fn upsert_open_sync_conflict(
        &self,
        conflict: &SyncConflictRecord,
    ) -> Result<SyncConflictRecord, StorageError> {
        self.with_conn(|conn| {
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM sync_conflicts
                     WHERE project_id = ?1 AND entity_type = ?2 AND entity_id = ?3 AND resolved = 0",
                    params![
                        conflict.project_id.to_string(),
                        entity_kind_str(conflict.entity_type),
                        conflict.entity_id,
                    ],
                    |r| r.get(0),
                )
                .optional()?;

            let mut stored = conflict.clone();
            if let Some(id) = existing_id {
                stored.id = id;
                conn.execute(
                    "UPDATE sync_conflicts
                     SET conflict_kind = ?2,
                         base_payload_json = ?3,
                         local_payload_json = ?4,
                         remote_payload_json = ?5,
                         local_revision = ?6,
                         remote_revision = ?7,
                         detected_at = ?8
                     WHERE id = ?1",
                    params![
                        stored.id,
                        stored.conflict_kind.as_str(),
                        stored.base_payload_json,
                        stored.local_payload_json,
                        stored.remote_payload_json,
                        stored.local_revision.map(|v| v as i64),
                        stored.remote_revision.map(|v| v as i64),
                        stored.detected_at.to_rfc3339(),
                    ],
                )?;
            } else {
                conn.execute(
                    "INSERT INTO sync_conflicts (
                        id, project_id, entity_type, entity_id, conflict_kind,
                        base_payload_json, local_payload_json, remote_payload_json,
                        local_revision, remote_revision, detected_at, resolved,
                        resolution, resolved_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, NULL, NULL)",
                    params![
                        stored.id,
                        stored.project_id.to_string(),
                        entity_kind_str(stored.entity_type),
                        stored.entity_id,
                        stored.conflict_kind.as_str(),
                        stored.base_payload_json,
                        stored.local_payload_json,
                        stored.remote_payload_json,
                        stored.local_revision.map(|v| v as i64),
                        stored.remote_revision.map(|v| v as i64),
                        stored.detected_at.to_rfc3339(),
                    ],
                )?;
            }
            Ok(stored)
        })
    }

    pub fn mark_sync_conflict_resolved(
        &self,
        conflict_id: &str,
        resolution: &str,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "UPDATE sync_conflicts
                 SET resolved = 1, resolution = ?2, resolved_at = ?3
                 WHERE id = ?1",
                params![conflict_id, resolution, now],
            )?;
            Ok(())
        })
    }

    pub fn count_open_conflicts(&self, project_id: Option<ProjectId>) -> Result<u64, StorageError> {
        self.with_conn(|conn| {
            let count: i64 = if let Some(pid) = project_id {
                conn.query_row(
                    "SELECT COUNT(*) FROM sync_conflicts WHERE project_id = ?1 AND resolved = 0",
                    params![pid.to_string()],
                    |r| r.get(0),
                )?
            } else {
                conn.query_row(
                    "SELECT COUNT(*) FROM sync_conflicts WHERE resolved = 0",
                    [],
                    |r| r.get(0),
                )?
            };
            Ok(count as u64)
        })
    }

    // -------------------------------------------------------------------------
    // Remote Tombstone Application & Synced Flag
    // -------------------------------------------------------------------------

    /// Applies a remote tombstone cleanly to local SQLite: deletes the active local row
    /// (and any draft), removes its baseline, and records the tombstone as `synced = 1`.
    pub fn apply_remote_tombstone(&self, tombstone: &Tombstone) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            let id_str = tombstone.entity_id.hyphenated().to_string();
            let etype = entity_kind_str(tombstone.entity_type);

            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_type = ?1 AND entity_id = ?2",
                params![etype, id_str],
            )?;

            match tombstone.entity_type {
                EntityKind::Project => {
                    tx.execute("DELETE FROM projects WHERE id = ?1", params![id_str])?;
                }
                EntityKind::Collection => {
                    tx.execute("DELETE FROM collections WHERE id = ?1", params![id_str])?;
                }
                EntityKind::Request => {
                    tx.execute("DELETE FROM requests WHERE id = ?1", params![id_str])?;
                }
                EntityKind::Response => {
                    tx.execute("DELETE FROM responses WHERE id = ?1", params![id_str])?;
                }
            }

            if let Some(pid) = tombstone.project_id {
                tx.execute(
                    "DELETE FROM sync_entity_baselines
                     WHERE project_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                    params![pid.to_string(), etype, id_str],
                )?;
            }

            tx.execute(
                "INSERT OR REPLACE INTO tombstones (
                    entity_id, entity_type, project_id, deleted_at, deleted_by,
                    deleted_revision, synced
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
                params![
                    id_str,
                    etype,
                    tombstone.project_id.map(|p| p.to_string()),
                    tombstone.deleted_at.to_rfc3339(),
                    tombstone.deleted_by.to_string(),
                    tombstone.deleted_revision as i64,
                ],
            )?;

            tx.commit()?;
            Ok(())
        })
    }

    pub fn mark_tombstones_synced(&self, entity_ids: &[Uuid]) -> Result<(), StorageError> {
        if entity_ids.is_empty() {
            return Ok(());
        }
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            for id in entity_ids {
                tx.execute(
                    "UPDATE tombstones SET synced = 1 WHERE entity_id = ?1",
                    params![id.hyphenated().to_string()],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}
