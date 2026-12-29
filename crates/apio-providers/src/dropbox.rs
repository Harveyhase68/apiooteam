use crate::oauth::{CloudOAuthProfile, CloudTokenSource};
use apio_sync::{
    LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider, WriteCondition,
    join_remote,
};
use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

pub const DEFAULT_DROPBOX_API_URL: &str = "https://api.dropboxapi.com/2";
pub const DEFAULT_DROPBOX_CONTENT_URL: &str = "https://content.dropboxapi.com/2";
pub const DROPBOX_MAX_SINGLE_UPLOAD_BYTES: u64 = 150 * 1024 * 1024; // 150 MiB

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DropboxConfig {
    /// User-supplied BYO Dropbox App Key (Client ID, ADR-006).
    #[serde(default)]
    pub client_id: String,
    /// Root folder path in Dropbox (must start with `/` or be empty for App Folder root).
    #[serde(default = "default_dropbox_base_path")]
    pub base_path: String,
    #[serde(default = "default_dropbox_api_url")]
    pub api_base_url: String,
    #[serde(default = "default_dropbox_content_url")]
    pub content_base_url: String,
}

fn default_dropbox_base_path() -> String {
    "/ApiOTeam".to_string()
}

fn default_dropbox_api_url() -> String {
    DEFAULT_DROPBOX_API_URL.to_string()
}

fn default_dropbox_content_url() -> String {
    DEFAULT_DROPBOX_CONTENT_URL.to_string()
}

impl DropboxConfig {
    pub fn oauth_profile(&self) -> CloudOAuthProfile {
        CloudOAuthProfile {
            provider_label: "Dropbox",
            auth_url: "https://www.dropbox.com/oauth2/authorize".to_string(),
            token_url: "https://api.dropboxapi.com/oauth2/token".to_string(),
            client_id: self.client_id.clone(),
            client_secret: None,
            scopes: vec![
                "files.metadata.read".to_string(),
                "files.content.read".to_string(),
                "files.content.write".to_string(),
                "account_info.read".to_string(),
            ],
            extra_auth_params: vec![("token_access_type".to_string(), "offline".to_string())],
        }
    }
}

/// Dropbox API v2 `StorageProvider`:
/// - `WriteCondition::IfAbsent` uses native `mode: "add", autorename: false` (HTTP 409 conflict -> `AlreadyExists`).
/// - `WriteCondition::IfMatch(rev)` uses native `mode: { ".tag": "update", "update": rev }` (HTTP 409 -> `PreconditionFailed`).
/// - Conditional `delete` passes `parent_rev` to `/files/delete_v2` (HTTP 409 -> `PreconditionFailed`).
pub struct DropboxProvider {
    id: String,
    config: DropboxConfig,
    tokens: Arc<CloudTokenSource>,
    client: Client,
}

impl DropboxProvider {
    pub fn new(
        id: impl Into<String>,
        config: DropboxConfig,
        tokens: Arc<CloudTokenSource>,
    ) -> Result<Self, ProviderError> {
        let client = Client::builder()
            .user_agent("ApiOTeam/0.1")
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self {
            id: id.into(),
            config,
            tokens,
            client,
        })
    }

    fn dbx_path(&self, rel: &str) -> Result<String, ProviderError> {
        if rel.contains("..") {
            return Err(ProviderError::InvalidPath {
                path: rel.to_string(),
                reason: "path traversal forbidden".to_string(),
            });
        }
        let joined = join_remote(&self.config.base_path, rel);
        if joined.is_empty() {
            Ok(String::new())
        } else {
            Ok(format!("/{joined}"))
        }
    }

    fn strip_base_prefix(&self, full: &str) -> String {
        let base = self.config.base_path.trim().trim_matches('/');
        let trimmed = full.trim().trim_matches('/');
        if base.is_empty() {
            trimmed.to_string()
        } else {
            trimmed
                .strip_prefix(&format!("{base}/"))
                .or_else(|| {
                    trimmed
                        .to_lowercase()
                        .strip_prefix(&format!("{}/", base.to_lowercase()))
                        .map(|rest| &trimmed[trimmed.len() - rest.len()..])
                })
                .unwrap_or(trimmed)
                .to_string()
        }
    }

    async fn send_authed(
        &self,
        build: impl Fn(&Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, ProviderError> {
        let token = self.tokens.get_valid_token().await?;
        let resp = build(&self.client, &token)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            if let Some(refreshed) = self.tokens.force_refresh().await? {
                return build(&self.client, &refreshed)
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()));
            }
        }
        Ok(resp)
    }
}

