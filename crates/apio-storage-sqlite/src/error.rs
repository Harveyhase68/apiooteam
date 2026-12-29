use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("UUID parse error: {0}")]
    Uuid(#[from] uuid::Error),

    #[error("timestamp parse error: {0}")]
    Chrono(#[from] chrono::ParseError),

    #[error("content hash error: {0}")]
    Hash(#[from] apio_domain::hash::HashError),

    #[error("entity not found: {entity_type} {id}")]
    NotFound {
        entity_type: &'static str,
        id: String,
    },

    #[error("database migration checksum mismatch for version {version} ({name})")]
    MigrationChecksumMismatch { version: i64, name: String },

    #[error("database integrity check failed after relocation: {0}")]
    IntegrityCheckFailed(String),

    #[error("invalid relocation destination: {0}")]
    InvalidRelocationTarget(String),

    #[error("compression error: {0}")]
    Compression(String),

    #[error("invalid data: {0}")]
    InvalidData(String),

    #[error("internal database lock poisoned")]
    LockPoisoned,
}
