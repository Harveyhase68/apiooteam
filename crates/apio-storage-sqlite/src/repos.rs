use crate::db::SqliteDatabase;
use crate::error::StorageError;
use apio_domain::{
    AuthConfig, ClientId, Collection, CollectionId, CollectionSettings, EntityKind, EntityMeta,
    EntitySaveState, HttpMethod, Project, ProjectId, ProjectSettings, Request, RequestBody,
    RequestDocument, RequestId, RequestSettings, TreeCollectionNode, TreeOverview,
    TreeProjectNode, TreeRequestNode, compute_content_hash,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
struct ProjectHashPayload<'a> {
    id: ProjectId,
    name: &'a str,
    description: &'a str,
    variables: &'a [apio_domain::Variable],
    settings: &'a ProjectSettings,
}

#[derive(Serialize)]
struct CollectionHashPayload<'a> {
    id: CollectionId,
    project_id: ProjectId,
    name: &'a str,
    description: &'a str,
    sort_order: i64,
    variables: &'a [apio_domain::Variable],
    settings: &'a CollectionSettings,
}

#[derive(Serialize)]
struct RequestHashPayload<'a> {
    id: RequestId,
    collection_id: CollectionId,
    project_id: ProjectId,
    name: &'a str,
    description: &'a str,
    sort_order: i64,
    method: &'a HttpMethod,
    url: &'a str,
    query_params: &'a [apio_domain::KeyValueItem],
    headers: &'a [apio_domain::HeaderItem],
    auth: &'a AuthConfig,
    body: &'a RequestBody,
    settings: &'a RequestSettings,
}

impl SqliteDatabase {
    /// Creates a new Project with UUIDv7 and commits it to SQLite.
    pub fn create_project(
        &self,
        name: impl Into<String>,
        description: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Project, StorageError> {
        let project = Project {
            id: ProjectId::new_v7(),
            name: name.into(),
            description: description.into(),
            variables: Vec::new(),
            settings: ProjectSettings::default(),
            meta: EntityMeta::new(client_id),
        };
        let content_hash = hash_project(&project)?;

        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO projects (
                    id, name, description, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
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
            Ok(project)
        })
    }

