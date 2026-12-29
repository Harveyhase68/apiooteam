use apio_domain::hash::HashError;
use apio_domain::{ClientId, compute_content_hash};
use apio_repo_format::schema::{
    CollectionFile, ExportAuthConfig, ExportCollectionSettings, ExportProjectSettings,
    ExportRequestBody, ExportRequestSettings, ExportVariable, ProjectFile, RequestFile,
    ResponseFile,
};
use chrono::Utc;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreeWayMerge<T> {
    /// Merged cleanly without conflicting field modifications.
    Merged(T),
    /// Both sides modified one or more overlapping fields differently.
    Conflict { conflicting_fields: Vec<String> },
}

/// Computes a deterministic, metadata-independent, secret-free canonical content hash
/// for a `ProjectFile` so two independent clients produce identical hashes for identical content.
pub fn portable_project_hash(file: &ProjectFile) -> Result<String, HashError> {
    #[derive(Serialize)]
    struct Canonical<'a> {
        id: &'a apio_domain::ProjectId,
        name: &'a str,
        description: &'a str,
        variables: &'a [ExportVariable],
        settings: &'a ExportProjectSettings,
    }
    compute_content_hash(&Canonical {
        id: &file.id,
        name: &file.name,
        description: &file.description,
        variables: &file.variables,
        settings: &file.settings,
    })
}

/// Deterministic, metadata-independent, secret-free canonical content hash for a `CollectionFile`.
pub fn portable_collection_hash(file: &CollectionFile) -> Result<String, HashError> {
    #[derive(Serialize)]
    struct Canonical<'a> {
        id: &'a apio_domain::CollectionId,
        project_id: &'a apio_domain::ProjectId,
        name: &'a str,
        description: &'a str,
        sort_order: i64,
        variables: &'a [ExportVariable],
        settings: &'a ExportCollectionSettings,
    }
    compute_content_hash(&Canonical {
        id: &file.id,
        project_id: &file.project_id,
        name: &file.name,
        description: &file.description,
        sort_order: file.sort_order,
        variables: &file.variables,
        settings: &file.settings,
    })
}

/// Deterministic, metadata-independent, secret-free canonical content hash for a `RequestFile`.
pub fn portable_request_hash(file: &RequestFile) -> Result<String, HashError> {
    #[derive(Serialize)]
    struct Canonical<'a> {
        id: &'a apio_domain::RequestId,
        project_id: &'a apio_domain::ProjectId,
        collection_id: &'a apio_domain::CollectionId,
        name: &'a str,
        description: &'a str,
        sort_order: i64,
        method: &'a apio_domain::HttpMethod,
        url: &'a str,
        query_params: &'a [apio_domain::KeyValueItem],
        headers: &'a [apio_domain::HeaderItem],
        auth: &'a ExportAuthConfig,
        body: &'a ExportRequestBody,
        settings: &'a ExportRequestSettings,
    }
    compute_content_hash(&Canonical {
        id: &file.id,
        project_id: &file.project_id,
        collection_id: &file.collection_id,
        name: &file.name,
        description: &file.description,
        sort_order: file.sort_order,
        method: &file.method,
        url: &file.url,
        query_params: &file.query_params,
        headers: &file.headers,
        auth: &file.auth,
        body: &file.body,
        settings: &file.settings,
    })
}

/// Deterministic canonical hash for a synchronized `ResponseFile`.
pub fn portable_response_hash(file: &ResponseFile) -> Result<String, HashError> {
    #[derive(Serialize)]
    struct Canonical<'a> {
        id: &'a apio_domain::ResponseId,
        request_id: &'a apio_domain::RequestId,
        status_code: u16,
        status_text: &'a str,
        headers: &'a [(String, String)],
        content_type: &'a Option<String>,
        body_hash: &'a Option<String>,
        is_saved_example: bool,
        example_name: &'a Option<String>,
        sync_enabled: bool,
    }
    compute_content_hash(&Canonical {
        id: &file.id,
        request_id: &file.request_id,
        status_code: file.status_code,
        status_text: &file.status_text,
        headers: &file.headers,
        content_type: &file.content_type,
        body_hash: &file.body_hash,
        is_saved_example: file.is_saved_example,
        example_name: &file.example_name,
        sync_enabled: file.sync_enabled,
    })
}

fn merge_field<T: PartialEq + Clone>(
    field_name: &str,
    base: &T,
    local: &T,
    remote: &T,
    conflicts: &mut Vec<String>,
) -> T {
    if local == remote {
        local.clone()
    } else if local == base {
        remote.clone()
    } else if remote == base {
        local.clone()
    } else {
        conflicts.push(field_name.to_string());
        local.clone()
    }
}

