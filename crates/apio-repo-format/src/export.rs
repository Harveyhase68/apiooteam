use crate::error::RepoFormatError;
use crate::schema::{
    AssetRef, ClientSyncSummary, CollectionFile, ExportAuthConfig, ExportMultipartPart,
    ExportMultipartValue, ExportRequestBody, ExportRequestSettings, FORMAT_VERSION,
    ManifestObjectEntry, ManifestTombstoneEntry, ProjectFile, ProjectManifest,
    ProjectManifestObjects, RepositoryManifest, RepositoryProjectSummary, RequestFile,
    ResponseFile, TombstoneFile,
};
use apio_domain::{
    BlobId, CollectionId, EntityKind, MultipartValue, ProjectId, RepositoryId, Request,
    RequestBody, RequestId, ResponseRecord, compute_content_hash,
};
use apio_storage_sqlite::{ResponseExportScope, SqliteDatabase};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub include_responses: ResponseExportScope,
    pub compress_assets: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_responses: ResponseExportScope::SavedExamplesOnly,
            compress_assets: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportSummary {
    pub target_dir: String,
    pub format_version: u32,
    pub projects_exported: usize,
    pub collections_exported: usize,
    pub requests_exported: usize,
    pub responses_exported: usize,
    pub assets_exported: usize,
    pub tombstones_exported: usize,
}