    /// Creates a new Collection inside `project_id` with UUIDv7.
    pub fn create_collection(
        &self,
        project_id: ProjectId,
        name: impl Into<String>,
        description: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Collection, StorageError> {
        let collection = Collection {
            id: CollectionId::new_v7(),
            project_id,
            name: name.into(),
            description: description.into(),
            sort_order: 0,
            variables: Vec::new(),
            settings: CollectionSettings::default(),
            meta: EntityMeta::new(client_id),
        };
        let content_hash = hash_collection(&collection)?;

        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO collections (
                    id, project_id, name, description, sort_order, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)",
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
            Ok(collection)
        })
    }

    /// Creates a new Request inside `collection_id` with UUIDv7.
    pub fn create_request(
        &self,
        collection_id: CollectionId,
        name: impl Into<String>,
        method: HttpMethod,
        url: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        self.with_conn(|conn| {
            let project_id_str: String = conn
                .query_row(
                    "SELECT project_id FROM collections WHERE id = ?1 AND deleted = 0",
                    params![collection_id.to_string()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "collection",
                    id: collection_id.to_string(),
                })?;

            let default_headers = default_request_headers();
            let request = Request {
                id: RequestId::new_v7(),
                collection_id,
                project_id: project_id_str.parse()?,
                name: name.into(),
                description: String::new(),
                sort_order: 0,
                method,
                url: url.into(),
                query_params: Vec::new(),
                headers: default_headers,
                auth: AuthConfig::None,
                body: RequestBody::None,
                settings: RequestSettings::default(),
                meta: EntityMeta::new(client_id),
            };
            insert_request_row(conn, &request)?;
            Ok(request)
        })
    }

    /// Loads a Request document, preferring its auto-persisted draft if one exists.
    pub fn get_request_document(&self, request_id: RequestId) -> Result<RequestDocument, StorageError> {
        self.with_conn(|conn| {
            let (committed, project_name, collection_name, committed_hash) =
                load_committed_request_with_names(conn, request_id)?;

            let draft_raw: Option<(String, i64)> = conn
                .query_row(
                    "SELECT draft_payload_json, is_new_uncommitted
                     FROM entity_drafts
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![request_id.to_string()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            let has_conflict: bool = conn
                .query_row(
                    "SELECT 1 FROM sync_conflicts
                     WHERE entity_type = 'request' AND entity_id = ?1 AND resolved = 0
                     LIMIT 1",
                    params![request_id.to_string()],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);

            let baseline_hash: Option<String> = conn
                .query_row(
                    "SELECT base_hash FROM sync_entity_baselines
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![request_id.to_string()],
                    |row| row.get(0),
                )
                .optional()?;

            let (request, has_draft, save_state) = match draft_raw {
                Some((json, is_new)) => {
                    let draft_req: Request = serde_json::from_str(&json)?;
                    let state = if has_conflict {
                        EntitySaveState::Conflicted
                    } else if is_new != 0 {
                        EntitySaveState::New
                    } else {
                        EntitySaveState::Draft
                    };
                    (draft_req, true, state)
                }
                None => {
                    let state = if has_conflict {
                        EntitySaveState::Conflicted
                    } else if let Some(bh) = baseline_hash {
                        if bh != committed_hash {
                            EntitySaveState::PendingSync
                        } else {
                            EntitySaveState::Clean
                        }
                    } else {
                        EntitySaveState::Clean
                    };
                    (committed, false, state)
                }
            };

            let undo_redo =
                crate::history::get_request_undo_redo_state(conn, &request_id.to_string())?;

            Ok(RequestDocument {
                request,
                has_draft,
                save_state,
                project_name,
                collection_name,
                can_undo: undo_redo.can_undo,
                can_redo: undo_redo.can_redo,
            })
        })
    }

    /// Auto-persists an in-progress Request draft to `entity_drafts` for crash recovery
    /// and appends an undoable snapshot to `edit_history` without bumping canonical `revision`.
    pub fn save_request_draft(
        &self,
        request: &Request,
    ) -> Result<apio_domain::UndoRedoState, StorageError> {
        self.with_conn(|conn| {
            let (committed, _, _, committed_hash) =
                load_committed_request_with_names(conn, request.id)?;
            let draft_hash = hash_request(request)?;

            let tx = conn.transaction()?;
            let undo_redo = crate::history::record_request_edit(
                &tx,
                &request.id.to_string(),
                &committed,
                request,
            )?;

            if draft_hash == committed_hash {
                tx.execute(
                    "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                    params![request.id.to_string()],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO entity_drafts (
                        entity_type, entity_id, draft_payload_json, base_revision, is_new_uncommitted, updated_at
                    ) VALUES ('request', ?1, ?2, ?3, 0, ?4)
                    ON CONFLICT(entity_type, entity_id) DO UPDATE SET
                        draft_payload_json = excluded.draft_payload_json,
                        updated_at = excluded.updated_at",
                    params![
                        request.id.to_string(),
                        serde_json::to_string(request)?,
                        committed.meta.revision as i64,
                        Utc::now().to_rfc3339(),
                    ],
                )?;
            }
            tx.commit()?;
            Ok(undo_redo)
        })
    }

    /// Explicit save (`CTRL+S` / Menu -> Save): commits the Request into canonical SQLite tables,
    /// increments `revision`, clears the draft & edit history, and checkpoints the WAL.
    /// Never triggers remote sync.
    pub fn commit_request(
        &self,
        mut request: Request,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        let committed = self.with_conn(|conn| {
            let current_rev: i64 = conn
                .query_row(
                    "SELECT revision FROM requests WHERE id = ?1 AND deleted = 0",
                    params![request.id.to_string()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "request",
                    id: request.id.to_string(),
                })?;

            request.meta.revision = (current_rev as u64) + 1;
            request.meta.updated_at = Utc::now();
            request.meta.updated_by = client_id;
            let content_hash = hash_request(&request)?;

            let tx = conn.transaction()?;
            tx.execute(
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
                     updated_by = ?17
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
            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                params![request.id.to_string()],
            )?;
            crate::history::clear_request_history(&tx, &request.id.to_string())?;
            tx.commit()?;
            Ok(request)
        })?;

        self.checkpoint_passive()?;
        Ok(committed)
    }

    /// Menu -> "Save As...": creates a fresh UUIDv7 copy of `source` in `target_collection_id`
    /// with `new_name`, committed immediately in SQLite.
    pub fn save_request_as(
        &self,
        mut source: Request,
        target_collection_id: CollectionId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        let created = self.with_conn(|conn| {
            let project_id_str: String = conn
                .query_row(
                    "SELECT project_id FROM collections WHERE id = ?1 AND deleted = 0",
                    params![target_collection_id.to_string()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "collection",
                    id: target_collection_id.to_string(),
                })?;

            source.id = RequestId::new_v7();
            source.collection_id = target_collection_id;
            source.project_id = project_id_str.parse()?;
            source.name = new_name.into();
            source.meta = EntityMeta::new(client_id);

            insert_request_row(conn, &source)?;
            Ok(source)
        })?;

        self.checkpoint_passive()?;
        Ok(created)
    }

    /// Discards an uncommitted draft and its undo history, reverting cleanly to the last committed revision.
    pub fn discard_request_draft(&self, request_id: RequestId) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                params![request_id.to_string()],
            )?;
            crate::history::clear_request_history(&tx, &request_id.to_string())?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Deletes a Request.
    ///
    /// ADR-003 rule: If this request was NEVER synchronized (no baseline in `sync_entity_baselines`),
    /// it is cleanly deleted locally without creating a remote tombstone ("no ghost tombstones").
    /// If it WAS previously synchronized, a tombstone is recorded so offline clients receive the deletion.
    pub fn delete_request(
        &self,
        request_id: RequestId,
        client_id: ClientId,
    ) -> Result<bool, StorageError> {
        self.with_conn(|conn| {
            let row: Option<(String, i64)> = conn
                .query_row(
                    "SELECT project_id, revision FROM requests WHERE id = ?1 AND deleted = 0",
                    params![request_id.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let Some((project_id, rev)) = row else {
                return Err(StorageError::NotFound {
                    entity_type: "request",
                    id: request_id.to_string(),
                });
            };

            let tx = conn.transaction()?;
            let tombstone_created =
                maybe_record_tombstone(&tx, EntityKind::Request, &request_id.to_string(), Some(&project_id), rev, client_id)?;

            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                params![request_id.to_string()],
            )?;
            tx.execute("DELETE FROM requests WHERE id = ?1", params![request_id.to_string()])?;
            tx.commit()?;
            Ok(tombstone_created)
        })
    }

    /// Deletes a Collection and its child Requests, creating tombstones ONLY for previously synced entities.
    pub fn delete_collection(
        &self,
        collection_id: CollectionId,
        client_id: ClientId,
    ) -> Result<usize, StorageError> {
        self.with_conn(|conn| {
            let row: Option<(String, i64)> = conn
                .query_row(
                    "SELECT project_id, revision FROM collections WHERE id = ?1 AND deleted = 0",
                    params![collection_id.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let Some((project_id, col_rev)) = row else {
                return Err(StorageError::NotFound {
                    entity_type: "collection",
                    id: collection_id.to_string(),
                });
            };

            let tx = conn.transaction()?;
            let mut tombstones = 0usize;

            let child_requests: Vec<(String, i64)> = {
                let mut stmt =
                    tx.prepare("SELECT id, revision FROM requests WHERE collection_id = ?1")?;
                let rows = stmt.query_map(params![collection_id.to_string()], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };

            for (req_id, req_rev) in child_requests {
                if maybe_record_tombstone(
                    &tx,
                    EntityKind::Request,
                    &req_id,
                    Some(&project_id),
                    req_rev,
                    client_id,
                )? {
                    tombstones += 1;
                }
                tx.execute(
                    "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                    params![req_id],
                )?;
            }

            if maybe_record_tombstone(
                &tx,
                EntityKind::Collection,
                &collection_id.to_string(),
                Some(&project_id),
                col_rev,
                client_id,
            )? {
                tombstones += 1;
            }

            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_type = 'collection' AND entity_id = ?1",
                params![collection_id.to_string()],
            )?;
            tx.execute(
                "DELETE FROM collections WHERE id = ?1",
                params![collection_id.to_string()],
            )?;
            tx.commit()?;
            Ok(tombstones)
        })
    }

    /// Deletes a Project and cascades locally, recording tombstones ONLY for previously synced entities.
    pub fn delete_project(
        &self,
        project_id: ProjectId,
        client_id: ClientId,
    ) -> Result<usize, StorageError> {
        self.with_conn(|conn| {
            let rev: Option<i64> = conn
                .query_row(
                    "SELECT revision FROM projects WHERE id = ?1 AND deleted = 0",
                    params![project_id.to_string()],
                    |r| r.get(0),
                )
                .optional()?;

            let Some(proj_rev) = rev else {
                return Err(StorageError::NotFound {
                    entity_type: "project",
                    id: project_id.to_string(),
                });
            };

            let tx = conn.transaction()?;
            let mut tombstones = 0usize;

            if maybe_record_tombstone(
                &tx,
                EntityKind::Project,
                &project_id.to_string(),
                Some(&project_id.to_string()),
                proj_rev,
                client_id,
            )? {
                tombstones += 1;
            }

            tx.execute(
                "DELETE FROM entity_drafts WHERE entity_id = ?1",
                params![project_id.to_string()],
            )?;
            tx.execute(
                "DELETE FROM projects WHERE id = ?1",
                params![project_id.to_string()],
            )?;
            tx.commit()?;
            Ok(tombstones)
        })
    }

    /// Builds the Project -> Collection -> Request tree sorted newest-first by default.
    pub fn get_tree_overview(&self) -> Result<TreeOverview, StorageError> {
        self.with_conn(|conn| {
            let drafts = load_draft_map(conn)?;
            let conflicts = load_open_conflicts(conn)?;
            let baselines = load_baseline_hashes(conn)?;

            // Load active projects newest-first
            let mut proj_stmt = conn.prepare(
                "SELECT id, name, content_hash, created_at
                 FROM projects
                 WHERE deleted = 0
                 ORDER BY created_at DESC, id DESC",
            )?;
            let projects_raw: Vec<(String, String, String, String)> = proj_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            // Load active collections (newest-first by default, respecting custom drag-and-drop sort_order)
            let mut col_stmt = conn.prepare(
                "SELECT id, project_id, name, content_hash, created_at
                 FROM collections
                 WHERE deleted = 0
                 ORDER BY sort_order ASC, created_at DESC, id DESC",
            )?;
            let cols_raw: Vec<(String, String, String, String, String)> = col_stmt
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            // Load active requests (newest-first by default, respecting custom drag-and-drop sort_order)
            let mut req_stmt = conn.prepare(
                "SELECT id, collection_id, project_id, name, method, content_hash, created_at
                 FROM requests
                 WHERE deleted = 0
                 ORDER BY sort_order ASC, created_at DESC, id DESC",
            )?;
            let reqs_raw: Vec<(String, String, String, String, String, String, String)> = req_stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut reqs_by_col: HashMap<String, Vec<TreeRequestNode>> = HashMap::new();
            for (id, col_id, proj_id, name, method_json, hash, created_at) in reqs_raw {
                let method: HttpMethod = serde_json::from_str(&method_json)?;
                let save_state = compute_save_state("request", &id, &hash, &drafts, &conflicts, &baselines);
                reqs_by_col.entry(col_id.clone()).or_default().push(TreeRequestNode {
                    id: id.parse()?,
                    collection_id: col_id.parse()?,
                    project_id: proj_id.parse()?,
                    name,
                    method: method.as_str().to_string(),
                    save_state,
                    created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
                });
            }

            let mut cols_by_proj: HashMap<String, Vec<TreeCollectionNode>> = HashMap::new();
            for (id, proj_id, name, hash, created_at) in cols_raw {
                let save_state =
                    compute_save_state("collection", &id, &hash, &drafts, &conflicts, &baselines);
                let requests = reqs_by_col.remove(&id).unwrap_or_default();
                cols_by_proj
                    .entry(proj_id.clone())
                    .or_default()
                    .push(TreeCollectionNode {
                        id: id.parse()?,
                        project_id: proj_id.parse()?,
                        name,
                        save_state,
                        created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
                        requests,
                    });
            }

            let mut projects = Vec::with_capacity(projects_raw.len());
            for (id, name, hash, created_at) in projects_raw {
                let save_state =
                    compute_save_state("project", &id, &hash, &drafts, &conflicts, &baselines);
                let collections = cols_by_proj.remove(&id).unwrap_or_default();
                projects.push(TreeProjectNode {
                    id: id.parse()?,
                    name,
                    save_state,
                    created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
                    collections,
                });
            }

            Ok(TreeOverview { projects })
        })
    }
}

fn maybe_record_tombstone(
    tx: &Connection,
    entity_type: EntityKind,
    entity_id: &str,
    project_id: Option<&str>,
    deleted_revision: i64,
    client_id: ClientId,
) -> Result<bool, StorageError> {
    let was_synced: bool = tx
        .query_row(
            "SELECT 1 FROM sync_entity_baselines WHERE entity_type = ?1 AND entity_id = ?2 LIMIT 1",
            params![entity_type.as_str(), entity_id],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);

    if !was_synced {
        return Ok(false);
    }

    tx.execute(
        "INSERT OR REPLACE INTO tombstones (
            entity_id, entity_type, project_id, deleted_at, deleted_by, deleted_revision, synced
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        params![
            entity_id,
            entity_type.as_str(),
            project_id,
            Utc::now().to_rfc3339(),
            client_id.to_string(),
            deleted_revision,
        ],
    )?;
    Ok(true)
}

pub(crate) fn default_request_headers() -> Vec<apio_domain::HeaderItem> {
    let entries = [
        ("Accept", "*/*", "Accepted response media types"),
        (
            "Accept-Encoding",
            "gzip, deflate, br, zstd",
            "Supported response compression",
        ),
        ("Cache-Control", "no-cache", "Bypass stale HTTP caches"),
        ("Connection", "keep-alive", "Reuse TCP connection"),
        (
            "User-Agent",
            concat!("ApiOTeam/", env!("CARGO_PKG_VERSION")),
            "ApiOTeam HTTP client identifier",
        ),
    ];
    entries
        .into_iter()
        .map(|(name, value, desc)| apio_domain::HeaderItem {
            id: uuid::Uuid::now_v7(),
            name: name.to_string(),
            value: value.to_string(),
            enabled: true,
            is_default: true,
            description: Some(desc.to_string()),
        })
        .collect()
}

pub(crate) fn insert_request_row(conn: &Connection, request: &Request) -> Result<(), StorageError> {
    let content_hash = hash_request(request)?;
    conn.execute(
        "INSERT INTO requests (
            id, collection_id, project_id, name, description, sort_order,
            method, url, query_params_json, headers_json, auth_json, body_json, settings_json,
            revision, content_hash, created_at, updated_at, updated_by, deleted
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 0)",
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
            request.meta.created_at.to_rfc3339(),
            request.meta.updated_at.to_rfc3339(),
            request.meta.updated_by.to_string(),
        ],
    )?;
    Ok(())
}

