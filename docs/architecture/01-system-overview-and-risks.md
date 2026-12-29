# 01. System Overview, Specification Analysis & Architectural Risks

## 1. Specification Summary

**ApiOTeam** is a local-first, offline-capable desktop API development and testing application built with **Tauri 2, Rust, React 19, TypeScript, Tailwind CSS 4, and SQLite**, licensed under **AGPL-3.0**.

Core invariants extracted from the Master Specification:
- **Zero-account local-first core:** Full offline usability; no cloud dependency in core crates.
- **3-level domain hierarchy:** `Project -> Collection -> Request`. No Workspaces and no separate Environment entity; variables live directly on Projects and Collections (`Collection` overrides `Project`).
- **Immutable identity:** Every Project, Collection, Request, Response, Lock, and Conflict record uses **UUIDv7** (monotonically time-ordered, never changed on rename/move, never reused after deletion).
- **SQLite as sole local persistence layer:** All metadata, history, and binary request/response bodies live inside SQLite (no external sidecar files for the local DB), with configurable DB location and lossless relocation.
- **Portable JSON repository format:** Human-readable, versioned per-entity JSON files with externalized binary assets (never Base64-inlined for large bodies), tombstones, and a repository manifest.
- **Provider-independent synchronization:** One sync engine targeting a common `StorageProvider` trait across Local FS, NAS/SMB/NFS, GitHub, GitLab, Google Drive, OneDrive, iCloud Drive, and Dropbox.
- **Safety & transparency:** Automatic local persistence with explicit commit/save semantics (`CTRL+S`), never silently discarding local edits or silently overwriting remote conflicts, OS keyring secret storage, and secret-free default exports.

---

## 2. High-Level System Architecture

To enforce Mandatory Engineering Rules #1–#3 (no unnecessary abstractions, no duplicated business logic between frontend and backend, no complex logic in React components), **all domain logic, persistence, variable resolution, HTTP execution, auth flows, hashing, import/export, and synchronization live exclusively in Rust**.

The React frontend is a thin, reactive desktop UI layer communicating with Rust over typed Tauri 2 IPC commands, events, and a custom binary streaming protocol.

```mermaid
flowchart TB
    subgraph UI["Frontend (React 19 + TypeScript + Tailwind CSS 4)"]
        Layout["Desktop Shell (Toolbar / Tree / Tabs / History)"]
        Store["Thin UI Store (Tabs, Selection, Draft Buffer, Theme)"]
        Editors["Code / Form / Variable Popover / Virtualized HEX Viewer"]
    end

    subgraph IPC["Tauri 2 Bridge"]
        Commands["Typed Commands (JSON DTOs)"]
        Events["Backend Push Events (Sync, HTTP Progress, Lock State)"]
        Proto["Custom Protocol apio-blob:// (Zero-Copy Binary Streaming)"]
    end

    subgraph Core["Rust Core Workspace (src-tauri / crates)"]
        AppSvc["Application Services (Use-Case Orchestration)"]
        Domain["apio-domain (Models, UUIDv7, Canonical Hash, Diff/Merge)"]
        DB["apio-storage-sqlite (WAL, Migrations, Chunked BLOBs, Drafts)"]
        HTTP["apio-http (reqwest, Auth/OAuth2, Var Resolver, Streaming)"]
        Secrets["apio-secrets (OS Keyring + Redaction)"]
        Repo["apio-repo-format (Versioned JSON Export/Import, Assets)"]
        Sync["apio-sync (Sync Engine, Locks, 3-Way Merge, Tombstones)"]
        Providers["apio-providers (StorageProvider Trait + 8 Backends)"]
    end

    UI <--> IPC
    IPC <--> AppSvc
    AppSvc --> Domain
    AppSvc --> DB
    AppSvc --> HTTP
    AppSvc --> Secrets
    AppSvc --> Repo
    AppSvc --> Sync
    HTTP --> Secrets
    HTTP --> DB
    Sync --> Repo
    Sync --> Providers
    Sync --> DB
    Providers --> Secrets
```

