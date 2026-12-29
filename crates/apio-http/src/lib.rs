//! Asynchronous HTTP request execution engine, authentication handlers, variable resolution,
//! streaming SQLite BLOB ingestion, and client-observed timing instrumentation for ApiOTeam.

pub mod auth;
pub mod engine;
pub mod error;

pub use auth::{
    OAuth2AuthCodeStart, OAuth2TokenBundle, fetch_client_credentials_token,
    refresh_oauth2_token, run_oauth2_pkce_flow,
};
pub use engine::{ExecutionContext, ExecutionOutput, execute_request};
pub use error::HttpEngineError;
