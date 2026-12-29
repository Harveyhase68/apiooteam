# 04. Portable JSON Repository Format

## 1. Design Principles

- **Transparent & human-readable:** Pretty-printed UTF-8 JSON (2-space indent, trailing newline) suitable for Git diffs, manual inspection, and external tooling.
- **Versioned:** Every manifest and entity JSON file includes `"format_version": 1` to support safe, deterministic future schema migrations.
- **No Base64 bloat:** Large binary request/response bodies are stored as separate content-addressed files under `assets/`, referenced by BLAKE3 hash and metadata from the entity JSON.
- **Secret-safe by default:** Credentials and secret variables are **never** written into JSON exports by default. Only structural placeholders (`"is_secret": true, "value": null`) are serialized.
- **Immutable identity:** Filenames use UUIDv7 (`<uuid>.json`) so renaming a project, collection, or request never causes file-rename churn or broken references.

---

## 2. Repository Directory Layout

```text
repository/
├── repository.json                          # Root repository manifest & project index
├── tombstones/
│   └── projects/
│       └── <project-uuid>.json              # Deleted project tombstones
└── projects/
    └── <project-uuid>/
        ├── manifest.json                    # Per-project sync manifest (project_revision, client acks, horizon)
        ├── sync.lock                        # Project-level synchronization lock (see ADR-001)
        ├── project.json                     # Project metadata, variables, settings
        ├── collections/
        │   └── <collection-uuid>.json       # One JSON file per collection
        ├── requests/
        │   └── <request-uuid>.json          # One JSON file per request
        ├── responses/                       # Optional: saved examples / opted-in synced responses only
        │   └── <response-uuid>.json         # Response metadata + asset reference
        ├── assets/                          # Content-addressed binary payloads (request & response bodies)
        │   └── <blake3-prefix-2>/
        │       └── <blake3-full>.bin        # Or .bin.zst if compressed (explicitly declared in JSON)
        └── tombstones/
            └── <entity-uuid>.json           # Deleted collection/request/response tombstones
```

### Why Separate `repository.json` + Per-Project `manifest.json`?
- Preserves the repository-level manifest (`repository_id`, `format_version`, `global_revision`, `updated_at`, `registered_clients`) required by Section 6.
- Allows independent concurrent synchronization of different projects without locking the entire repository (see `docs/DECISIONS.md` ADR-002).
- Keeps binary assets scoped inside each project folder so exporting/importing a single project is self-contained.

---

## 3. File Schemas (`format_version: 1`)

### 3.1 Root Manifest (`repository.json`)

```json
{
  "format_version": 1,
  "repository_id": "019b8a10-1000-7000-8000-000000000001",
  "global_revision": 42,
  "tombstone_horizon_revision": 0,
  "updated_at": "2026-12-29T14:30:00.000Z",
  "projects": [
    {
      "id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
      "name": "Payments API",
      "project_revision": 18,
      "updated_at": "2026-12-29T14:30:00.000Z"
    }
  ],
  "clients": {
    "019b8a01-aaaa-7000-8000-000000000001": {
      "label": "Workstation-Win11",
      "last_synced_revision": 42,
      "last_seen_at": "2026-12-29T14:30:00.000Z"
    }
  }
}
```

*Important:* Client registration in `clients` is **advisory** (for stale-client detection and safe tombstone retention). A brand-new or unregistered client can always clone/sync a repository without pre-registration.

### 3.2 Per-Project Manifest (`projects/<project-uuid>/manifest.json`)

```json
{
  "format_version": 1,
  "project_id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
  "project_revision": 18,
  "tombstone_horizon_revision": 0,
  "updated_at": "2026-12-29T14:30:00.000Z",
  "updated_by": "019b8a01-aaaa-7000-8000-000000000001",
  "objects": {
    "project": {
      "id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
      "revision": 4,
      "content_hash": "b3:8a9f..."
    },
    "collections": {
      "019b8a24-...": { "revision": 3, "content_hash": "b3:21cd..." }
    },
    "requests": {
      "019b8a25-...": { "revision": 7, "content_hash": "b3:99ef..." }
    },
    "responses": {
      "019b8a29-...": { "revision": 1, "content_hash": "b3:44ab..." }
    }
  },
  "tombstones": {
    "019b8a22-...": {
      "entity_type": "request",
      "deleted_revision": 15,
      "deleted_at": "2026-12-28T09:12:00.000Z"
    }
  },
  "clients": {
    "019b8a01-aaaa-7000-8000-000000000001": {
      "last_synced_revision": 18,
      "last_seen_at": "2026-12-29T14:30:00.000Z"
    }
  }
}
```

**Performance benefit:** Storing the `(revision, content_hash)` index inside `manifest.json` lets the sync engine determine *which* files changed with a **single remote read**, avoiding hundreds of unnecessary HTTP GET requests against cloud providers like Google Drive, Dropbox, or GitHub!

### 3.3 Project JSON (`projects/<project-uuid>/project.json`)