pub(crate) fn load_committed_request_with_names(
    conn: &Connection,
    request_id: RequestId,
) -> Result<(Request, String, String, String), StorageError> {
    let row = conn
        .query_row(
            "SELECT r.id, r.collection_id, r.project_id, r.name, r.description, r.sort_order,
                    r.method, r.url, r.query_params_json, r.headers_json, r.auth_json, r.body_json,
                    r.settings_json, r.revision, r.content_hash, r.created_at, r.updated_at,
                    r.updated_by, r.deleted, p.name, c.name
             FROM requests r
             JOIN projects p ON p.id = r.project_id
             JOIN collections c ON c.id = r.collection_id
             WHERE r.id = ?1 AND r.deleted = 0",
            params![request_id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, i64>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, String>(16)?,
                    row.get::<_, String>(17)?,
                    row.get::<_, i64>(18)?,
                    row.get::<_, String>(19)?,
                    row.get::<_, String>(20)?,
                ))
            },
        )
        .optional()?;

    let Some((
        id,
        collection_id,
        project_id,
        name,
        description,
        sort_order,
        method_json,
        url,
        query_params_json,
        headers_json,
        auth_json,
        body_json,
        settings_json,
        revision,
        content_hash,
        created_at,
        updated_at,
        updated_by,
        deleted,
        project_name,
        collection_name,
    )) = row
    else {
        return Err(StorageError::NotFound {
            entity_type: "request",
            id: request_id.to_string(),
        });
    };

    let req = Request {
        id: id.parse()?,
        collection_id: collection_id.parse()?,
        project_id: project_id.parse()?,
        name,
        description,
        sort_order,
        method: serde_json::from_str(&method_json)?,
        url,
        query_params: serde_json::from_str(&query_params_json)?,
        headers: serde_json::from_str(&headers_json)?,
        auth: serde_json::from_str(&auth_json)?,
        body: serde_json::from_str(&body_json)?,
        settings: serde_json::from_str(&settings_json)?,
        meta: EntityMeta {
            revision: revision as u64,
            created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
            updated_at: DateTime::parse_from_rfc3339(&updated_at)?.with_timezone(&Utc),
            updated_by: updated_by.parse()?,
            deleted: deleted != 0,
        },
    };

    Ok((req, project_name, collection_name, content_hash))
}

