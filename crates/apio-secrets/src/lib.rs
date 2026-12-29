//! Secure credential storage (OS Keyring) and log/snapshot secret redaction for ApiOTeam.
//!
//! Credentials are never stored in plaintext in SQLite or JSON exports.
//! Supports automatic transparent chunking for secrets larger than Windows Credential Manager's
//! 2560-byte blob limit (e.g., large JWTs, RSA private keys, and OAuth 2.0 token bundles).

use apio_domain::SecretRef;
use secrecy::{ExposeSecret, SecretString};
use std::collections::HashMap;
use std::sync::RwLock;
use thiserror::Error;

pub const KEYRING_SERVICE_NAME: &str = "dev.apioteam.app";
/// Keep individual Windows Credential Manager entries safely under the 2560-byte CRED_MAX_CREDENTIAL_BLOB_SIZE limit
/// (Windows stores UTF-16LE in some APIs, so 1000 UTF-8 chars <= 2000 bytes).
const MAX_KEYRING_CHUNK_CHARS: usize = 900;
const CHUNK_MANIFEST_PREFIX: &str = "__apio_chunked_v1:";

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

    fn entry_for_key(&self, key: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, key)
            .map_err(|e| SecretError::BackendUnavailable(e.to_string()))
    }

    fn delete_chunks(&self, base_key: &str, count: usize) {
        for idx in 0..count {
            if let Ok(entry) = self.entry_for_key(&format!("{base_key}::chunk_{idx}")) {
                let _ = entry.delete_credential();
            }
        }
    }
}

impl SecretStore for OsKeyringStore {
    fn backend_name(&self) -> &'static str {
        "os_keyring"
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<Option<SecretString>, SecretError> {
        let entry = self.entry_for_key(&secret_ref.key)?;
        match entry.get_password() {
            Ok(secret) => {
                if let Some(count_str) = secret.strip_prefix(CHUNK_MANIFEST_PREFIX) {
                    let count: usize = count_str.parse().map_err(|_| {
                        SecretError::BackendUnavailable("corrupt chunked secret manifest".into())
                    })?;
                    let mut assembled = String::new();
                    for idx in 0..count {
                        let part_entry =
                            self.entry_for_key(&format!("{}::chunk_{idx}", secret_ref.key))?;
                        let part = part_entry
                            .get_password()
                            .map_err(|e| SecretError::BackendUnavailable(e.to_string()))?;
                        assembled.push_str(&part);
                    }
                    Ok(Some(SecretString::from(assembled)))
                } else {
                    Ok(Some(SecretString::from(secret)))
                }
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(SecretError::BackendUnavailable(err.to_string())),
        }
    }

    fn set(&self, secret_ref: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        let raw = value.expose_secret();
        let entry = self.entry_for_key(&secret_ref.key)?;

        // Clean up any previous chunk manifest if overwriting
        if let Ok(prev) = entry.get_password() {
            if let Some(count_str) = prev.strip_prefix(CHUNK_MANIFEST_PREFIX) {
                if let Ok(old_count) = count_str.parse::<usize>() {
                    self.delete_chunks(&secret_ref.key, old_count);
                }
            }
        }

        if raw.chars().count() <= MAX_KEYRING_CHUNK_CHARS && !raw.starts_with(CHUNK_MANIFEST_PREFIX)
        {
            entry
                .set_password(raw)
                .map_err(|e| SecretError::BackendUnavailable(e.to_string()))
        } else {
            let chunks = split_into_char_chunks(raw, MAX_KEYRING_CHUNK_CHARS);
            for (idx, chunk) in chunks.iter().enumerate() {
                let part_entry =
                    self.entry_for_key(&format!("{}::chunk_{idx}", secret_ref.key))?;
                part_entry
                    .set_password(chunk)
                    .map_err(|e| SecretError::BackendUnavailable(e.to_string()))?;
            }
            let manifest = format!("{CHUNK_MANIFEST_PREFIX}{}", chunks.len());
            entry
                .set_password(&manifest)
                .map_err(|e| SecretError::BackendUnavailable(e.to_string()))
        }
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        let entry = self.entry_for_key(&secret_ref.key)?;
        if let Ok(prev) = entry.get_password() {
            if let Some(count_str) = prev.strip_prefix(CHUNK_MANIFEST_PREFIX) {
                if let Ok(old_count) = count_str.parse::<usize>() {
                    self.delete_chunks(&secret_ref.key, old_count);
                }
            }
        }
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(SecretError::BackendUnavailable(err.to_string())),
        }
    }
}

pub(crate) fn split_into_char_chunks(input: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    for ch in input.chars() {
        current.push(ch);
        count += 1;
        if count >= max_chars {
            chunks.push(std::mem::take(&mut current));
            count = 0;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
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
    fn split_into_char_chunks_handles_large_unicode_secrets() {
        let big = "ä".repeat(2500);
        let chunks = split_into_char_chunks(&big, MAX_KEYRING_CHUNK_CHARS);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks.concat(), big);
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
