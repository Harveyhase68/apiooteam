use crate::error::RepoFormatError;
use crate::schema::{
    AssetRef, CollectionFile, ExportMultipartValue, ExportRequestBody, FORMAT_VERSION,
    ProjectFile, RequestFile, ResponseFile, TombstoneFile,
};
use apio_domain::{
    BlobId, CollectionId, EntityKind, EntityMeta, MultipartPart, MultipartValue, ProjectId,
    Request, RequestBody, RequestId, ResponseId, ResponseRecord, SecretScope, Tombstone,
};
use apio_storage_sqlite::{ExistingEntityCheck, SqliteDatabase};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportScope {
    Repository,
    Project,
    Collection,
    Request,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionStrategy {
    /// Leave existing local entity untouched.
    Skip,
    /// Allocate brand-new UUIDv7 identifiers and remap all internal references cleanly.
    ImportAsCopy,
    /// Explicitly update the existing local entity with the imported version.
    Overwrite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportCollision {
    DuplicateActive {
        entity_type: EntityKind,
        entity_id: Uuid,
        incoming_name: String,
        existing_name: String,
        incoming_revision: u64,
        existing_revision: u64,
    },
    DeletedTombstone {
        entity_type: EntityKind,
        entity_id: Uuid,
        incoming_name: String,
        deleted_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreflightReport {
    pub scope: ImportScope,
    pub format_version: u32,
    pub projects_count: usize,
    pub collections_count: usize,
    pub requests_count: usize,
    pub responses_count: usize,
    pub tombstones_count: usize,
    pub collisions: Vec<ImportCollision>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ImportOptions {
    pub collision_strategy: CollisionStrategy,
    /// Required when importing a standalone Collection package.
    pub target_project_id: Option<ProjectId>,
    /// Required when importing a standalone Request package.
    pub target_collection_id: Option<CollectionId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSummary {
    pub scope: ImportScope,
    pub projects_imported: usize,
    pub collections_imported: usize,
    pub requests_imported: usize,
    pub responses_imported: usize,
    pub tombstones_imported: usize,
    pub skipped_count: usize,
    pub remapped_uuids: usize,
}

struct LoadedProjectBundle {
    base_dir: PathBuf,
    project: ProjectFile,
    collections: Vec<CollectionFile>,
    requests: Vec<RequestFile>,
    responses: Vec<ResponseFile>,
    tombstones: Vec<TombstoneFile>,
}

#[allow(clippy::large_enum_variant)]
enum LoadedSource {
    Repository(Vec<LoadedProjectBundle>),
    Project(LoadedProjectBundle),
    Collection {
        base_dir: PathBuf,
        collection: CollectionFile,
        requests: Vec<RequestFile>,
        responses: Vec<ResponseFile>,
    },
    Request {
        base_dir: PathBuf,
        request: RequestFile,
        responses: Vec<ResponseFile>,
    },
}

/// Read-only preflight scan: parses incoming versioned JSON files and checks every UUIDv7 against
/// local SQLite active entities and tombstones BEFORE modifying a single row.
pub fn inspect_import_source(
    db: &SqliteDatabase,
    source_path: impl AsRef<Path>,
) -> Result<ImportPreflightReport, RepoFormatError> {
    let loaded = load_source(source_path.as_ref())?;
    let mut collisions = Vec::new();
    let mut warnings = Vec::new();

    let (scope, p_cnt, c_cnt, r_cnt, resp_cnt, t_cnt) = match &loaded {
        LoadedSource::Repository(bundles) => {
            let mut p = 0;
            let mut c = 0;
            let mut r = 0;
            let mut resp = 0;
            let mut t = 0;
            for b in bundles {
                p += 1;
                c += b.collections.len();
                r += b.requests.len();
                resp += b.responses.len();
                t += b.tombstones.len();
                collect_project_collisions(db, b, &mut collisions)?;
            }
            (ImportScope::Repository, p, c, r, resp, t)
        }
        LoadedSource::Project(b) => {
            collect_project_collisions(db, b, &mut collisions)?;
            (
                ImportScope::Project,
                1,
                b.collections.len(),
                b.requests.len(),
                b.responses.len(),
                b.tombstones.len(),
            )
        }
        LoadedSource::Collection {
            collection,
            requests,
            responses,
            ..
        } => {
            check_collision(
                db,
                EntityKind::Collection,
                collection.id.as_uuid(),
                &collection.name,
                collection.revision,
                &mut collisions,
            )?;
            for req in requests {
                check_collision(
                    db,
                    EntityKind::Request,
                    req.id.as_uuid(),
                    &req.name,
                    req.revision,
                    &mut collisions,
                )?;
            }
            (
                ImportScope::Collection,
                0,
                1,
                requests.len(),
                responses.len(),
                0,
            )
        }
        LoadedSource::Request {
            request, responses, ..
        } => {
            check_collision(
                db,
                EntityKind::Request,
                request.id.as_uuid(),
                &request.name,
                request.revision,
                &mut collisions,
            )?;
            (ImportScope::Request, 0, 0, 1, responses.len(), 0)
        }
    };

    if !collisions.is_empty() {
        warnings.push(format!(
            "Detected {} UUID collision(s). Choose Skip, Import as Copy (new UUIDv7s), or Overwrite.",
            collisions.len()
        ));
    }

    Ok(ImportPreflightReport {
        scope,
        format_version: FORMAT_VERSION,
        projects_count: p_cnt,
        collections_count: c_cnt,
        requests_count: r_cnt,
        responses_count: resp_cnt,
        tombstones_count: t_cnt,
        collisions,
        warnings,
    })
}

/// Executes an import from a portable ApiOTeam repository/package into SQLite, verifying BLAKE3
/// hashes on every externalized binary asset and handling UUID collisions safely.
pub fn execute_import(
    db: &SqliteDatabase,
    source_path: impl AsRef<Path>,
    options: &ImportOptions,
) -> Result<ImportSummary, RepoFormatError> {
    let loaded = load_source(source_path.as_ref())?;
    let mut summary = ImportSummary {
        scope: match loaded {
            LoadedSource::Repository(_) => ImportScope::Repository,
            LoadedSource::Project(_) => ImportScope::Project,
            LoadedSource::Collection { .. } => ImportScope::Collection,
            LoadedSource::Request { .. } => ImportScope::Request,
        },
        projects_imported: 0,
        collections_imported: 0,
        requests_imported: 0,
        responses_imported: 0,
        tombstones_imported: 0,
        skipped_count: 0,
        remapped_uuids: 0,
    };

    match loaded {
        LoadedSource::Repository(bundles) => {
            for b in bundles {
                import_project_bundle(db, b, options.collision_strategy, &mut summary)?;
            }
        }
        LoadedSource::Project(bundle) => {
            import_project_bundle(db, bundle, options.collision_strategy, &mut summary)?;
        }
        LoadedSource::Collection {
            base_dir,
            collection,
            requests,
            responses,
        } => {
            let target_pid = options.target_project_id.ok_or_else(|| {
                RepoFormatError::InvalidImportTarget(
                    "Importing a standalone Collection requires a target_project_id.".into(),
                )
            })?;
            // Verify target project exists
            let _ = db.get_project(target_pid)?;

            let mut col_map = HashMap::new();
            let mut req_map = HashMap::new();
            let mut asset_cache = HashMap::new();

            let col_check = db.inspect_existing_uuid(EntityKind::Collection, collection.id.as_uuid())?;
            let final_col_id = match resolve_id(
                col_check,
                options.collision_strategy,
                collection.id.as_uuid(),
                &mut summary,
            ) {
                Some(uuid) => CollectionId::from_uuid(uuid),
                None => return Ok(summary),
            };
            col_map.insert(collection.id, final_col_id);

            let domain_col = collection.into_domain(Some(final_col_id), Some(target_pid));
            db.upsert_imported_collection(&domain_col)?;
            summary.collections_imported += 1;

            for rf in requests {
                let req_check = db.inspect_existing_uuid(EntityKind::Request, rf.id.as_uuid())?;
                let Some(final_req_uuid) =
                    resolve_id(req_check, options.collision_strategy, rf.id.as_uuid(), &mut summary)
                else {
                    continue;
                };
                let final_req_id = RequestId::from_uuid(final_req_uuid);
                req_map.insert(rf.id, final_req_id);

                let domain_req = request_file_to_domain(
                    db,
                    rf,
                    final_req_id,
                    target_pid,
                    final_col_id,
                    &base_dir,
                    &mut asset_cache,
                )?;
                db.upsert_imported_request(&domain_req)?;
                summary.requests_imported += 1;
            }

            import_responses(
                db,
                responses,
                target_pid,
                &req_map,
                options.collision_strategy,
                &base_dir,
                &mut asset_cache,
                &mut summary,
            )?;
        }
        LoadedSource::Request {
            base_dir,
            request,
            responses,
        } => {
            let target_cid = options.target_collection_id.ok_or_else(|| {
                RepoFormatError::InvalidImportTarget(
                    "Importing a standalone Request requires a target_collection_id.".into(),
                )
            })?;
            let target_col = db.get_collection(target_cid)?;
            let mut req_map = HashMap::new();
            let mut asset_cache = HashMap::new();

            let req_check = db.inspect_existing_uuid(EntityKind::Request, request.id.as_uuid())?;
            let Some(final_req_uuid) = resolve_id(
                req_check,
                options.collision_strategy,
                request.id.as_uuid(),
                &mut summary,
            ) else {
                return Ok(summary);
            };
            let final_req_id = RequestId::from_uuid(final_req_uuid);
            req_map.insert(request.id, final_req_id);

            let domain_req = request_file_to_domain(
                db,
                request,
                final_req_id,
                target_col.project_id,
                target_cid,
                &base_dir,
                &mut asset_cache,
            )?;
            db.upsert_imported_request(&domain_req)?;
            summary.requests_imported += 1;

            import_responses(
                db,
                responses,
                target_col.project_id,
                &req_map,
                options.collision_strategy,
                &base_dir,
                &mut asset_cache,
                &mut summary,
            )?;
        }
    }

    db.checkpoint_passive()?;
    Ok(summary)
}

fn import_project_bundle(
    db: &SqliteDatabase,
    bundle: LoadedProjectBundle,
    strategy: CollisionStrategy,
    summary: &mut ImportSummary,
) -> Result<(), RepoFormatError> {
    let proj_check = db.inspect_existing_uuid(EntityKind::Project, bundle.project.id.as_uuid())?;
    let is_copy_all = strategy == CollisionStrategy::ImportAsCopy
        && !matches!(proj_check, ExistingEntityCheck::NotFound);

    let final_proj_id = match resolve_id(
        proj_check,
        strategy,
        bundle.project.id.as_uuid(),
        summary,
    ) {
        Some(uuid) => ProjectId::from_uuid(uuid),
        None => return Ok(()),
    };

    let mut domain_proj = bundle.project.into_domain(Some(final_proj_id));
    if is_copy_all {
        domain_proj.name = format!("{} (Imported Copy)", domain_proj.name);
    }
    db.upsert_imported_project(&domain_proj)?;
    summary.projects_imported += 1;

    let mut col_map: HashMap<CollectionId, CollectionId> = HashMap::new();
    let mut req_map: HashMap<RequestId, RequestId> = HashMap::new();
    let mut asset_cache: HashMap<String, BlobId> = HashMap::new();

    for cf in bundle.collections {
        let orig_col_id = cf.id;
        let final_col_id = if is_copy_all {
            summary.remapped_uuids += 1;
            CollectionId::new_v7()
        } else {
            let check = db.inspect_existing_uuid(EntityKind::Collection, cf.id.as_uuid())?;
            match resolve_id(check, strategy, cf.id.as_uuid(), summary) {
                Some(uuid) => CollectionId::from_uuid(uuid),
                None => continue,
            }
        };
        col_map.insert(orig_col_id, final_col_id);

        let domain_col = cf.into_domain(Some(final_col_id), Some(final_proj_id));
        db.upsert_imported_collection(&domain_col)?;
        summary.collections_imported += 1;
    }

    for rf in bundle.requests {
        let orig_req_id = rf.id;
        let Some(&mapped_col_id) = col_map.get(&rf.collection_id) else {
            summary.skipped_count += 1;
            continue;
        };

        let final_req_id = if is_copy_all {
            summary.remapped_uuids += 1;
            RequestId::new_v7()
        } else {
            let check = db.inspect_existing_uuid(EntityKind::Request, rf.id.as_uuid())?;
            match resolve_id(check, strategy, rf.id.as_uuid(), summary) {
                Some(uuid) => RequestId::from_uuid(uuid),
                None => continue,
            }
        };
        req_map.insert(orig_req_id, final_req_id);

        let domain_req = request_file_to_domain(
            db,
            rf,
            final_req_id,
            final_proj_id,
            mapped_col_id,
            &bundle.base_dir,
            &mut asset_cache,
        )?;
        db.upsert_imported_request(&domain_req)?;
        summary.requests_imported += 1;
    }

    import_responses(
        db,
        bundle.responses,
        final_proj_id,
        &req_map,
        if is_copy_all {
            CollisionStrategy::ImportAsCopy
        } else {
            strategy
        },
        &bundle.base_dir,
        &mut asset_cache,
        summary,
    )?;

    if !is_copy_all {
        for tf in bundle.tombstones {
            let tomb = Tombstone {
                entity_id: tf.entity_id,
                entity_type: tf.entity_type,
                project_id: Some(final_proj_id),
                deleted_at: tf.deleted_at,
                deleted_by: tf.deleted_by,
                deleted_revision: tf.deleted_revision,
            };
            db.upsert_tombstone(&tomb, true)?;
            summary.tombstones_imported += 1;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_responses(
    db: &SqliteDatabase,
    responses: Vec<ResponseFile>,
    target_project_id: ProjectId,
    req_map: &HashMap<RequestId, RequestId>,
    strategy: CollisionStrategy,
    base_dir: &Path,
    asset_cache: &mut HashMap<String, BlobId>,
    summary: &mut ImportSummary,
) -> Result<(), RepoFormatError> {
    for rf in responses {
        let Some(&mapped_req_id) = req_map.get(&rf.request_id) else {
            continue;
        };
        let check = db.inspect_existing_uuid(EntityKind::Response, rf.id.as_uuid())?;
        let Some(final_uuid) = resolve_id(check, strategy, rf.id.as_uuid(), summary) else {
            continue;
        };

        let body_blob_id = match &rf.body_asset {
            Some(asset) => Some(import_asset_to_blob(db, base_dir, asset, asset_cache)?),
            None => None,
        };

        let record = ResponseRecord {
            id: ResponseId::from_uuid(final_uuid),
            request_id: mapped_req_id,
            project_id: target_project_id,
            status_code: rf.status_code,
            status_text: rf.status_text,
            http_version: rf.http_version,
            headers: rf.headers,
            raw_headers: rf.raw_headers,
            content_type: rf.content_type,
            body_size: rf.body_size,
            body_hash: rf.body_hash,
            body_blob_id,
            timing: rf.timing,
            received_at: rf.received_at,
            is_saved_example: rf.is_saved_example,
            example_name: rf.example_name,
            sync_enabled: rf.sync_enabled,
            meta: EntityMeta {
                revision: rf.revision,
                created_at: rf.received_at,
                updated_at: rf.updated_at,
                updated_by: rf.updated_by,
                deleted: false,
            },
        };
        // Avoid PK error on Overwrite by removing old row first if needed
        let _ = db.delete_response(record.id, record.meta.updated_by);
        db.insert_response(&record, &serde_json::json!({ "imported_from_repo": true }))?;
        summary.responses_imported += 1;
    }
    Ok(())
}

fn resolve_id(
    check: ExistingEntityCheck,
    strategy: CollisionStrategy,
    incoming_id: Uuid,
    summary: &mut ImportSummary,
) -> Option<Uuid> {
    match check {
        ExistingEntityCheck::NotFound => Some(incoming_id),
        ExistingEntityCheck::Active { .. } => match strategy {
            CollisionStrategy::Skip => {
                summary.skipped_count += 1;
                None
            }
            CollisionStrategy::ImportAsCopy => {
                summary.remapped_uuids += 1;
                Some(Uuid::now_v7())
            }
            CollisionStrategy::Overwrite => Some(incoming_id),
        },
        ExistingEntityCheck::Tombstoned { .. } => match strategy {
            // Never silently resurrect a tombstoned UUID!
            CollisionStrategy::Skip | CollisionStrategy::Overwrite => {
                summary.skipped_count += 1;
                None
            }
            CollisionStrategy::ImportAsCopy => {
                summary.remapped_uuids += 1;
                Some(Uuid::now_v7())
            }
        },
    }
}

fn request_file_to_domain(
    db: &SqliteDatabase,
    rf: RequestFile,
    final_req_id: RequestId,
    final_proj_id: ProjectId,
    final_col_id: CollectionId,
    base_dir: &Path,
    asset_cache: &mut HashMap<String, BlobId>,
) -> Result<Request, RepoFormatError> {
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
        ExportRequestBody::Binary {
            content_type,
            asset,
        } => {
            let blob_id = import_asset_to_blob(db, base_dir, &asset, asset_cache)?;
            RequestBody::Binary {
                blob_id,
                filename: asset.filename,
                content_type,
                byte_length: asset.byte_length,
                blake3_hash: asset.blake3,
            }
        }
        ExportRequestBody::MultipartFormData { parts } => {
            let mut out = Vec::with_capacity(parts.len());
            for p in parts {
                let value = match p.value {
                    ExportMultipartValue::Text { value } => MultipartValue::Text { value },
                    ExportMultipartValue::Binary { asset } => {
                        let blob_id = import_asset_to_blob(db, base_dir, &asset, asset_cache)?;
                        MultipartValue::Binary {
                            blob_id,
                            filename: asset.filename.unwrap_or_else(|| "file.bin".into()),
                            byte_length: asset.byte_length,
                            blake3_hash: asset.blake3,
                        }
                    }
                };
                out.push(MultipartPart {
                    id: p.id,
                    name: p.name,
                    enabled: p.enabled,
                    content_type: p.content_type,
                    value,
                });
            }
            RequestBody::MultipartFormData { parts: out }
        }
    };

    let req_id_str = final_req_id.to_string();
    Ok(Request {
        id: final_req_id,
        collection_id: final_col_id,
        project_id: final_proj_id,
        name: rf.name,
        description: rf.description,
        sort_order: rf.sort_order,
        method: rf.method,
        url: rf.url,
        query_params: rf.query_params,
        headers: rf.headers,
        auth: rf.auth.into_domain(SecretScope::RequestAuth, &req_id_str),
        body,
        settings: rf.settings.into(),
        meta: EntityMeta {
            revision: rf.revision,
            created_at: rf.created_at,
            updated_at: rf.updated_at,
            updated_by: rf.updated_by,
            deleted: rf.deleted,
        },
    })
}

fn import_asset_to_blob(
    db: &SqliteDatabase,
    base_dir: &Path,
    asset: &AssetRef,
    cache: &mut HashMap<String, BlobId>,
) -> Result<BlobId, RepoFormatError> {
    if let Some(&cached) = cache.get(&asset.blake3) {
        return Ok(cached);
    }

    let full_path = base_dir.join(&asset.path);
    if !full_path.exists() {
        return Err(RepoFormatError::MissingAsset(
            full_path.to_string_lossy().to_string(),
        ));
    }

    let stored = fs::read(&full_path)?;
    let raw_bytes = if asset.compression == "zstd" {
        zstd::bulk::decompress(&stored, asset.byte_length as usize)
            .map_err(|e| RepoFormatError::Compression(e.to_string()))?
    } else {
        stored
    };

    let actual_b3 = blake3::hash(&raw_bytes).to_hex().to_string();
    if actual_b3 != asset.blake3 {
        return Err(RepoFormatError::AssetHashMismatch {
            path: asset.path.clone(),
            expected: asset.blake3.clone(),
            actual: actual_b3,
        });
    }

    let meta = db.write_blob(
        Cursor::new(&raw_bytes),
        asset.mime_type.as_deref(),
        asset.filename.as_deref(),
    )?;
    cache.insert(asset.blake3.clone(), meta.id);
    Ok(meta.id)
}

fn collect_project_collisions(
    db: &SqliteDatabase,
    bundle: &LoadedProjectBundle,
    out: &mut Vec<ImportCollision>,
) -> Result<(), RepoFormatError> {
    check_collision(
        db,
        EntityKind::Project,
        bundle.project.id.as_uuid(),
        &bundle.project.name,
        bundle.project.revision,
        out,
    )?;
    for col in &bundle.collections {
        check_collision(
            db,
            EntityKind::Collection,
            col.id.as_uuid(),
            &col.name,
            col.revision,
            out,
        )?;
    }
    for req in &bundle.requests {
        check_collision(
            db,
            EntityKind::Request,
            req.id.as_uuid(),
            &req.name,
            req.revision,
            out,
        )?;
    }
    Ok(())
}

fn check_collision(
    db: &SqliteDatabase,
    entity_type: EntityKind,
    entity_id: Uuid,
    incoming_name: &str,
    incoming_revision: u64,
    out: &mut Vec<ImportCollision>,
) -> Result<(), RepoFormatError> {
    match db.inspect_existing_uuid(entity_type, entity_id)? {
        ExistingEntityCheck::NotFound => {}
        ExistingEntityCheck::Active { name, revision } => {
            out.push(ImportCollision::DuplicateActive {
                entity_type,
                entity_id,
                incoming_name: incoming_name.to_string(),
                existing_name: name,
                incoming_revision,
                existing_revision: revision,
            });
        }
        ExistingEntityCheck::Tombstoned { deleted_at } => {
            out.push(ImportCollision::DeletedTombstone {
                entity_type,
                entity_id,
                incoming_name: incoming_name.to_string(),
                deleted_at,
            });
        }
    }
    Ok(())
}

fn load_source(path: &Path) -> Result<LoadedSource, RepoFormatError> {
    if !path.exists() {
        return Err(RepoFormatError::UnrecognizedSource(
            path.to_string_lossy().to_string(),
        ));
    }

    if path.is_file() {
        let base_dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let raw = fs::read_to_string(path)?;
        let val: serde_json::Value = serde_json::from_str(&raw)?;
        validate_format_version(&val)?;
        match val.get("entity_type").and_then(|v| v.as_str()) {
            Some("request") => {
                let request: RequestFile = serde_json::from_value(val)?;
                return Ok(LoadedSource::Request {
                    base_dir,
                    request,
                    responses: Vec::new(),
                });
            }
            Some("collection") => {
                let collection: CollectionFile = serde_json::from_value(val)?;
                return Ok(LoadedSource::Collection {
                    base_dir,
                    collection,
                    requests: Vec::new(),
                    responses: Vec::new(),
                });
            }
            _ => {
                return Err(RepoFormatError::UnrecognizedSource(
                    path.to_string_lossy().to_string(),
                ));
            }
        }
    }

    // 1. Repository root (`repository.json` + `projects/*/project.json`)
    if path.join("repository.json").exists() {
        let raw = fs::read_to_string(path.join("repository.json"))?;
        let val: serde_json::Value = serde_json::from_str(&raw)?;
        validate_format_version(&val)?;
        let projects_root = path.join("projects");
        let mut bundles = Vec::new();
        if projects_root.is_dir() {
            for entry in fs::read_dir(&projects_root)? {
                let pdir = entry?.path();
                if pdir.is_dir() && pdir.join("project.json").exists() {
                    bundles.push(load_project_bundle(&pdir)?);
                }
            }
        }
        return Ok(LoadedSource::Repository(bundles));
    }

    // 2. Single Project folder (`project.json`)
    if path.join("project.json").exists() {
        return Ok(LoadedSource::Project(load_project_bundle(path)?));
    }

    // 3. Standalone Collection folder (`collection.json`)
    if path.join("collection.json").exists() {
        let collection: CollectionFile = read_versioned_json(&path.join("collection.json"))?;
        let requests = read_json_dir(&path.join("requests"))?;
        let responses = read_json_dir(&path.join("responses"))?;
        return Ok(LoadedSource::Collection {
            base_dir: path.to_path_buf(),
            collection,
            requests,
            responses,
        });
    }

    // 4. Standalone Request folder (`request.json`)
    if path.join("request.json").exists() {
        let request: RequestFile = read_versioned_json(&path.join("request.json"))?;
        let responses = read_json_dir(&path.join("responses"))?;
        return Ok(LoadedSource::Request {
            base_dir: path.to_path_buf(),
            request,
            responses,
        });
    }

    Err(RepoFormatError::UnrecognizedSource(
        path.to_string_lossy().to_string(),
    ))
}

fn load_project_bundle(project_dir: &Path) -> Result<LoadedProjectBundle, RepoFormatError> {
    let project: ProjectFile = read_versioned_json(&project_dir.join("project.json"))?;
    let collections: Vec<CollectionFile> = read_json_dir(&project_dir.join("collections"))?;
    let requests: Vec<RequestFile> = read_json_dir(&project_dir.join("requests"))?;
    let responses: Vec<ResponseFile> = read_json_dir(&project_dir.join("responses"))?;
    let tombstones: Vec<TombstoneFile> = read_json_dir(&project_dir.join("tombstones"))?;

    Ok(LoadedProjectBundle {
        base_dir: project_dir.to_path_buf(),
        project,
        collections,
        requests,
        responses,
        tombstones,
    })
}

fn read_versioned_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, RepoFormatError> {
    let raw = fs::read_to_string(path)?;
    let val: serde_json::Value = serde_json::from_str(&raw)?;
    validate_format_version(&val)?;
    Ok(serde_json::from_value(val)?)
}

fn read_json_dir<T: for<'de> Deserialize<'de>>(dir: &Path) -> Result<Vec<T>, RepoFormatError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("json") {
            items.push(read_versioned_json(&p)?);
        }
    }
    Ok(items)
}

fn validate_format_version(val: &serde_json::Value) -> Result<(), RepoFormatError> {
    let found = val
        .get("format_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    if found == 0 || found > FORMAT_VERSION {
        return Err(RepoFormatError::UnsupportedFormatVersion {
            found,
            supported: FORMAT_VERSION,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{
        ExportOptions, export_collection_package, export_project_repository, export_request_package,
    };
    use apio_domain::{AuthConfig, HttpMethod, SecretRef, Variable};
    use apio_storage_sqlite::ResponseExportScope;
    use tempfile::tempdir;

    #[test]
    fn full_project_repo_roundtrip_strips_secrets_externalizes_binary_assets_and_handles_collisions()
    {
        let dir = tempdir().unwrap();
        let db1 = SqliteDatabase::open(dir.path().join("src.db")).unwrap();
        let cid = db1.ensure_client_id().unwrap();

        let mut proj = db1.create_project("Payments Repo", "Main API", cid).unwrap();
        proj.variables
            .push(Variable::new_plain("base_url", "https://api.example.com"));
        proj.variables.push(Variable::new_secret(
            "secret_key",
            SecretRef::new(SecretScope::ProjectVariable, "var:proj:sec"),
        ));
        proj = db1.update_project(proj, cid).unwrap();

        let col = db1
            .create_collection(proj.id, "Uploads", "Binary endpoints", cid)
            .unwrap();
        let mut req = db1
            .create_request(
                col.id,
                "Upload Binary",
                HttpMethod::Post,
                "{{base_url}}/upload",
                cid,
            )
            .unwrap();

        // Attach binary body (stored in SQLite BLOB) + Bearer auth
        let bin_payload: Vec<u8> = (0..12_000).map(|i| (i % 251) as u8).collect();
        let blob = db1
            .write_blob(
                Cursor::new(&bin_payload),
                Some("application/octet-stream"),
                Some("firmware.bin"),
            )
            .unwrap();
        req.body = RequestBody::Binary {
            blob_id: blob.id,
            filename: Some("firmware.bin".into()),
            content_type: "application/octet-stream".into(),
            byte_length: blob.total_size,
            blake3_hash: blob.blake3_hash.clone(),
        };
        req.auth = AuthConfig::Bearer {
            token_ref: SecretRef::new(SecretScope::RequestAuth, "auth:req:bearer_token"),
            prefix: Some("Bearer".into()),
        };
        req = db1.commit_request(req, cid).unwrap();

        // Export complete project repository
        let export_dir = dir.path().join("repo_out");
        let exp = export_project_repository(
            &db1,
            proj.id,
            &export_dir,
            &ExportOptions {
                include_responses: ResponseExportScope::SavedExamplesOnly,
                compress_assets: true,
            },
        )
        .unwrap();

        assert_eq!(exp.projects_exported, 1);
        assert_eq!(exp.collections_exported, 1);
        assert_eq!(exp.requests_exported, 1);
        assert_eq!(exp.assets_exported, 1);
        assert!(export_dir.join("repository.json").exists());

        // Verify JSON files contain NO secret_ref or base64 binary payload
        let req_json = fs::read_to_string(
            export_dir
                .join("projects")
                .join(proj.id.to_string())
                .join("requests")
                .join(format!("{}.json", req.id)),
        )
        .unwrap();
        assert!(req_json.contains("\"format_version\": 1"));
        assert!(req_json.contains("\"secret_placeholder\": true"));
        assert!(!req_json.contains("auth:req:bearer_token"));
        assert!(req_json.contains("assets/"));

        // Import into a brand-new SQLite database
        let db2 = SqliteDatabase::open(dir.path().join("dst.db")).unwrap();
        let preflight = inspect_import_source(&db2, &export_dir).unwrap();
        assert_eq!(preflight.scope, ImportScope::Repository);
        assert!(preflight.collisions.is_empty());

        let imp1 = execute_import(
            &db2,
            &export_dir,
            &ImportOptions {
                collision_strategy: CollisionStrategy::Skip,
                target_project_id: None,
                target_collection_id: None,
            },
        )
        .unwrap();
        assert_eq!(imp1.projects_imported, 1);
        assert_eq!(imp1.requests_imported, 1);

        // Verify binary body round-tripped into db2 SQLite BLOB with identical bytes & BLAKE3
        let imported_req = db2.get_request_document(req.id).unwrap().request;
        let RequestBody::Binary {
            blob_id: imported_blob_id,
            blake3_hash,
            ..
        } = imported_req.body
        else {
            panic!("expected binary body after import");
        };
        assert_eq!(blake3_hash, blob.blake3_hash);
        let (_, imported_bytes) = db2.read_blob_all(imported_blob_id).unwrap();
        assert_eq!(imported_bytes, bin_payload);

        // Second preflight detects exact duplicate UUIDs!
        let preflight2 = inspect_import_source(&db2, &export_dir).unwrap();
        assert_eq!(preflight2.collisions.len(), 3); // project + collection + request

        // ImportAsCopy allocates brand-new UUIDv7s and remaps parent links cleanly
        let imp_copy = execute_import(
            &db2,
            &export_dir,
            &ImportOptions {
                collision_strategy: CollisionStrategy::ImportAsCopy,
                target_project_id: None,
                target_collection_id: None,
            },
        )
        .unwrap();
        assert_eq!(imp_copy.projects_imported, 1);
        assert_eq!(imp_copy.remapped_uuids, 3);
        assert_eq!(db2.get_tree_overview().unwrap().projects.len(), 2);

        // Test standalone Collection & Request export + import
        let col_dir = dir.path().join("col_pkg");
        export_collection_package(&db1, col.id, &col_dir, &ExportOptions::default()).unwrap();
        let req_dir = dir.path().join("req_pkg");
        export_request_package(&db1, req.id, &req_dir, &ExportOptions::default()).unwrap();

        assert_eq!(
            inspect_import_source(&db2, &col_dir).unwrap().scope,
            ImportScope::Collection
        );
        assert_eq!(
            inspect_import_source(&db2, &req_dir).unwrap().scope,
            ImportScope::Request
        );
    }
}