#[async_trait]
impl StorageProvider for DropboxProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Dropbox (API v2)".to_string(),
            lock_guarantee: LockGuarantee::StrongExclusive,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: Some(DROPBOX_MAX_SINGLE_UPLOAD_BYTES),
            limitation_notes: "Natively supports atomic create-if-absent (WriteMode::Add, autorename=false) and rev-based Compare-And-Swap on lock renewal, takeover, and delete (parent_rev). Max 150 MiB per single upload.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let url = format!(
            "{}/users/get_current_account",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| c.post(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_dropbox_error(status, &body, &url));
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let dbx_prefix = self.dbx_path(prefix)?;
        let url = format!(
            "{}/files/list_folder",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| {
                c.post(&url).bearer_auth(tok).json(&json!({
                    "path": dbx_prefix,
                    "recursive": true,
                    "include_deleted": false
                }))
            })
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if status == StatusCode::CONFLICT && is_dropbox_not_found(&body) {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            return Err(map_dropbox_error(status, &body, prefix));
        }

        let mut out = Vec::new();
        if let Some(entries) = body.get("entries").and_then(|v| v.as_array()) {
            for entry in entries {
                if entry.get(".tag").and_then(|v| v.as_str()) == Some("file") {
                    let full_display = entry
                        .get("path_display")
                        .or_else(|| entry.get("path_lower"))
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let logical = self.strip_base_prefix(full_display);
                    out.push(parse_dropbox_meta(&logical, entry));
                }
            }
        }
        Ok(out)
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        let dbx_p = self.dbx_path(path)?;
        let url = format!(
            "{}/files/get_metadata",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| c.post(&url).bearer_auth(tok).json(&json!({ "path": dbx_p })))
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if status == StatusCode::CONFLICT && is_dropbox_not_found(&body) {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(map_dropbox_error(status, &body, path));
        }
        Ok(Some(parse_dropbox_meta(path, &body)))
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let dbx_p = self.dbx_path(path)?;
        let url = format!(
            "{}/files/download",
            self.config.content_base_url.trim_end_matches('/')
        );
        let arg = serde_json::to_string(&json!({ "path": dbx_p }))
            .map_err(|e| ProviderError::Io(e.to_string()))?;

        let resp = self
            .send_authed(|c, tok| {
                c.post(&url)
                    .bearer_auth(tok)
                    .header("Dropbox-API-Arg", &arg)
            })
            .await?;
        let status = resp.status();
        if status == StatusCode::CONFLICT {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            if is_dropbox_not_found(&body) {
                return Ok(None);
            }
            return Err(map_dropbox_error(status, &body, path));
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_dropbox_error(status, &body, path));
        }

        let api_res_json: serde_json::Value = resp
            .headers()
            .get("dropbox-api-result")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let mut meta = parse_dropbox_meta(path, &api_res_json);
        meta.size = bytes.len() as u64;
        Ok(Some((bytes, meta)))
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        if data.len() as u64 > DROPBOX_MAX_SINGLE_UPLOAD_BYTES {
            return Err(ProviderError::PayloadTooLarge {
                path: path.to_string(),
                size: data.len() as u64,
                limit: DROPBOX_MAX_SINGLE_UPLOAD_BYTES,
            });
        }
        let dbx_p = self.dbx_path(path)?;
        let url = format!(
            "{}/files/upload",
            self.config.content_base_url.trim_end_matches('/')
        );
        let mode_val = match &condition {
            WriteCondition::IfAbsent => json!("add"),
            WriteCondition::IfMatch(rev) => json!({ ".tag": "update", "update": rev }),
            WriteCondition::Unconditional => json!("overwrite"),
        };
        let arg = serde_json::to_string(&json!({
            "path": dbx_p,
            "mode": mode_val,
            "autorename": false,
            "mute": true
        }))
        .map_err(|e| ProviderError::Io(e.to_string()))?;

        let resp = self
            .send_authed(|c, tok| {
                c.post(&url)
                    .bearer_auth(tok)
                    .header("Content-Type", "application/octet-stream")
                    .header("Dropbox-API-Arg", &arg)
                    .body(data.clone())
            })
            .await?;

        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if status == StatusCode::CONFLICT {
            return Err(match condition {
                WriteCondition::IfAbsent => ProviderError::AlreadyExists {
                    path: path.to_string(),
                },
                WriteCondition::IfMatch(_) => ProviderError::PreconditionFailed {
                    path: path.to_string(),
                },
                WriteCondition::Unconditional => map_dropbox_error(status, &body, path),
            });
        }
        if !status.is_success() {
            return Err(map_dropbox_error(status, &body, path));
        }
        Ok(parse_dropbox_meta(path, &body))
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let dbx_p = self.dbx_path(path)?;
        let url = format!(
            "{}/files/delete_v2",
            self.config.api_base_url.trim_end_matches('/')
        );
        let mut payload = json!({ "path": dbx_p });
        if let Some(rev) = expected_etag {
            payload["parent_rev"] = json!(rev);
        }
        let resp = self
            .send_authed(|c, tok| c.post(&url).bearer_auth(tok).json(&payload))
            .await?;
        let status = resp.status();
        if status == StatusCode::CONFLICT {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            if is_dropbox_not_found(&body) {
                return Ok(());
            }
            if expected_etag.is_some() {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
            return Err(map_dropbox_error(status, &body, path));
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_dropbox_error(status, &body, path));
        }
        Ok(())
    }
}

fn parse_dropbox_meta(path: &str, v: &serde_json::Value) -> ObjectMeta {
    ObjectMeta {
        path: path.to_string(),
        size: v.get("size").and_then(|n| n.as_u64()).unwrap_or(0),
        etag: v
            .get("rev")
            .and_then(|s| s.as_str())
            .map(ToString::to_string),
        modified_at: v
            .get("server_modified")
            .and_then(|s| s.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc)),
    }
}

fn is_dropbox_not_found(body: &serde_json::Value) -> bool {
    let summary = body
        .get("error_summary")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_lowercase();
    summary.contains("not_found")
}

fn map_dropbox_error(status: StatusCode, body: &serde_json::Value, path: &str) -> ProviderError {
    let msg = body
        .get("error_summary")
        .and_then(|v| v.as_str())
        .unwrap_or("Dropbox API error")
        .to_string();
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::AuthFailed(msg),
        StatusCode::NOT_FOUND => ProviderError::NotFound {
            path: path.to_string(),
        },
        StatusCode::CONFLICT => ProviderError::PreconditionFailed {
            path: path.to_string(),
        },
        _ => ProviderError::Network(format!("HTTP {status}: {msg}")),
    }
}
