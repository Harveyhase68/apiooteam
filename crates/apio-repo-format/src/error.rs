use thiserror::Error;

#[derive(Debug, Error)]
pub enum RepoFormatError {
    #[error("SQLite storage error: {0}")]
    Storage(#[from] apio_storage_sqlite::StorageError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON parse/serialize error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("content hash error: {0}")]
    Hash(#[from] apio_domain::hash::HashError),

    #[error("unsupported format_version {found} (supported up to {supported})")]
    UnsupportedFormatVersion { found: u32, supported: u32 },

    #[error("unrecognized import path or missing ApiOTeam JSON files: {0}")]
    UnrecognizedSource(String),

    #[error("binary asset integrity mismatch for '{path}': expected BLAKE3 {expected}, got {actual}")]
    AssetHashMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("missing binary asset file: {0}")]
    MissingAsset(String),

    #[error("invalid import configuration: {0}")]
    InvalidImportTarget(String),

    #[error("compression error: {0}")]
    Compression(String),
}
