# 05. Synchronization Protocol & Storage Provider Interface

## 1. Common `StorageProvider` Interface

All 8 storage backends implement a single, provider-agnostic async Rust trait in `crates/apio-sync` (implemented in `crates/apio-providers`). The synchronization engine never branches on concrete provider names — it adapts purely via `ProviderCapabilities`.

```rust
use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures_core::Stream;
use std::pin::Pin;

pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, StorageError>> + Send>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockGuarantee {
    /// True atomic exclusive create / compare-and-swap enforced by provider (Local FS, SMB3/NFSv4, Git Ref CAS, GDrive/OneDrive/Dropbox conditional ops)
    StrongExclusive,
    /// Conditional write supported via ETag/generation check on update, with small create race window verified post-write
    OptimisticCas,
    /// Asynchronous local-sync-folder daemon (e.g., iCloud Drive); no true remote exclusive lock — best-effort lease + conflict copy detection
    BestEffortEventual,
}

#[derive(Debug, Clone)]
pub struct ProviderCapabilities {
    pub lock_guarantee: LockGuarantee,
    pub supports_create_if_absent: bool,
    pub supports_conditional_update: bool,
    pub supports_atomic_batch_commit: bool, // True for GitHub/GitLab Git Tree API
    pub supports_streaming_io: bool,
    pub max_single_upload_bytes: Option<u64>,
    pub limitation_notes: &'static str,
}

#[derive(Debug, Clone)]
pub struct ObjectMeta {
    pub path: String,
    pub size: u64,
    pub etag: Option<String>,          // ETag, Git blob SHA, Drive generation, Dropbox rev
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub enum WriteCondition {
    /// Unconditional overwrite (used only for immutable content-addressed assets!)
    Unconditional,
    /// Fail with `StorageError::AlreadyExists` if object exists (used for exclusive lock creation)
    IfAbsent,
    /// Fail with `StorageError::PreconditionFailed` if remote ETag/rev differs (used for lock renewal, takeover, manifest update)
    IfMatch(String),
}

#[async_trait]
pub trait StorageProvider: Send + Sync {
    fn provider_id(&self) -> ProviderId;
    fn capabilities(&self) -> ProviderCapabilities;

    /// Verify connectivity and credentials without mutating remote state.
    async fn health_check(&self) -> Result<(), StorageError>;

    /// List objects under a logical prefix (e.g., "projects/<uuid>/requests/").
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, StorageError>;

    /// Fetch metadata (including ETag/version) without downloading payload.
    async fn head(&self, path: &str) -> Result<Option<ObjectMeta>, StorageError>;

    /// Read small structured files (manifests, JSON entities, lock files) along with current ETag.
    async fn read_bytes(&self, path: &str) -> Result<Option<(Bytes, ObjectMeta)>, StorageError>;

    /// Stream large binary assets without loading into RAM.
    async fn read_stream(&self, path: &str) -> Result<Option<(ByteStream, ObjectMeta)>, StorageError>;

    /// Write small structured files with optional precondition (IfAbsent / IfMatch).
    async fn write_bytes(
        &self,
        path: &str,
        data: Bytes,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, StorageError>;

    /// Stream-upload large binary assets (content-addressed under assets/).
    async fn write_stream(
        &self,
        path: &str,
        stream: ByteStream,
        content_length: u64,
        condition: WriteCondition,
    ) -> Result<ObjectMeta, StorageError>;

    /// Conditional delete (IfMatch ensures a client only deletes the lock version it owns!).
    async fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> Result<(), StorageError>;

    /// Optional batch commit hook for Git-based providers (GitHub / GitLab) to commit multiple JSON/asset
    /// changes in one atomic tree commit rather than N individual commits.
    async fn commit_batch(
        &self,
        _ops: Vec<BatchOp>,
        _message: &str,
    ) -> Result<(), StorageError> {
        Err(StorageError::UnsupportedOperation)
    }
}
```

---

## 2. Provider Concurrency & Locking Matrix (Honest Limitations)

Because Section 7 mandates *"Do not assume that a normal file upload provides an atomic lock. Use ETags, version IDs or conditional writes where supported. Document the limitations of providers that cannot guarantee exclusive locking"*, each provider implements lock acquisition as follows:

