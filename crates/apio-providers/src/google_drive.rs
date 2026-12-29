use crate::oauth::{CloudOAuthProfile, CloudTokenSource};
use apio_sync::{
    LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider, WriteCondition,
};
use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

pub const DEFAULT_GDRIVE_API_URL: &str = "https://www.googleapis.com/drive/v3";
pub const DEFAULT_GDRIVE_UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3";
const GDRIVE_FOLDER_MIME: &str = "application/vnd.google-apps.folder";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleDriveConfig {
    /// User-supplied BYO Google OAuth 2.0 Client ID (Desktop App type, ADR-006).
    #[serde(default)]
    pub client_id: String,
    /// Optional OAuth Client Secret (Google Desktop OAuth clients sometimes require it alongside PKCE).
    #[serde(default)]
    pub client_secret: Option<String>,
    /// Parent folder ID in Google Drive (default `"root"`).
    #[serde(default = "default_root_folder_id")]
    pub root_folder_id: String,
    /// Subfolder name created inside `root_folder_id` (default `"ApiOTeam"`).
    #[serde(default = "default_root_folder_name")]
    pub root_folder_name: String,
    #[serde(default = "default_gdrive_api_url")]
    pub api_base_url: String,
    #[serde(default = "default_gdrive_upload_url")]
    pub upload_base_url: String,
}

fn default_root_folder_id() -> String {
    "root".to_string()
}

fn default_root_folder_name() -> String {
    "ApiOTeam".to_string()
}

fn default_gdrive_api_url() -> String {
    DEFAULT_GDRIVE_API_URL.to_string()
}

fn default_gdrive_upload_url() -> String {
    DEFAULT_GDRIVE_UPLOAD_URL.to_string()
}

