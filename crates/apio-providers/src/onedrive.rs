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
use std::sync::Arc;

pub const DEFAULT_GRAPH_API_URL: &str = "https://graph.microsoft.com/v1.0";
/// Microsoft Graph simple upload limit is 4 MiB; larger files use resumable upload sessions.
pub const ONEDRIVE_SIMPLE_UPLOAD_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneDriveConfig {
    /// User-supplied BYO Microsoft Entra / Azure App Client ID (ADR-006).
    #[serde(default)]
    pub client_id: String,
    /// Tenant ID (`"consumers"` for personal accounts, `"common"` for personal + work/school).
    #[serde(default = "default_tenant_id")]
    pub tenant_id: String,
    /// Use isolated `/me/drive/special/approot` when true, or `/me/drive/root` when false.
    #[serde(default = "default_true")]
    pub use_app_folder: bool,
    /// Base subfolder inside OneDrive root/approot (default `"ApiOTeam"`).
    #[serde(default = "default_base_path")]
    pub base_path: String,
    #[serde(default = "default_graph_api_url")]
    pub api_base_url: String,
}

fn default_tenant_id() -> String {
    "common".to_string()
}

fn default_true() -> bool {
    true
}

fn default_base_path() -> String {
    "ApiOTeam".to_string()
}

fn default_graph_api_url() -> String {
    DEFAULT_GRAPH_API_URL.to_string()
}

impl OneDriveConfig {
    pub fn oauth_profile(&self) -> CloudOAuthProfile {
        let tenant = if self.tenant_id.trim().is_empty() {
            "common"
        } else {
            self.tenant_id.trim()
        };
        let scope = if self.use_app_folder {
            "Files.ReadWrite.AppFolder"
        } else {
            "Files.ReadWrite"
        };
        CloudOAuthProfile {
            provider_label: "Microsoft OneDrive",
            auth_url: format!(
                "https://login.microsoftonline.com/{tenant}/oauth2/v2.0/authorize"
            ),
            token_url: format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token"),
            client_id: self.client_id.clone(),
            client_secret: None,
            scopes: vec![scope.to_string(), "offline_access".to_string()],
            extra_auth_params: Vec::new(),
        }
    }
}

/// Microsoft OneDrive (Graph API v1.0) `StorageProvider`:
/// - `WriteCondition::IfAbsent` enforces native server-side `@microsoft.graph.conflictBehavior=fail` (HTTP 409 -> `AlreadyExists`).
/// - `WriteCondition::IfMatch(eTag)` and conditional `delete` enforce native `If-Match: <eTag>` CAS (HTTP 412 -> `PreconditionFailed`).
pub struct OneDriveProvider {
    id: String,
    config: OneDriveConfig,
    tokens: Arc<CloudTokenSource>,
    client: Client,
}

impl OneDriveProvider {
    pub fn new(
        id: impl Into<String>,
        config: OneDriveConfig,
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

    fn drive_root_prefix(&self) -> String {
        let base = self.config.api_base_url.trim_end_matches('/');
        if self.config.use_app_folder {
            format!("{base}/me/drive/special/approot")
        } else {
            format!("{base}/me/drive/root")
        }
    }

    fn item_path(&self, rel: &str) -> Result<String, ProviderError> {
        if rel.contains("..") {
            return Err(ProviderError::InvalidPath {
                path: rel.to_string(),
                reason: "path traversal forbidden".to_string(),
            });
        }
        Ok(join_remote(&self.config.base_path, rel))
    }

    fn item_url(&self, rel: &str, suffix: &str) -> Result<String, ProviderError> {
        let full = self.item_path(rel)?;
        let encoded = encode_path_segments(&full);
        let root = self.drive_root_prefix();
        if encoded.is_empty() {
            Ok(format!("{root}{suffix}"))
        } else {
            Ok(format!("{root}:/{encoded}:{suffix}"))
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

    async fn list_recursive(
        &self,
        logical_prefix: &str,
        out: &mut Vec<ObjectMeta>,
    ) -> Result<(), ProviderError> {
        let url = self.item_url(logical_prefix, "/children")?;
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_graph_error(status, &body, logical_prefix));
        }

        if let Some(items) = body.get("value").and_then(|v| v.as_array()) {
            for item in items {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let child_path = join_remote(logical_prefix, name);
                if item.get("folder").is_some() {
                    Box::pin(self.list_recursive(&child_path, out)).await?;
                } else {
                    out.push(parse_graph_meta(&child_path, item));
                }
            }
        }
        Ok(())
    }
}

#[async_trait]
impl StorageProvider for OneDriveProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Microsoft OneDrive (Graph API)".to_string(),
            lock_guarantee: LockGuarantee::StrongExclusive,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: Some(250 * 1024 * 1024),
            limitation_notes: "Natively supports atomic create-if-absent (@microsoft.graph.conflictBehavior=fail) and If-Match eTag CAS for lock renewal, takeover, and owner-only release. Requires a BYO Microsoft Entra App Client ID.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let url = format!(
            "{}/me/drive",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_graph_error(status, &body, &url));
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let mut out = Vec::new();
        self.list_recursive(prefix.trim().trim_matches('/'), &mut out)
            .await?;
        Ok(out)
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        let url = self.item_url(path, "")?;
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_graph_error(status, &body, path));
        }
        Ok(Some(parse_graph_meta(path, &body)))
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let Some(meta) = self.head(path).await? else {
            return Ok(None);
        };
        let url = self.item_url(path, "/content")?;
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = resp.status();
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_graph_error(status, &body, path));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Some((bytes, meta)))
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        if data.len() as u64 > ONEDRIVE_SIMPLE_UPLOAD_LIMIT {
            return self.write_large_upload_session(path, data, condition).await;
        }

        let (url, if_match): (String, Option<String>) = match &condition {
            WriteCondition::IfAbsent => (
                format!(
                    "{}?@microsoft.graph.conflictBehavior=fail",
                    self.item_url(path, "/content")?
                ),
                None,
            ),
            WriteCondition::IfMatch(etag) => (
                self.item_url(path, "/content")?,
                Some(etag.clone()),
            ),
            WriteCondition::Unconditional => (
                format!(
                    "{}?@microsoft.graph.conflictBehavior=replace",
                    self.item_url(path, "/content")?
                ),
                None,
            ),
        };

        let resp = self
            .send_authed(|c, tok| {
                let mut req = c
                    .put(&url)
                    .bearer_auth(tok)
                    .header("Content-Type", "application/octet-stream")
                    .body(data.clone());
                if let Some(ref etag) = if_match {
                    req = req.header("If-Match", etag);
                }
                req
            })
            .await?;

        let status = resp.status();
        if matches!(condition, WriteCondition::IfAbsent) && status == StatusCode::CONFLICT {
            return Err(ProviderError::AlreadyExists {
                path: path.to_string(),
            });
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(ProviderError::PreconditionFailed {
                path: path.to_string(),
            });
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_graph_error(status, &body, path));
        }
        Ok(parse_graph_meta(path, &body))
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let url = self.item_url(path, "")?;
        let resp = self
            .send_authed(|c, tok| {
                let mut req = c.delete(&url).bearer_auth(tok);
                if let Some(etag) = expected_etag {
                    req = req.header("If-Match", etag);
                }
                req
            })
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(());
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(ProviderError::PreconditionFailed {
                path: path.to_string(),
            });
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_graph_error(status, &body, path));
        }
        Ok(())
    }
}