| Provider | Transport / API | Lock Mechanism | Lock Guarantee | Known Limitations (Documented in UI) |
|---|---|---|---|---|
| **Local Filesystem** | `std::fs` / `tokio::fs` | `OpenOptions::create_new(true)` (`O_CREAT \| O_EXCL`) + temp-file `fsync` + atomic `rename` | `StrongExclusive` | Safe across local processes on NTFS, APFS, ext4, btrfs. |
| **Local NAS / Network Share** | Mounted SMB / NFS path | `O_CREAT \| O_EXCL` + post-create read-back verification (`lock.id` & `client_id`) | `StrongExclusive` (SMB3/NFSv4) / `OptimisticCas` (older mounts) | Legacy SMB1/NFSv3 or misconfigured consumer NAS mounts may weaken `O_EXCL`; post-write read-back + lease verification mitigates races. |
| **GitHub** | GitHub REST / Git Data API | Dedicated Git ref CAS (`refs/apiooteam/locks/<project-uuid>`) or conditional `PUT /contents` with `sha`; data writes use atomic Git Tree + Commit + Ref CAS | `StrongExclusive` | Requires repo push scope (PAT or OAuth PKCE). GitHub file size limit: 100 MiB per blob (warn user before syncing oversized responses). |
| **GitLab** | GitLab REST Commits & Repository Files API | Dedicated lock ref/file CAS + multi-action `POST /repository/commits` (`last_commit_id` / `expected_old_oid`) | `StrongExclusive` | Supports self-hosted GitLab URLs. File size limits depend on instance configuration. |
| **Google Drive** | Drive v3 REST API | `If-Match: <etag>` on updates + Drive AppProperties/name check + duplicate-file detection after creation (Drive allows duplicate filenames in the same folder!) | `OptimisticCas` | Drive lacks strict atomic create-if-absent by filename; immediately after creating `sync.lock`, client lists all files named `sync.lock` in the folder and yields if an older lock exists! |
| **Microsoft OneDrive** | Microsoft Graph API | `@microsoft.graph.conflictBehavior=fail` on create + `If-Match: <eTag>` on renew/takeover/delete | `StrongExclusive` | Graph API natively supports atomic fail-on-conflict and ETag CAS. |
| **Dropbox** | Dropbox API v2 | `WriteMode::Add` (`autorename: false`) on create + `WriteMode::Update(rev)` on renew/takeover + `parent_rev` on delete | `StrongExclusive` | Natively supports atomic create-if-absent and `rev`-based CAS. |
| **Apple iCloud Drive** | Local synced iCloud folder (macOS `NSFileCoordinator` / Windows iCloud folder) | Local `O_CREAT \| O_EXCL` + conflict-copy scanner (`* 2.json`, `* (conflict)*`) | `BestEffortEventual` | **No cross-platform Apple REST API.** Sync is asynchronous & eventually consistent across devices; two offline Macs can acquire locks independently until iCloud reconciles. ApiOTeam surfaces a clear warning and detects/imports iCloud conflict copies safely instead of losing data. Unavailable natively on Linux. |

---

## 3. Synchronization Lock Protocol

### Lock File Schema (`projects/<project-uuid>/sync.lock`, see ADR-001)

```json
{
  "format_version": 1,
  "id": "019b8a23-9000-7000-8000-000000000001",
  "project_id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
  "project_name": "Payments API",
  "client_id": "019b8a01-aaaa-7000-8000-000000000001",
  "client_label": "Workstation-Win11",
  "operation": "synchronization",
  "started_at": "2026-12-29T14:30:00.000Z",
  "heartbeat_at": "2026-12-29T14:31:00.000Z",
  "expires_at": "2026-12-29T14:35:00.000Z"
}
```

### Lock Lifecycle & Safety Invariants
1. **Acquire:**
   - Attempt `write_bytes(lock_path, lock_json, WriteCondition::IfAbsent)`.
   - On `AlreadyExists`: read existing lock + `etag`.
     - If `now < existing.expires_at` (with 15s clock-skew grace margin): **abort sync** and display who holds the active lock and when it expires. Never delete an active lock.
     - If `now >= existing.expires_at` (expired):
       1. Re-read remote `manifest.json` to ensure no partial/completed upload just landed.
       2. Perform conditional takeover `write_bytes(lock_path, new_lock_json, WriteCondition::IfMatch(existing_etag))`.
       3. If takeover fails with `PreconditionFailed`, another client won the race — abort cleanly.
2. **Heartbeat Renewal:**
   - Default lease TTL: **5 minutes**.
   - Background renewal task refreshes `heartbeat_at` and extends `expires_at` every **60 seconds** using `WriteCondition::IfMatch(current_etag)`.
   - If renewal fails with `PreconditionFailed` (lock lost!), immediately **cancel** the in-progress upload before touching `manifest.json`.
3. **Release:**
   - Executed in a guaranteed `finally`-equivalent async guard (`Drop` / scoped runner) after manifest commit or error.
   - Calls `delete(lock_path, Some(&current_etag))` — **only** the lock owner matching its own `etag` (and verifying `lock.id` + `client_id`) can release the lock.
4. **Crash / Interrupted Upload Safety:**
   - Entity files and content-addressed assets are uploaded **before** updating `manifest.json`.
   - `manifest.json` is the **atomic commit point** (and for Git providers, all files + manifest are committed together in one Git commit).
   - If a client crashes mid-upload, unreferenced assets/staged objects are harmless; once the lock expires, the next client safely takes over and reconciles from the last valid `manifest.json`.

---

## 4. End-to-End Synchronization State Machine (10-Step Protocol)

