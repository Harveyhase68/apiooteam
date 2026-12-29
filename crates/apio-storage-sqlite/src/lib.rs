//! Local-first SQLite persistence layer for ApiOTeam.
//!
//! All projects, collections, requests, drafts, response history, and chunked binary BLOBs
//! live inside a single configurable SQLite database in WAL mode.

pub mod blobs;
pub mod bootstrap;
pub mod db;
pub mod error;
pub mod history;
pub mod repo_io;
pub mod repos;
pub mod repos_phase2;
pub mod responses;
pub mod sync_store;

pub use blobs::{BlobMeta, BlobRangeSlice, DEFAULT_CHUNK_SIZE};
pub use bootstrap::{BootstrapConfig, ResolvedDatabaseLocation};
pub use db::{RelocationReport, SqliteDatabase};
pub use error::StorageError;
pub use repo_io::{ExistingEntityCheck, ResponseExportScope};
pub use sync_store::{
    ConflictKind, ConflictPolicy, ProjectSyncBindingRecord, ProviderKind, ProviderMode,
    StorageProviderRecord, SyncConflictRecord, SyncEntityBaselineRecord, SyncPolicy,
};
