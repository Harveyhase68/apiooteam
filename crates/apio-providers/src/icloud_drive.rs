use crate::local_fs::LocalFsProvider;
use apio_sync::{
    LockGuarantee, ObjectMeta, ProviderCapabilities, ProviderError, StorageProvider, WriteCondition,
};
use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ICloudDriveConfig {
    /// Local synced iCloud Drive folder path (macOS `~/Library/Mobile Documents/com~apple~CloudDocs/ApiOTeam`
    /// or Windows `%USERPROFILE%\iCloudDrive\ApiOTeam`).
    pub folder_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ICloudArtifactKind {
    /// iCloud Drive conflict duplicate created during asynchronous offline reconciliation
    /// (e.g., `request-uuid 2.json` or `sync (conflict).lock`).
    ConflictCopy,
    /// Un-downloaded iCloud stub placeholder (`.foo.json.icloud`) waiting for macOS/Windows iCloud daemon.
    EvictedPlaceholder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ICloudConflictArtifact {
    pub relative_path: String,
    pub kind: ICloudArtifactKind,
    pub suggested_original_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ICloudDiagnosticsReport {
    pub folder_path: String,
    pub platform_supported: bool,
    pub platform_notice: String,
    pub conflict_copies: Vec<ICloudConflictArtifact>,
    pub evicted_placeholders: Vec<ICloudConflictArtifact>,
}

/// Returns the platform-default synced iCloud Drive folder suggestion (and an explicit notice on Linux).
pub fn default_icloud_drive_folder() -> (Option<String>, bool, String) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let p = std::path::PathBuf::from(home)
                .join("Library")
                .join("Mobile Documents")
                .join("com~apple~CloudDocs")
                .join("ApiOTeam");
            return (
                Some(p.to_string_lossy().to_string()),
                true,
                "Uses macOS iCloud Drive synced folder. Synchronization across devices is asynchronous and eventually consistent.".to_string(),
            );
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = std::path::PathBuf::from(profile)
                .join("iCloudDrive")
                .join("ApiOTeam");
            return (
                Some(p.to_string_lossy().to_string()),
                true,
                "Uses iCloud for Windows synced folder. Ensure 'Always keep on this device' is enabled on the folder to avoid .icloud placeholder stubs.".to_string(),
            );
        }
    }

    (
        None,
        false,
        "Apple does not provide a native iCloud Drive daemon or REST API on Linux. You may still point to a synced folder path if mounted externally, or use GitHub, GitLab, Google Drive, OneDrive, or Dropbox for cross-platform Linux sync.".to_string(),
    )
}

/// Apple iCloud Drive `StorageProvider`:
/// - Operates on the local macOS / Windows iCloud Drive synced folder using `O_CREAT | O_EXCL` + atomic rename.
/// - Honestly declares `LockGuarantee::BestEffortEventual` because Apple provides no cross-platform REST CAS API
///   and two offline devices can write independently until iCloud Drive reconciles asynchronously.
/// - Includes a built-in conflict-copy and `.icloud` stub scanner so conflicting files are surfaced cleanly
///   instead of silently losing data.
pub struct ICloudDriveProvider {
    inner: LocalFsProvider,
}

impl ICloudDriveProvider {
    pub fn new(id: impl Into<String>, folder_path: impl AsRef<Path>) -> Self {
        Self {
            inner: LocalFsProvider::new(id, folder_path),
        }
    }

    /// Scans the iCloud Drive folder for conflict duplicates (`* 2.json`, `* (conflict)*`)
    /// and un-downloaded `.icloud` placeholder files so ApiOTeam can alert the user safely.
    pub fn scan_diagnostics(&self) -> Result<ICloudDiagnosticsReport, ProviderError> {
        let root = self.inner.root().to_path_buf();
        let (_, platform_supported, platform_notice) = default_icloud_drive_folder();
        let mut conflict_copies = Vec::new();
        let mut evicted_placeholders = Vec::new();

        if root.exists() {
            scan_dir_recursive(
                &root,
                &root,
                &mut conflict_copies,
                &mut evicted_placeholders,
            )?;
        }

        Ok(ICloudDiagnosticsReport {
            folder_path: root.to_string_lossy().to_string(),
            platform_supported,
            platform_notice,
            conflict_copies,
            evicted_placeholders,
        })
    }
}

