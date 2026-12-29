use apio_sync::{
    BatchOp, LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider,
    WriteCondition, join_remote,
};
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const DEFAULT_GITLAB_BASE_URL: &str = "https://gitlab.com";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitLabConfig {
    /// Self-hosted or SaaS GitLab base URL (e.g. `https://gitlab.com` or `https://git.company.local`).
    #[serde(default = "default_gitlab_url")]
    pub base_url: String,
    /// Project path with namespace (`group/project`) or numeric project ID.
    pub project_id_or_path: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default)]
    pub base_path: String,
    /// Set true for OAuth Bearer tokens; false (default) sends `PRIVATE-TOKEN` header for PATs.
    #[serde(default)]
    pub use_oauth_bearer: bool,
}

fn default_gitlab_url() -> String {
    DEFAULT_GITLAB_BASE_URL.to_string()
}

fn default_branch() -> String {
    "main".to_string()
}

/// GitLab `StorageProvider`:
/// - Supports gitlab.com and self-hosted GitLab instances.
/// - Atomic multi-action commits via `POST /api/v4/projects/:id/repository/commits`.
/// - Lock files & conditional writes enforced via Repository Files API `last_commit_id` CAS.
pub struct GitLabProvider {
    id: String,
    config: GitLabConfig,
    token: String,
    client: Client,
}

impl GitLabProvider {
    pub fn new(
        id: impl Into<String>,
        config: GitLabConfig,
        token: String,
    ) -> Result<Self, ProviderError> {
        let client = Client::builder()
            .user_agent("ApiOTeam/0.1")
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self {
            id: id.into(),
            config,
            token,
            client,
        })
    }

    fn encoded_project(&self) -> String {
        url::form_urlencoded::byte_serialize(self.config.project_id_or_path.trim().as_bytes())
            .collect()
    }

    fn api_url(&self, suffix: &str) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        format!(
            "{base}/api/v4/projects/{}/{}",
            self.encoded_project(),
            suffix.trim_start_matches('/')
        )
    }

    fn repo_path(&self, rel: &str) -> String {
        join_remote(&self.config.base_path, rel)
    }

    fn auth_headers(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.token.is_empty() {
            return req;
        }
        if self.config.use_oauth_bearer {
            req.bearer_auth(&self.token)
        } else {
            req.header("PRIVATE-TOKEN", &self.token)
        }
    }
}

