use chrono::{DateTime, Utc};
use thiserror::Error;

/// Storage-layer error returned by `StorageProvider` implementations.
#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("object already exists at path '{path}'")]
    AlreadyExists { path: String },

    #[error("precondition failed (ETag / revision mismatch) at path '{path}'")]
    PreconditionFailed { path: String },

    #[error("object not found at path '{path}'")]
    NotFound { path: String },

    #[error("authentication or permission denied: {0}")]
    AuthFailed(String),

    #[error("network or transport error: {0}")]
    Network(String),

    #[error("invalid storage path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },

    #[error("payload exceeds provider limit ({size} bytes > {limit} bytes) at '{path}'")]
    PayloadTooLarge { path: String, size: u64, limit: u64 },

    #[error("operation not supported by this provider")]
    UnsupportedOperation,

    #[error("storage I/O error: {0}")]
    Io(String),
}

/// High-level synchronization engine error.
#[derive(Debug, Error)]
pub enum SyncError {
    #[error("storage provider error: {0}")]
    Provider(#[from] ProviderError),

    #[error("local SQLite error: {0}")]
    Database(#[from] apio_storage_sqlite::StorageError),

    #[error("repository format error: {0}")]
    RepoFormat(#[from] apio_repo_format::RepoFormatError),

    #[error("content hash error: {0}")]
    Hash(#[from] apio_domain::hash::HashError),

    #[error("project is currently locked by {client_label} (client {client_id}) until {expires_at}")]
    LockedByOther {
        client_id: String,
        client_label: String,
        expires_at: DateTime<Utc>,
    },

    #[error("synchronization lock was lost during upload — aborted safely before committing manifest")]
    LockLost,

    #[error("remote manifest changed concurrently during synchronization — retry sync safely")]
    ConcurrentRemoteChange,

    #[error("local client is stale (last synced revision {local_revision} < remote tombstone horizon {horizon_revision}); explicit stale-client reconciliation is required")]
    StaleClient {
        local_revision: u64,
        horizon_revision: u64,
    },

    #[error("provider is configured in backup-only mode; use Backup instead of two-way Sync")]
    BackupOnlyProvider,

    #[error("asset integrity mismatch for '{path}': expected BLAKE3 {expected}, got {actual}")]
    AssetIntegrityMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("invalid sync configuration or payload: {0}")]
    InvalidData(String),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("compression error: {0}")]
    Compression(String),
}