```json
{
  "format_version": 1,
  "entity_type": "project",
  "id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
  "revision": 4,
  "content_hash": "b3:8a9f...",
  "created_at": "2026-12-20T10:00:00.000Z",
  "updated_at": "2026-12-29T14:15:00.000Z",
  "updated_by": "019b8a01-aaaa-7000-8000-000000000001",
  "deleted": false,
  "name": "Payments API",
  "description": "Core payment gateway endpoints",
  "variables": [
    {
      "id": "019b8a23-8000-7000-8000-000000000002",
      "name": "base_url",
      "enabled": true,
      "is_secret": false,
      "value": "https://api.example.com/v1"
    },
    {
      "id": "019b8a23-8000-7000-8000-000000000003",
      "name": "api_key",
      "enabled": true,
      "is_secret": true,
      "value": null,
      "secret_placeholder": true
    }
  ],
  "settings": {
    "default_headers": [],
    "default_timeout_ms": 30000,
    "follow_redirects": true,
    "max_redirects": 10,
    "tls": { "verify_certificates": true },
    "proxy": { "mode": "system", "no_proxy": [] }
  }
}
```

### 3.4 Collection JSON (`collections/<collection-uuid>.json`)
Same audit header (`format_version`, `entity_type: "collection"`, `id`, `project_id`, `revision`, `content_hash`, `created_at`, `updated_at`, `updated_by`, `deleted`) plus `name`, `description`, `sort_order`, `variables`, and `settings`.

### 3.5 Request JSON (`requests/<request-uuid>.json`)

```json
{
  "format_version": 1,
  "entity_type": "request",
  "id": "019b8a25-1111-7000-8000-000000000001",
  "project_id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
  "collection_id": "019b8a24-1111-7000-8000-000000000001",
  "revision": 7,
  "content_hash": "b3:99ef...",
  "created_at": "2026-12-21T11:00:00.000Z",
  "updated_at": "2026-12-29T14:20:00.000Z",
  "updated_by": "019b8a01-aaaa-7000-8000-000000000001",
  "deleted": false,
  "name": "Upload Receipt PDF",
  "description": "",
  "sort_order": 0,
  "method": { "kind": "post" },
  "url": "{{base_url}}/receipts",
  "query_params": [],
  "headers": [
    {
      "id": "019b8a25-2222-7000-8000-000000000001",
      "name": "Accept",
      "value": "application/json",
      "enabled": true,
      "is_default": true
    }
  ],
  "auth": {
    "type": "bearer",
    "prefix": "Bearer",
    "secret_placeholder": true
  },
  "body": {
    "type": "binary",
    "filename": "receipt.pdf",
    "content_type": "application/pdf",
    "byte_length": 482910,
    "asset": {
      "path": "assets/7f/7f4e9a...bin.zst",
      "blake3": "7f4e9a...",
      "sha256": "e3b0c4...",
      "compression": "zstd",
      "stored_size": 310244
    }
  },
  "settings": {
    "encode_url": true
  }
}
```

### 3.6 Response Metadata JSON (`responses/<response-uuid>.json`)
Contains response metadata (`status_code`, `status_text`, `http_version`, `headers`, `content_type`, `body_size`, `timing`, `received_at`, `is_saved_example`, `example_name`) and an `asset` pointer to `assets/<prefix>/<blake3>.bin[.zst]` (never inline Base64 for large bodies; small UTF-8 bodies <= 64 KiB may optionally also live in `assets/` uniformly so every response uses one clean asset mechanism).

### 3.7 Tombstone JSON (`tombstones/<entity-uuid>.json`)

```json
{
  "format_version": 1,
  "entity_type": "request",
  "entity_id": "019b8a22-5555-7000-8000-000000000001",
  "project_id": "019b8a23-7c4e-7a10-8f21-4c9e3a210001",
  "deleted_at": "2026-12-28T09:12:00.000Z",
  "deleted_by": "019b8a01-aaaa-7000-8000-000000000001",
  "deleted_revision": 15
}
```

---

## 4. Import & Export Packages

ApiOTeam supports both **Repository Directory Export** (folder tree above) and **Portable Single-Bundle Archive (`.apioteam.zip` / `.apioteam.json`)**:

| Scope | Export Format | Includes Binary Assets? | Includes Responses? |
|---|---|---|---|
| Complete Project | Directory or `.apioteam.zip` | Yes (`assets/`) | Optional (Saved examples / All / None) |
| Single Collection | Directory or `.apioteam.zip` (or `.json` if no binary assets) | Yes (`assets/`) | Optional |
| Single Request | `.json` or `.apioteam.zip` (if binary body/responses included) | Yes (`assets/`) | Optional |
| Single Response | `.json` + companion asset or `.apioteam.zip` | Yes | Single response |

### Duplicate UUID Conflict Handling on Import
Before writing imported records into SQLite, the importer runs a **dry-run preflight scan** comparing every incoming UUIDv7 against local active entities and local tombstones:
1. **No collision:** Import directly preserving original UUIDv7s.
2. **Duplicate UUID detected (exists locally):** Present an explicit import resolution UI per collision (with bulk "Apply to all"):
   - **Skip** (keep existing local item unchanged)
   - **Import as Copy** (generate new UUIDv7s and remap internal `project_id`/`collection_id`/`request_id` references cleanly)
   - **Merge / Update** (run the 3-way/2-way conflict preview; never overwrite silently)
3. **Matches local Tombstone:** Warn the user that this UUID was previously deleted locally and offer **Skip** or **Import as Copy (New UUIDv7)** (never silently resurrect a tombstoned UUID).
