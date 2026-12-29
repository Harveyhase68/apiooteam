use apio_domain::ProjectId;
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

pub const DEFAULT_GITHUB_API_URL: &str = "https://api.github.com";
pub const GITHUB_MAX_BLOB_BYTES: u64 = 100 * 1024 * 1024; // 100 MiB GitHub limit

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubConfig {
    pub owner: String,
    pub repo: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default)]
    pub base_path: String,
    #[serde(default = "default_github_api_url")]
    pub api_base_url: String,
}

fn default_branch() -> String {
    "main".to_string()
}

fn default_github_api_url() -> String {
    DEFAULT_GITHUB_API_URL.to_string()
}

/// GitHub `StorageProvider` (ADR-005):
/// - Locking via isolated Git refs (`refs/apiooteam/locks/<project-uuid>`) using atomic
///   Git ref Create-If-Absent (`POST /git/refs`) and fast-forward CAS (`PATCH /git/refs` with `force: false`).
/// - Atomic multi-file sync commits via Git Data API (`blobs` -> `trees` -> `commits` -> `refs/heads/<branch>`).
pub struct GitHubProvider {
    id: String,
    config: GitHubConfig,
    token: String,
    client: Client,
}

impl GitHubProvider {
    pub fn new(
        id: impl Into<String>,
        config: GitHubConfig,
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

    fn api_url(&self, suffix: &str) -> String {
        let base = self.config.api_base_url.trim_end_matches('/');
        format!(
            "{base}/repos/{}/{}/{}",
            self.config.owner.trim(),
            self.config.repo.trim(),
            suffix.trim_start_matches('/')
        )
    }

    fn repo_path(&self, rel: &str) -> String {
        join_remote(&self.config.base_path, rel)
    }

    fn lock_ref_suffix(project_id: ProjectId) -> String {
        format!("apiooteam/locks/{project_id}")
    }

    fn auth_headers(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let mut r = req
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if !self.token.is_empty() {
            r = r.bearer_auth(&self.token);
        }
        r
    }

    async fn create_blob(&self, data: &[u8]) -> Result<String, ProviderError> {
        let resp = self
            .auth_headers(self.client.post(self.api_url("git/blobs")))
            .json(&json!({
                "content": BASE64.encode(data),
                "encoding": "base64"
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_github_error(status, &body, "git/blobs"));
        }
        body.get("sha")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
            .ok_or_else(|| ProviderError::Network("missing blob sha in GitHub response".into()))
    }

    async fn read_blob(&self, sha: &str) -> Result<Bytes, ProviderError> {
        let resp = self
            .auth_headers(self.client.get(self.api_url(&format!("git/blobs/{sha}"))))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(map_github_error(status, &body, sha));
        }
        let content_b64 = body
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .replace(['\n', '\r'], "");
        let decoded = BASE64
            .decode(content_b64)
            .map_err(|e| ProviderError::Io(format!("invalid GitHub base64 blob: {e}")))?;
        Ok(Bytes::from(decoded))
    }
}

#[async_trait]
impl StorageProvider for GitHubProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "GitHub Repository".to_string(),
            lock_guarantee: LockGuarantee::StrongExclusive,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: true,
            supports_streaming_io: false,
            max_single_upload_bytes: Some(GITHUB_MAX_BLOB_BYTES),
            limitation_notes: "Uses isolated Git refs (refs/apiooteam/locks/<project-uuid>) with atomic Git ref CAS for locking and single atomic Git Tree commits for data sync. Max 100 MiB per Git blob.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let base = self.config.api_base_url.trim_end_matches('/');
        let url = format!(
            "{base}/repos/{}/{}",
            self.config.owner.trim(),
            self.config.repo.trim()
        );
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
                    .unwrap_or("GitHub authentication failed")
                    .to_string(),
            ));
        }
        if !status.is_success() {
            return Err(map_github_error(status, &body, &url));
        }
        if body
            .get("permissions")
            .and_then(|p| p.get("push"))
            .and_then(|v| v.as_bool())
            == Some(false)
        {
            return Err(ProviderError::AuthFailed(
                "GitHub token does not have push permission on this repository".to_string(),
            ));
        }
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let full = self.repo_path(prefix);
        let url = self.api_url(&format!(
            "contents/{}?ref={}",
            encode_path_segments(&full),
            url::form_urlencoded::byte_serialize(self.config.branch.as_bytes()).collect::<String>()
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
            return Err(map_github_error(status, &body, &full));
        }
        let mut out = Vec::new();
        if let Some(arr) = body.as_array() {
            for item in arr {
                if item.get("type").and_then(|v| v.as_str()) == Some("file") {
                    out.push(ObjectMeta {
                        path: item
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                        etag: item
                            .get("sha")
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
            "contents/{}?ref={}",
            encode_path_segments(&full),
            url::form_urlencoded::byte_serialize(self.config.branch.as_bytes()).collect::<String>()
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
            return Err(map_github_error(status, &body, &full));
        }
        Ok(Some(ObjectMeta {
            path: path.to_string(),
            size: body.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
            etag: body
                .get("sha")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            modified_at: None,
        }))
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let full = self.repo_path(path);
        let url = self.api_url(&format!(
            "contents/{}?ref={}",
            encode_path_segments(&full),
            url::form_urlencoded::byte_serialize(self.config.branch.as_bytes()).collect::<String>()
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
            return Err(map_github_error(status, &body, &full));
        }

        let sha = body
            .get("sha")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let size = body.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

        let bytes = if let Some(content_str) = body.get("content").and_then(|v| v.as_str()) {
            let cleaned = content_str.replace(['\n', '\r'], "");
            Bytes::from(
                BASE64
                    .decode(cleaned)
                    .map_err(|e| ProviderError::Io(format!("invalid GitHub base64: {e}")))?,
            )
        } else if let Some(ref blob_sha) = sha {
            // Files > 1 MiB omit inline content in /contents and require /git/blobs/:sha
            self.read_blob(blob_sha).await?
        } else {
            Bytes::new()
        };

        Ok(Some((
            bytes,
            ObjectMeta {
                path: path.to_string(),
                size,
                etag: sha,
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
        if data.len() as u64 > GITHUB_MAX_BLOB_BYTES {
            return Err(ProviderError::PayloadTooLarge {
                path: path.to_string(),
                size: data.len() as u64,
                limit: GITHUB_MAX_BLOB_BYTES,
            });
        }
        let full = self.repo_path(path);
        let url = self.api_url(&format!("contents/{}", encode_path_segments(&full)));

        let existing_sha = match &condition {
            WriteCondition::IfAbsent => None,
            WriteCondition::IfMatch(sha) => Some(sha.clone()),
            WriteCondition::Unconditional => self.head(path).await?.and_then(|m| m.etag),
        };

        let mut payload = json!({
            "message": format!("ApiOTeam update {full}"),
            "content": BASE64.encode(&data),
            "branch": self.config.branch,
        });
        if let Some(sha) = existing_sha {
            payload["sha"] = json!(sha);
        }

        let resp = self
            .auth_headers(self.client.put(&url))
            .json(&payload)
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !status.is_success() {
            if matches!(condition, WriteCondition::IfAbsent)
                && (status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::CONFLICT)
            {
                return Err(ProviderError::AlreadyExists {
                    path: path.to_string(),
                });
            }
            if status == StatusCode::CONFLICT || status == StatusCode::UNPROCESSABLE_ENTITY {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
            return Err(map_github_error(status, &body, &full));
        }

        let new_sha = body
            .get("content")
            .and_then(|c| c.get("sha"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        Ok(ObjectMeta {
            path: path.to_string(),
            size: data.len() as u64,
            etag: new_sha,
            modified_at: None,
        })
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let sha = match expected_etag {
            Some(s) => s.to_string(),
            None => match self.head(path).await?.and_then(|m| m.etag) {
                Some(s) => s,
                None => return Ok(()),
            },
        };
        let full = self.repo_path(path);
        let url = self.api_url(&format!("contents/{}", encode_path_segments(&full)));
        let resp = self
            .auth_headers(self.client.delete(&url))
            .json(&json!({
                "message": format!("ApiOTeam delete {full}"),
                "sha": sha,
                "branch": self.config.branch,
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(());
        }
        if status == StatusCode::CONFLICT {
            return Err(ProviderError::PreconditionFailed {
                path: path.to_string(),
            });
        }
        if !status.is_success() {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_github_error(status, &body, &full));
        }
        Ok(())
    }

    /// Commits all changed entity files, assets, tombstones, and manifests in ONE atomic Git commit
    /// via GitHub's Git Data API (blobs -> tree -> commit -> ref CAS).
    async fn commit_batch(&self, ops: Vec<BatchOp>, message: &str) -> Result<(), ProviderError> {
        if ops.is_empty() {
            return Ok(());
        }

        // 1. Get current branch HEAD commit SHA
        let ref_url = self.api_url(&format!("git/ref/heads/{}", self.config.branch));
        let ref_resp = self
            .auth_headers(self.client.get(&ref_url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let ref_status = ref_resp.status();
        let ref_body: serde_json::Value = ref_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !ref_status.is_success() {
            return Err(map_github_error(ref_status, &ref_body, &ref_url));
        }
        let base_commit_sha = ref_body
            .get("object")
            .and_then(|o| o.get("sha"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing HEAD commit sha".into()))?
            .to_string();

        // 2. Get base tree SHA
        let commit_url = self.api_url(&format!("git/commits/{base_commit_sha}"));
        let commit_resp = self
            .auth_headers(self.client.get(&commit_url))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let commit_body: serde_json::Value = commit_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let base_tree_sha = commit_body
            .get("tree")
            .and_then(|t| t.get("sha"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing base tree sha".into()))?
            .to_string();

        // 3. Upload blobs and construct tree entries
        let mut tree_entries = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                BatchOp::Put { path, data } => {
                    if data.len() as u64 > GITHUB_MAX_BLOB_BYTES {
                        return Err(ProviderError::PayloadTooLarge {
                            path,
                            size: data.len() as u64,
                            limit: GITHUB_MAX_BLOB_BYTES,
                        });
                    }
                    let blob_sha = self.create_blob(&data).await?;
                    tree_entries.push(json!({
                        "path": self.repo_path(&path),
                        "mode": "100644",
                        "type": "blob",
                        "sha": blob_sha
                    }));
                }
                BatchOp::Delete { path } => {
                    tree_entries.push(json!({
                        "path": self.repo_path(&path),
                        "mode": "100644",
                        "type": "blob",
                        "sha": serde_json::Value::Null
                    }));
                }
            }
        }

        // 4. Create new tree
        let tree_resp = self
            .auth_headers(self.client.post(self.api_url("git/trees")))
            .json(&json!({
                "base_tree": base_tree_sha,
                "tree": tree_entries
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let tree_status = tree_resp.status();
        let tree_body: serde_json::Value = tree_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !tree_status.is_success() {
            return Err(map_github_error(tree_status, &tree_body, "git/trees"));
        }
        let new_tree_sha = tree_body
            .get("sha")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing new tree sha".into()))?
            .to_string();

        // 5. Create commit
        let new_commit_resp = self
            .auth_headers(self.client.post(self.api_url("git/commits")))
            .json(&json!({
                "message": message,
                "tree": new_tree_sha,
                "parents": [base_commit_sha]
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let new_commit_status = new_commit_resp.status();
        let new_commit_body: serde_json::Value = new_commit_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if !new_commit_status.is_success() {
            return Err(map_github_error(
                new_commit_status,
                &new_commit_body,
                "git/commits",
            ));
        }
        let new_commit_sha = new_commit_body
            .get("sha")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing new commit sha".into()))?
            .to_string();

        // 6. Fast-forward branch ref atomically (force: false guarantees CAS!)
        let patch_url = self.api_url(&format!("git/refs/heads/{}", self.config.branch));
        let patch_resp = self
            .auth_headers(self.client.patch(&patch_url))
            .json(&json!({
                "sha": new_commit_sha,
                "force": false
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let patch_status = patch_resp.status();
        if patch_status == StatusCode::UNPROCESSABLE_ENTITY || patch_status == StatusCode::CONFLICT
        {
            return Err(ProviderError::PreconditionFailed {
                path: format!("refs/heads/{}", self.config.branch),
            });
        }
        if !patch_status.is_success() {
            let body: serde_json::Value = patch_resp.json().await.unwrap_or_default();
            return Err(map_github_error(patch_status, &body, &patch_url));
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Isolated Git Ref Locking (ADR-005): refs/apiooteam/locks/<project-uuid>
    // -------------------------------------------------------------------------

    async fn read_lock_bytes(
        &self,
        project_id: ProjectId,
    ) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let ref_suffix = Self::lock_ref_suffix(project_id);
        let url = self.api_url(&format!("git/ref/{ref_suffix}"));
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
            return Err(map_github_error(status, &body, &ref_suffix));
        }
        let commit_sha = body
            .get("object")
            .and_then(|o| o.get("sha"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing lock ref commit sha".into()))?
            .to_string();

        // Read lock commit -> tree -> sync.lock blob
        let commit_resp = self
            .auth_headers(
                self.client
                    .get(self.api_url(&format!("git/commits/{commit_sha}"))),
            )
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let commit_body: serde_json::Value = commit_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let tree_sha = commit_body
            .get("tree")
            .and_then(|t| t.get("sha"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing lock commit tree sha".into()))?;

        let tree_resp = self
            .auth_headers(
                self.client
                    .get(self.api_url(&format!("git/trees/{tree_sha}"))),
            )
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let tree_body: serde_json::Value = tree_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let blob_sha = tree_body
            .get("tree")
            .and_then(|t| t.as_array())
            .and_then(|arr| arr.first())
            .and_then(|entry| entry.get("sha"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing sync.lock blob in lock tree".into()))?;

        let bytes = self.read_blob(blob_sha).await?;
        let size = bytes.len() as u64;
        Ok(Some((
            bytes,
            ObjectMeta {
                path: format!("refs/{ref_suffix}"),
                size,
                etag: Some(commit_sha),
                modified_at: None,
            },
        )))
    }

    async fn write_lock_bytes(
        &self,
        project_id: ProjectId,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let ref_suffix = Self::lock_ref_suffix(project_id);
        let blob_sha = self.create_blob(&data).await?;

        // Create single-file tree containing sync.lock
        let tree_resp = self
            .auth_headers(self.client.post(self.api_url("git/trees")))
            .json(&json!({
                "tree": [{
                    "path": "sync.lock",
                    "mode": "100644",
                    "type": "blob",
                    "sha": blob_sha
                }]
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let tree_body: serde_json::Value = tree_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let tree_sha = tree_body
            .get("sha")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing lock tree sha".into()))?
            .to_string();

        let parents: Vec<String> = match &condition {
            WriteCondition::IfMatch(parent_sha) => vec![parent_sha.clone()],
            _ => Vec::new(),
        };

        let commit_resp = self
            .auth_headers(self.client.post(self.api_url("git/commits")))
            .json(&json!({
                "message": format!("ApiOTeam lock {project_id}"),
                "tree": tree_sha,
                "parents": parents
            }))
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let commit_body: serde_json::Value = commit_resp
            .json()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        let commit_sha = commit_body
            .get("sha")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ProviderError::Network("missing lock commit sha".into()))?
            .to_string();

        match condition {
            WriteCondition::IfAbsent => {
                let resp = self
                    .auth_headers(self.client.post(self.api_url("git/refs")))
                    .json(&json!({
                        "ref": format!("refs/{ref_suffix}"),
                        "sha": commit_sha
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?;
                let status = resp.status();
                if status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::CONFLICT {
                    return Err(ProviderError::AlreadyExists {
                        path: format!("refs/{ref_suffix}"),
                    });
                }
                if !status.is_success() {
                    let body: serde_json::Value = resp.json().await.unwrap_or_default();
                    return Err(map_github_error(status, &body, &ref_suffix));
                }
            }
            WriteCondition::IfMatch(_) => {
                // Fast-forward only (force: false): succeeds ONLY if current ref == parent_sha!
                let resp = self
                    .auth_headers(
                        self.client
                            .patch(self.api_url(&format!("git/refs/{ref_suffix}"))),
                    )
                    .json(&json!({
                        "sha": commit_sha,
                        "force": false
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?;
                let status = resp.status();
                if status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::CONFLICT {
                    return Err(ProviderError::PreconditionFailed {
                        path: format!("refs/{ref_suffix}"),
                    });
                }
                if !status.is_success() {
                    let body: serde_json::Value = resp.json().await.unwrap_or_default();
                    return Err(map_github_error(status, &body, &ref_suffix));
                }
            }
            WriteCondition::Unconditional => {
                let resp = self
                    .auth_headers(
                        self.client
                            .patch(self.api_url(&format!("git/refs/{ref_suffix}"))),
                    )
                    .json(&json!({
                        "sha": commit_sha,
                        "force": true
                    }))
                    .send()
                    .await
                    .map_err(|e| ProviderError::Network(e.to_string()))?;
                if resp.status() == StatusCode::NOT_FOUND
                    || resp.status() == StatusCode::UNPROCESSABLE_ENTITY
                {
                    let create = self
                        .auth_headers(self.client.post(self.api_url("git/refs")))
                        .json(&json!({
                            "ref": format!("refs/{ref_suffix}"),
                            "sha": commit_sha
                        }))
                        .send()
                        .await
                        .map_err(|e| ProviderError::Network(e.to_string()))?;
                    if !create.status().is_success() {
                        let status = create.status();
                        let body: serde_json::Value = create.json().await.unwrap_or_default();
                        return Err(map_github_error(status, &body, &ref_suffix));
                    }
                }
            }
        }

        Ok(ObjectMeta {
            path: format!("refs/{ref_suffix}"),
            size: data.len() as u64,
            etag: Some(commit_sha),
            modified_at: None,
        })
    }

    async fn delete_lock(
        &self,
        project_id: ProjectId,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        if let Some(exp) = expected_etag {
            if let Some((_, cur)) = self.read_lock_bytes(project_id).await? {
                if cur.etag.as_deref() != Some(exp) {
                    return Err(ProviderError::PreconditionFailed {
                        path: cur.path,
                    });
                }
            } else {
                return Ok(());
            }
        }

        let ref_suffix = Self::lock_ref_suffix(project_id);
        let resp = self
            .auth_headers(
                self.client
                    .delete(self.api_url(&format!("git/refs/{ref_suffix}"))),
            )
            .send()
            .await
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            return Err(map_github_error(status, &body, &ref_suffix));
        }
        Ok(())
    }
}

fn encode_path_segments(path: &str) -> String {
    path.split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

fn map_github_error(status: StatusCode, body: &serde_json::Value, path: &str) -> ProviderError {
    let msg = body
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("GitHub API error")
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