### Recommended Rust Workspace Layout

Keeping domain and infrastructure in a Cargo workspace (with `src-tauri` as the thin desktop entrypoint) ensures fast incremental compilation, strict dependency direction (core crates never depend on Tauri or cloud SDKs), and headless unit/integration testing without launching a WebView:

```text
apiooteam/
├── Cargo.toml                     # Cargo workspace root
├── package.json                   # Frontend workspace (Vite + React 19 + Tailwind 4 + Vitest)
├── src/                           # React 19 frontend
│   ├── app/                       # Shell, providers, keyboard shortcut manager
│   ├── components/                # Reusable UI primitives (design system)
│   ├── features/                  # Feature slices: projects, requests, response, sync, settings
│   ├── ipc/                       # Generated/typed Tauri command & event bindings
│   └── stores/                    # Thin UI state (Zustand or React context + reducers)
├── crates/
│   ├── apio-domain/               # Pure domain types, UUIDv7, variables, canonical hashing, merge logic
│   ├── apio-storage-sqlite/       # SQLite pool, migrations, repositories, chunked BLOB I/O, relocation
│   ├── apio-secrets/              # OS credential store abstraction + log redaction
│   ├── apio-http/                 # HTTP execution, streaming, timing, auth (Basic/JWT/OAuth1/OAuth2 PKCE)
│   ├── apio-repo-format/          # Portable JSON serialization, import/export, Zstd assets, validation
│   ├── apio-sync/                 # Sync state machine, lock manager, 3-way merge, tombstones, conflict handling
│   └── apio-providers/            # StorageProvider trait + LocalFS, NAS, GitHub, GitLab, GDrive, OneDrive, iCloud, Dropbox
├── src-tauri/                     # Tauri 2 shell: commands, custom URI protocol, native menus, window state
└── docs/                          # Architecture specs, ADRs, roadmap
```

### Dependency Rules (Enforced by Cargo)
1. `apio-domain` has **zero** I/O, database, network, or Tauri dependencies.
2. `apio-storage-sqlite`, `apio-http`, `apio-repo-format`, and `apio-sync` depend on `apio-domain` (and `apio-secrets` where needed), never on `src-tauri`.
3. `apio-providers` implements `StorageProvider` defined in `apio-sync` (or a small shared trait module); cloud provider backends can be feature-gated at compile time without changing core code.
4. TypeScript DTO types are generated from Rust types (e.g. via `ts-rs` or `specta`) so IPC contracts cannot drift silently.

---

## 3. Identified Architectural Risks, Tensions & Contradictions

Careful analysis of the specification reveals **10 concrete architectural tensions and risks** that must be resolved cleanly in the design before implementation starts.

### Risk 1 — Auto-Persistence vs. Explicit Commit / Dirty Close Confirmation
- **Spec tension:**
  - Section 4: *"All changes must be persisted automatically. `CTRL+S` must explicitly trigger a database flush/checkpoint and any necessary synchronization-related save operations."*
  - Section 11: *"All changes must be persisted automatically in SQLite. However, the application must maintain a clear distinction between persisted local changes and the last committed request definition. When closing a modified request, project or application, provide an appropriate save/confirmation dialog if changes have not been explicitly committed."*
- **Why this is dangerous if mishandled:** If every keystroke overwrites the canonical `requests` table and increments `revision`, then (a) there is no "last committed definition" to diff against or revert to, (b) every keystroke triggers sync churn, and (c) close confirmation becomes meaningless.
- **Architectural resolution:** Introduce an explicit **Draft Layer (`entity_drafts`)** inside SQLite alongside the canonical committed tables:
  - Every edit auto-saves (debounced ~250ms, plus immediate save on blur/tab-switch) into `entity_drafts` in SQLite. Crash recovery is 100% automatic.
  - Canonical tables (`projects`, `collections`, `requests`) hold the **last committed definition** with `revision` and `content_hash`.
  - `CTRL+S` (and Menu -> Save / Save As...) atomically commits the draft into the canonical table, increments `revision`, clears the draft, marks the item `pending_sync` (if synced), and executes a SQLite `PRAGMA wal_checkpoint(PASSIVE)` — synchronization itself is **never** triggered automatically and is always initiated explicitly by the user.
  - Sending a request executes the **active draft** if present (without forcing a commit), matching developer expectations.
  - Closing an item/app with uncommitted drafts prompts: **Save & Commit**, **Keep Draft (Restore Next Time)**, **Discard Draft**, or **Cancel**.

