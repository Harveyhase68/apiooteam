use crate::error::ProviderError;
use apio_domain::ProjectId;
use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockGuarantee {
    /// Atomic exclusive create / Compare-And-Swap enforced by the provider
    /// (Local FS O_EXCL, Git Ref CAS, OneDrive conflictBehavior=fail, Dropbox WriteMode::Add).
    StrongExclusive,
    /// Conditional write via ETag/generation check or post-write read-back verification.
    OptimisticCas,
    /// Asynchronous local-sync-folder daemon (e.g., iCloud Drive); best-effort lease + conflict detection.
    BestEffortEventual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub provider_name: String,
    pub lock_guarantee: LockGuarantee,
    pub supports_create_if_absent: bool,
    pub supports_conditional_update: bool,
    pub supports_atomic_batch_commit: bool,
    pub supports_streaming_io: bool,
    pub max_single_upload_bytes: Option<u64>,
    pub limitation_notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectMeta {
    pub path: String,
    pub size: u64,
    pub etag: Option<String>,
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteCondition {
    /// Unconditional overwrite (used for immutable content-addressed assets or backup snapshots).
    Unconditional,
    /// Fail with `ProviderError::AlreadyExists` if object already exists.
    IfAbsent,
    /// Fail with `ProviderError::PreconditionFailed` if remote ETag/rev differs.
    IfMatch(String),
}

#[derive(Debug, Clone)]
pub enum BatchOp {
    Put { path: String, data: Bytes },
    Delete { path: String },
}

/// Logical lock path inside a repository per ADR-001: `projects/<project-uuid>/sync.lock`.
pub fn project_lock_path(project_id: ProjectId) -> String {
    format!("projects/{project_id}/sync.lock")
}

/// Provider-agnostic storage abstraction implemented by all storage backends
/// (Local FS, NAS, GitHub, GitLab, Google Drive, OneDrive, iCloud Drive, Dropbox).
///
/// The synchronization engine never branches on concrete provider names — it adapts
/// purely through `ProviderCapabilities` and this trait's lock/batch hooks.
#[async_trait]
pub trait StorageProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;

    /// Verify connectivity and credentials without mutating remote state.
    async fn health_check(&self) -> Result<(), ProviderError>;

    /// List objects under a logical relative prefix (e.g., `"projects/<uuid>/requests/"`).
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError>;

    /// Fetch metadata (including ETag/version) without downloading payload.
    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError>;

    /// Read an object along with its current ETag/version.
    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError>;

    /// Write an object with an optional concurrency precondition (`IfAbsent` / `IfMatch`).
    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError>;

    /// Conditional delete (`expected_etag` ensures a client only deletes the version it owns).
    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError>;

    /// Optional atomic multi-file commit hook for Git-based providers (GitHub / GitLab).
    async fn commit_batch(
        &self,
        _ops: Vec<BatchOp>,
        _message: &str,
    ) -> Result<(), ProviderError> {
        Err(ProviderError::UnsupportedOperation)
    }

    // -------------------------------------------------------------------------
    // Lock Storage Primitives (Default: `projects/<uuid>/sync.lock` file;
    // GitHub / GitLab may override to use isolated Git refs per ADR-005).
    // -------------------------------------------------------------------------

    async fn read_lock_bytes(
        &self,
        project_id: ProjectId,
    ) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        self.read_bytes(&project_lock_path(project_id)).await
    }

    async fn write_lock_bytes(
        &self,
        project_id: ProjectId,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        self.write_bytes(&project_lock_path(project_id), data, condition)
            .await
    }

    async fn delete_lock(
        &self,
        project_id: ProjectId,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        self.delete(&project_lock_path(project_id), expected_etag)
            .await
    }
}