impl GoogleDriveConfig {
    pub fn oauth_profile(&self) -> CloudOAuthProfile {
        CloudOAuthProfile {
            provider_label: "Google Drive",
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            token_url: "https://oauth2.googleapis.com/token".to_string(),
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            scopes: vec!["https://www.googleapis.com/auth/drive.file".to_string()],
            extra_auth_params: vec![
                ("access_type".to_string(), "offline".to_string()),
                ("prompt".to_string(), "consent".to_string()),
            ],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveFileItem {
    id: String,
    name: String,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    md5_checksum: Option<String>,
    #[serde(default)]
    modified_time: Option<String>,
    #[serde(default)]
    mime_type: Option<String>,
}

impl DriveFileItem {
    fn etag(&self) -> Option<String> {
        self.version.clone().or_else(|| self.md5_checksum.clone())
    }

    fn size_u64(&self) -> u64 {
        self.size
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    }

    fn modified_dt(&self) -> Option<DateTime<Utc>> {
        self.modified_time
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
    }
}

/// Google Drive v3 REST API `StorageProvider`:
/// - Uses `If-Match` / Drive `version` checks for conditional updates and deletes.
/// - Because Google Drive allows duplicate filenames in the same folder, `WriteCondition::IfAbsent`
///   performs an immediate post-create duplicate-file scan ordered by `createdTime ASC, id ASC`
///   and deletes its own duplicate + yields `AlreadyExists` if an older file won the race.
pub struct GoogleDriveProvider {
    id: String,
    config: GoogleDriveConfig,
    tokens: Arc<CloudTokenSource>,
    client: Client,
    folder_cache: RwLock<HashMap<(String, String), String>>,
}

impl GoogleDriveProvider {
    pub fn new(
        id: impl Into<String>,
        config: GoogleDriveConfig,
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
            folder_cache: RwLock::new(HashMap::new()),
        })
    }

    async fn bearer(&self) -> Result<String, ProviderError> {
        self.tokens.get_valid_token().await
    }

    async fn send_authed(
        &self,
        build: impl Fn(&Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, ProviderError> {
        let token = self.bearer().await?;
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

    fn split_segments(&self, path: &str) -> Result<(Vec<String>, String), ProviderError> {
        let mut segs: Vec<String> = Vec::new();
        let root_name = self.config.root_folder_name.trim().trim_matches('/');
        if !root_name.is_empty() {
            segs.push(root_name.to_string());
        }
        for part in path.trim().trim_matches('/').split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." {
                return Err(ProviderError::InvalidPath {
                    path: path.to_string(),
                    reason: "path traversal forbidden".to_string(),
                });
            }
            segs.push(part.to_string());
        }
        let filename = segs.pop().ok_or_else(|| ProviderError::InvalidPath {
            path: path.to_string(),
            reason: "empty path".to_string(),
        })?;
        Ok((segs, filename))
    }

    async fn find_children_by_name(
        &self,
        parent_id: &str,
        name: &str,
        folders_only: bool,
    ) -> Result<Vec<DriveFileItem>, ProviderError> {
        let escaped = name.replace('\'', "\\'");
        let mime_clause = if folders_only {
            format!(" and mimeType = '{GDRIVE_FOLDER_MIME}'")
        } else {
            format!(" and mimeType != '{GDRIVE_FOLDER_MIME}'")
        };
        let q = format!(
            "'{parent_id}' in parents and name = '{escaped}' and trashed = false{mime_clause}"
        );
        let url = format!(
            "{}/files?q={}&fields=files(id,name,size,version,md5Checksum,modifiedTime,mimeType)&orderBy=createdTime%20asc&pageSize=100",
            self.config.api_base_url.trim_end_matches('/'),
            url_encode(&q)
        );
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gdrive_error(status, &body, name));
        }
        let mut files: Vec<DriveFileItem> = serde_json::from_value(
            body.get("files")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Array(Vec::new())),
        )
        .map_err(|e| ProviderError::Io(e.to_string()))?;
        // Stable tie-breaker by id in case createdTime timestamps are identical
        files.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(files)
    }

    async fn resolve_folder_chain(
        &self,
        folders: &[String],
        create_missing: bool,
    ) -> Result<Option<String>, ProviderError> {
        let mut current = self.config.root_folder_id.trim().to_string();
        if current.is_empty() {
            current = "root".to_string();
        }
        for folder in folders {
            let cache_key = (current.clone(), folder.clone());
            if let Some(cached) = self.folder_cache.read().await.get(&cache_key).cloned() {
                current = cached;
                continue;
            }
            let existing = self.find_children_by_name(&current, folder, true).await?;
            if let Some(first) = existing.first() {
                self.folder_cache
                    .write()
                    .await
                    .insert(cache_key, first.id.clone());
                current = first.id.clone();
                continue;
            }
            if !create_missing {
                return Ok(None);
            }
            let url = format!(
                "{}/files?fields=id,name",
                self.config.api_base_url.trim_end_matches('/')
            );
            let meta = json!({
                "name": folder,
                "mimeType": GDRIVE_FOLDER_MIME,
                "parents": [current]
            });
            let resp = self
                .send_authed(|c, tok| c.post(&url).bearer_auth(tok).json(&meta))
                .await?;
            let status = resp.status();
            let body: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| ProviderError::Network(e.to_string()))?;
            if !status.is_success() {
                return Err(map_gdrive_error(status, &body, folder));
            }
            let new_id = body
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ProviderError::Network("Google Drive folder creation missing id".into()))?
                .to_string();
            self.folder_cache
                .write()
                .await
                .insert(cache_key, new_id.clone());
            current = new_id;
        }
        Ok(Some(current))
    }

    async fn create_file_multipart(
        &self,
        parent_id: &str,
        filename: &str,
        data: &[u8],
    ) -> Result<DriveFileItem, ProviderError> {
        let boundary = format!("apio_boundary_{}", uuid::Uuid::now_v7().simple());
        let meta_json = serde_json::to_string(&json!({
            "name": filename,
            "parents": [parent_id]
        }))
        .map_err(|e| ProviderError::Io(e.to_string()))?;

        let mut payload = Vec::with_capacity(meta_json.len() + data.len() + 256);
        payload.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta_json}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        payload.extend_from_slice(data);
        payload.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let url = format!(
            "{}/files?uploadType=multipart&fields=id,name,size,version,md5Checksum,modifiedTime,mimeType",
            self.config.upload_base_url.trim_end_matches('/')
        );
        let content_type = format!("multipart/related; boundary={boundary}");
        let body_bytes = Bytes::from(payload);

        let resp = self
            .send_authed(|c, tok| {
                c.post(&url)
                    .bearer_auth(tok)
                    .header("Content-Type", &content_type)
                    .body(body_bytes.clone())
            })
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gdrive_error(status, &body, filename));
        }
        serde_json::from_value(body).map_err(|e| ProviderError::Io(e.to_string()))
    }

    async fn update_file_media(
        &self,
        file_id: &str,
        data: Bytes,
        if_match: Option<&str>,
    ) -> Result<DriveFileItem, ProviderError> {
        let url = format!(
            "{}/files/{file_id}?uploadType=media&fields=id,name,size,version,md5Checksum,modifiedTime,mimeType",
            self.config.upload_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| {
                let mut req = c
                    .patch(&url)
                    .bearer_auth(tok)
                    .header("Content-Type", "application/octet-stream")
                    .body(data.clone());
                if let Some(etag) = if_match {
                    req = req.header("If-Match", etag);
                }
                req
            })
            .await?;
        let status = resp.status();
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(ProviderError::PreconditionFailed {
                path: file_id.to_string(),
            });
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gdrive_error(status, &body, file_id));
        }
        serde_json::from_value(body).map_err(|e| ProviderError::Io(e.to_string()))
    }

    async fn delete_by_id(
        &self,
        file_id: &str,
        if_match: Option<&str>,
    ) -> Result<(), ProviderError> {
        let url = format!(
            "{}/files/{file_id}",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| {
                let mut req = c.delete(&url).bearer_auth(tok);
                if let Some(etag) = if_match {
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
                path: file_id.to_string(),
            });
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_gdrive_error(status, &body, file_id));
        }
        Ok(())
    }

    async fn list_recursive(
        &self,
        folder_id: &str,
        logical_prefix: &str,
        out: &mut Vec<ObjectMeta>,
    ) -> Result<(), ProviderError> {
        let q = format!("'{folder_id}' in parents and trashed = false");
        let url = format!(
            "{}/files?q={}&fields=files(id,name,size,version,md5Checksum,modifiedTime,mimeType)&pageSize=1000",
            self.config.api_base_url.trim_end_matches('/'),
            url_encode(&q)
        );
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gdrive_error(status, &body, logical_prefix));
        }
        let items: Vec<DriveFileItem> = serde_json::from_value(
            body.get("files")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Array(Vec::new())),
        )
        .map_err(|e| ProviderError::Io(e.to_string()))?;

        for item in items {
            let child_logical = if logical_prefix.is_empty() {
                item.name.clone()
            } else {
                format!("{logical_prefix}/{}", item.name)
            };
            if item.mime_type.as_deref() == Some(GDRIVE_FOLDER_MIME) {
                Box::pin(self.list_recursive(&item.id, &child_logical, out)).await?;
            } else {
                out.push(ObjectMeta {
                    path: child_logical,
                    size: item.size_u64(),
                    etag: item.etag(),
                    modified_at: item.modified_dt(),
                });
            }
        }
        Ok(())
    }
}