### Risk 2 — Lock File Name `{project_name}.lock` Conflicts with Immutable UUIDv7 Identity
- **Spec contradiction:**
  - Section 3: *"UUIDs are permanent identifiers and must never change when an object is renamed or moved."*
  - Section 5: Projects are keyed by `projects/<project-uuid>/`.
  - Section 7: *"Use a project-level lock file: `{project_name}.lock`."*
- **Why this breaks:**
  1. Two projects can share the same display name.
  2. Display names can contain characters illegal on Windows/macOS/cloud providers (`/ \ : * ? " < > |`, trailing dots/spaces).
  3. If Client A renames `"Billing API"` to `"Payments API"` while Client B still knows it as `"Billing API"`, they write two *different* lock files and both believe they hold an exclusive lock!
- **Architectural resolution:** Key the lock file by immutable UUIDv7: `projects/<project-uuid>/sync.lock` (or `locks/<project-uuid>.lock`), and include `"project_name"` inside the lock JSON payload for human inspection. *(Flagged in `docs/DECISIONS.md` ADR-001 for user confirmation.)*

### Risk 3 — Global `repository.json` Revision vs. Project-Level Locking
- **Spec tension:**
  - Section 6 defines a single root `repository.json` containing `global_revision` and registered clients.
  - Section 7 defines a **project-level** lock.
- **Why this breaks:** If Client A syncs Project 1 and Client B syncs Project 2 concurrently in the same repository, separate project locks will **not** prevent concurrent read-modify-write races on the shared root `repository.json`.
- **Architectural resolution:**
  - Make **each Project** carry its own `projects/<project-uuid>/manifest.json` (`project_revision`, `tombstone_horizon_revision`, `client_acks`) protected by `projects/<project-uuid>/sync.lock`.
  - Keep root `repository.json` as a lightweight repository index (`repository_id`, `format_version`, `global_revision`, list of project summaries & tombstones) updated via optimistic CAS/ETag retry (or a short-lived `repository.lock` when adding/removing projects or advancing `global_revision`).
  - *(Flagged in `docs/DECISIONS.md` ADR-002 for user confirmation.)*

### Risk 4 — Arbitrarily Large Binary Bodies Inside SQLite BLOBs Without OOM
- **Spec tension:**
  - Section 4: *"Binary request bodies and response bodies must be stored as SQLite BLOBs. Do not rely on external binary files for the local database."*
  - Section 8: *"Do not impose an arbitrary default response-size limit. Support streaming responses and large payloads. Avoid loading unnecessarily large response bodies entirely into frontend memory."*
- **Technical constraint:** SQLite limits any single BLOB column to `SQLITE_MAX_LENGTH` (default 1 GB, hard max ~2.14 GB), and incremental `sqlite3_blob_write` requires knowing the exact final byte length beforehand — impossible for HTTP `Transfer-Encoding: chunked` responses! Loading a 500 MB response into a single `Vec<u8>` or IPC JSON payload would crash the app.
- **Architectural resolution:**
  - Implement **Content-Addressed Chunked BLOB Storage** inside SQLite (`blobs` + `blob_chunks`, fixed 1 MiB uncompressed chunk size).
  - HTTP responses stream directly from `reqwest::Response::bytes_stream()` into a BLAKE3 hasher + Zstd compressor + `blob_chunks` rows inside a single SQLite transaction, keeping Rust RAM usage bounded to a few MiB regardless of payload size (even multi-gigabyte responses!).
  - The frontend reads slices (e.g., 64 KiB pages for HEX viewer, first N KB for text preview, or direct image bytes) via a Tauri custom protocol (`apio-blob://localhost/<blob_id>?offset=0&len=65536`), completely avoiding JSON/Base64 IPC overhead.
  - 100% of local data stays inside the single SQLite database file (no external sidecar files).