fn load_draft_map(conn: &Connection) -> Result<HashMap<(String, String), bool>, StorageError> {
    let mut stmt =
        conn.prepare("SELECT entity_type, entity_id, is_new_uncommitted FROM entity_drafts")?;
    let mut map = HashMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? != 0,
        ))
    })?;
    for row in rows {
        let (et, id, is_new) = row?;
        map.insert((et, id), is_new);
    }
    Ok(map)
}

fn load_open_conflicts(conn: &Connection) -> Result<HashSet<(String, String)>, StorageError> {
    let mut stmt =
        conn.prepare("SELECT entity_type, entity_id FROM sync_conflicts WHERE resolved = 0")?;
    let mut set = HashSet::new();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        set.insert(row?);
    }
    Ok(set)
}

fn load_baseline_hashes(
    conn: &Connection,
) -> Result<HashMap<(String, String), String>, StorageError> {
    let mut stmt =
        conn.prepare("SELECT entity_type, entity_id, base_hash FROM sync_entity_baselines")?;
    let mut map = HashMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (et, id, hash) = row?;
        map.insert((et, id), hash);
    }
    Ok(map)
}

fn compute_save_state(
    entity_type: &str,
    entity_id: &str,
    content_hash: &str,
    drafts: &HashMap<(String, String), bool>,
    conflicts: &HashSet<(String, String)>,
    baselines: &HashMap<(String, String), String>,
) -> EntitySaveState {
    let key = (entity_type.to_string(), entity_id.to_string());
    if conflicts.contains(&key) {
        return EntitySaveState::Conflicted;
    }
    if let Some(&is_new) = drafts.get(&key) {
        return if is_new {
            EntitySaveState::New
        } else {
            EntitySaveState::Draft
        };
    }
    if let Some(base_hash) = baselines.get(&key) {
        if base_hash != content_hash {
            return EntitySaveState::PendingSync;
        }
    }
    EntitySaveState::Clean
}

