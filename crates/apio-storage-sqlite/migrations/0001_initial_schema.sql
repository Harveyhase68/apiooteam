-- ApiOTeam Initial SQLite Schema (Version 1)
-- Enforces WAL mode, foreign keys, UUIDv7 primary keys, chunked BLOB storage,
-- draft/commit separation, response history keyset pagination, and sync metadata.

CREATE TABLE IF NOT EXISTS projects (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    variables_json    TEXT NOT NULL DEFAULT '[]',
    settings_json     TEXT NOT NULL DEFAULT '{}',
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_projects_active_created
    ON projects (deleted, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS collections (
    id                TEXT PRIMARY KEY,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    sort_order        INTEGER NOT NULL DEFAULT 0,
    variables_json    TEXT NOT NULL DEFAULT '[]',
    settings_json     TEXT NOT NULL DEFAULT '{}',
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_collections_project_order
    ON collections (project_id, deleted, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS requests (
    id                TEXT PRIMARY KEY,
    collection_id     TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    sort_order        INTEGER NOT NULL DEFAULT 0,
    method            TEXT NOT NULL DEFAULT '{"kind":"get"}',
    url               TEXT NOT NULL DEFAULT '',
    query_params_json TEXT NOT NULL DEFAULT '[]',
    headers_json      TEXT NOT NULL DEFAULT '[]',
    auth_json         TEXT NOT NULL DEFAULT '{"type":"none"}',
    body_json         TEXT NOT NULL DEFAULT '{"type":"none"}',
    settings_json     TEXT NOT NULL DEFAULT '{}',
    revision          INTEGER NOT NULL DEFAULT 1,
    content_hash      TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    updated_by        TEXT NOT NULL,
    deleted           INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_requests_collection_order
    ON requests (collection_id, deleted, created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_requests_project
    ON requests (project_id, deleted);

CREATE TABLE IF NOT EXISTS entity_drafts (
    entity_type        TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request')),
    entity_id          TEXT NOT NULL,
    draft_payload_json TEXT NOT NULL,
    base_revision      INTEGER NOT NULL,
    is_new_uncommitted INTEGER NOT NULL DEFAULT 0 CHECK (is_new_uncommitted IN (0, 1)),
    updated_at         TEXT NOT NULL,
    PRIMARY KEY (entity_type, entity_id)
);

CREATE TABLE IF NOT EXISTS edit_history (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_type  TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request')),
    entity_id    TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    UNIQUE (entity_type, entity_id, seq)
);

CREATE TABLE IF NOT EXISTS blobs (
    id                TEXT PRIMARY KEY,
    blake3_hash       TEXT NOT NULL,
    sha256_hash       TEXT,
    total_size        INTEGER NOT NULL,
    stored_size       INTEGER NOT NULL,
    chunk_size        INTEGER NOT NULL DEFAULT 1048576,
    chunk_count       INTEGER NOT NULL,
    compression       TEXT NOT NULL DEFAULT 'none' CHECK (compression IN ('none', 'zstd')),
    mime_type         TEXT,
    original_filename TEXT,
    created_at        TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_blobs_blake3
    ON blobs (blake3_hash);

CREATE TABLE IF NOT EXISTS blob_chunks (
    blob_id           TEXT NOT NULL REFERENCES blobs(id) ON DELETE CASCADE,
    chunk_index       INTEGER NOT NULL,
    uncompressed_size INTEGER NOT NULL,
    data              BLOB NOT NULL,
    PRIMARY KEY (blob_id, chunk_index)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS responses (
    id                    TEXT PRIMARY KEY,
    request_id            TEXT NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
    project_id            TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status_code           INTEGER NOT NULL,
    status_text           TEXT NOT NULL DEFAULT '',
    http_version          TEXT NOT NULL DEFAULT 'HTTP/1.1',
    headers_json          TEXT NOT NULL DEFAULT '[]',
    raw_headers           TEXT,
    content_type          TEXT,
    body_size             INTEGER NOT NULL DEFAULT 0,
    body_hash             TEXT,
    body_blob_id          TEXT REFERENCES blobs(id) ON DELETE SET NULL,
    timing_json           TEXT NOT NULL,
    request_snapshot_json TEXT NOT NULL,
    received_at           TEXT NOT NULL,
    is_saved_example      INTEGER NOT NULL DEFAULT 0 CHECK (is_saved_example IN (0, 1)),
    example_name          TEXT,
    sync_enabled          INTEGER NOT NULL DEFAULT 0 CHECK (sync_enabled IN (0, 1)),
    revision              INTEGER NOT NULL DEFAULT 1,
    updated_at            TEXT NOT NULL,
    updated_by            TEXT NOT NULL,
    deleted               INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_responses_request_history
    ON responses (request_id, deleted, received_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_responses_saved_sync
    ON responses (project_id, sync_enabled, deleted);

CREATE TABLE IF NOT EXISTS tombstones (
    entity_id        TEXT PRIMARY KEY,
    entity_type      TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    project_id       TEXT,
    deleted_at       TEXT NOT NULL,
    deleted_by       TEXT NOT NULL,
    deleted_revision INTEGER NOT NULL,
    synced           INTEGER NOT NULL DEFAULT 0 CHECK (synced IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_tombstones_project
    ON tombstones (project_id, deleted_revision);

CREATE TABLE IF NOT EXISTS storage_providers (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    provider_type  TEXT NOT NULL CHECK (provider_type IN (
                       'local_fs', 'nas', 'github', 'gitlab',
                       'google_drive', 'onedrive', 'icloud_drive', 'dropbox'
                   )),
    mode           TEXT NOT NULL DEFAULT 'sync' CHECK (mode IN ('sync', 'backup_only', 'manual_only')),
    config_json    TEXT NOT NULL,
    credential_ref TEXT,
    is_default     INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS project_sync_bindings (
    project_id           TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    provider_id          TEXT NOT NULL REFERENCES storage_providers(id) ON DELETE RESTRICT,
    repository_id        TEXT NOT NULL,
    remote_root_path     TEXT NOT NULL DEFAULT '',
    last_synced_revision INTEGER NOT NULL DEFAULT 0,
    last_synced_at       TEXT,
    sync_responses       INTEGER NOT NULL DEFAULT 0 CHECK (sync_responses IN (0, 1)),
    sync_policy          TEXT NOT NULL DEFAULT 'manual' CHECK (sync_policy IN ('manual', 'on_save', 'periodic')),
    conflict_policy      TEXT NOT NULL DEFAULT 'prompt' CHECK (conflict_policy IN ('prompt', 'keep_both')),
    last_error           TEXT
);

CREATE TABLE IF NOT EXISTS sync_entity_baselines (
    project_id        TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    entity_type       TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    entity_id         TEXT NOT NULL,
    base_revision     INTEGER NOT NULL,
    base_hash         TEXT NOT NULL,
    base_payload_json TEXT NOT NULL,
    remote_etag       TEXT,
    synced_at         TEXT NOT NULL,
    PRIMARY KEY (project_id, entity_type, entity_id)
);

CREATE TABLE IF NOT EXISTS sync_conflicts (
    id                  TEXT PRIMARY KEY,
    project_id          TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    entity_type         TEXT NOT NULL CHECK (entity_type IN ('project', 'collection', 'request', 'response')),
    entity_id           TEXT NOT NULL,
    conflict_kind       TEXT NOT NULL CHECK (conflict_kind IN (
                            'modify_modify', 'modify_delete', 'delete_modify', 'duplicate_uuid_import'
                        )),
    base_payload_json   TEXT,
    local_payload_json  TEXT,
    remote_payload_json TEXT,
    local_revision      INTEGER,
    remote_revision     INTEGER,
    detected_at         TEXT NOT NULL,
    resolved            INTEGER NOT NULL DEFAULT 0 CHECK (resolved IN (0, 1)),
    resolution          TEXT,
    resolved_at         TEXT
);

CREATE INDEX IF NOT EXISTS idx_sync_conflicts_open
    ON sync_conflicts (project_id, resolved);

CREATE TABLE IF NOT EXISTS app_settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS ui_session_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    state_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
