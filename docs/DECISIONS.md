# Architectural Decision Records (Confirmed)

All core architectural decisions below have been confirmed and govern implementation across Phases 1–8.

---

### ADR-001: Project Lock File Naming (`projects/<project-uuid>/sync.lock`) — **Accepted**
- **Decision:** Store the project lock file at `projects/<project-uuid>/sync.lock` keyed by immutable UUIDv7, including `"project_name"` inside the JSON payload for human readability.
- **Rationale:** Project display names may be duplicated across projects, contain OS-illegal characters, or change on rename. Keying by UUIDv7 eliminates split-brain locks.

---

### ADR-002: Per-Project Manifest + Root Repository Manifest — **Accepted**
- **Decision:** Each project maintains its own `projects/<project-uuid>/manifest.json` (`project_revision`, object hash index, `tombstone_horizon_revision`, client acks) protected by its project lock. Root `repository.json` acts as the repository index (`repository_id`, `format_version`, `global_revision`, project index) updated via optimistic CAS/ETag retry.
- **Rationale:** Syncing one project never locks the entire repository.

---

### ADR-003: Local SQLite Persistence, Explicit Save (`CTRL+S` / Save As) & Explicit User-Triggered Sync — **Accepted (Refined)**
- **Decision:**
  1. All local edits are crash-safely backed up into SQLite `entity_drafts`.
  2. Committing changes into canonical SQLite tables (`revision += 1` + `PRAGMA wal_checkpoint(PASSIVE)`) happens explicitly via **`CTRL+S`**, **Menu -> Save**, or **Menu -> Save As...** (which saves a copy under a new name/collection with a new UUIDv7).
  3. Clicking **Send** executes the currently edited request directly without forcing a commit or synchronization.
  4. **Synchronization is ALWAYS explicitly triggered by the user** — `CTRL+S` never automatically starts network/cloud synchronization.
  5. **No remote tombstones ("Leichen") for unsynced scratch items:** If a user creates a quick test request, tests it, and deletes it before ever syncing it to a remote repository (no entry in `sync_entity_baselines`), deleting it removes it cleanly locally without generating a remote tombstone. Only entities that were previously synchronized generate a synced tombstone upon deletion.
  6. Closing a modified tab or app with uncommitted drafts prompts the user (Save & Commit / Keep Draft for Next Launch / Discard / Cancel) so work is never silently discarded.

---

### ADR-004: Chunked BLOB Storage Inside SQLite for Large Binary Payloads — **Accepted**
- **Decision:** Store binary request and response bodies in `blobs` + `blob_chunks` (1 MiB uncompressed chunks, optional Zstd compression for compressible MIME types, BLAKE3 content-addressed) 100% inside SQLite. Stream slices to the WebView via Tauri's `apio-blob://` custom protocol.
- **Rationale:** Supports arbitrarily large chunked HTTP responses with O(1 MiB) RAM and zero external sidecar files.

---

### ADR-005: GitHub & GitLab Locking Strategy — **Accepted**
- **Decision:** Use isolated Git refs (`refs/apiooteam/locks/<project-uuid>`) via Git's atomic ref Compare-And-Swap API for locking, and commit synced project JSON/assets as a single clean atomic Git Tree commit on the target branch (falling back to a lock branch only if custom refs are restricted by host policy).

---

### ADR-006: Cloud Provider OAuth Client IDs (Google Drive, OneDrive, Dropbox) — **Accepted**
- **Decision:** Implement OAuth 2.0 Authorization Code + PKCE (loopback `127.0.0.1` redirect) with user-configurable OAuth Client IDs (BYO OAuth App), plus Personal Access Token (PAT) support for GitHub and GitLab.

---

### ADR-007: Secrets in Variables & Linux Keyring Fallback — **Accepted**
- **Decision:**
  1. Project & Collection variables support `is_secret: bool`; secret values and Auth credentials live exclusively in the OS Credential Store (`keyring`).
  2. Default JSON exports never contain secret values (`"is_secret": true, "value": null, "secret_placeholder": true`).
  3. On headless Linux without a D-Bus Secret Service daemon, never fall back to plaintext — offer a passphrase-encrypted local keystore (Argon2id + XChaCha20-Poly1305) or session-only in-memory storage.

---

### ADR-008: Naming, Bundle Identifier, Repository & Packaging — **Accepted**
- **Decision:**
  - Product / Window Name: **ApiOTeam**
  - Executable Name: `ApiOTeam.exe` (Windows) / `apioteam` (Linux/macOS)
  - Tauri Bundle Identifier: `dev.apioteam.app`
  - Rust Crate Prefix: `apio-*`
  - **GitHub Repository:** Strictly `https://github.com/Harveyhase68/apiooteam` (double `o` — never touch any separate `apioteam` repository).
  - Release Packaging: Windows NSIS Installer + Portable ZIP (`apioteam.portable` marker file activates portable local data mode), plus Linux (AppImage/`.deb`) and macOS (`.dmg`).

---

### ADR-009: Frontend Editor, State Store, IPC Types & Variable Syntax — **Accepted**
- **Decision:**
  - Code / JSON / XML / YAML / Body Editor: **CodeMirror 6**
  - Variable Syntax: Keep **`{{variable_name}}`** across URL, query params, headers, auth, and request bodies (CodeMirror 6 custom `MatchDecorator` renders inline hover tooltips and click-to-edit popovers without colliding with JSON/XML syntax highlighting).
  - Thin UI State Store: **Zustand**
  - Rust-to-TypeScript IPC Types: **`ts-rs`**