```mermaid
sequenceDiagram
    participant LocalDB as Local SQLite
    participant Engine as Sync Engine (Rust)
    participant Remote as StorageProvider

    Engine->>Remote: 1. Read remote manifest.json (+ ETag)
    Engine->>LocalDB: 2. Load local committed entities, tombstones & baselines
    Engine->>Engine: 3. Check staleness (local_rev < tombstone_horizon_rev?)
    alt Stale Local Client
        Engine-->>LocalDB: Enter Safe Stale-Client Reconciliation UI
    else Up-to-Date Horizon
        Engine->>Engine: 4. Diff remote manifest hashes vs baselines vs local hashes
        Engine->>Remote: 5. Fetch ONLY remotely changed JSON files & missing assets
        Engine->>Engine: 6. Run 3-Way Merge (Base vs Local vs Remote)
        Engine->>LocalDB: 7. Save clean remote updates + preserve any Conflicts in sync_conflicts
        alt Local changes to push
            Engine->>Remote: 8. Acquire Project Lock (with heartbeat)
            Engine->>Remote: 9. Re-check manifest ETag; upload ONLY changed entities, tombstones & new assets
            Engine->>Remote: 10. Increment project_revision & write manifest.json (IfMatch) + update repository.json
            Engine->>Remote: 11. Release Lock (IfMatch own ETag)
            Engine->>LocalDB: 12. Update sync_entity_baselines & last_synced_revision
        end
    end
```

### Detailed 3-Way Merge Decision Table (Per Entity UUIDv7)

Let:
- `B` = Baseline (`sync_entity_baselines.base_hash`) from last successful sync
- `L` = Current committed Local state (`content_hash` or Tombstone)
- `R` = Current Remote state (`content_hash` or Tombstone)

| Local vs Base | Remote vs Base | Action |
|---|---|---|
| `L == B` | `R == B` | No-op |
| `L != B` (modified/added/deleted) | `R == B` | Push `L` to remote (increment remote revision on manifest commit) |
| `L == B` | `R != B` (modified/added/deleted) | Pull `R` cleanly into local SQLite (apply deletion if `R` is tombstone) |
| `L != B` | `R != B` AND `L.hash == R.hash` | Convergent identical change — accept cleanly, update baseline |
| `L` modified | `R` modified (`L.hash != R.hash`) | Try **field-level 3-way merge** on disjoint fields (e.g., `L` changed `headers`, `R` changed `url`). If same field or list item conflicts -> **Create `sync_conflicts` record (`modify_modify`)**! |
| `L` modified | `R` tombstoned | **Create `sync_conflicts` record (`modify_delete`)** — preserve local version until user decides (Restore as new copy or Accept deletion) |
| `L` tombstoned | `R` modified | **Create `sync_conflicts` record (`delete_modify`)** — preserve remote version until user decides |

### Rules for Unresolved Conflicts
- **Never silently overwrite** local or remote user changes.
- Unresolved conflicts are stored in `sync_conflicts` with `base_payload_json`, `local_payload_json`, and `remote_payload_json`.
- While an entity has an unresolved conflict, that entity is **held back from remote push** (other non-conflicting entities in the same project can still sync cleanly).
- The Conflict Resolution UI lets the user compare side-by-side and pick:
  1. **Keep Local**
  2. **Keep Remote**
  3. **Custom Merged Version** (edit fields directly)
  4. **Keep Both** (keeps remote under original UUID, duplicates local with a new UUIDv7 and `" (Conflict Copy)"` suffix)

### Backup-Only Mode
Any configured `StorageProvider` can be set to `mode = "backup_only"`:
- Pushes one-way timestamped snapshots (or incremental repo mirrors) without mutating local SQLite state or running two-way merges.
- Restoring from a backup runs through the safe **Import Preflight** workflow.

---

## 5. Tombstone Retention Policy

- **Never-synced local entities:** If a project, collection, request, or response was never synchronized to a remote repository (no entry in `sync_entity_baselines`), deleting it removes it cleanly from local SQLite **without** creating a remote tombstone — preventing scratch test requests from leaving "ghost" tombstones in repositories.
- **Previously synced entities:** Deleting a synced entity removes its active payload file on remote, writes `tombstones/<entity-uuid>.json`, and adds an entry to `manifest.json`.
- **Never reuse a deleted UUIDv7.**
- **Explicit user-triggered sync:** Synchronization is always initiated explicitly by the user (`CTRL+S` persists and checkpoints locally in SQLite without automatically triggering remote sync).
- **Pruning rules (Conservative by default):**
  1. Automatic pruning runs only when a tombstone is older than `retention_days` (default: **90 days**) **AND** `tombstone.deleted_revision <= min(registered_active_clients.last_synced_revision)` (ignoring clients explicitly marked retired by the user).
  2. Pruning advances `tombstone_horizon_revision` in `manifest.json`.
  3. Any reconnecting client with `local_last_synced_revision < tombstone_horizon_revision` is never silently merged; it enters Stale-Client Reconciliation so deleted objects cannot be resurrected.