/// Field-level 3-way merge for `ProjectFile`.
pub fn merge_project(
    base: Option<&ProjectFile>,
    local: &ProjectFile,
    remote: &ProjectFile,
    client_id: ClientId,
) -> ThreeWayMerge<ProjectFile> {
    let Some(base) = base else {
        return ThreeWayMerge::Conflict {
            conflicting_fields: vec!["no_common_base".to_string()],
        };
    };

    let mut conflicts = Vec::new();
    let name = merge_field("name", &base.name, &local.name, &remote.name, &mut conflicts);
    let description = merge_field(
        "description",
        &base.description,
        &local.description,
        &remote.description,
        &mut conflicts,
    );
    let variables = merge_field(
        "variables",
        &base.variables,
        &local.variables,
        &remote.variables,
        &mut conflicts,
    );
    let settings = merge_field(
        "settings",
        &base.settings,
        &local.settings,
        &remote.settings,
        &mut conflicts,
    );

    if !conflicts.is_empty() {
        return ThreeWayMerge::Conflict {
            conflicting_fields: conflicts,
        };
    }

    let mut merged = local.clone();
    merged.name = name;
    merged.description = description;
    merged.variables = variables;
    merged.settings = settings;
    merged.revision = local.revision.max(remote.revision) + 1;
    merged.updated_at = Utc::now();
    merged.updated_by = client_id;
    if let Ok(h) = portable_project_hash(&merged) {
        merged.content_hash = h;
    }
    ThreeWayMerge::Merged(merged)
}

/// Field-level 3-way merge for `CollectionFile`.
pub fn merge_collection(
    base: Option<&CollectionFile>,
    local: &CollectionFile,
    remote: &CollectionFile,
    client_id: ClientId,
) -> ThreeWayMerge<CollectionFile> {
    let Some(base) = base else {
        return ThreeWayMerge::Conflict {
            conflicting_fields: vec!["no_common_base".to_string()],
        };
    };

    let mut conflicts = Vec::new();
    let name = merge_field("name", &base.name, &local.name, &remote.name, &mut conflicts);
    let description = merge_field(
        "description",
        &base.description,
        &local.description,
        &remote.description,
        &mut conflicts,
    );
    let sort_order = merge_field(
        "sort_order",
        &base.sort_order,
        &local.sort_order,
        &remote.sort_order,
        &mut conflicts,
    );
    let variables = merge_field(
        "variables",
        &base.variables,
        &local.variables,
        &remote.variables,
        &mut conflicts,
    );
    let settings = merge_field(
        "settings",
        &base.settings,
        &local.settings,
        &remote.settings,
        &mut conflicts,
    );

    if !conflicts.is_empty() {
        return ThreeWayMerge::Conflict {
            conflicting_fields: conflicts,
        };
    }

    let mut merged = local.clone();
    merged.name = name;
    merged.description = description;
    merged.sort_order = sort_order;
    merged.variables = variables;
    merged.settings = settings;
    merged.revision = local.revision.max(remote.revision) + 1;
    merged.updated_at = Utc::now();
    merged.updated_by = client_id;
    if let Ok(h) = portable_collection_hash(&merged) {
        merged.content_hash = h;
    }
    ThreeWayMerge::Merged(merged)
}

/// Field-level 3-way merge for `RequestFile`.
/// Disjoint edits (e.g., Client A edits `headers`, Client B edits `url`) merge cleanly!
pub fn merge_request(
    base: Option<&RequestFile>,
    local: &RequestFile,
    remote: &RequestFile,
    client_id: ClientId,
) -> ThreeWayMerge<RequestFile> {
    let Some(base) = base else {
        return ThreeWayMerge::Conflict {
            conflicting_fields: vec!["no_common_base".to_string()],
        };
    };

    let mut conflicts = Vec::new();
    let collection_id = merge_field(
        "collection_id",
        &base.collection_id,
        &local.collection_id,
        &remote.collection_id,
        &mut conflicts,
    );
    let name = merge_field("name", &base.name, &local.name, &remote.name, &mut conflicts);
    let description = merge_field(
        "description",
        &base.description,
        &local.description,
        &remote.description,
        &mut conflicts,
    );
    let sort_order = merge_field(
        "sort_order",
        &base.sort_order,
        &local.sort_order,
        &remote.sort_order,
        &mut conflicts,
    );
    let method = merge_field(
        "method",
        &base.method,
        &local.method,
        &remote.method,
        &mut conflicts,
    );
    let url = merge_field("url", &base.url, &local.url, &remote.url, &mut conflicts);
    let query_params = merge_field(
        "query_params",
        &base.query_params,
        &local.query_params,
        &remote.query_params,
        &mut conflicts,
    );
    let headers = merge_field(
        "headers",
        &base.headers,
        &local.headers,
        &remote.headers,
        &mut conflicts,
    );
    let auth = merge_field("auth", &base.auth, &local.auth, &remote.auth, &mut conflicts);
    let body = merge_field("body", &base.body, &local.body, &remote.body, &mut conflicts);
    let settings = merge_field(
        "settings",
        &base.settings,
        &local.settings,
        &remote.settings,
        &mut conflicts,
    );

    if !conflicts.is_empty() {
        return ThreeWayMerge::Conflict {
            conflicting_fields: conflicts,
        };
    }

    let mut merged = local.clone();
    merged.collection_id = collection_id;
    merged.name = name;
    merged.description = description;
    merged.sort_order = sort_order;
    merged.method = method;
    merged.url = url;
    merged.query_params = query_params;
    merged.headers = headers;
    merged.auth = auth;
    merged.body = body;
    merged.settings = settings;
    merged.revision = local.revision.max(remote.revision) + 1;
    merged.updated_at = Utc::now();
    merged.updated_by = client_id;
    if let Ok(h) = portable_request_hash(&merged) {
        merged.content_hash = h;
    }
    ThreeWayMerge::Merged(merged)
}
