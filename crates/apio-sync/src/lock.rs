use crate::error::{ProviderError, SyncError};
use crate::provider::{StorageProvider, WriteCondition, project_lock_path};
use apio_domain::{ClientId, ProjectId};
use apio_repo_format::FORMAT_VERSION;
use bytes::Bytes;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const DEFAULT_LOCK_TTL_SECS: i64 = 300; // 5 minutes
pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: u64 = 60;
pub const CLOCK_SKEW_GRACE_SECS: i64 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncLockPayload {
    pub format_version: u32,
    pub id: Uuid,
    pub project_id: ProjectId,
    pub project_name: String,
    pub client_id: ClientId,
    pub client_label: String,
    pub operation: String,
    pub started_at: DateTime<Utc>,
    pub heartbeat_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Holds an active acquired project lock along with its live ETag and optional
/// background heartbeat renewal task.
pub struct ActiveLockHandle {
    pub project_id: ProjectId,
    pub lock_path: String,
    pub payload: Arc<Mutex<SyncLockPayload>>,
    pub current_etag: Arc<Mutex<Option<String>>>,
    pub lock_lost: Arc<AtomicBool>,
    heartbeat_cancel: CancellationToken,
    heartbeat_task: Option<tokio::task::JoinHandle<()>>,
}

impl ActiveLockHandle {
    pub fn is_lost(&self) -> bool {
        self.lock_lost.load(Ordering::SeqCst)
    }

    pub async fn stop_heartbeat(&mut self) {
        self.heartbeat_cancel.cancel();
        if let Some(handle) = self.heartbeat_task.take() {
            let _ = handle.await;
        }
    }
}

pub struct LockManager;

impl LockManager {
    /// Acquires a project-level synchronization lock with strict safety invariants:
    /// 1. Attempts atomic `WriteCondition::IfAbsent`.
    /// 2. If a lock exists and is still active (`now < expires_at + grace`), aborts with `LockedByOther`.
    ///    Never deletes an active lock.
    /// 3. If the lock is expired, invokes `before_takeover` (to re-check remote manifest state),
    ///    then performs conditional takeover via `WriteCondition::IfMatch(existing_etag)`.
    #[allow(clippy::too_many_arguments)]
    pub async fn acquire<F, Fut>(
        provider: Arc<dyn StorageProvider>,
        project_id: ProjectId,
        project_name: &str,
        client_id: ClientId,
        client_label: &str,
        ttl_secs: i64,
        heartbeat_interval_secs: Option<u64>,
        before_takeover: F,
    ) -> Result<ActiveLockHandle, SyncError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<(), SyncError>>,
    {
        let now = Utc::now();
        let ttl = Duration::seconds(ttl_secs.max(10));
        let payload = SyncLockPayload {
            format_version: FORMAT_VERSION,
            id: Uuid::now_v7(),
            project_id,
            project_name: project_name.to_string(),
            client_id,
            client_label: client_label.to_string(),
            operation: "synchronization".to_string(),
            started_at: now,
            heartbeat_at: now,
            expires_at: now + ttl,
        };
        let bytes = Bytes::from(serde_json::to_vec_pretty(&payload)?);

        let acquired_meta = match provider
            .write_lock_bytes(project_id, bytes.clone(), WriteCondition::IfAbsent)
            .await
        {
            Ok(meta) => meta,
            Err(ProviderError::AlreadyExists { .. }) => {
                // Read existing lock and inspect expiration
                match provider.read_lock_bytes(project_id).await? {
                    None => {
                        // Lock disappeared between create attempt and read -> retry create once
                        provider
                            .write_lock_bytes(project_id, bytes.clone(), WriteCondition::IfAbsent)
                            .await?
                    }
                    Some((existing_bytes, existing_meta)) => {
                        let existing_lock: SyncLockPayload =
                            serde_json::from_slice(&existing_bytes).map_err(|e| {
                                SyncError::InvalidData(format!(
                                    "corrupted remote lock file at {}: {e}",
                                    project_lock_path(project_id)
                                ))
                            })?;

                        let effective_expiry =
                            existing_lock.expires_at + Duration::seconds(CLOCK_SKEW_GRACE_SECS);
                        if Utc::now() < effective_expiry {
                            return Err(SyncError::LockedByOther {
                                client_id: existing_lock.client_id.to_string(),
                                client_label: existing_lock.client_label,
                                expires_at: existing_lock.expires_at,
                            });
                        }

                        // Expired lock recovery: re-check remote repository state BEFORE takeover!
                        before_takeover().await?;

                        let condition = match existing_meta.etag {
                            Some(etag) => WriteCondition::IfMatch(etag),
                            None => WriteCondition::Unconditional,
                        };
                        match provider
                            .write_lock_bytes(project_id, bytes.clone(), condition)
                            .await
                        {
                            Ok(meta) => meta,
                            Err(ProviderError::PreconditionFailed { .. }) => {
                                // Another client won the expired-lock takeover race
                                return Err(SyncError::ConcurrentRemoteChange);
                            }
                            Err(e) => return Err(SyncError::Provider(e)),
                        }
                    }
                }
            }
            Err(e) => return Err(SyncError::Provider(e)),
        };

        // Post-acquire read-back verification for OptimisticCas / BestEffortEventual providers
        if let Some((verify_bytes, verify_meta)) = provider.read_lock_bytes(project_id).await? {
            let verified: SyncLockPayload = serde_json::from_slice(&verify_bytes)?;
            if verified.id != payload.id || verified.client_id != client_id {
                return Err(SyncError::LockedByOther {
                    client_id: verified.client_id.to_string(),
                    client_label: verified.client_label,
                    expires_at: verified.expires_at,
                });
            }
            let effective_etag = verify_meta.etag.or(acquired_meta.etag);
            return Ok(Self::spawn_handle(
                provider,
                project_id,
                payload,
                effective_etag,
                ttl,
                heartbeat_interval_secs,
            ));
        }

        Ok(Self::spawn_handle(
            provider,
            project_id,
            payload,
            acquired_meta.etag,
            ttl,
            heartbeat_interval_secs,
        ))
    }

    fn spawn_handle(
        provider: Arc<dyn StorageProvider>,
        project_id: ProjectId,
        payload: SyncLockPayload,
        etag: Option<String>,
        ttl: Duration,
        heartbeat_interval_secs: Option<u64>,
    ) -> ActiveLockHandle {
        let payload_arc = Arc::new(Mutex::new(payload));
        let etag_arc = Arc::new(Mutex::new(etag));
        let lock_lost = Arc::new(AtomicBool::new(false));
        let cancel = CancellationToken::new();

        let task = heartbeat_interval_secs.map(|interval_secs| {
            let p_ref = Arc::clone(&payload_arc);
            let e_ref = Arc::clone(&etag_arc);
            let lost_ref = Arc::clone(&lock_lost);
            let token = cancel.clone();
            tokio::spawn(async move {
                let mut ticker =
                    tokio::time::interval(std::time::Duration::from_secs(interval_secs.max(5)));
                ticker.tick().await; // consume immediate first tick
                loop {
                    tokio::select! {
                        _ = token.cancelled() => break,
                        _ = ticker.tick() => {
                            let mut p = p_ref.lock().await;
                            let now = Utc::now();
                            p.heartbeat_at = now;
                            p.expires_at = now + ttl;
                            let Ok(data) = serde_json::to_vec_pretty(&*p) else {
                                lost_ref.store(true, Ordering::SeqCst);
                                break;
                            };
                            drop(p);

                            let cur_etag = e_ref.lock().await.clone();
                            let cond = match cur_etag {
                                Some(e) => WriteCondition::IfMatch(e),
                                None => WriteCondition::Unconditional,
                            };
                            match provider.write_lock_bytes(project_id, Bytes::from(data), cond).await {
                                Ok(meta) => {
                                    *e_ref.lock().await = meta.etag;
                                }
                                Err(err) => {
                                    tracing::warn!("Lock heartbeat renewal failed for {project_id}: {err}");
                                    lost_ref.store(true, Ordering::SeqCst);
                                    break;
                                }
                            }
                        }
                    }
                }
            })
        });

        ActiveLockHandle {
            project_id,
            lock_path: project_lock_path(project_id),
            payload: payload_arc,
            current_etag: etag_arc,
            lock_lost,
            heartbeat_cancel: cancel,
            heartbeat_task: task,
        }
    }

    /// Releases a lock ONLY if the remote lock is still owned by this client & lock ID.
    pub async fn release(
        provider: &dyn StorageProvider,
        handle: &mut ActiveLockHandle,
    ) -> Result<(), SyncError> {
        handle.stop_heartbeat().await;
        if handle.is_lost() {
            // Never delete a lock we lost ownership of!
            return Ok(());
        }

        let own = handle.payload.lock().await.clone();
        let own_etag = handle.current_etag.lock().await.clone();

        // Owner verification before deletion
        if let Ok(Some((remote_bytes, remote_meta))) =
            provider.read_lock_bytes(handle.project_id).await
            && let Ok(remote_lock) = serde_json::from_slice::<SyncLockPayload>(&remote_bytes) {
                if remote_lock.id != own.id || remote_lock.client_id != own.client_id {
                    tracing::warn!(
                        "Refusing to delete lock for {}: owned by {} (not {})",
                        handle.project_id,
                        remote_lock.client_id,
                        own.client_id
                    );
                    return Ok(());
                }
                let etag_to_use = remote_meta.etag.or(own_etag);
                let _ = provider
                    .delete_lock(handle.project_id, etag_to_use.as_deref())
                    .await;
                return Ok(());
            }

        let _ = provider
            .delete_lock(handle.project_id, own_etag.as_deref())
            .await;
        Ok(())
    }
}
