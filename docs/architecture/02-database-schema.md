# 02. Local SQLite Database Schema

## 1. Design Goals & Pragmas

SQLite is the **sole local persistence layer** (Section 4). Every project, collection, request, uncommitted draft, variable definition, response metadata record, response history entry, binary payload, tombstone, conflict, and local sync cursor lives inside a single configurable SQLite database file (plus its SQLite WAL/SHM journal files managed by SQLite itself).

### Connection Configuration (Applied on Every Connection)

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;         -- FULL optional via setting; PASSIVE checkpoint on CTRL+S
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -32000;          -- ~32 MiB page cache
PRAGMA mmap_size = 268435456;        -- 256 MiB mmap where supported
```

### UUIDv7 Representation
All primary IDs are stored as canonical 36-character lowercase RFC 9562 **UUIDv7** `TEXT` strings (e.g., `019b8a23-7c4e-7a10-8f21-4c9e3a210001`).
- Lexicographically time-ordered (`ORDER BY id DESC` natively sorts newest first and preserves B-tree locality).
- Directly inspectable in any SQLite client and 1:1 identical to the JSON repository format.

### Timestamps
All timestamps are RFC 3339 UTC strings with millisecond precision (`2026-12-29T14:30:00.123Z`), lexicographically sortable and lossless across JSON serialization.

---

## 2. Schema Version & Migrations

Migrations are forward-only, versioned SQL scripts embedded in `apio-storage-sqlite/migrations/` (e.g., `0001_initial_schema.sql`), executed inside a transaction on startup with a pre-migration automatic backup copy when upgrading an existing database.

```sql
CREATE TABLE schema_migrations (
    version      INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    checksum     TEXT NOT NULL,       -- BLAKE3 of migration SQL
    applied_at   TEXT NOT NULL
);
```

---

## 3. Core Entity Tables (Committed State)

### 3.1 `projects`

```sql
CREATE TABLE projects (
    id                TEXT PRIMARY KEY,          -- UUIDv7
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    variables_json    TEXT NOT NULL DEFAULT '[]',-- Vec<Variable> (secret values excluded; secret_ref only)
    settings_json     TEXT NOT NULL DEFAULT '{}',-- ProjectSettings (TLS, proxy, default headers, sync opts)
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,             -- BLAKE3 of canonical syncable payload
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,             -- client_id
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX idx_projects_active_created ON projects (deleted, created_at DESC, id DESC);
```

### 3.2 `collections`

```sql
CREATE TABLE collections (
    id                TEXT PRIMARY KEY,          -- UUIDv7
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    sort_order        INTEGER NOT NULL DEFAULT 0,
    variables_json    TEXT NOT NULL DEFAULT '[]',-- Vec<Variable> (overrides project variables)
    settings_json     TEXT NOT NULL DEFAULT '{}',-- CollectionSettings (auth inheritance, defaults)
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX idx_collections_project_order ON collections (project_id, deleted, created_at DESC, id DESC);
```

### 3.3 `requests`

```sql
CREATE TABLE requests (
    id                TEXT PRIMARY KEY,          -- UUIDv7
    collection_id     TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    sort_order        INTEGER NOT NULL DEFAULT 0,
    method            TEXT NOT NULL DEFAULT 'GET',
    url               TEXT NOT NULL DEFAULT '',
    query_params_json TEXT NOT NULL DEFAULT '[]',-- Vec<KeyValueItem>
    headers_json      TEXT NOT NULL DEFAULT '[]',-- Vec<HeaderItem> (custom + default overrides)
    auth_json         TEXT NOT NULL DEFAULT '{"type":"none"}', -- AuthConfig (secret_ref only)
    body_json         TEXT NOT NULL DEFAULT '{"type":"none"}', -- RequestBody (references blobs.id for binary)
    settings_json     TEXT NOT NULL DEFAULT '{}',-- RequestSettings (timeout, redirects, TLS, proxy)
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX idx_requests_collection_order ON requests (collection_id, deleted, created_at DESC, id DESC);
CREATE INDEX idx_requests_project ON requests (project_id, deleted);
```

*Note on `project_id` on `requests`*: Denormalized alongside `collection_id` with a foreign key (and validated on collection moves) so project-scoped sync queries, exports, and conflict lookups run via a single indexed scan.

---

## 4. Auto-Persisted Draft Layer & Undo/Redo

This layer cleanly resolves the tension between **automatic SQLite persistence** (zero data loss on crash) and **explicit commit/save state (`CTRL+S` + unsaved-changes confirmation)**.

```sql
CREATE TABLE entity_drafts (
    entity_type       TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request')),
    entity_id         TEXT NOT NULL,
    draft_payload_json TEXT NOT NULL,            -- Full serialized draft state
    base_revision     INTEGER NOT NULL,          -- Committed revision this draft started from
    is_new_uncommitted INTEGER NOT NULL DEFAULT 0 CHECK (is_new_uncommitted IN (0, 1)),
    updated_at        TEXT NOT NULL,
    PRIMARY KEY (entity_type, entity_id)
);

-- Bounded per-entity undo/redo stack persisted for crash-safe undo across sessions (pruned e.g. last 100 steps/entity)
CREATE TABLE edit_history (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_type       TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request')),
    entity_id         TEXT NOT NULL,
    seq               INTEGER NOT NULL,
    payload_json      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    UNIQUE (entity_type, entity_id, seq)
);
```

- When a user edits a request, `entity_drafts` is updated automatically (debounced ~250ms, immediate on blur/send/tab switch).
- On `CTRL+S`, a single SQLite transaction:
  1. Validates and writes the draft into `projects` / `collections` / `requests`.
  2. Increments `revision` by 1 and recomputes `content_hash`.
  3. Deletes the `entity_drafts` row.
  4. Runs `PRAGMA wal_checkpoint(PASSIVE)`.
  5. Emits an `entity:committed` event. Remote synchronization is never auto-triggered by `CTRL+S` and is always initiated explicitly by the user.

---

## 5. Content-Addressed Chunked BLOB Storage (Zero External Files)

Supports streaming binary request bodies and arbitrarily large HTTP response bodies (including multi-gigabyte chunked transfers) strictly inside SQLite with bounded O(1 MiB) RAM usage.

```sql
CREATE TABLE blobs (
    id                TEXT PRIMARY KEY,          -- UUIDv7 (or content-addressed lookup via blake3_hash)
    blake3_hash       TEXT NOT NULL,             -- BLAKE3 hex of UNCOMPRESSED bytes
    sha256_hash       TEXT,                      -- Optional SHA-256 hex (computed when needed for interop)
    total_size        INTEGER NOT NULL,          -- Uncompressed byte length
    stored_size       INTEGER NOT NULL,          -- Sum of compressed chunk byte lengths
    chunk_size        INTEGER NOT NULL DEFAULT 1048576, -- 1 MiB uncompressed per chunk
    chunk_count       INTEGER NOT NULL,
    compression       TEXT NOT NULL DEFAULT 'none' CHECK (compression IN ('none', 'zstd')),
    mime_type         TEXT,
    original_filename TEXT,
    created_at        TEXT NOT NULL
);

CREATE INDEX idx_blobs_blake3 ON blobs (blake3_hash);

CREATE TABLE blob_chunks (
    blob_id           TEXT NOT NULL REFERENCES blobs(id) ON DELETE CASCADE,
    chunk_index       INTEGER NOT NULL,          -- 0-based
    uncompressed_size INTEGER NOT NULL,
    data              BLOB NOT NULL,             -- Raw or Zstd-compressed bytes
    PRIMARY KEY (blob_id, chunk_index)
) WITHOUT ROWID;
```

### Why `WITHOUT ROWID` + 1 MiB Chunks?
- Range reads for the HEX viewer (`offset..offset+len`) compute `start_chunk = offset / chunk_size` and `end_chunk = (offset + len - 1) / chunk_size`, fetching only 1–2 chunks directly from the clustered primary key index.
- Streaming HTTP responses write one 1 MiB chunk at a time while incrementally updating the BLAKE3 hasher.
- Garbage collection deletes unreferenced `blobs` rows (via `DELETE FROM blobs WHERE id NOT IN (...)` during maintenance) when responses or binary request bodies are deleted.

---

## 6. Response History & Saved Examples

Runtime response history is kept strictly separate from synced project definitions unless explicitly marked as saved/syncable (Section 8).

```sql
CREATE TABLE responses (
    id                TEXT PRIMARY KEY,          -- UUIDv7 (time-ordered!)
    request_id        TEXT NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status_code       INTEGER NOT NULL,
    status_text       TEXT NOT NULL DEFAULT '',
    http_version      TEXT NOT NULL DEFAULT 'HTTP/1.1',
    headers_json      TEXT NOT NULL DEFAULT '[]',-- Ordered Vec<(String, String)> preserving duplicates
    raw_headers       TEXT,                      -- Synthesized/captured raw header block
    content_type      TEXT,
    body_size         INTEGER NOT NULL DEFAULT 0,
    body_hash         TEXT,                      -- BLAKE3 hex of uncompressed body
    body_blob_id      TEXT REFERENCES blobs(id) ON DELETE SET NULL,
    timing_json       TEXT NOT NULL,             -- { dns_ms, ttfb_ms, download_ms, total_ms, ... }
    request_snapshot_json TEXT NOT NULL,         -- Resolved method/URL/headers (with secrets REDACTED!)
    received_at       TEXT NOT NULL,
    is_saved_example  INTEGER NOT NULL DEFAULT 0 CHECK (is_saved_example IN (0, 1)),
    example_name      TEXT,
    sync_enabled      INTEGER NOT NULL DEFAULT 0 CHECK (sync_enabled IN (0, 1)),
    revision          INTEGER NOT NULL DEFAULT 1,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

-- Optimized for "show latest 10 responses, lazy-load older via keyset pagination"
CREATE INDEX idx_responses_request_history
    ON responses (request_id, deleted, received_at DESC, id DESC);

CREATE INDEX idx_responses_saved_sync
    ON responses (project_id, sync_enabled, deleted);
```

### Keyset Pagination Query (Latest 10 + Infinite Scroll)
```sql
SELECT id, status_code, status_text, content_type, body_size, timing_json,
       received_at, is_saved_example, example_name, sync_enabled
FROM responses
WHERE request_id = ?1
  AND deleted = 0
  AND (?2 IS NULL OR id < ?2)
ORDER BY id DESC
LIMIT 10;
```
Notice that metadata queries **never touch `blob_chunks`**, so listing or scrolling thousands of responses takes < 1 ms even if individual responses are hundreds of megabytes.

---

## 7. Tombstones, Synchronization State & Conflicts

```sql
CREATE TABLE tombstones (
    entity_id         TEXT PRIMARY KEY,          -- Deleted UUIDv7 (never reused)
    entity_type       TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    project_id        TEXT,                      -- Scope for project-level sync
    deleted_at        TEXT NOT NULL,
    deleted_by        TEXT NOT NULL,             -- client_id
    deleted_revision  INTEGER NOT NULL,          -- Repository/project revision where deletion was recorded
    synced            INTEGER NOT NULL DEFAULT 0 CHECK (synced IN (0, 1))
);

CREATE INDEX idx_tombstones_project ON tombstones (project_id, deleted_revision);

-- Configured storage providers & repository bindings
CREATE TABLE storage_providers (
    id                TEXT PRIMARY KEY,          -- UUIDv7
    name              TEXT NOT NULL,
    provider_type     TEXT NOT NULL CHECK (provider_type IN (
                          'local_fs', 'nas', 'github', 'gitlab',
                          'google_drive', 'onedrive', 'icloud_drive', 'dropbox'
                      )),
    mode              TEXT NOT NULL DEFAULT 'sync' CHECK (mode IN ('sync', 'backup_only', 'manual_only')),
    config_json       TEXT NOT NULL,             -- Provider-specific non-secret config (path, repo, folder_id)
    credential_ref    TEXT,                      -- Reference key in OS keyring (never raw secret!)
    is_default        INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

-- Links a local Project to a StorageProvider repository
CREATE TABLE project_sync_bindings (
    project_id              TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    provider_id             TEXT NOT NULL REFERENCES storage_providers(id) ON DELETE RESTRICT,
    repository_id           TEXT NOT NULL,       -- UUIDv7 of remote repository
    remote_root_path        TEXT NOT NULL DEFAULT '',
    last_synced_revision    INTEGER NOT NULL DEFAULT 0,
    last_synced_at          TEXT,
    sync_responses          INTEGER NOT NULL DEFAULT 0 CHECK (sync_responses IN (0, 1)),
    sync_policy             TEXT NOT NULL DEFAULT 'manual' CHECK (sync_policy IN ('manual', 'on_save', 'periodic')),
    conflict_policy         TEXT NOT NULL DEFAULT 'prompt' CHECK (conflict_policy IN ('prompt', 'keep_both')),
    last_error              TEXT
);

-- Tracks the last-synced ancestor snapshot per entity to enable true 3-way merge!
CREATE TABLE sync_entity_baselines (
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    entity_type       TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    entity_id         TEXT NOT NULL,
    base_revision     INTEGER NOT NULL,
    base_hash         TEXT NOT NULL,
    base_payload_json TEXT NOT NULL,             -- Last mutually agreed canonical JSON
    remote_etag       TEXT,                      -- Provider ETag/SHA for change detection & CAS
    synced_at         TEXT NOT NULL,
    PRIMARY KEY (project_id, entity_type, entity_id)
);

-- Preserves unresolved sync conflicts (never silently overwritten!)
CREATE TABLE sync_conflicts (
    id                 TEXT PRIMARY KEY,         -- UUIDv7
    project_id         TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    entity_type        TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    entity_id          TEXT NOT NULL,
    conflict_kind      TEXT NOT NULL CHECK (conflict_kind IN (
                           'modify_modify', 'modify_delete', 'delete_modify', 'duplicate_uuid_import'
                       )),
    base_payload_json  TEXT,                     -- Common ancestor (nullable on duplicate import)
    local_payload_json TEXT,                     -- Local version (nullable on local delete)
    remote_payload_json TEXT,                    -- Remote version (nullable on remote delete)
    local_revision     INTEGER,
    remote_revision    INTEGER,
    detected_at        TEXT NOT NULL,
    resolved           INTEGER NOT NULL DEFAULT 0 CHECK (resolved IN (0, 1)),
    resolution         TEXT,                     -- 'keep_local', 'keep_remote', 'merged', 'keep_both'
    resolved_at        TEXT
);

CREATE INDEX idx_sync_conflicts_open ON sync_conflicts (project_id, resolved);
```

---

## 8. Application Metadata, Settings & UI Session State

```sql
-- Key-value app settings (non-secret; DB path lives in bootstrap.json in OS config dir)
CREATE TABLE app_settings (
    key               TEXT PRIMARY KEY,
    value_json        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

-- Local client identity (generated once as UUIDv7 on first launch)
-- Stored in app_settings under key = 'client_identity': { "client_id": "...", "device_label": "..." }

-- Open tabs, tab ordering, active selection, panel sizes for instant crash/restart restoration
CREATE TABLE ui_session_state (
    id                INTEGER PRIMARY KEY CHECK (id = 1),
    state_json        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
```

---

## 9. Database Location & Lossless Relocation Protocol

Because the SQLite path itself must be configurable, a tiny bootstrap file lives in the OS-standard application config directory (`tauri::path::BaseDirectory::AppConfig` -> `bootstrap.json`):

```json
{
  "format_version": 1,
  "database_path": "/home/user/.local/share/ApiOTeam/apioteam.db",
  "previous_database_path": null
}
```

### Safe Relocation Steps
1. User selects a new target file path in **Settings -> Storage**.
2. Backend validates destination directory is writable, has sufficient free disk space (`>= 1.5x` current DB size), and is not inside a conflicting file.
3. Backend acquires an application-wide write lock (pauses pending HTTP response saves and background sync jobs).
4. Executes `VACUUM INTO ?dest_path` on the active connection — SQLite produces a clean, self-contained, WAL-consolidated copy without touching the source file.
5. Opens a temporary read-only connection to `dest_path`, runs `PRAGMA integrity_check;` (must return `ok`), and verifies table row counts match (`projects`, `collections`, `requests`, `responses`, `blobs`, `blob_chunks`).
6. Writes `bootstrap.json.tmp`, calls `sync_all()`, and atomically renames to `bootstrap.json`.
7. Swaps the active SQLite connection pool to `dest_path` and closes old handles.
8. Only after step 7 succeeds, optionally deletes the old `.db` / `-wal` / `-shm` files if the user opted to move rather than copy (default: keep old copy as backup or move cleanly with confirmation).