/// Exports a complete Project into a transparent, versioned ApiOTeam JSON Repository directory:
/// `repository.json`, `projects/<uuid>/manifest.json`, `project.json`, `collections/`, `requests/`,
/// optional `responses/`, content-addressed `assets/`, and `tombstones/`.
pub fn export_project_repository(
    db: &SqliteDatabase,
    project_id: ProjectId,
    target_dir: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<ExportSummary, RepoFormatError> {
    let repo_root = target_dir.as_ref();
    fs::create_dir_all(repo_root)?;

    let client_id = db.ensure_client_id()?;
    let project = db.get_project(project_id)?;
    let collections = db.list_project_collections(project_id)?;
    let requests = db.list_project_requests(project_id)?;
    let responses = db.list_responses_for_export(project_id, None, options.include_responses)?;
    let tombstones = db.list_project_tombstones(project_id)?;

    let project_dir = repo_root.join("projects").join(project.id.to_string());
    let cols_dir = project_dir.join("collections");
    let reqs_dir = project_dir.join("requests");
    let resps_dir = project_dir.join("responses");
    let tombs_dir = project_dir.join("tombstones");
    fs::create_dir_all(&cols_dir)?;
    fs::create_dir_all(&reqs_dir)?;
    fs::create_dir_all(&tombs_dir)?;
    if !responses.is_empty() {
        fs::create_dir_all(&resps_dir)?;
    }

    let mut written_assets: HashSet<String> = HashSet::new();

    // 1. project.json
    let proj_hash = compute_content_hash(&project)?;
    let proj_file = ProjectFile::from_domain(&project, proj_hash.clone());
    write_pretty_json(&project_dir.join("project.json"), &proj_file)?;

    // 2. collections/<uuid>.json
    let mut manifest_cols = BTreeMap::new();
    for col in &collections {
        let col_hash = compute_content_hash(col)?;
        let col_file = CollectionFile::from_domain(col, col_hash.clone());
        write_pretty_json(&cols_dir.join(format!("{}.json", col.id)), &col_file)?;
        manifest_cols.insert(
            col.id.to_string(),
            ManifestObjectEntry {
                revision: col.meta.revision,
                content_hash: col_hash,
            },
        );
    }

    // 3. requests/<uuid>.json + externalized binary request assets
    let mut manifest_reqs = BTreeMap::new();
    for req in &requests {
        let req_hash = compute_content_hash(req)?;
        let req_file = build_request_file(
            db,
            req,
            req_hash.clone(),
            &project_dir,
            options.compress_assets,
            &mut written_assets,
        )?;
        write_pretty_json(&reqs_dir.join(format!("{}.json", req.id)), &req_file)?;
        manifest_reqs.insert(
            req.id.to_string(),
            ManifestObjectEntry {
                revision: req.meta.revision,
                content_hash: req_hash,
            },
        );
    }

    // 4. responses/<uuid>.json + externalized binary response assets
    let mut manifest_resps = BTreeMap::new();
    for resp in &responses {
        let resp_file = build_response_file(
            db,
            resp,
            &project_dir,
            options.compress_assets,
            &mut written_assets,
        )?;
        let resp_hash = compute_content_hash(&resp_file)?;
        write_pretty_json(&resps_dir.join(format!("{}.json", resp.id)), &resp_file)?;
        manifest_resps.insert(
            resp.id.to_string(),
            ManifestObjectEntry {
                revision: resp.meta.revision,
                content_hash: resp_hash,
            },
        );
    }

    // 5. tombstones/<uuid>.json
    let mut manifest_tombstones = BTreeMap::new();
    for tomb in &tombstones {
        let tomb_file = TombstoneFile {
            format_version: FORMAT_VERSION,
            entity_type: tomb.entity_type,
            entity_id: tomb.entity_id,
            project_id: tomb.project_id,
            deleted_at: tomb.deleted_at,
            deleted_by: tomb.deleted_by,
            deleted_revision: tomb.deleted_revision,
        };
        write_pretty_json(
            &tombs_dir.join(format!("{}.json", tomb.entity_id.hyphenated())),
            &tomb_file,
        )?;
        manifest_tombstones.insert(
            tomb.entity_id.hyphenated().to_string(),
            ManifestTombstoneEntry {
                entity_type: tomb.entity_type,
                deleted_revision: tomb.deleted_revision,
                deleted_at: tomb.deleted_at,
            },
        );
    }

    // 6. Per-project manifest.json (increment project_revision if updating an existing export)
    let proj_manifest_path = project_dir.join("manifest.json");
    let prev_proj_rev = if proj_manifest_path.exists() {
        fs::read_to_string(&proj_manifest_path)
            .ok()
            .and_then(|s| serde_json::from_str::<ProjectManifest>(&s).ok())
            .map(|m| m.project_revision)
            .unwrap_or(0)
    } else {
        0
    };
    let next_proj_rev = prev_proj_rev + 1;
    let now = Utc::now();

    let mut proj_clients = BTreeMap::new();
    proj_clients.insert(
        client_id.to_string(),
        ClientSyncSummary {
            label: None,
            last_synced_revision: next_proj_rev,
            last_seen_at: now,
        },
    );

    let proj_manifest = ProjectManifest {
        format_version: FORMAT_VERSION,
        project_id: project.id,
        project_revision: next_proj_rev,
        tombstone_horizon_revision: 0,
        updated_at: now,
        updated_by: client_id,
        objects: ProjectManifestObjects {
            project: ManifestObjectEntry {
                revision: project.meta.revision,
                content_hash: proj_hash,
            },
            collections: manifest_cols,
            requests: manifest_reqs,
            responses: manifest_resps,
        },
        tombstones: manifest_tombstones,
        clients: proj_clients,
    };
    write_pretty_json(&proj_manifest_path, &proj_manifest)?;

    // 7. Root repository.json (merge into existing manifest if present)
    let repo_manifest_path = repo_root.join("repository.json");
    let mut repo_manifest = if repo_manifest_path.exists() {
        let raw = fs::read_to_string(&repo_manifest_path)?;
        serde_json::from_str::<RepositoryManifest>(&raw)?
    } else {
        RepositoryManifest {
            format_version: FORMAT_VERSION,
            repository_id: RepositoryId::new_v7(),
            global_revision: 0,
            tombstone_horizon_revision: 0,
            updated_at: now,
            projects: Vec::new(),
            clients: BTreeMap::new(),
        }
    };

    repo_manifest.global_revision += 1;
    repo_manifest.updated_at = now;
    repo_manifest.projects.retain(|p| p.id != project.id);
    repo_manifest.projects.push(RepositoryProjectSummary {
        id: project.id,
        name: project.name.clone(),
        project_revision: next_proj_rev,
        updated_at: now,
    });
    repo_manifest.clients.insert(
        client_id.to_string(),
        ClientSyncSummary {
            label: None,
            last_synced_revision: repo_manifest.global_revision,
            last_seen_at: now,
        },
    );
    write_pretty_json(&repo_manifest_path, &repo_manifest)?;

    Ok(ExportSummary {
        target_dir: repo_root.to_string_lossy().to_string(),
        format_version: FORMAT_VERSION,
        projects_exported: 1,
        collections_exported: collections.len(),
        requests_exported: requests.len(),
        responses_exported: responses.len(),
        assets_exported: written_assets.len(),
        tombstones_exported: tombstones.len(),
    })
}

/// Exports a single Collection (plus its Requests, externalized binary assets, and optional Responses)
/// into a standalone versioned folder.
pub fn export_collection_package(
    db: &SqliteDatabase,
    collection_id: CollectionId,
    target_dir: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<ExportSummary, RepoFormatError> {
    let dir = target_dir.as_ref();
    let reqs_dir = dir.join("requests");
    let resps_dir = dir.join("responses");
    fs::create_dir_all(&reqs_dir)?;

    let collection = db.get_collection(collection_id)?;
    let requests = db.list_collection_requests(collection_id)?;
    let req_ids: Vec<RequestId> = requests.iter().map(|r| r.id).collect();
    let responses = db.list_responses_for_export(
        collection.project_id,
        Some(&req_ids),
        options.include_responses,
    )?;
    if !responses.is_empty() {
        fs::create_dir_all(&resps_dir)?;
    }

    let col_hash = compute_content_hash(&collection)?;
    let col_file = CollectionFile::from_domain(&collection, col_hash);
    write_pretty_json(&dir.join("collection.json"), &col_file)?;

    let mut written_assets = HashSet::new();
    for req in &requests {
        let req_hash = compute_content_hash(req)?;
        let req_file = build_request_file(
            db,
            req,
            req_hash,
            dir,
            options.compress_assets,
            &mut written_assets,
        )?;
        write_pretty_json(&reqs_dir.join(format!("{}.json", req.id)), &req_file)?;
    }

    for resp in &responses {
        let resp_file =
            build_response_file(db, resp, dir, options.compress_assets, &mut written_assets)?;
        write_pretty_json(&resps_dir.join(format!("{}.json", resp.id)), &resp_file)?;
    }

    Ok(ExportSummary {
        target_dir: dir.to_string_lossy().to_string(),
        format_version: FORMAT_VERSION,
        projects_exported: 0,
        collections_exported: 1,
        requests_exported: requests.len(),
        responses_exported: responses.len(),
        assets_exported: written_assets.len(),
        tombstones_exported: 0,
    })
}

/// Exports a single Request (plus any binary body asset and optional Responses) into `target_dir`.
pub fn export_request_package(
    db: &SqliteDatabase,
    request_id: RequestId,
    target_dir: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<ExportSummary, RepoFormatError> {
    let dir = target_dir.as_ref();
    fs::create_dir_all(dir)?;

    let doc = db.get_request_document(request_id)?;
    let req = doc.request;
    let responses = db.list_responses_for_export(
        req.project_id,
        Some(&[req.id]),
        options.include_responses,
    )?;

    let mut written_assets = HashSet::new();
    let req_hash = compute_content_hash(&req)?;
    let req_file = build_request_file(
        db,
        &req,
        req_hash,
        dir,
        options.compress_assets,
        &mut written_assets,
    )?;
    write_pretty_json(&dir.join("request.json"), &req_file)?;

    if !responses.is_empty() {
        let resps_dir = dir.join("responses");
        fs::create_dir_all(&resps_dir)?;
        for resp in &responses {
            let resp_file =
                build_response_file(db, resp, dir, options.compress_assets, &mut written_assets)?;
            write_pretty_json(&resps_dir.join(format!("{}.json", resp.id)), &resp_file)?;
        }
    }

    Ok(ExportSummary {
        target_dir: dir.to_string_lossy().to_string(),
        format_version: FORMAT_VERSION,
        projects_exported: 0,
        collections_exported: 0,
        requests_exported: 1,
        responses_exported: responses.len(),
        assets_exported: written_assets.len(),
        tombstones_exported: 0,
    })
}

fn build_request_file(
    db: &SqliteDatabase,
    req: &Request,
    content_hash: String,
    base_dir: &Path,
    compress_assets: bool,
    written_assets: &mut HashSet<String>,
) -> Result<RequestFile, RepoFormatError> {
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
        RequestBody::FormUrlEncoded { entries } => ExportRequestBody::FormUrlEncoded {
            entries: entries.clone(),
        },
        RequestBody::Binary {
            blob_id,
            filename,
            content_type,
            ..
        } => {
            let asset = write_blob_asset(
                db,
                *blob_id,
                base_dir,
                compress_assets,
                filename.as_deref(),
                Some(content_type.as_str()),
                written_assets,
            )?;
            ExportRequestBody::Binary {
                content_type: content_type.clone(),
                asset,
            }
        }
        RequestBody::MultipartFormData { parts } => {
            let mut out_parts = Vec::with_capacity(parts.len());
            for p in parts {
                let val = match &p.value {
                    MultipartValue::Text { value } => ExportMultipartValue::Text {
                        value: value.clone(),
                    },
                    MultipartValue::Binary {
                        blob_id, filename, ..
                    } => {
                        let asset = write_blob_asset(
                            db,
                            *blob_id,
                            base_dir,
                            compress_assets,
                            Some(filename.as_str()),
                            p.content_type.as_deref(),
                            written_assets,
                        )?;
                        ExportMultipartValue::Binary { asset }
                    }
                };
                out_parts.push(ExportMultipartPart {
                    id: p.id,
                    name: p.name.clone(),
                    enabled: p.enabled,
                    content_type: p.content_type.clone(),
                    value: val,
                });
            }
            ExportRequestBody::MultipartFormData { parts: out_parts }
        }
    };

    Ok(RequestFile {
        format_version: FORMAT_VERSION,
        entity_type: EntityKind::Request,
        id: req.id,
        project_id: req.project_id,
        collection_id: req.collection_id,
        revision: req.meta.revision,
        content_hash,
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
    })
}

fn build_response_file(
    db: &SqliteDatabase,
    resp: &ResponseRecord,
    base_dir: &Path,
    compress_assets: bool,
    written_assets: &mut HashSet<String>,
) -> Result<ResponseFile, RepoFormatError> {
    let body_asset = match resp.body_blob_id {
        Some(blob_id) => Some(write_blob_asset(
            db,
            blob_id,
            base_dir,
            compress_assets,
            None,
            resp.content_type.as_deref(),
            written_assets,
        )?),
        None => None,
    };

    Ok(ResponseFile {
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
    })
}

fn write_blob_asset(
    db: &SqliteDatabase,
    blob_id: BlobId,
    base_dir: &Path,
    compress_assets: bool,
    filename_override: Option<&str>,
    mime_override: Option<&str>,
    written_assets: &mut HashSet<String>,
) -> Result<AssetRef, RepoFormatError> {
    let (meta, raw_bytes) = db.read_blob_all(blob_id)?;
    let prefix = &meta.blake3_hash[..2.min(meta.blake3_hash.len())];
    let mime = mime_override
        .map(ToOwned::to_owned)
        .or_else(|| meta.mime_type.clone());
    let should_zstd =
        compress_assets && apio_storage_sqlite::blobs::should_compress_mime(mime.as_deref());

    let (ext, compression, payload) = if should_zstd {
        let compressed = zstd::bulk::compress(&raw_bytes, 3)
            .map_err(|e| RepoFormatError::Compression(e.to_string()))?;
        ("bin.zst", "zstd", compressed)
    } else {
        ("bin", "none", raw_bytes)
    };

    let rel_path = format!("assets/{prefix}/{}.{ext}", meta.blake3_hash);
    let full_path: PathBuf = base_dir.join(&rel_path);
    if !full_path.exists() {
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&full_path, &payload)?;
    }
    written_assets.insert(rel_path.clone());

    Ok(AssetRef {
        path: rel_path,
        blake3: meta.blake3_hash,
        sha256: meta.sha256_hash,
        compression: compression.to_string(),
        byte_length: meta.total_size,
        stored_size: payload.len() as u64,
        mime_type: mime,
        filename: filename_override
            .map(ToOwned::to_owned)
            .or(meta.original_filename),
    })
}

pub(crate) fn write_pretty_json<T: Serialize>(path: &Path, value: &T) -> Result<(), RepoFormatError> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}