pub(crate) fn hash_project(p: &Project) -> Result<String, StorageError> {
    Ok(compute_content_hash(&ProjectHashPayload {
        id: p.id,
        name: &p.name,
        description: &p.description,
        variables: &p.variables,
        settings: &p.settings,
    })?)
}

pub(crate) fn hash_collection(c: &Collection) -> Result<String, StorageError> {
    Ok(compute_content_hash(&CollectionHashPayload {
        id: c.id,
        project_id: c.project_id,
        name: &c.name,
        description: &c.description,
        sort_order: c.sort_order,
        variables: &c.variables,
        settings: &c.settings,
    })?)
}

pub(crate) fn hash_request(r: &Request) -> Result<String, StorageError> {
    Ok(compute_content_hash(&RequestHashPayload {
        id: r.id,
        collection_id: r.collection_id,
        project_id: r.project_id,
        name: &r.name,
        description: &r.description,
        sort_order: r.sort_order,
        method: &r.method,
        url: &r.url,
        query_params: &r.query_params,
        headers: &r.headers,
        auth: &r.auth,
        body: &r.body,
        settings: &r.settings,
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::BootstrapConfig;
    use std::io::Cursor;
    use tempfile::tempdir;

    #[test]
    fn full_sqlite_lifecycle_draft_commit_save_as_and_tombstone_rules() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("apioteam.db");
        let db = SqliteDatabase::open(&db_path).unwrap();
        let client_id = db.ensure_client_id().unwrap();
        assert_eq!(client_id, db.ensure_client_id().unwrap());

        let project = db
            .create_project("Payments API", "Core endpoints", client_id)
            .unwrap();
        let collection = db
            .create_collection(project.id, "Receipts", "", client_id)
            .unwrap();
        let req = db
            .create_request(
                collection.id,
                "Get Receipt",
                HttpMethod::Get,
                "{{base_url}}/receipts/1",
                client_id,
            )
            .unwrap();

        // Auto-save draft without changing committed revision
        let mut edited = req.clone();
        edited.url = "{{base_url}}/receipts/99".to_string();
        db.save_request_draft(&edited).unwrap();

        let doc = db.get_request_document(req.id).unwrap();
        assert!(doc.has_draft);
        assert_eq!(doc.save_state, EntitySaveState::Draft);
        assert_eq!(doc.request.url, "{{base_url}}/receipts/99");
        assert_eq!(doc.request.meta.revision, 1);

        // CTRL+S commit increments revision and clears draft
        let committed = db.commit_request(edited, client_id).unwrap();
        assert_eq!(committed.meta.revision, 2);
        let doc_after = db.get_request_document(req.id).unwrap();
        assert!(!doc_after.has_draft);
        assert_eq!(doc_after.save_state, EntitySaveState::Clean);

        // Save As creates a fresh UUIDv7 copy
        let copy = db
            .save_request_as(committed.clone(), collection.id, "Get Receipt Copy", client_id)
            .unwrap();
        assert_ne!(copy.id, committed.id);
        assert_eq!(copy.meta.revision, 1);

        // Deleting a NEVER-SYNCED request must NOT create a remote tombstone ("keine Leichen")
        let tombstone_created = db.delete_request(copy.id, client_id).unwrap();
        assert!(!tombstone_created);

        // Simulate synced baseline for `committed`, then delete -> MUST create tombstone
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO sync_entity_baselines
                    (project_id, entity_type, entity_id, base_revision, base_hash, base_payload_json, synced_at)
                 VALUES (?1, 'request', ?2, 2, 'b3:dummy', '{}', ?3)",
                params![
                    project.id.to_string(),
                    committed.id.to_string(),
                    Utc::now().to_rfc3339()
                ],
            )?;
            Ok(())
        })
        .unwrap();

        let tombstone_for_synced = db.delete_request(committed.id, client_id).unwrap();
        assert!(tombstone_for_synced);
    }

    #[test]
    fn chunked_blob_streaming_compression_and_cross_chunk_range_reads() {
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("blobs.db")).unwrap();

        // Build ~45 KiB synthetic text payload and store with 10 KiB chunks to exercise 5 chunks.
        let payload: Vec<u8> = (0..45_000).map(|i| b'A' + (i % 26) as u8).collect();
        let expected_b3 = blake3::hash(&payload).to_hex().to_string();

        let meta = db
            .write_blob_with_chunk_size(
                Cursor::new(&payload),
                Some("application/json"),
                Some("large.json"),
                10_000,
            )
            .unwrap();

        assert_eq!(meta.total_size, 45_000);
        assert_eq!(meta.chunk_count, 5);
        assert_eq!(meta.compression, "zstd");
        assert!(meta.stored_size < meta.total_size, "Zstd should compress repetitive JSON/text");
        assert_eq!(meta.blake3_hash, expected_b3);

        // Cross-chunk range read spanning chunks 1, 2, and 3
        let slice = db.read_blob_range(meta.id, 18_500, 15_000).unwrap();
        assert_eq!(slice.bytes, payload[18_500..33_500]);

        // Uncompressed binary MIME type skips Zstd
        let png_bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        let img_meta = db
            .write_blob(Cursor::new(&png_bytes), Some("image/png"), Some("logo.png"))
            .unwrap();
        assert_eq!(img_meta.compression, "none");
        let img_slice = db.read_blob_range(img_meta.id, 0, 100).unwrap();
        assert_eq!(img_slice.bytes, png_bytes);
    }

    #[test]
    fn lossless_database_relocation_preserves_all_entities_and_blobs() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("old/apioteam.db");
        let dst = dir.path().join("new/apioteam.db");

        let db = SqliteDatabase::open(&src).unwrap();
        let client_id = db.ensure_client_id().unwrap();
        let proj = db.create_project("Relocate Test", "", client_id).unwrap();
        let col = db.create_collection(proj.id, "C1", "", client_id).unwrap();
        let _req = db
            .create_request(col.id, "R1", HttpMethod::Post, "https://example.test", client_id)
            .unwrap();
        let blob = db
            .write_blob(Cursor::new(b"hello world binary"), Some("text/plain"), None)
            .unwrap();

        let report = db.relocate_to(&dst).unwrap();
        assert_eq!(report.new_path, dst);
        assert_eq!(report.verified_projects, 1);
        assert_eq!(report.verified_collections, 1);
        assert_eq!(report.verified_requests, 1);
        assert_eq!(report.verified_blobs, 1);

        let tree = db.get_tree_overview().unwrap();
        assert_eq!(tree.projects.len(), 1);
        let read_back = db.read_blob_range(blob.id, 0, 64).unwrap();
        assert_eq!(read_back.bytes, b"hello world binary");
    }

    #[test]
    fn bootstrap_portable_mode_resolves_inside_exe_dir() {
        let dir = tempdir().unwrap();
        let config_dir = dir.path().join("os_config");
        let data_dir = dir.path().join("os_data");
        let exe_dir = dir.path().join("portable_app");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::write(exe_dir.join("apioteam.portable"), b"").unwrap();

        let resolved =
            BootstrapConfig::resolve(&config_dir, &data_dir, Some(&exe_dir)).unwrap();
        assert!(resolved.is_portable);
        assert!(resolved.database_path.starts_with(&exe_dir));
    }
}
