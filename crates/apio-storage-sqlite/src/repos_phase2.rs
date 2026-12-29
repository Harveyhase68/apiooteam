use crate::db::SqliteDatabase;
use crate::error::StorageError;
use crate::repos::{
    hash_collection, hash_project, hash_request, insert_request_row,
    load_committed_request_with_names,
};
use apio_domain::{
    ClientId, Collection, CollectionId, EntityKind, EntityMeta, Project, ProjectId, Request,
    RequestDocument, RequestId, UncommittedDraftSummary,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

impl SqliteDatabase {
    /// Loads a full Project (including project-level variables and settings).
    pub fn get_project(&self, project_id: ProjectId) -> Result<Project, StorageError> {
        self.with_conn(|conn| load_project(conn, project_id))
    }

    /// Commits edits to a Project (name, description, variables, settings), increments revision,
    /// and checkpoints SQLite WAL.
    pub fn update_project(
        &self,
        mut project: Project,
        client_id: ClientId,
    ) -> Result<Project, StorageError> {
        let updated = self.with_conn(|conn| {
            let current_rev: i64 = conn
                .query_row(
                    "SELECT revision FROM projects WHERE id = ?1 AND deleted = 0",
                    params![project.id.to_string()],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "project",
                    id: project.id.to_string(),
                })?;

            project.meta.revision = (current_rev as u64) + 1;
            project.meta.updated_at = Utc::now();
            project.meta.updated_by = client_id;
            let content_hash = hash_project(&project)?;

            conn.execute(
                "UPDATE projects
                 SET name = ?2,
                     description = ?3,
                     variables_json = ?4,
                     settings_json = ?5,
                     revision = ?6,
                     content_hash = ?7,
                     updated_at = ?8,
                     updated_by = ?9
                 WHERE id = ?1",
                params![
                    project.id.to_string(),
                    project.name,
                    project.description,
                    serde_json::to_string(&project.variables)?,
                    serde_json::to_string(&project.settings)?,
                    project.meta.revision as i64,
                    content_hash,
                    project.meta.updated_at.to_rfc3339(),
                    project.meta.updated_by.to_string(),
                ],
            )?;
            Ok(project)
        })?;

        self.checkpoint_passive()?;
        Ok(updated)
    }

    /// Renames a Project while strictly preserving its permanent UUIDv7.
    pub fn rename_project(
        &self,
        project_id: ProjectId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Project, StorageError> {
        let mut proj = self.get_project(project_id)?;
        proj.name = new_name.into();
        self.update_project(proj, client_id)
    }

    /// Deep-clones a Project (plus all its Collections and Requests) with brand-new UUIDv7s.
    pub fn duplicate_project(
        &self,
        project_id: ProjectId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Project, StorageError> {
        let source = self.get_project(project_id)?;
        let cloned = self.with_conn(|conn| {
            let tx = conn.transaction()?;

            let mut new_project = source.clone();
            new_project.id = ProjectId::new_v7();
            new_project.name = new_name.into();
            new_project.meta = EntityMeta::new(client_id);
            let proj_hash = hash_project(&new_project)?;

            tx.execute(
                "INSERT INTO projects (
                    id, name, description, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
                params![
                    new_project.id.to_string(),
                    new_project.name,
                    new_project.description,
                    serde_json::to_string(&new_project.variables)?,
                    serde_json::to_string(&new_project.settings)?,
                    new_project.meta.revision as i64,
                    proj_hash,
                    new_project.meta.created_at.to_rfc3339(),
                    new_project.meta.updated_at.to_rfc3339(),
                    new_project.meta.updated_by.to_string(),
                ],
            )?;

            let col_ids: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM collections WHERE project_id = ?1 AND deleted = 0 ORDER BY sort_order ASC, created_at DESC",
                )?;
                let rows = stmt.query_map(params![project_id.to_string()], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };

            for old_col_id_str in col_ids {
                let old_col_id: CollectionId = old_col_id_str.parse()?;
                let mut col = load_collection(&tx, old_col_id)?;
                col.id = CollectionId::new_v7();
                col.project_id = new_project.id;
                col.meta = EntityMeta::new(client_id);
                let col_hash = hash_collection(&col)?;

                tx.execute(
                    "INSERT INTO collections (
                        id, project_id, name, description, sort_order, variables_json, settings_json,
                        revision, content_hash, created_at, updated_at, updated_by, deleted
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)",
                    params![
                        col.id.to_string(),
                        col.project_id.to_string(),
                        col.name,
                        col.description,
                        col.sort_order,
                        serde_json::to_string(&col.variables)?,
                        serde_json::to_string(&col.settings)?,
                        col.meta.revision as i64,
                        col_hash,
                        col.meta.created_at.to_rfc3339(),
                        col.meta.updated_at.to_rfc3339(),
                        col.meta.updated_by.to_string(),
                    ],
                )?;

                let req_ids: Vec<String> = {
                    let mut stmt = tx.prepare(
                        "SELECT id FROM requests WHERE collection_id = ?1 AND deleted = 0 ORDER BY sort_order ASC, created_at DESC",
                    )?;
                    let rows = stmt.query_map(params![old_col_id_str], |r| r.get(0))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };

                for old_req_id_str in req_ids {
                    let old_req_id: RequestId = old_req_id_str.parse()?;
                    let (mut req, _, _, _) = load_committed_request_with_names(&tx, old_req_id)?;
                    req.id = RequestId::new_v7();
                    req.collection_id = col.id;
                    req.project_id = new_project.id;
                    req.meta = EntityMeta::new(client_id);
                    insert_request_row(&tx, &req)?;
                }
            }

            tx.commit()?;
            Ok(new_project)
        })?;

        self.checkpoint_passive()?;
        Ok(cloned)
    }

    /// Loads a full Collection (including collection-level variables and settings).
    pub fn get_collection(&self, collection_id: CollectionId) -> Result<Collection, StorageError> {
        self.with_conn(|conn| load_collection(conn, collection_id))
    }

    /// Commits edits to a Collection (name, description, variables, settings), increments revision,
    /// and checkpoints SQLite WAL.
    pub fn update_collection(
        &self,
        mut collection: Collection,
        client_id: ClientId,
    ) -> Result<Collection, StorageError> {
        let updated = self.with_conn(|conn| {
            let current_rev: i64 = conn
                .query_row(
                    "SELECT revision FROM collections WHERE id = ?1 AND deleted = 0",
                    params![collection.id.to_string()],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "collection",
                    id: collection.id.to_string(),
                })?;

            collection.meta.revision = (current_rev as u64) + 1;
            collection.meta.updated_at = Utc::now();
            collection.meta.updated_by = client_id;
            let content_hash = hash_collection(&collection)?;

            conn.execute(
                "UPDATE collections
                 SET name = ?2,
                     description = ?3,
                     sort_order = ?4,
                     variables_json = ?5,
                     settings_json = ?6,
                     revision = ?7,
                     content_hash = ?8,
                     updated_at = ?9,
                     updated_by = ?10
                 WHERE id = ?1",
                params![
                    collection.id.to_string(),
                    collection.name,
                    collection.description,
                    collection.sort_order,
                    serde_json::to_string(&collection.variables)?,
                    serde_json::to_string(&collection.settings)?,
                    collection.meta.revision as i64,
                    content_hash,
                    collection.meta.updated_at.to_rfc3339(),
                    collection.meta.updated_by.to_string(),
                ],
            )?;
            Ok(collection)
        })?;

        self.checkpoint_passive()?;
        Ok(updated)
    }

    /// Renames a Collection while preserving its permanent UUIDv7.
    pub fn rename_collection(
        &self,
        collection_id: CollectionId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Collection, StorageError> {
        let mut col = self.get_collection(collection_id)?;
        col.name = new_name.into();
        self.update_collection(col, client_id)
    }

    /// Duplicates a Collection and all its Requests with fresh UUIDv7s inside the same Project.
    pub fn duplicate_collection(
        &self,
        collection_id: CollectionId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Collection, StorageError> {
        let source = self.get_collection(collection_id)?;
        let cloned = self.with_conn(|conn| {
            let tx = conn.transaction()?;

            let mut new_col = source.clone();
            new_col.id = CollectionId::new_v7();
            new_col.name = new_name.into();
            new_col.sort_order = 0;
            new_col.meta = EntityMeta::new(client_id);
            let col_hash = hash_collection(&new_col)?;

            tx.execute(
                "INSERT INTO collections (
                    id, project_id, name, description, sort_order, variables_json, settings_json,
                    revision, content_hash, created_at, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)",
                params![
                    new_col.id.to_string(),
                    new_col.project_id.to_string(),
                    new_col.name,
                    new_col.description,
                    new_col.sort_order,
                    serde_json::to_string(&new_col.variables)?,
                    serde_json::to_string(&new_col.settings)?,
                    new_col.meta.revision as i64,
                    col_hash,
                    new_col.meta.created_at.to_rfc3339(),
                    new_col.meta.updated_at.to_rfc3339(),
                    new_col.meta.updated_by.to_string(),
                ],
            )?;

            let req_ids: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM requests WHERE collection_id = ?1 AND deleted = 0 ORDER BY sort_order ASC, created_at DESC",
                )?;
                let rows = stmt.query_map(params![collection_id.to_string()], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };

            for old_req_id_str in req_ids {
                let old_req_id: RequestId = old_req_id_str.parse()?;
                let (mut req, _, _, _) = load_committed_request_with_names(&tx, old_req_id)?;
                req.id = RequestId::new_v7();
                req.collection_id = new_col.id;
                req.meta = EntityMeta::new(client_id);
                insert_request_row(&tx, &req)?;
            }

            tx.commit()?;
            Ok(new_col)
        })?;

        self.checkpoint_passive()?;
        Ok(cloned)
    }

    /// Persists custom drag-and-drop ordering for collections within a project.
    /// Assigned sort orders start at 1 so newly created items (sort_order = 0) stay newest-first at top.
    pub fn reorder_collections(
        &self,
        project_id: ProjectId,
        ordered_ids: &[CollectionId],
        client_id: ClientId,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            let now = Utc::now().to_rfc3339();
            for (idx, col_id) in ordered_ids.iter().enumerate() {
                tx.execute(
                    "UPDATE collections
                     SET sort_order = ?3, updated_at = ?4, updated_by = ?5
                     WHERE id = ?1 AND project_id = ?2 AND deleted = 0",
                    params![
                        col_id.to_string(),
                        project_id.to_string(),
                        (idx as i64) + 1,
                        now,
                        client_id.to_string(),
                    ],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Renames a Request while strictly preserving its permanent UUIDv7.
    /// If a draft exists for this request, updates the draft name as well so uncommitted edits are preserved.
    pub fn rename_request(
        &self,
        request_id: RequestId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        let new_name = new_name.into();
        let updated = self.with_conn(|conn| {
            let (mut committed, _, _, _) = load_committed_request_with_names(conn, request_id)?;
            committed.name = new_name.clone();
            committed.meta.revision += 1;
            committed.meta.updated_at = Utc::now();
            committed.meta.updated_by = client_id;
            let content_hash = hash_request(&committed)?;

            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE requests
                 SET name = ?2, revision = ?3, content_hash = ?4, updated_at = ?5, updated_by = ?6
                 WHERE id = ?1",
                params![
                    request_id.to_string(),
                    committed.name,
                    committed.meta.revision as i64,
                    content_hash,
                    committed.meta.updated_at.to_rfc3339(),
                    client_id.to_string(),
                ],
            )?;

            // Keep active draft in sync if present
            let existing_draft: Option<String> = tx
                .query_row(
                    "SELECT draft_payload_json FROM entity_drafts
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![request_id.to_string()],
                    |r| r.get(0),
                )
                .optional()?;

            if let Some(draft_json) = existing_draft {
                let mut draft_req: Request = serde_json::from_str(&draft_json)?;
                draft_req.name = new_name;
                draft_req.meta.revision = committed.meta.revision;
                tx.execute(
                    "UPDATE entity_drafts SET draft_payload_json = ?2, updated_at = ?3
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![
                        request_id.to_string(),
                        serde_json::to_string(&draft_req)?,
                        Utc::now().to_rfc3339(),
                    ],
                )?;
            }

            tx.commit()?;
            Ok(committed)
        })?;

        self.checkpoint_passive()?;
        Ok(updated)
    }

    /// Duplicates a Request with a fresh UUIDv7 inside the same collection.
    pub fn duplicate_request(
        &self,
        request_id: RequestId,
        new_name: impl Into<String>,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        let doc = self.get_request_document(request_id)?;
        let target_collection_id = doc.request.collection_id;
        self.save_request_as(doc.request, target_collection_id, new_name, client_id)
    }

    /// Moves a Request to `target_collection_id` (within the same or another project) while
    /// strictly preserving its permanent UUIDv7. Also updates any active draft.
    pub fn move_request(
        &self,
        request_id: RequestId,
        target_collection_id: CollectionId,
        client_id: ClientId,
    ) -> Result<Request, StorageError> {
        let moved = self.with_conn(|conn| {
            let target_project_id_str: String = conn
                .query_row(
                    "SELECT project_id FROM collections WHERE id = ?1 AND deleted = 0",
                    params![target_collection_id.to_string()],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "collection",
                    id: target_collection_id.to_string(),
                })?;

            let target_project_id: ProjectId = target_project_id_str.parse()?;
            let (mut req, _, _, _) = load_committed_request_with_names(conn, request_id)?;
            req.collection_id = target_collection_id;
            req.project_id = target_project_id;
            req.sort_order = 0;
            req.meta.revision += 1;
            req.meta.updated_at = Utc::now();
            req.meta.updated_by = client_id;
            let content_hash = hash_request(&req)?;

            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE requests
                 SET collection_id = ?2, project_id = ?3, sort_order = 0,
                     revision = ?4, content_hash = ?5, updated_at = ?6, updated_by = ?7
                 WHERE id = ?1",
                params![
                    request_id.to_string(),
                    target_collection_id.to_string(),
                    target_project_id.to_string(),
                    req.meta.revision as i64,
                    content_hash,
                    req.meta.updated_at.to_rfc3339(),
                    client_id.to_string(),
                ],
            )?;

            let existing_draft: Option<String> = tx
                .query_row(
                    "SELECT draft_payload_json FROM entity_drafts
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![request_id.to_string()],
                    |r| r.get(0),
                )
                .optional()?;

            if let Some(draft_json) = existing_draft {
                let mut draft_req: Request = serde_json::from_str(&draft_json)?;
                draft_req.collection_id = target_collection_id;
                draft_req.project_id = target_project_id;
                tx.execute(
                    "UPDATE entity_drafts SET draft_payload_json = ?2, updated_at = ?3
                     WHERE entity_type = 'request' AND entity_id = ?1",
                    params![
                        request_id.to_string(),
                        serde_json::to_string(&draft_req)?,
                        Utc::now().to_rfc3339(),
                    ],
                )?;
            }

            tx.commit()?;
            Ok(req)
        })?;

        self.checkpoint_passive()?;
        Ok(moved)
    }

    /// Persists custom drag-and-drop ordering of requests within a collection.
    pub fn reorder_requests(
        &self,
        collection_id: CollectionId,
        ordered_ids: &[RequestId],
        client_id: ClientId,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            let now = Utc::now().to_rfc3339();
            for (idx, req_id) in ordered_ids.iter().enumerate() {
                tx.execute(
                    "UPDATE requests
                     SET sort_order = ?3, updated_at = ?4, updated_by = ?5
                     WHERE id = ?1 AND collection_id = ?2 AND deleted = 0",
                    params![
                        req_id.to_string(),
                        collection_id.to_string(),
                        (idx as i64) + 1,
                        now,
                        client_id.to_string(),
                    ],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Steps one edit backward in a Request's persisted undo history.
    pub fn undo_request_draft(&self, request_id: RequestId) -> Result<RequestDocument, StorageError> {
        self.step_request_draft(request_id, -1)
    }

    /// Steps one edit forward in a Request's persisted redo history.
    pub fn redo_request_draft(&self, request_id: RequestId) -> Result<RequestDocument, StorageError> {
        self.step_request_draft(request_id, 1)
    }

    fn step_request_draft(
        &self,
        request_id: RequestId,
        delta: i64,
    ) -> Result<RequestDocument, StorageError> {
        self.with_conn(|conn| {
            let (committed, _, _, committed_hash) =
                load_committed_request_with_names(conn, request_id)?;
            let tx = conn.transaction()?;
            if let Some((stepped, is_baseline)) =
                crate::history::step_request_history(&tx, &request_id.to_string(), delta)?
            {
                let stepped_hash = hash_request(&stepped)?;
                if is_baseline || stepped_hash == committed_hash {
                    tx.execute(
                        "DELETE FROM entity_drafts WHERE entity_type = 'request' AND entity_id = ?1",
                        params![request_id.to_string()],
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
                            request_id.to_string(),
                            serde_json::to_string(&stepped)?,
                            committed.meta.revision as i64,
                            Utc::now().to_rfc3339(),
                        ],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })?;

        self.get_request_document(request_id)
    }

    /// Lists all currently uncommitted drafts across the database (used by close confirmation dialogs).
    pub fn list_uncommitted_drafts(&self) -> Result<Vec<UncommittedDraftSummary>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT d.entity_id, r.name, r.project_id, p.name, d.updated_at
                 FROM entity_drafts d
                 JOIN requests r ON r.id = d.entity_id AND r.deleted = 0
                 JOIN projects p ON p.id = r.project_id AND p.deleted = 0
                 WHERE d.entity_type = 'request'
                 ORDER BY d.updated_at DESC",
            )?;

            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;

            let mut out = Vec::new();
            for row in rows {
                let (entity_id, name, project_id, project_name, updated_at) = row?;
                out.push(UncommittedDraftSummary {
                    entity_type: EntityKind::Request,
                    entity_id: entity_id.parse()?,
                    name,
                    project_id: project_id.parse()?,
                    project_name,
                    updated_at: DateTime::parse_from_rfc3339(&updated_at)?.with_timezone(&Utc),
                });
            }
            Ok(out)
        })
    }

    /// Commits all pending request drafts in one sweep (used by "Save All & Quit").
    pub fn commit_all_drafts(&self, client_id: ClientId) -> Result<usize, StorageError> {
        let draft_ids: Vec<RequestId> = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT entity_id FROM entity_drafts WHERE entity_type = 'request'",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?.parse()?);
            }
            Ok(ids)
        })?;

        let mut count = 0usize;
        for req_id in draft_ids {
            let doc = self.get_request_document(req_id)?;
            if doc.has_draft {
                self.commit_request(doc.request, client_id)?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Discards all pending uncommitted drafts (used when user explicitly chooses "Discard All").
    pub fn discard_all_drafts(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM entity_drafts", [])?;
            tx.execute("DELETE FROM edit_history", [])?;
            tx.execute("DELETE FROM edit_history_cursors", [])?;
            tx.commit()?;
            Ok(())
        })
    }
}

