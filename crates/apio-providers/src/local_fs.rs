use apio_sync::{LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider, WriteCondition};
use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalFsConfig {
    pub root_path: String,
}

/// Local Filesystem `StorageProvider`:
/// - Atomic exclusive lock creation via `OpenOptions::create_new(true)` (`O_CREAT | O_EXCL`).
/// - Crash-safe atomic writes via sibling temp file + `sync_all()` + `rename`.
/// - Deterministic BLAKE3 content ETags supporting `WriteCondition::IfMatch` and conditional `delete`.
pub struct LocalFsProvider {
    id: String,
    root: PathBuf,
}

impl LocalFsProvider {
    pub fn new(id: impl Into<String>, root: impl AsRef<Path>) -> Self {
        Self {
            id: id.into(),
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn resolve_safe(&self, rel: &str) -> Result<PathBuf, ProviderError> {
        let trimmed = rel.trim().trim_start_matches('/');
        let mut out = self.root.clone();
        for comp in Path::new(trimmed).components() {
            match comp {
                Component::Normal(seg) => out.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(ProviderError::InvalidPath {
                        path: rel.to_string(),
                        reason: "path traversal or absolute component is forbidden".to_string(),
                    });
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn compute_file_etag(data: &[u8]) -> String {
        format!("b3:{}", blake3::hash(data).to_hex())
    }

    pub(crate) fn read_meta_sync(path: &Path, logical: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        if !path.exists() {
            return Ok(None);
        }
        let data = fs::read(path).map_err(|e| ProviderError::Io(e.to_string()))?;
        let fs_meta = fs::metadata(path).map_err(|e| ProviderError::Io(e.to_string()))?;
        let modified_at = fs_meta.modified().ok().map(DateTime::<Utc>::from);
        Ok(Some(ObjectMeta {
            path: logical.to_string(),
            size: data.len() as u64,
            etag: Some(Self::compute_file_etag(&data)),
            modified_at,
        }))
    }
}

#[async_trait]
impl StorageProvider for LocalFsProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Local Filesystem".to_string(),
            lock_guarantee: LockGuarantee::StrongExclusive,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: None,
            limitation_notes: "Uses OS-level O_CREAT | O_EXCL lock creation and atomic rename; strong exclusivity across local processes on NTFS, APFS, ext4, and btrfs.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&root).map_err(|e| ProviderError::Io(e.to_string()))?;
            let probe = root.join(format!(".apio-health-{}", Uuid::now_v7()));
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&probe)
                .map_err(|e| ProviderError::Io(format!("directory not writable: {e}")))?;
            f.write_all(b"ok").map_err(|e| ProviderError::Io(e.to_string()))?;
            drop(f);
            let _ = fs::remove_file(&probe);
            Ok(())
        })
        .await
        .map_err(|e| ProviderError::Io(e.to_string()))?
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let start = self.resolve_safe(prefix)?;
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || {
            if !start.exists() {
                return Ok(Vec::new());
            }
            let mut results = Vec::new();
            walk_dir_collect(&root, &start, &mut results)?;
            Ok(results)
        })
        .await
        .map_err(|e| ProviderError::Io(e.to_string()))?
    }

    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, ProviderError> {
        let abs = self.resolve_safe(path)?;
        let logical = path.to_string();
        tokio::task::spawn_blocking(move || Self::read_meta_sync(&abs, &logical))
            .await
            .map_err(|e| ProviderError::Io(e.to_string()))?
    }

    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, ProviderError> {
        let abs = self.resolve_safe(path)?;
        let logical = path.to_string();
        tokio::task::spawn_blocking(move || {
            if !abs.exists() {
                return Ok(None);
            }
            let data = fs::read(&abs).map_err(|e| ProviderError::Io(e.to_string()))?;
            let fs_meta = fs::metadata(&abs).map_err(|e| ProviderError::Io(e.to_string()))?;
            let modified_at = fs_meta.modified().ok().map(DateTime::<Utc>::from);
            let etag = Self::compute_file_etag(&data);
            let meta = ObjectMeta {
                path: logical,
                size: data.len() as u64,
                etag: Some(etag),
                modified_at,
            };
            Ok(Some((Bytes::from(data), meta)))
        })
        .await
        .map_err(|e| ProviderError::Io(e.to_string()))?
    }

    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, ProviderError> {
        let abs = self.resolve_safe(path)?;
        let logical = path.to_string();
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = abs.parent() {
                fs::create_dir_all(parent).map_err(|e| ProviderError::Io(e.to_string()))?;
            }

            match condition {
                WriteCondition::IfAbsent => {
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&abs)
                        .map_err(|e| {
                            if e.kind() == std::io::ErrorKind::AlreadyExists {
                                ProviderError::AlreadyExists {
                                    path: logical.clone(),
                                }
                            } else {
                                ProviderError::Io(e.to_string())
                            }
                        })?;
                    file.write_all(&data)
                        .map_err(|e| ProviderError::Io(e.to_string()))?;
                    file.sync_all()
                        .map_err(|e| ProviderError::Io(e.to_string()))?;
                }
                WriteCondition::IfMatch(expected) => {
                    let current = Self::read_meta_sync(&abs, &logical)?;
                    let actual_etag = current.and_then(|m| m.etag);
                    if actual_etag.as_deref() != Some(expected.as_str()) {
                        return Err(ProviderError::PreconditionFailed { path: logical });
                    }
                    atomic_replace_file(&abs, &data)?;
                }
                WriteCondition::Unconditional => {
                    atomic_replace_file(&abs, &data)?;
                }
            }

            let etag = Self::compute_file_etag(&data);
            Ok(ObjectMeta {
                path: logical,
                size: data.len() as u64,
                etag: Some(etag),
                modified_at: Some(Utc::now()),
            })
        })
        .await
        .map_err(|e| ProviderError::Io(e.to_string()))?
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        let abs = self.resolve_safe(path)?;
        let logical = path.to_string();
        let expected = expected_etag.map(ToString::to_string);
        tokio::task::spawn_blocking(move || {
            if !abs.exists() {
                return Ok(());
            }
            if let Some(exp) = expected {
                let current = Self::read_meta_sync(&abs, &logical)?;
                if current.and_then(|m| m.etag).as_deref() != Some(exp.as_str()) {
                    return Err(ProviderError::PreconditionFailed { path: logical });
                }
            }
            fs::remove_file(&abs).map_err(|e| ProviderError::Io(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(|e| ProviderError::Io(e.to_string()))?
    }
}

pub(crate) fn atomic_replace_file(target: &Path, data: &[u8]) -> Result<(), ProviderError> {
    let parent = target
        .parent()
        .ok_or_else(|| ProviderError::Io("target has no parent directory".to_string()))?;
    let tmp = parent.join(format!(".apio-tmp-{}", Uuid::now_v7()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| ProviderError::Io(e.to_string()))?;
    f.write_all(data)
        .map_err(|e| ProviderError::Io(e.to_string()))?;
    f.sync_all().map_err(|e| ProviderError::Io(e.to_string()))?;
    drop(f);
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        ProviderError::Io(e.to_string())
    })?;
    Ok(())
}

fn walk_dir_collect(
    root: &Path,
    dir: &Path,
    out: &mut Vec<ObjectMeta>,
) -> Result<(), ProviderError> {
    if dir.is_file() {
        let rel = dir
            .strip_prefix(root)
            .unwrap_or(dir)
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(meta) = LocalFsProvider::read_meta_sync(dir, &rel)? {
            out.push(meta);
        }
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| ProviderError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| ProviderError::Io(e.to_string()))?;
        let p = entry.path();
        if p.is_dir() {
            walk_dir_collect(root, &p, out)?;
        } else if p.is_file() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or_default();
            if name.starts_with(".apio-tmp-") || name.starts_with(".apio-health-") {
                continue;
            }
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if let Some(meta) = LocalFsProvider::read_meta_sync(&p, &rel)? {
                out.push(meta);
            }
        }
    }
    Ok(())
}
