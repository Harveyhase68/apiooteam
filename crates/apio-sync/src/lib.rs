//! Provider-agnostic synchronization engine, project-level locking, and 3-way merge for ApiOTeam.

pub mod engine;
pub mod error;
pub mod lock;
pub mod merge;
pub mod provider;

pub use engine::{BackupReport, ConflictResolution, SyncEngine, SyncOptions, SyncReport, join_remote};
pub use error::{ProviderError, SyncError};
pub use lock::{ActiveLockHandle, LockManager, SyncLockPayload};
pub use merge::{
    ThreeWayMerge, merge_collection, merge_project, merge_request, portable_collection_hash,
    portable_project_hash, portable_request_hash, portable_response_hash,
};
pub use provider::{
    BatchOp, LockGuarantee, ObjectMeta, ProviderCapabilities, StorageProvider, WriteCondition,
    project_lock_path,
};
