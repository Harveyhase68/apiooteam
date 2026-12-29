//! Secure credential storage (OS Keyring) and log/snapshot secret redaction for ApiOTeam.
//!
//! Credentials are never stored in plaintext in SQLite or JSON exports.

use apio_domain::SecretRef;
use secrecy::{ExposeSecret, SecretString};
use std::collections::HashMap;
use std::sync::RwLock;
use thiserror::Error;

pub const KEYRING_SERVICE_NAME: &str = "dev.apioteam.app";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("OS credential store unavailable or failed: {0}")]
    BackendUnavailable(String),

    #[error("internal lock error on secret store")]
    LockPoisoned,
}

/// Provider-agnostic interface for storing and retrieving sensitive credentials.
pub trait SecretStore: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn get(&self, secret_ref: &SecretRef) -> Result<Option<SecretString>, SecretError>;
    fn set(&self, secret_ref: &SecretRef, value: SecretString) -> Result<(), SecretError>;
    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError>;
}

/// Native OS credential store backed by Windows Credential Manager, macOS Keychain,
/// or Linux Secret Service (D-Bus).
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service: String,
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE_NAME)
    }
}

impl OsKeyringStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry_for(&self, secret_ref: &SecretRef) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, &secret_ref.key)
            .map_err(|e| SecretError::BackendUnavailable(e.to_string()))
    }
}

impl SecretStore for OsKeyringStore {
    fn backend_name(&self) -> &'static str {
        "os_keyring"
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<Option<SecretString>, SecretError> {
        let entry = self.entry_for(secret_ref)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(SecretString::from(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::BackendUnavailable(err.to_string())),
        }
    }

    fn set(&self, secret_ref: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        let entry = self.entry_for(secret_ref)?;
        entry
            .set_password(value.expose_secret())
            .map_err(|e| SecretError::BackendUnavailable(e.to_string()))
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        let entry = self.entry_for(secret_ref)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(SecretError::BackendUnavailable(err.to_string())),
        }
    }
}

/// Session-only in-memory secret store for tests and explicit ephemeral fallback
/// (never writes plaintext secrets to disk).
#[derive(Default)]
pub struct InMemorySecretStore {
    entries: RwLock<HashMap<String, SecretString>>,
}

impl InMemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for InMemorySecretStore {
    fn backend_name(&self) -> &'static str {
        "in_memory_session"
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<Option<SecretString>, SecretError> {
        let guard = self.entries.read().map_err(|_| SecretError::LockPoisoned)?;
        Ok(guard.get(&secret_ref.key).cloned())
    }

    fn set(&self, secret_ref: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        let mut guard = self.entries.write().map_err(|_| SecretError::LockPoisoned)?;
        guard.insert(secret_ref.key.clone(), value);
        Ok(())
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        let mut guard = self.entries.write().map_err(|_| SecretError::LockPoisoned)?;
        guard.remove(&secret_ref.key);
        Ok(())
    }
}

/// Redacts sensitive values from log messages, HTTP trace output, and saved request snapshots.
#[derive(Default, Clone)]
pub struct SecretRedactor {
    secrets: Vec<String>,
}

impl SecretRedactor {
    pub fn new<I, S>(secrets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut list: Vec<String> = secrets
            .into_iter()
            .map(Into::into)
            .filter(|s| !s.is_empty())
            .collect();
        // Sort longest-first so shorter substrings cannot partially leak longer secrets.
        list.sort_by(|a, b| b.len().cmp(&a.len()));
        list.dedup();
        Self { secrets: list }
    }

    pub fn redact(&self, input: &str) -> String {
        let mut out = input.to_string();
        for secret in &self.secrets {
            if out.contains(secret) {
                out = out.replace(secret, "[REDACTED]");
            }
        }
        out
    }
}

impl std::fmt::Debug for SecretRedactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretRedactor")
            .field("registered_count", &self.secrets.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apio_domain::SecretScope;

    #[test]
    fn in_memory_secret_store_crud_works() {
        let store = InMemorySecretStore::new();
        let key = SecretRef::new(SecretScope::RequestAuth, "auth:req1:bearer");

        assert!(store.get(&key).unwrap().is_none());
        store
            .set(&key, SecretString::from("my-token-123".to_string()))
            .unwrap();
        assert_eq!(
            store.get(&key).unwrap().unwrap().expose_secret(),
            "my-token-123"
        );
        store.delete(&key).unwrap();
        assert!(store.get(&key).unwrap().is_none());
    }

    #[test]
    fn redactor_replaces_all_registered_secrets_and_hides_debug() {
        let redactor = SecretRedactor::new(["tok", "tok_live_999999", "superpass"]);
        let line = "Authorization: Bearer tok_live_999999; pwd=superpass";
        let redacted = redactor.redact(line);

        assert_eq!(redacted, "Authorization: Bearer [REDACTED]; pwd=[REDACTED]");
        assert!(!redacted.contains("tok_live_999999"));
        assert!(!redacted.contains("superpass"));

        let dbg = format!("{redactor:?}");
        assert!(!dbg.contains("superpass"));
        assert!(!dbg.contains("tok_live_999999"));
    }
}