### Risk 5 — Cloud Provider Locking Limitations (Especially iCloud Drive & Git Providers)
- **Spec requirement:** Exclusive lock semantics across 8 heterogeneous storage providers (Local FS, NAS, GitHub, GitLab, Google Drive, OneDrive, iCloud Drive, Dropbox).
- **Technical reality:**
  - **iCloud Drive** has **no public cross-platform REST API** for third-party desktop apps on Windows/Linux; on macOS/Windows it operates via an asynchronously synced local folder where atomic remote locking does not exist and Apple's daemon silently creates conflict files (`file 2.json`).
  - **GitHub / GitLab** are Git repositories, not dumb blob stores: writing and deleting a `.lock` file via Git commits creates noisy lock/unlock commit spam and fails if two users push simultaneously. However, Git APIs offer **true atomic Compare-And-Swap** on Git refs (`HEAD` commit SHA or a dedicated lock ref `refs/apiooteam/locks/<project-uuid>`).
  - **Google Drive / OneDrive / Dropbox** vary in conditional creation/update support (`If-Match` / `rev` / `mode=add` / `generation`).
  - **NAS / SMB / NFS** reliability depends on protocol version (SMB3/NFSv4 support atomic `O_CREAT|O_EXCL`; older mounts may not).
- **Architectural resolution:** Expose explicit `ProviderCapabilities` on `StorageProvider` (`atomic_create_exclusive`, `etag_conditional_write`, `git_ref_cas`, `eventual_local_sync_folder`) and implement provider-specific lock strategies + honest UI/documentation warnings where exclusive locking is best-effort (e.g., iCloud Drive). Never fake atomicity!

### Risk 6 — OAuth Credentials for Cloud Storage Providers in an Open-Source Desktop App
- **Spec requirement:** No mandatory ApiOTeam cloud service/accounts; open-source AGPL-3.0; supports Google Drive, OneDrive, Dropbox, GitHub, GitLab.
- **Technical reality:** Publishing an open-source desktop app with embedded OAuth `client_secret` values is impossible/insecure (anyone can extract them), and Google/Microsoft require verified OAuth consent screens for public Drive/OneDrive apps.
- **Architectural resolution:**
  - Use **OAuth 2.0 Authorization Code + PKCE** (public native client, no client secret) with loopback redirect `http://127.0.0.1:<ephemeral_port>/oauth/callback`.
  - Support **Personal Access Tokens (PATs)** as an immediate zero-OAuth-setup option for GitHub and GitLab.
  - Allow users to configure **custom OAuth Client IDs (BYO OAuth App)** in provider settings (with optional official community-registered PKCE client IDs if the maintainer chooses to register them later).

### Risk 7 — Secret Leakage Through Project/Collection Variables
- **Spec tension:** Section 3 puts variables on Projects & Collections, while Section 9 & 13 prohibit storing credentials in plaintext or exporting secrets in JSON repositories by default.
- **Why this happens in practice:** Users routinely store Bearer tokens, API keys, and passwords inside `{{api_key}}` variables, not only inside the Auth tab.
- **Architectural resolution:**
  - Give every variable an `is_secret: bool` flag (plus optional heuristic warning if a variable name matches `token|secret|password|apikey|key`).
  - Store secret variable values and Auth credentials exclusively in the **OS Credential Store** (`keyring`: Windows Credential Manager, macOS Keychain, Linux Secret Service) referenced only by an opaque `secret_key` UUID/path.
  - Default JSON exports emit the variable definition with `is_secret: true` and `value: null` so structure/documentation stays intact without leaking secrets.
  - On Linux environments without a D-Bus Secret Service daemon, never silently fall back to plaintext — inform the user and offer a passphrase-encrypted local keystore (Argon2id + XChaCha20-Poly1305) or session-only in-memory secrets.