fn load_project(conn: &Connection, project_id: ProjectId) -> Result<Project, StorageError> {
    let row = conn
        .query_row(
            "SELECT id, name, description, variables_json, settings_json,
                    revision, created_at, updated_at, updated_by, deleted
             FROM projects
             WHERE id = ?1 AND deleted = 0",
            params![project_id.to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()?;

    let Some((
        id,
        name,
        description,
        variables_json,
        settings_json,
        revision,
        created_at,
        updated_at,
        updated_by,
        deleted,
    )) = row
    else {
        return Err(StorageError::NotFound {
            entity_type: "project",
            id: project_id.to_string(),
        });
    };

    Ok(Project {
        id: id.parse()?,
        name,
        description,
        variables: serde_json::from_str(&variables_json)?,
        settings: serde_json::from_str(&settings_json)?,
        meta: EntityMeta {
            revision: revision as u64,
            created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
            updated_at: DateTime::parse_from_rfc3339(&updated_at)?.with_timezone(&Utc),
            updated_by: updated_by.parse()?,
            deleted: deleted != 0,
        },
    })
}

fn load_collection(
    conn: &Connection,
    collection_id: CollectionId,
) -> Result<Collection, StorageError> {
    let row = conn
        .query_row(
            "SELECT id, project_id, name, description, sort_order, variables_json, settings_json,
                    revision, created_at, updated_at, updated_by, deleted
             FROM collections
             WHERE id = ?1 AND deleted = 0",
            params![collection_id.to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)?,
                ))
            },
        )
        .optional()?;

    let Some((
        id,
        project_id,
        name,
        description,
        sort_order,
        variables_json,
        settings_json,
        revision,
        created_at,
        updated_at,
        updated_by,
        deleted,
    )) = row
    else {
        return Err(StorageError::NotFound {
            entity_type: "collection",
            id: collection_id.to_string(),
        });
    };

    Ok(Collection {
        id: id.parse()?,
        project_id: project_id.parse()?,
        name,
        description,
        sort_order,
        variables: serde_json::from_str(&variables_json)?,
        settings: serde_json::from_str(&settings_json)?,
        meta: EntityMeta {
            revision: revision as u64,
            created_at: DateTime::parse_from_rfc3339(&created_at)?.with_timezone(&Utc),
            updated_at: DateTime::parse_from_rfc3339(&updated_at)?.with_timezone(&Utc),
            updated_by: updated_by.parse()?,
            deleted: deleted != 0,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use apio_domain::{EntitySaveState, HttpMethod, KeyboardShortcuts, Variable};
    use tempfile::tempdir;

    #[test]
    fn rename_move_duplicate_and_reorder_preserve_uuid_invariants() {
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("phase2.db")).unwrap();
        let cid = db.ensure_client_id().unwrap();

        let p1 = db.create_project("Alpha", "", cid).unwrap();
        let c1 = db.create_collection(p1.id, "Users", "", cid).unwrap();
        let c2 = db.create_collection(p1.id, "Orders", "", cid).unwrap();
        let r1 = db
            .create_request(c1.id, "List Users", HttpMethod::Get, "/users", cid)
            .unwrap();
        let r2 = db
            .create_request(c1.id, "Create User", HttpMethod::Post, "/users", cid)
            .unwrap();

        // Rename preserves permanent UUIDv7
        let renamed = db.rename_request(r1.id, "Fetch All Users", cid).unwrap();
        assert_eq!(renamed.id, r1.id);
        assert_eq!(renamed.meta.revision, 2);

        // Move to another collection preserves permanent UUIDv7
        let moved = db.move_request(r1.id, c2.id, cid).unwrap();
        assert_eq!(moved.id, r1.id);
        assert_eq!(moved.collection_id, c2.id);

        // Duplicate generates brand-new UUIDv7
        let dup = db.duplicate_request(r2.id, "Create User Copy", cid).unwrap();
        assert_ne!(dup.id, r2.id);
        assert_eq!(dup.collection_id, c1.id);

        // Reorder requests inside c1
        db.reorder_requests(c1.id, &[r2.id, dup.id], cid).unwrap();
        let tree = db.get_tree_overview().unwrap();
        let col1 = tree.projects[0]
            .collections
            .iter()
            .find(|c| c.id == c1.id)
            .unwrap();
        assert_eq!(col1.requests[0].id, r2.id);
        assert_eq!(col1.requests[1].id, dup.id);

        // Project & collection variable updates
        let mut proj_full = db.get_project(p1.id).unwrap();
        proj_full
            .variables
            .push(Variable::new_plain("base_url", "https://api.test"));
        let saved_proj = db.update_project(proj_full, cid).unwrap();
        assert_eq!(saved_proj.meta.revision, 2);
        assert_eq!(saved_proj.variables.len(), 1);

        // Deep-duplicate project creates fresh UUIDv7s for every child
        let p_copy = db.duplicate_project(p1.id, "Alpha Clone", cid).unwrap();
        assert_ne!(p_copy.id, p1.id);
        let tree2 = db.get_tree_overview().unwrap();
        assert_eq!(tree2.projects.len(), 2);
    }

    #[test]
    fn undo_redo_and_uncommitted_drafts_lifecycle() {
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("undo.db")).unwrap();
        let cid = db.ensure_client_id().unwrap();

        let p = db.create_project("UndoProj", "", cid).unwrap();
        let c = db.create_collection(p.id, "Col", "", cid).unwrap();
        let req = db
            .create_request(c.id, "Ping", HttpMethod::Get, "https://v0", cid)
            .unwrap();

        let mut step1 = req.clone();
        step1.url = "https://v1".to_string();
        let ur1 = db.save_request_draft(&step1).unwrap();
        assert!(ur1.can_undo);
        assert!(!ur1.can_redo);

        let mut step2 = step1.clone();
        step2.url = "https://v2".to_string();
        db.save_request_draft(&step2).unwrap();

        assert_eq!(db.list_uncommitted_drafts().unwrap().len(), 1);

        // Undo -> v1
        let d1 = db.undo_request_draft(req.id).unwrap();
        assert_eq!(d1.request.url, "https://v1");
        assert!(d1.has_draft);
        assert!(d1.can_undo);
        assert!(d1.can_redo);

        // Undo -> v0 (clean baseline!)
        let d0 = db.undo_request_draft(req.id).unwrap();
        assert_eq!(d0.request.url, "https://v0");
        assert!(!d0.has_draft);
        assert_eq!(d0.save_state, EntitySaveState::Clean);
        assert!(!d0.can_undo);
        assert!(d0.can_redo);

        // Redo -> v1
        let r1 = db.redo_request_draft(req.id).unwrap();
        assert_eq!(r1.request.url, "https://v1");
        assert!(r1.has_draft);

        // Commit all drafts clears drafts & history
        let committed_count = db.commit_all_drafts(cid).unwrap();
        assert_eq!(committed_count, 1);
        assert!(db.list_uncommitted_drafts().unwrap().is_empty());

        // Shortcuts round-trip
        let sc = KeyboardShortcuts {
            send_request: "Ctrl+Shift+Enter".to_string(),
            ..Default::default()
        };
        db.save_shortcuts(&sc).unwrap();
        assert_eq!(db.get_shortcuts().unwrap().send_request, "Ctrl+Shift+Enter");
    }
}