#[async_trait]
impl StorageProvider for GoogleDriveProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Google Drive (v3)".to_string(),
            lock_guarantee: LockGuarantee::OptimisticCas,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: Some(5 * 1024 * 1024 * 1024),
            limitation_notes: "Google Drive allows duplicate filenames in the same folder and lacks strict server-side atomic create-if-absent. ApiOTeam uses version/If-Match CAS plus immediate post-create duplicate-lock detection and automatic tie-breaking.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let url = format!(
            "{}/about?fields=user,storageQuota",
            self.config.api_base_url.trim_end_matches('/')
        );
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_gdrive_error(status, &body, &url));
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let mut folders = Vec::new();
        let root_name = self.config.root_folder_name.trim().trim_matches('/');
        if !root_name.is_empty() {
            folders.push(root_name.to_string());
        }
        let clean_prefix = prefix.trim().trim_matches('/');
        if !clean_prefix.is_empty() {
            for seg in clean_prefix.split('/') {
                if !seg.is_empty() && seg != "." {
                    folders.push(seg.to_string());
                }
            }
        }
        let Some(folder_id) = self.resolve_folder_chain(&folders, false).await? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        self.list_recursive(&folder_id, clean_prefix, &mut out)
            .await?;
        Ok(out)
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        let (folders, name) = self.split_segments(path)?;
        let Some(parent_id) = self.resolve_folder_chain(&folders, false).await? else {
            return Ok(None);
        };
        let files = self.find_children_by_name(&parent_id, &name, false).await?;
        Ok(files.first().map(|item| ObjectMeta {
            path: path.to_string(),
            size: item.size_u64(),
            etag: item.etag(),
            modified_at: item.modified_dt(),
        }))
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let (folders, name) = self.split_segments(path)?;
        let Some(parent_id) = self.resolve_folder_chain(&folders, false).await? else {
            return Ok(None);
        };
        let files = self.find_children_by_name(&parent_id, &name, false).await?;
        let Some(item) = files.first() else {
            return Ok(None);
        };

        let url = format!(
            "{}/files/{}?alt=media",
            self.config.api_base_url.trim_end_matches('/'),
            item.id
        );
        let resp = self
            .send_authed(|c, tok| c.get(&url).bearer_auth(tok))
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_gdrive_error(status, &body, path));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let meta = ObjectMeta {
            path: path.to_string(),
            size: bytes.len() as u64,
            etag: item.etag(),
            modified_at: item.modified_dt(),
        };
        Ok(Some((bytes, meta)))
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let (folders, name) = self.split_segments(path)?;
        let parent_id = self
            .resolve_folder_chain(&folders, true)
            .await?
            .ok_or_else(|| ProviderError::Io("failed creating Google Drive parent folder".into()))?;

        let existing = self.find_children_by_name(&parent_id, &name, false).await?;

        let item = match condition {
            WriteCondition::IfAbsent => {
                if !existing.is_empty() {
                    return Err(ProviderError::AlreadyExists {
                        path: path.to_string(),
                    });
                }
                let created = self.create_file_multipart(&parent_id, &name, &data).await?;

                // Google Drive duplicate-lock race guard: immediately re-list and yield if an older file exists!
                let after = self.find_children_by_name(&parent_id, &name, false).await?;
                if after.len() > 1 {
                    if let Some(winner) = after.first() {
                        if winner.id != created.id {
                            let _ = self.delete_by_id(&created.id, None).await;
                            return Err(ProviderError::AlreadyExists {
                                path: path.to_string(),
                            });
                        }
                    }
                }
                created
            }
            WriteCondition::IfMatch(expected) => {
                let Some(target) = existing.first() else {
                    return Err(ProviderError::PreconditionFailed {
                        path: path.to_string(),
                    });
                };
                if target.etag().as_deref() != Some(expected.as_str()) {
                    return Err(ProviderError::PreconditionFailed {
                        path: path.to_string(),
                    });
                }
                self.update_file_media(&target.id, data, Some(&expected))
                    .await?
            }
            WriteCondition::Unconditional => {
                if let Some(target) = existing.first() {
                    self.update_file_media(&target.id, data, None).await?
                } else {
                    self.create_file_multipart(&parent_id, &name, &data).await?
                }
            }
        };

        Ok(ObjectMeta {
            path: path.to_string(),
            size: item.size_u64(),
            etag: item.etag(),
            modified_at: item.modified_dt(),
        })
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let (folders, name) = self.split_segments(path)?;
        let Some(parent_id) = self.resolve_folder_chain(&folders, false).await? else {
            return Ok(());
        };
        let existing = self.find_children_by_name(&parent_id, &name, false).await?;
        let Some(target) = existing.first() else {
            return Ok(());
        };
        if let Some(exp) = expected_etag {
            if target.etag().as_deref() != Some(exp) {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
        }
        self.delete_by_id(&target.id, expected_etag).await
    }
}

fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn map_gdrive_error(status: StatusCode, body: &serde_json::Value, path: &str) -> ProviderError {
    let msg = body
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|v| v.as_str())
        .unwrap_or("Google Drive API error")
        .to_string();
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::AuthFailed(msg),
        StatusCode::NOT_FOUND => ProviderError::NotFound {
            path: path.to_string(),
        },
        StatusCode::PRECONDITION_FAILED => ProviderError::PreconditionFailed {
            path: path.to_string(),
        },
        _ => ProviderError::Network(format!("HTTP {status}: {msg}")),
    }
}
