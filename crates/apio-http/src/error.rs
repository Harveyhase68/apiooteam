use thiserror::Error;

#[derive(Debug, Error)]
pub enum HttpEngineError {
    #[error("invalid HTTP method '{0}': {1}")]
    InvalidMethod(String, String),

    #[error("invalid URL '{0}': {1}")]
    InvalidUrl(String, String),

    #[error("invalid header '{0}': {1}")]
    InvalidHeader(String, String),

    #[error("request cancelled by user")]
    Cancelled,

    #[error("authentication error: {0}")]
    Auth(String),

    #[error("TLS / proxy configuration error: {0}")]
    ClientConfig(String),

    #[error("HTTP transport error: {0}")]
    Transport(String),

    #[error("storage error: {0}")]
    Storage(#[from] apio_storage_sqlite::StorageError),

    #[error("secret store error: {0}")]
    Secret(#[from] apio_secrets::SecretError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