#[async_trait]
impl StorageProvider for ICloudDriveProvider {
    fn provider_id(&self) -> &str {
        self.inner.provider_id()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "Apple iCloud Drive".to_string(),
            lock_guarantee: LockGuarantee::BestEffortEventual,
            supports_create_if_absent: true,
            supports_conditional_update: true,
            supports_atomic_batch_commit: false,
            supports_streaming_io: true,
            max_single_upload_bytes: None,
            limitation_notes: "WARNING: Apple offers no cross-platform iCloud REST API with atomic locks. iCloud Drive syncs asynchronously (eventual consistency): two offline devices may acquire locks independently until iCloud reconciles. ApiOTeam automatically scans for iCloud conflict copies ('* 2.json', '* (conflict)*') and '.icloud' stubs to prevent data loss. Not natively available on Linux.".to_string(),
        }
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        self.inner.health_check().await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, ProviderError> {
        let items = self.inner.list(prefix).await?;
        // Filter out .icloud placeholders and iCloud conflict duplicates from active canonical object listing
        Ok(items
            .into_iter()
            .filter(|m| {
                let filename = Path::new(&m.path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                classify_icloud_artifact(filename).is_none()
            })
            .collect())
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
        self.inner.write_bytes(path, data, condition).await
    }

    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), ProviderError> {
        self.inner.delete(path, expected_etag).await
    }
}

/// Classifies a filename as an iCloud `.icloud` evicted stub or conflict copy if applicable.
pub fn classify_icloud_artifact(filename: &str) -> Option<(ICloudArtifactKind, Option<String>)> {
    // 1. Un-downloaded iCloud stub placeholder: `.manifest.json.icloud`
    if filename.ends_with(".icloud") {
        let stripped = filename
            .trim_start_matches('.')
            .trim_end_matches(".icloud")
            .to_string();
        return Some((ICloudArtifactKind::EvictedPlaceholder, Some(stripped)));
    }

    let lower = filename.to_lowercase();
    // 2. Explicit conflict suffix: `foo (conflict).json`, `foo (conflicted copy).json`, `foo-conflict-1.json`
    if lower.contains("(conflict") || lower.contains("conflicted copy") || lower.contains("-conflict")
    {
        return Some((ICloudArtifactKind::ConflictCopy, None));
    }

    // 3. macOS / iCloud Drive numeric duplicate suffix: `manifest 2.json`, `019b...-0001 3.json`, `sync 2.lock`
    if let Some((stem, ext)) = filename.rsplit_once('.') {
        if let Some((base, num_str)) = stem.rsplit_once(' ') {
            if !base.is_empty()
                && !num_str.is_empty()
                && num_str.chars().all(|c| c.is_ascii_digit())
                && num_str.parse::<u32>().map(|n| n >= 2).unwrap_or(false)
            {
                return Some((
                    ICloudArtifactKind::ConflictCopy,
                    Some(format!("{base}.{ext}")),
                ));
            }
        }
    }

    None
}

fn scan_dir_recursive(
    root: &Path,
    dir: &Path,
    conflicts: &mut Vec<ICloudConflictArtifact>,
    stubs: &mut Vec<ICloudConflictArtifact>,
) -> Result<(), ProviderError> {
    for entry in fs::read_dir(dir).map_err(|e| ProviderError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| ProviderError::Io(e.to_string()))?;
        let p = entry.path();
        if p.is_dir() {
            scan_dir_recursive(root, &p, conflicts, stubs)?;
        } else if p.is_file() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or_default();
            if let Some((kind, suggested)) = classify_icloud_artifact(name) {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let artifact = ICloudConflictArtifact {
                    relative_path: rel,
                    kind: kind.clone(),
                    suggested_original_name: suggested,
                };
                match kind {
                    ICloudArtifactKind::ConflictCopy => conflicts.push(artifact),
                    ICloudArtifactKind::EvictedPlaceholder => stubs.push(artifact),
                }
            }
        }
    }
    Ok(())
}
