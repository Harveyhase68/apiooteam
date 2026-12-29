//! Pure domain models, UUIDv7 identifiers, canonical hashing, and variable resolution for ApiOTeam.
//!
//! This crate intentionally has zero I/O, database, network, or UI framework dependencies.

pub mod hash;
pub mod id;
pub mod model;
pub mod variables;

pub use hash::{canonical_json_bytes, compute_content_hash};
pub use id::{
    BlobId, ClientId, CollectionId, ConflictId, LockId, ProjectId, ProviderId, RepositoryId,
    RequestId, ResponseId,
};
pub use model::*;
pub use variables::{
    ResolvedVariable, VariableOccurrence, VariableResolutionResult, VariableScope,
    extract_variable_occurrences, resolve_template,
};