#[async_trait]
impl StorageProvider for GitLabProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "GitLab Repository".to_string(),
            lock_guarantee: LockGuarantee::StrongExclusive,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: true,
            supports_streaming_io: false,
            max_single_upload_bytes: None,
            limitation_notes: "Supports gitlab.com and self-hosted GitLab. Uses atomic multi-action commits (POST /repository/commits) and last_commit_id CAS on lock files. Max file size depends on instance configuration.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let base = self.config.base_url.trim_end_matches('/');
        let url = format!("{base}/api/v4/projects/{}", self.encoded_project());
        let resp = self
            .auth_headers(self.client.get(&url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(ProviderError::AuthFailed(
                body.get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("GitLab authentication failed")
                    .to_string(),
            ));
        }
        if !status.is_success() {
            return Err(map_gitlab_error(status, &body, &url));
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let full = self.repo_path(prefix);
        let url = self.api_url(&format!(
            "repository/tree?path={}&ref={}&recursive=true&per_page=100",
            url_encode(&full),
            url_encode(&self.config.branch)
        ));
        let resp = self
            .auth_headers(self.client.get(&url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gitlab_error(status, &body, &full));
        }
        let mut out = Vec::new();
        if let Some(arr) = body.as_array() {
            for item in arr {
                if item.get("type").and_then(|v| v.as_str()) == Some("blob") {
                    out.push(ObjectMeta {
                        path: item
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        size: 0,
                        etag: item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string),
                        modified_at: None,
                    });
                }
            }
        }
        Ok(out)
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        let full = self.repo_path(path);
        let url = self.api_url(&format!(
            "repository/files/{}?ref={}",
            url_encode(&full),
            url_encode(&self.config.branch)
        ));
        let resp = self
            .auth_headers(self.client.head(&url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Network(format!(
                "GitLab HEAD {full} failed: HTTP {status}"
            )));
        }
        let etag = resp
            .headers()
            .get("x-gitlab-last-commit-id")
            .or_else(|| resp.headers().get("x-gitlab-blob-id"))
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let size = resp
            .headers()
            .get("x-gitlab-size")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        Ok(Some(ObjectMeta {
            path: path.to_string(),
            size,
            etag,
            modified_at: None,
        }))
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let full = self.repo_path(path);
        let url = self.api_url(&format!(
            "repository/files/{}?ref={}",
            url_encode(&full),
            url_encode(&self.config.branch)
        ));
        let resp = self
            .auth_headers(self.client.get(&url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_gitlab_error(status, &body, &full));
        }

        let content_b64 = body
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .replace(['\n', '\r'], "");
        let raw = BASE64
            .decode(content_b64)
            .map_err(|e| ProviderError::Io(format!("invalid GitLab base64: {e}")))?;
        let etag = body
            .get("last_commit_id")
            .or_else(|| body.get("blob_id"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let size = body
            .get("size")
            .and_then(|v| v.as_u64())
            .unwrap_or(raw.len() as u64);

        Ok(Some((
            Bytes::from(raw),
            ObjectMeta {
                path: path.to_string(),
                size,
                etag,
                modified_at: None,
            },
        )))
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let full = self.repo_path(path);
        let url = self.api_url(&format!("repository/files/{}", url_encode(&full)));
        let b64 = BASE64.encode(&data);

        let resp = match &condition {
            WriteCondition::IfAbsent => {
                self.auth_headers(self.client.post(&url))
                    .json(&json!({
                        "branch": self.config.branch,
                        "encoding": "base64",
                        "content": b64,
                        "commit_message": format!("ApiOTeam create {full}")
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?
            }
            WriteCondition::IfMatch(last_commit_id) => {
                self.auth_headers(self.client.put(&url))
                    .json(&json!({
                        "branch": self.config.branch,
                        "encoding": "base64",
                        "content": b64,
                        "last_commit_id": last_commit_id,
                        "commit_message": format!("ApiOTeam update {full}")
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?
            }
            WriteCondition::Unconditional => {
                let exists = self.head(path).await?.is_some();
                let req = if exists {
                    self.client.put(&url)
                } else {
                    self.client.post(&url)
                };
                self.auth_headers(req)
                    .json(&json!({
                        "branch": self.config.branch,
                        "encoding": "base64",
                        "content": b64,
                        "commit_message": format!("ApiOTeam write {full}")
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?
            }
        };

        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            let msg = body
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_lowercase();
            if matches!(condition, WriteCondition::IfAbsent)
                && (status == StatusCode::BAD_REQUEST || status == StatusCode::CONFLICT)
                && msg.contains("already exists")
            {
                return Err(ProviderError::AlreadyExists {
                    path: path.to_string(),
                });
            }
            if matches!(condition, WriteCondition::IfMatch(_))
                && (status == StatusCode::BAD_REQUEST || status == StatusCode::CONFLICT)
            {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
            return Err(map_gitlab_error(status, &body, &full));
        }

        // Refresh metadata so caller gets the latest commit ID as ETag
        if let Some(meta) = self.head(path).await? {
            return Ok(meta);
        }
        Ok(ObjectMeta {
            path: path.to_string(),
            size: data.len() as u64,
            etag: None,
            modified_at: None,
        })
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let full = self.repo_path(path);
        let url = self.api_url(&format!("repository/files/{}", url_encode(&full)));
        let mut payload = json!({
            "branch": self.config.branch,
            "commit_message": format!("ApiOTeam delete {full}")
        });
        if let Some(lcid) = expected_etag {
            payload["last_commit_id"] = json!(lcid);
        }

        let resp = self
            .auth_headers(self.client.delete(&url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(());
        }
        if status == StatusCode::BAD_REQUEST || status == StatusCode::CONFLICT {
            if expected_etag.is_some() {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_gitlab_error(status, &body, &full));
        }
        Ok(())
    }

    /// Commits all changes atomically via GitLab's multi-action Commits API.
    async fn commit_batch(&self, ops: Vec<BatchOp>, message: &str) -> Result<(), ProviderError> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut actions = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                BatchOp::Put { path, data } => {
                    let exists = self.head(&path).await?.is_some();
                    actions.push(json!({
                        "action": if exists { "update" } else { "create" },
                        "file_path": self.repo_path(&path),
                        "encoding": "base64",
                        "content": BASE64.encode(&data)
                    }));
                }
                BatchOp::Delete { path } => {
                    if self.head(&path).await?.is_some() {
                        actions.push(json!({
                            "action": "delete",
                            "file_path": self.repo_path(&path)
                        }));
                    }
                }
            }
        }
        if actions.is_empty() {
            return Ok(());
        }

        let url = self.api_url("repository/commits");
        let resp = self
            .auth_headers(self.client.post(&url))
            .json(&json!({
                "branch": self.config.branch,
                "commit_message": message,
                "actions": actions
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status();
        if status == StatusCode::CONFLICT {
            return Err(ProviderError::PreconditionFailed {
                path: self.config.branch.clone(),
            });
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_gitlab_error(status, &body, &url));
        }
        Ok(())
    }
}

fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn map_gitlab_error(status: StatusCode, body: &serde_json::Value, path: &str) -> ProviderError {
    let msg = body
        .get("message")
        .or_else(|| body.get("error"))
        .and_then(|v| v.as_str())
        .unwrap_or("GitLab API error")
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