### Risk 8 — Tombstone Pruning & Offline Client Resurrection
- **Spec requirement:** Section 6 requires preserving deleted UUIDv7s as tombstones, ensuring offline clients receive deletions, and not prematurely removing tombstones.
- **Risk:** If tombstones are deleted after a fixed time while an offline client has not synced yet, reconnecting causes that client to mistake its local copy for a "new" object and resurrect deleted data.
- **Architectural resolution:**
  - Record `tombstone_horizon_revision` in the manifest whenever tombstones are pruned.
  - Automatic pruning only deletes tombstones older than the retention window (default: 90 days) **AND** `<= min(active_client.last_synced_revision)`.
  - If a client reconnects with `local_last_synced_revision < remote.tombstone_horizon_revision`, sync refuses blind merge and enters **Safe Stale-Client Reconciliation** (showing local-only items and asking whether to drop them as deleted or re-import them as new copies with new UUIDv7s).

### Risk 9 — `CONNECT` Method, Raw Response Headers & Timing Granularity in `reqwest`
- **Spec requirements:** Section 9 requires `CONNECT, where technically applicable`; Section 10 requires raw response header representation where available and timing breakdown without misrepresenting total time as server time.
- **Technical reality:**
  - `reqwest` natively supports all standard methods (`GET`..`TRACE`) and arbitrary custom methods, but does not expose HTTP `CONNECT` tunneling directly or wire-level raw header byte order (especially on HTTP/2 where headers are lowercase/HPACK-encoded).
  - `reqwest` alone only yields total elapsed time unless instrumented.
- **Architectural resolution:**
  - Wrap `reqwest` behind `apio-http`'s `HttpExecutor`:
    - Instrument DNS resolution (`reqwest::dns::Resolve`) and response-header arrival vs. body-completion timestamps to reliably report: `dns_ms` (where resolvable), `ttfb_ms` (first byte / headers received), `download_ms`, and `total_ms` — explicitly labeled as client-observed network timings, never "server processing time".
    - Capture headers preserving duplicate keys and exact order returned by `hyper` (`HeaderMap` preserves order and duplicates); synthesize faithful raw HTTP header lines (noting HTTP/2 canonical lowercase when applicable).
    - Implement `CONNECT` via a dedicated `tokio::net::TcpStream` + `hyper` tunnel probe path when explicitly invoked against a proxy/host:port target, with clear UI guidance where inapplicable.
    - Use `rustls` with OS native root certificates (`rustls-platform-verifier` / `rustls-native-certs`) + optional user-provided custom CA, client certs (mTLS), and per-project/request TLS verification toggle (with loud visual warning when disabled).

### Risk 10 — Lossless Live SQLite Database Relocation
- **Spec requirement:** Section 4 requires configurable SQLite DB path and lossless relocation.
- **Risk:** Moving an open WAL-mode DB by copying files directly risks losing uncommitted WAL frames or leaving corrupted `-shm`/`-wal` sidecars.
- **Architectural resolution:**
  - Maintain a tiny bootstrap config file (`bootstrap.json` in OS app config dir) pointing to the active DB path.
  - Relocation protocol: (1) Acquire exclusive app-level write barrier (block new sync/writes); (2) Run `VACUUM INTO '<dest_path>'` (produces a clean, compacted, crash-safe copy atomically); (3) Open `<dest_path>`, run `PRAGMA integrity_check` and verify entity row counts; (4) Atomically rewrite `bootstrap.json` (temp file + fsync + rename); (5) Switch active DB pool to `<dest_path>`; (6) Optionally remove old DB files only after verification succeeds (or keep backup as user preference).

### Minor Naming Note
- The GitHub repository slug is `Harveyhase68/apiooteam` (double `o`), while the Master Specification names the product **ApiOTeam** (single `O`). All architecture docs use **ApiOTeam** as the product name; bundle ID, binary name, and crate prefix (`apio-*`) are listed in `docs/DECISIONS.md` for final confirmation.
