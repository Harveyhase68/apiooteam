//! Portable, human-readable, versioned JSON repository format and safe import/export engine for ApiOTeam.
//!
//! Guarantees:
//! - Every JSON file carries `format_version: 1`.
//! - Large binary bodies are stored as content-addressed files under `assets/` (never Base64 inlined).
//! - Secrets and credentials are stripped by default (`secret_placeholder: true`).
//! - Imports run a read-only preflight duplicate-UUID & tombstone collision scan before mutating SQLite.

pub mod error;
pub mod export;
pub mod import;
pub mod schema;

pub use error::RepoFormatError;
pub use export::{
    ExportOptions, ExportSummary, export_collection_package, export_project_repository,
    export_request_package,
};
pub use import::{
    CollisionStrategy, ImportCollision, ImportOptions, ImportPreflightReport, ImportScope,
    ImportSummary, execute_import, inspect_import_source,
};
pub use schema::{
    AssetRef, CollectionFile, FORMAT_VERSION, ManifestObjectEntry, ManifestTombstoneEntry,
    ProjectFile, ProjectManifest, RepositoryManifest, RequestFile, ResponseFile, TombstoneFile,
};
