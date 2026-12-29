use crate::db::SqliteDatabase;
use crate::error::StorageError;
use crate::repos::{
    hash_collection, hash_project, hash_request, insert_request_row,
    load_committed_request_with_names,
};
use apio_domain::{
    Collection, CollectionId, EntityKind, Project, ProjectId, Request, RequestId, ResponseId,
    ResponseRecord, Tombstone,
};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseExportScope {
    None,
    SavedExamplesOnly,
    SyncedOnly,
    All,
}

#[derive(Debug, Clone)]
pub enum ExistingEntityCheck {
    NotFound,
    Active { name: String, revision: u64 },
    Tombstoned { deleted_at: DateTime<Utc> },
}

impl SqliteDatabase {
    /// Lists all active Collections belonging to `project_id`.
    pub fn list_project_collections(
        &self,
        project_id: ProjectId,
    ) -> Result<Vec<Collection>, StorageError> {
        let ids: Vec<CollectionId> = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM collections
                 WHERE project_id = ?1 AND deleted = 0
                 ORDER BY sort_order ASC, created_at DESC, id DESC",
            )?;
            let rows = stmt.query_map(params![project_id.to_string()], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?.parse()?);
            }
            Ok(out)
        })?;

        let mut cols = Vec::with_capacity(ids.len());
        for id in ids {
            cols.push(self.get_collection(id)?);
        }
        Ok(cols)
    }

    /// Lists all active committed Requests belonging to `collection_id`.
    pub fn list_collection_requests(
        &self,
        collection_id: CollectionId,
    ) -> Result<Vec<Request>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM requests
                 WHERE collection_id = ?1 AND deleted = 0
                 ORDER BY sort_order ASC, created_at DESC, id DESC",
            )?;
            let ids: Vec<String> = stmt
                .query_map(params![collection_id.to_string()], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::with_capacity(ids.len());
            for id_str in ids {
                let req_id: RequestId = id_str.parse()?;
                let (req, _, _, _) = load_committed_request_with_names(conn, req_id)?;
                out.push(req);
            }
            Ok(out)
        })
    }

    /// Lists all active committed Requests belonging to `project_id`.
    pub fn list_project_requests(&self, project_id: ProjectId) -> Result<Vec<Request>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM requests
                 WHERE project_id = ?1 AND deleted = 0
                 ORDER BY sort_order ASC, created_at DESC, id DESC",
            )?;
            let ids: Vec<String> = stmt
                .query_map(params![project_id.to_string()], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::with_capacity(ids.len());
            for id_str in ids {
                let req_id: RequestId = id_str.parse()?;
                let (req, _, _, _) = load_committed_request_with_names(conn, req_id)?;
                out.push(req);
            }
            Ok(out)
        })
    }

    /// Lists Responses for a Project (optionally scoped to a single collection or request) matching `scope`.
    pub fn list_responses_for_export(
        &self,
        project_id: ProjectId,
        request_ids: Option<&[RequestId]>,
        scope: ResponseExportScope,
    ) -> Result<Vec<ResponseRecord>, StorageError> {
        if scope == ResponseExportScope::None {
            return Ok(Vec::new());
        }

        let filter_clause = match scope {
            ResponseExportScope::None => return Ok(Vec::new()),
            ResponseExportScope::SavedExamplesOnly => "AND is_saved_example = 1",
            ResponseExportScope::SyncedOnly => "AND sync_enabled = 1",
            ResponseExportScope::All => "",
        };

        let ids: Vec<ResponseId> = self.with_conn(|conn| {
            let sql = format!(
                "SELECT id, request_id FROM responses
                 WHERE project_id = ?1 AND deleted = 0 {filter_clause}
                 ORDER BY id DESC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![project_id.to_string()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            let allowed: Option<std::collections::HashSet<String>> = request_ids
                .map(|slice| slice.iter().map(|r| r.to_string()).collect());
            let mut out = Vec::new();
            for row in rows {
                let (resp_id_str, req_id_str) = row?;
                if let Some(ref set) = allowed {
                    if !set.contains(&req_id_str) {
                        continue;
                    }
                }
                out.push(resp_id_str.parse()?);
            }
            Ok(out)
        })?;

        let mut records = Vec::with_capacity(ids.len());
        for id in ids {
            records.push(self.get_response(id)?);
        }
        Ok(records)
    }

    /// Lists all tombstones associated with `project_id`.
    pub fn list_project_tombstones(
        &self,
        project_id: ProjectId,
    ) -> Result<Vec<Tombstone>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT entity_id, entity_type, project_id, deleted_at, deleted_by, deleted_revision
                 FROM tombstones
                 WHERE project_id = ?1
                 ORDER BY deleted_at DESC",
            )?;
            let rows = stmt.query_map(params![project_id.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (entity_id, entity_type, pid, deleted_at, deleted_by, deleted_revision) = row?;
                let kind = match entity_type.as_str() {
                    "project" => EntityKind::Project,
                    "collection" => EntityKind::Collection,
                    "request" => EntityKind::Request,
                    _ => EntityKind::Response,
                };
                out.push(Tombstone {
                    entity_id: entity_id.parse()?,
                    entity_type: kind,
                    project_id: match pid {
                        Some(s) => Some(s.parse()?),
                        None => None,
                    },
                    deleted_at: DateTime::parse_from_rfc3339(&deleted_at)?.with_timezone(&Utc),
                    deleted_by: deleted_by.parse()?,
                    deleted_revision: deleted_revision as u64,
                });
            }
            Ok(out)
        })
    }

    /// Checks whether a UUIDv7 already exists locally as an active entity or as a tombstone.
    pub fn inspect_existing_uuid(
        &self,
        kind: EntityKind,
        id: Uuid,
    ) -> Result<ExistingEntityCheck, StorageError> {
        self.with_conn(|conn| {
            let id_str = id.hyphenated().to_string();
            let tomb: Option<String> = conn
                .query_row(
                    "SELECT deleted_at FROM tombstones WHERE entity_id = ?1",
                    params![id_str],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(ts) = tomb {
                return Ok(ExistingEntityCheck::Tombstoned {
                    deleted_at: DateTime::parse_from_rfc3339(&ts)?.with_timezone(&Utc),
                });
            }

            let active: Option<(String, i64)> = match kind {
                EntityKind::Project => conn
                    .query_row(
                        "SELECT name, revision FROM projects WHERE id = ?1 AND deleted = 0",
                        params![id_str],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?,
                EntityKind::Collection => conn
                    .query_row(
                        "SELECT name, revision FROM collections WHERE id = ?1 AND deleted = 0",
                        params![id_str],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?,
                EntityKind::Request => conn
                    .query_row(
                        "SELECT name, revision FROM requests WHERE id = ?1 AND deleted = 0",
                        params![id_str],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?,
                EntityKind::Response => conn
                    .query_row(
                        "SELECT COALESCE(example_name, CAST(status_code AS TEXT)), revision FROM responses WHERE id = ?1 AND deleted = 0",
                        params![id_str],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?,
            };

            Ok(match active {
                Some((name, rev)) => ExistingEntityCheck::Active {
                    name,
                    revision: rev as u64,
                },
                None => ExistingEntityCheck::NotFound,
            })
        })
    }

    /// Inserts or updates a Project directly from a portable repository import (preserving UUIDv7).
    pub fn upsert_imported_project(&self, project: &Project) -> Result<(), StorageError> {
        let content_hash = hash_project(project)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO projects (
                    id, name, description, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    description = excluded.description,
                    variables_json = excluded.variables_json,
                    settings_json = excluded.settings_json,
                    revision = excluded.revision,
                    content_hash = excluded.content_hash,
                    updated_at = excluded.updated_at,
                    updated_by = excluded.updated_by,
                    deleted = 0",
                params![
                    project.id.to_string(),
                    project.name,
                    project.description,
                    serde_json::to_string(&project.variables)?,
                    serde_json::to_string(&project.settings)?,
                    project.meta.revision as i64,
                    content_hash,
                    project.meta.created_at.to_rfc3339(),
                    project.meta.updated_at.to_rfc3339(),
                    project.meta.updated_by.to_string(),
                ],
            )?;
            Ok(())
        })
    }

    /// Inserts or updates a Collection directly from a portable repository import.
    pub fn upsert_imported_collection(&self, collection: &Collection) -> Result<(), StorageError> {
        let content_hash = hash_collection(collection)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO collections (
                    id, project_id, name, description, sort_order, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)
                ON CONFLICT(id) DO UPDATE SET
                    project_id = excluded.project_id,
                    name = excluded.name,
                    description = excluded.description,
                    sort_order = excluded.sort_order,
                    variables_json = excluded.variables_json,
                    settings_json = excluded.settings_json,
                    revision = excluded.revision,
                    content_hash = excluded.content_hash,
                    updated_at = excluded.updated_at,
                    updated_by = excluded.updated_by,
                    deleted = 0",
                params![
                    collection.id.to_string(),
                    collection.project_id.to_string(),
                    collection.name,
                    collection.description,
                    collection.sort_order,
                    serde_json::to_string(&collection.variables)?,
                    serde_json::to_string(&collection.settings)?,
                    collection.meta.revision as i64,
                    content_hash,
                    collection.meta.created_at.to_rfc3339(),
                    collection.meta.updated_at.to_rfc3339(),
                    collection.meta.updated_by.to_string(),
                ],
            )?;
            Ok(())
        })
    }

    /// Inserts or updates a Request directly from a portable repository import.
    pub fn upsert_imported_request(&self, request: &Request) -> Result<(), StorageError> {
        let content_hash = hash_request(request)?;
        self.with_conn(|conn| {
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM requests WHERE id = ?1",
                    params![request.id.to_string()],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);

            if !exists {
                insert_request_row(conn, request)?;
            } else {
                conn.execute(
                    "UPDATE requests
                     SET collection_id = ?2,
                         project_id = ?3,
                         name = ?4,
                         description = ?5,
                         sort_order = ?6,
                         method = ?7,
                         url = ?8,
                         query_params_json = ?9,
                         headers_json = ?10,
                         auth_json = ?11,
                         body_json = ?12,
                         settings_json = ?13,
                         revision = ?14,
                         content_hash = ?15,
                         updated_at = ?16,
                         updated_by = ?17,
                         deleted = 0
                     WHERE id = ?1",
                    params![
                        request.id.to_string(),
                        request.collection_id.to_string(),
                        request.project_id.to_string(),
                        request.name,
                        request.description,
                        request.sort_order,
                        serde_json::to_string(&request.method)?,
                        request.url,
                        serde_json::to_string(&request.query_params)?,
                        serde_json::to_string(&request.headers)?,
                        serde_json::to_string(&request.auth)?,
                        serde_json::to_string(&request.body)?,
                        serde_json::to_string(&request.settings)?,
                        request.meta.revision as i64,
                        content_hash,
                        request.meta.updated_at.to_rfc3339(),
                        request.meta.updated_by.to_string(),
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Inserts or updates a Tombstone from a repository import/sync.
    pub fn upsert_tombstone(&self, tombstone: &Tombstone, synced: bool) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO tombstones (
                    entity_id, entity_type, project_id, deleted_at, deleted_by, deleted_revision, synced
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    tombstone.entity_id.hyphenated().to_string(),
                    tombstone.entity_type.as_str(),
                    tombstone.project_id.map(|p| p.to_string()),
                    tombstone.deleted_at.to_rfc3339(),
                    tombstone.deleted_by.to_string(),
                    tombstone.deleted_revision as i64,
                    if synced { 1i64 } else { 0i64 },
                ],
            )?;
            Ok(())
        })
    }
}