impl OneDriveProvider {
    /// Resumable chunked upload session for payloads > 4 MiB on Microsoft Graph.
    async fn write_large_upload_session(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let session_url = self.item_url(path, "/createUploadSession")?;
        let behavior = match condition {
            WriteCondition::IfAbsent => "fail",
            _ => "replace",
        };
        let payload = serde_json::json!({
            "item": {
                "@microsoft.graph.conflictBehavior": behavior
            }
        });
        let resp = self
            .send_authed(|c, tok| c.post(&session_url).bearer_auth(tok).json(&payload))
            .await?;
        let status = resp.status();
        if matches!(condition, WriteCondition::IfAbsent) && status == StatusCode::CONFLICT {
            return Err(ProviderError::AlreadyExists {
                path: path.to_string(),
            });
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_graph_error(status, &body, path));
        }
        let upload_url = body
            .get("uploadUrl")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("OneDrive upload session missing uploadUrl".into()))?
            .to_string();

        // Upload in 3.2 MiB chunks (multiple of 320 KiB required by Graph API)
        const CHUNK: usize = 320 * 1024 * 10;
        let total = data.len();
        let mut offset = 0usize;
        let mut final_body = serde_json::Value::Null;
        while offset < total {
            let end = (offset + CHUNK).min(total);
            let slice = data.slice(offset..end);
            let range = format!("bytes {offset}-{}/{total}", end - 1);
            let put_resp = self
                .client
                .put(&upload_url)
                .header("Content-Range", range)
                .body(slice)
                .send()
                .await
                .map_err(|e| ProviderError::Network(e.to_string()))?;
            let put_status = put_resp.status();
            let put_json: serde_json::Value = put_resp.json().await.unwrap_or_default();
            if !put_status.is_success() {
                return Err(map_graph_error(put_status, &put_json, path));
            }
            final_body = put_json;
            offset = end;
        }
        Ok(parse_graph_meta(path, &final_body))
    }
}

fn parse_graph_meta(path: &str, v: &serde_json::Value) -> ObjectMeta {
    ObjectMeta {
        path: path.to_string(),
        size: v.get("size").and_then(|n| n.as_u64()).unwrap_or(0),
        etag: v
            .get("eTag")
            .or_else(|| v.get("cTag"))
            .and_then(|s| s.as_str())
            .map(ToString::to_string),
        modified_at: v
            .get("lastModifiedDateTime")
            .and_then(|s| s.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc)),
    }
}

fn encode_path_segments(path: &str) -> String {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

fn map_graph_error(status: StatusCode, body: &serde_json::Value, path: &str) -> ProviderError {
    let msg = body
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|v| v.as_str())
        .unwrap_or("Microsoft Graph API error")
        .to_string();
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::AuthFailed(msg),
        StatusCode::NOT_FOUND => ProviderError::NotFound {
            path: path.to_string(),
        },
        StatusCode::PRECONDITION_FAILED => ProviderError::PreconditionFailed {
            path: path.to_string(),
        },
        StatusCode::CONFLICT => ProviderError::AlreadyExists {
            path: path.to_string(),
        },
        _ => ProviderError::Network(format!("HTTP {status}: {msg}")),
    }
}
