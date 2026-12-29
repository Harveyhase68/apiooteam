use crate::AppState;
use apio_domain::{
    BlobId, CollectionId, PkceMethod, ProjectId, Request, RequestId, ResponseId, ResponseRecord,
    SecretRef, SecretScope, Variable,
};
use apio_http::{
    ExecutionContext, ExecutionOutput, execute_request, fetch_client_credentials_token,
    run_oauth2_pkce_flow,
};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use tauri::State;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectiveVariableDto {
    pub name: String,
    pub scope: String, // "collection" | "project"
    pub overrides_project: bool,
    pub is_secret: bool,
    /// `None` when `is_secret == true` so secrets are never exposed unintentionally.
    pub value: Option<String>,
    pub has_secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlobInfoDto {
    pub blob_id: BlobId,
    pub total_size: u64,
    pub blake3_hash: String,
    pub mime_type: Option<String>,
    pub filename: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlobWindowDto {
    pub blob_id: BlobId,
    pub total_size: u64,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuth2TokenStatusDto {
    pub has_token: bool,
    pub is_expired: bool,
    pub expires_at: Option<String>,
    pub scope: Option<String>,
    pub has_refresh_token: bool,
}

#[tauri::command]
pub async fn execute_http_request(
    state: State<'_, AppState>,
    request: Request,
) -> Result<ExecutionOutput, String> {
    let project = state
        .db
        .get_project(request.project_id)
        .map_err(|e| e.to_string())?;
    let collection = state
        .db
        .get_collection(request.collection_id)
        .map_err(|e| e.to_string())?;

    let token = CancellationToken::new();
    {
        let mut guard = state.in_flight.lock().map_err(|_| "lock poisoned".to_string())?;
        if let Some(prev) = guard.insert(request.id, token.clone()) {
            prev.cancel();
        }
    }

    let result = execute_request(ExecutionContext {
        request: &request,
        project: &project,
        collection: &collection,
        db: &state.db,
        secrets: state.secrets.as_ref(),
        client_id: state.client_id,
        cancel_token: token,
    })
    .await
    .map_err(|e| e.to_string());

    if let Ok(mut guard) = state.in_flight.lock() {
        guard.remove(&request.id);
    }

    result
}

#[tauri::command]
pub fn cancel_http_request(
    state: State<'_, AppState>,
    request_id: RequestId,
) -> Result<bool, String> {
    let mut guard = state
        .in_flight
        .lock()
        .map_err(|_| "lock poisoned".to_string())?;
    if let Some(token) = guard.remove(&request_id) {
        token.cancel();
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
pub fn list_request_responses(
    state: State<'_, AppState>,
    request_id: RequestId,
    before_id: Option<ResponseId>,
    limit: Option<usize>,
) -> Result<Vec<ResponseRecord>, String> {
    state
        .db
        .list_request_responses(request_id, before_id, limit.unwrap_or(10))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_response_preview(
    state: State<'_, AppState>,
    response_id: ResponseId,
) -> Result<ExecutionOutput, String> {
    let record = state
        .db
        .get_response(response_id)
        .map_err(|e| e.to_string())?;

    const PREVIEW_CAP: usize = 512 * 1024;
    let (preview_text, preview_truncated) = match record.body_blob_id {
        Some(blob_id) => {
            let slice = state
                .db
                .read_blob_range(blob_id, 0, PREVIEW_CAP)
                .map_err(|e| e.to_string())?;
            let truncated = record.body_size > slice.bytes.len() as u64;
            let text = if !slice.bytes.contains(&0) && std::str::from_utf8(&slice.bytes).is_ok() {
                Some(String::from_utf8_lossy(&slice.bytes).to_string())
            } else {
                None
            };
            (text, truncated)
        }
        None => (None, false),
    };

    Ok(ExecutionOutput {
        response: record,
        preview_text,
        preview_truncated,
        unresolved_variables: Vec::new(),
    })
}

#[tauri::command]
pub fn save_response_as_example(
    state: State<'_, AppState>,
    response_id: ResponseId,
    example_name: String,
    sync_enabled: bool,
) -> Result<ResponseRecord, String> {
    state
        .db
        .save_response_as_example(response_id, example_name, sync_enabled, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_response_sync_enabled(
    state: State<'_, AppState>,
    response_id: ResponseId,
    sync_enabled: bool,
) -> Result<ResponseRecord, String> {
    state
        .db
        .set_response_sync_enabled(response_id, sync_enabled, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_response(
    state: State<'_, AppState>,
    response_id: ResponseId,
) -> Result<bool, String> {
    state
        .db
        .delete_response(response_id, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_response_json(
    state: State<'_, AppState>,
    response_id: ResponseId,
) -> Result<String, String> {
    state
        .db
        .export_response_json(response_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn import_response_json(
    state: State<'_, AppState>,
    request_id: RequestId,
    raw_json: String,
) -> Result<ResponseRecord, String> {
    state
        .db
        .import_response_json(request_id, &raw_json, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn read_blob_bytes_capped(
    state: State<'_, AppState>,
    blob_id: BlobId,
    max_bytes: Option<usize>,
) -> Result<BlobWindowDto, String> {
    let cap = max_bytes.unwrap_or(16 * 1024 * 1024).min(32 * 1024 * 1024);
    let slice = state
        .db
        .read_blob_range(blob_id, 0, cap)
        .map_err(|e| e.to_string())?;
    Ok(BlobWindowDto {
        blob_id,
        total_size: slice.meta.total_size,
        offset: 0,
        bytes: slice.bytes,
    })
}

#[tauri::command]
pub fn upload_binary_blob(
    state: State<'_, AppState>,
    bytes: Vec<u8>,
    mime_type: Option<String>,
    filename: Option<String>,
) -> Result<BlobInfoDto, String> {
    let meta = state
        .db
        .write_blob(
            Cursor::new(bytes),
            mime_type.as_deref(),
            filename.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    Ok(BlobInfoDto {
        blob_id: meta.id,
        total_size: meta.total_size,
        blake3_hash: meta.blake3_hash,
        mime_type: meta.mime_type,
        filename: meta.original_filename,
    })
}

#[tauri::command]
pub fn read_blob_window(
    state: State<'_, AppState>,
    blob_id: BlobId,
    offset: u64,
    len: usize,
) -> Result<BlobWindowDto, String> {
    let capped = len.min(256 * 1024);
    let slice = state
        .db
        .read_blob_range(blob_id, offset, capped)
        .map_err(|e| e.to_string())?;
    Ok(BlobWindowDto {
        blob_id,
        total_size: slice.meta.total_size,
        offset: slice.offset,
        bytes: slice.bytes,
    })
}

#[tauri::command]
pub fn patch_binary_blob(
    state: State<'_, AppState>,
    blob_id: BlobId,
    offset: u64,
    bytes: Vec<u8>,
) -> Result<BlobInfoDto, String> {
    let meta = state
        .db
        .patch_blob_bytes(blob_id, offset, &bytes)
        .map_err(|e| e.to_string())?;
    Ok(BlobInfoDto {
        blob_id: meta.id,
        total_size: meta.total_size,
        blake3_hash: meta.blake3_hash,
        mime_type: meta.mime_type,
        filename: meta.original_filename,
    })
}

#[tauri::command]
pub fn get_effective_variables(
    state: State<'_, AppState>,
    project_id: ProjectId,
    collection_id: CollectionId,
) -> Result<Vec<EffectiveVariableDto>, String> {
    let project = state.db.get_project(project_id).map_err(|e| e.to_string())?;
    let collection = state
        .db
        .get_collection(collection_id)
        .map_err(|e| e.to_string())?;

    let effective =
        apio_domain::variables::build_effective_variables(&project.variables, &collection.variables);

    let mut list: Vec<EffectiveVariableDto> = Vec::with_capacity(effective.len());
    for (_, v) in effective {
        let has_secret = if v.is_secret {
            v.secret_ref
                .as_ref()
                .and_then(|r| state.secrets.get(r).ok().flatten())
                .is_some()
        } else {
            false
        };
        list.push(EffectiveVariableDto {
            name: v.name,
            scope: match v.scope {
                apio_domain::VariableScope::Collection => "collection".to_string(),
                apio_domain::VariableScope::Project => "project".to_string(),
            },
            overrides_project: v.overrides_project,
            is_secret: v.is_secret,
            value: if v.is_secret { None } else { v.value },
            has_secret,
        });
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

#[tauri::command]
pub fn upsert_inline_variable(
    state: State<'_, AppState>,
    scope: String,
    entity_id: String,
    name: String,
    value: String,
    is_secret: bool,
) -> Result<(), String> {
    let trimmed_name = name.trim().to_string();
    if trimmed_name.is_empty() {
        return Err("Variable name cannot be empty.".to_string());
    }

    if scope == "project" {
        let pid: ProjectId = entity_id.parse().map_err(|e: uuid::Error| e.to_string())?;
        let mut proj = state.db.get_project(pid).map_err(|e| e.to_string())?;
        upsert_var_in_vec(
            &mut proj.variables,
            SecretScope::ProjectVariable,
            &entity_id,
            &trimmed_name,
            &value,
            is_secret,
            state.secrets.as_ref(),
        )?;
        state
            .db
            .update_project(proj, state.client_id)
            .map_err(|e| e.to_string())?;
    } else if scope == "collection" {
        let cid: CollectionId = entity_id.parse().map_err(|e: uuid::Error| e.to_string())?;
        let mut col = state.db.get_collection(cid).map_err(|e| e.to_string())?;
        upsert_var_in_vec(
            &mut col.variables,
            SecretScope::CollectionVariable,
            &entity_id,
            &trimmed_name,
            &value,
            is_secret,
            state.secrets.as_ref(),
        )?;
        state
            .db
            .update_collection(col, state.client_id)
            .map_err(|e| e.to_string())?;
    } else {
        return Err(format!("Unsupported variable scope '{scope}'"));
    }

    Ok(())
}

#[tauri::command]
pub fn delete_inline_variable(
    state: State<'_, AppState>,
    scope: String,
    entity_id: String,
    name: String,
) -> Result<(), String> {
    if scope == "project" {
        let pid: ProjectId = entity_id.parse().map_err(|e: uuid::Error| e.to_string())?;
        let mut proj = state.db.get_project(pid).map_err(|e| e.to_string())?;
        if let Some(pos) = proj.variables.iter().position(|v| v.name == name) {
            let removed = proj.variables.remove(pos);
            if let Some(sref) = removed.secret_ref {
                let _ = state.secrets.delete(&sref);
            }
            state
                .db
                .update_project(proj, state.client_id)
                .map_err(|e| e.to_string())?;
        }
    } else if scope == "collection" {
        let cid: CollectionId = entity_id.parse().map_err(|e: uuid::Error| e.to_string())?;
        let mut col = state.db.get_collection(cid).map_err(|e| e.to_string())?;
        if let Some(pos) = col.variables.iter().position(|v| v.name == name) {
            let removed = col.variables.remove(pos);
            if let Some(sref) = removed.secret_ref {
                let _ = state.secrets.delete(&sref);
            }
            state
                .db
                .update_collection(col, state.client_id)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn upsert_var_in_vec(
    vars: &mut Vec<Variable>,
    secret_scope: SecretScope,
    entity_id: &str,
    name: &str,
    value: &str,
    is_secret: bool,
    secrets: &dyn apio_secrets::SecretStore,
) -> Result<(), String> {
    if let Some(existing) = vars.iter_mut().find(|v| v.name == name) {
        existing.enabled = true;
        existing.is_secret = is_secret;
        if is_secret {
            let sref = existing
                .secret_ref
                .clone()
                .unwrap_or_else(|| SecretRef::new(secret_scope, format!("var:{entity_id}:{}", existing.id)));
            secrets
                .set(&sref, SecretString::from(value.to_string()))
                .map_err(|e| e.to_string())?;
            existing.value = None;
            existing.secret_ref = Some(sref);
        } else {
            existing.value = Some(value.to_string());
            existing.secret_ref = None;
        }
    } else {
        let id = Uuid::now_v7();
        if is_secret {
            let sref = SecretRef::new(secret_scope, format!("var:{entity_id}:{id}"));
            secrets
                .set(&sref, SecretString::from(value.to_string()))
                .map_err(|e| e.to_string())?;
            vars.push(Variable {
                id,
                name: name.to_string(),
                enabled: true,
                is_secret: true,
                value: None,
                secret_ref: Some(sref),
                description: None,
            });
        } else {
            vars.push(Variable {
                id,
                name: name.to_string(),
                enabled: true,
                is_secret: false,
                value: Some(value.to_string()),
                secret_ref: None,
                description: None,
            });
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn oauth2_fetch_client_credentials(
    state: State<'_, AppState>,
    token_url: String,
    client_id: String,
    client_secret_ref: Option<SecretRef>,
    scopes: Vec<String>,
    audience: Option<String>,
    token_cache_ref: SecretRef,
) -> Result<OAuth2TokenStatusDto, String> {
    let client_secret = match client_secret_ref {
        Some(r) => state
            .secrets
            .get(&r)
            .map_err(|e| e.to_string())?
            .map(|s| secrecy::ExposeSecret::expose_secret(&s).to_string()),
        None => None,
    };

    let client = reqwest::Client::new();
    let bundle = fetch_client_credentials_token(
        &client,
        &token_url,
        &client_id,
        client_secret.as_deref(),
        &scopes,
        audience.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;

    apio_http::auth::store_oauth2_bundle(state.secrets.as_ref(), &token_cache_ref, &bundle)
        .map_err(|e| e.to_string())?;

    Ok(OAuth2TokenStatusDto {
        has_token: true,
        is_expired: bundle.is_expired_soon(),
        expires_at: bundle.expires_at.map(|d| d.to_rfc3339()),
        scope: bundle.scope,
        has_refresh_token: bundle.refresh_token.is_some(),
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn oauth2_start_auth_code_pkce(
    state: State<'_, AppState>,
    auth_url: String,
    token_url: String,
    client_id: String,
    client_secret_ref: Option<SecretRef>,
    scopes: Vec<String>,
    use_pkce: bool,
    pkce_method: PkceMethod,
    audience: Option<String>,
    token_cache_ref: SecretRef,
) -> Result<OAuth2TokenStatusDto, String> {
    let client_secret = match client_secret_ref {
        Some(r) => state
            .secrets
            .get(&r)
            .map_err(|e| e.to_string())?
            .map(|s| secrecy::ExposeSecret::expose_secret(&s).to_string()),
        None => None,
    };

    let client = reqwest::Client::new();
    let bundle = run_oauth2_pkce_flow(
        &client,
        &auth_url,
        &token_url,
        &client_id,
        client_secret.as_deref(),
        &scopes,
        use_pkce,
        pkce_method,
        audience.as_deref(),
        open_in_system_browser,
    )
    .await
    .map_err(|e| e.to_string())?;

    apio_http::auth::store_oauth2_bundle(state.secrets.as_ref(), &token_cache_ref, &bundle)
        .map_err(|e| e.to_string())?;

    Ok(OAuth2TokenStatusDto {
        has_token: true,
        is_expired: bundle.is_expired_soon(),
        expires_at: bundle.expires_at.map(|d| d.to_rfc3339()),
        scope: bundle.scope,
        has_refresh_token: bundle.refresh_token.is_some(),
    })
}

#[tauri::command]
pub fn oauth2_get_token_status(
    state: State<'_, AppState>,
    token_cache_ref: SecretRef,
) -> Result<OAuth2TokenStatusDto, String> {
    let cached = apio_http::auth::load_oauth2_bundle(state.secrets.as_ref(), &token_cache_ref)
        .map_err(|e| e.to_string())?;
    match cached {
        Some(b) => Ok(OAuth2TokenStatusDto {
            has_token: true,
            is_expired: b.is_expired_soon(),
            expires_at: b.expires_at.map(|d| d.to_rfc3339()),
            scope: b.scope,
            has_refresh_token: b.refresh_token.is_some(),
        }),
        None => Ok(OAuth2TokenStatusDto {
            has_token: false,
            is_expired: false,
            expires_at: None,
            scope: None,
            has_refresh_token: false,
        }),
    }
}

#[tauri::command]
pub fn oauth2_clear_token_cache(
    state: State<'_, AppState>,
    token_cache_ref: SecretRef,
) -> Result<(), String> {
    state
        .secrets
        .delete(&token_cache_ref)
        .map_err(|e| e.to_string())
}

fn open_in_system_browser(raw_url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw_url).map_err(|e| format!("Invalid OAuth URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Refusing to open non-HTTP(S) URL in browser.".to_string());
    }

    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", parsed.as_str()])
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"))?;

    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open")
        .arg(parsed.as_str())
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"))?;

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open")
        .arg(parsed.as_str())
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"))?;

    let _ = status;
    Ok(())
}
