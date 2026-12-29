use crate::local_fs::LocalFsProvider;
use apio_sync::{
    LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider, WriteCondition,
};
use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NasConfig {
    /// Mounted SMB/NFS or UNC share path (e.g. `\\NAS\apioteam` or `/mnt/nas/apioteam`).
    pub mount_path: String,
    #[serde(default)]
    pub verify_readback: bool,
}

/// Local NAS / Network Share `StorageProvider`:
/// - Uses `O_CREAT | O_EXCL` via `LocalFsProvider` PLUS mandatory post-write read-back
///   verification (`blake3` hash equality check) to mitigate weak `O_EXCL` semantics on
///   older SMB1/NFSv3 or consumer NAS mounts.
pub struct NasProvider {
    inner: LocalFsProvider,
}

impl NasProvider {
    pub fn new(id: impl Into<String>, mount_path: impl AsRef<Path>) -> Self {
        Self {
            inner: LocalFsProvider::new(id, mount_path),
        }
    }
}

#[async_trait]
impl StorageProvider for NasProvider {
    fn provider_id(&self) -> &str {
        self.inner.provider_id()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Local NAS / Network Share".to_string(),
            lock_guarantee: LockGuarantee::OptimisticCas,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: None,
            limitation_notes: "Uses O_CREAT | O_EXCL plus mandatory post-write read-back verification. SMB3/NFSv4 mounts provide strong locking; legacy SMB1/NFSv3 mounts may weaken O_EXCL.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        self.inner.health_check().await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        self.inner.list(prefix).await
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        self.inner.head(path).await
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        self.inner.read_bytes(path).await
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let expected_hash = LocalFsProvider::compute_file_etag(&data);
        let meta = self.inner.write_bytes(path, data, condition.clone()).await?;

        // Mandatory read-back verification on conditional writes (locks & manifests)
        if condition != WriteCondition::Unconditional {
            let Some((_, verified)) = self.inner.read_bytes(path).await? else {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            };
            if verified.etag.as_deref() != Some(expected_hash.as_str()) {
                return Err(ProviderError::PreconditionFailed {
                    path: path.to_string(),
                });
            }
            return Ok(verified);
        }

        Ok(meta)
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        self.inner.delete(path, expected_etag).await
    }
}
