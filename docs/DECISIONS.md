# Technical Decisions Requiring Confirmation (Proposed ADRs)

Before Phase 1 implementation begins, please review and confirm (or adjust) the following architectural decisions. Each item addresses a concrete tension or open choice in the Master Specification.

---

### ADR-001: Project Lock File Naming (`{project_uuid}` vs. `{project_name}.lock`)
- **Context:** Section 7 specifies `{project_name}.lock`, while Section 3 requires UUIDv7 permanent identity unaffected by renames. Using a mutable display name in a lock filename causes invalid-character failures across OSes/cloud providers, collisions on duplicate names, and split-brain locks when a project is renamed by one client.
- **Proposed Decision:** Store the lock file at `projects/<project-uuid>/sync.lock` (keyed by immutable UUIDv7) and include `"project_name"` inside the JSON payload for human readability.
- **Alternative:** Use `locks/<sanitized-slug>-<short-uuid>.lock` or strictly `{project_name}.lock` (with rename restrictions during sync).

---

### ADR-002: Per-Project Manifest + Root Repository Manifest
- **Context:** Section 6 defines a root `repository.json` with `global_revision`, while Section 7 defines a **project-level** lock. Without per-project manifests, two clients syncing different projects simultaneously race on the single root `repository.json`.
- **Proposed Decision:** Keep root `repository.json` (with `repository_id`, `format_version`, `global_revision`, project index, and client table) **and** add `projects/<project-uuid>/manifest.json` (`project_revision`, object hash index, `tombstone_horizon_revision`) protected by the project lock. Root `repository.json` updates via optimistic CAS/ETag retry.
- **Alternative:** Single repository-wide lock protecting the whole repository (simpler, but blocks concurrent sync of unrelated projects).

---

### ADR-003: Two-Layer Local Persistence (Auto-Saved Drafts vs. `CTRL+S` Committed State)
- **Context:** Section 4 requires automatic SQLite persistence + `CTRL+S` checkpoint/sync, while Section 11 requires distinguishing local auto-persisted changes from the last committed request definition and prompting on close if uncommitted.
- **Proposed Decision:**
  1. Keystrokes auto-save (debounced ~250ms) into SQLite `entity_drafts` (100% crash-safe).
  2. Clicking **Send** executes the active draft without forcing a commit.
  3. **`CTRL+S`** commits the draft to the canonical table (`revision += 1`), runs `PRAGMA wal_checkpoint(PASSIVE)`, and marks the item `Pending Sync` (or triggers sync if auto-sync-on-save is enabled).
  4. Closing a modified tab/app offers: **Save & Commit**, **Keep Drafts for Next Launch**, **Discard Drafts**, or **Cancel**.

---

### ADR-004: Chunked BLOB Storage Inside SQLite for Large Binary Payloads
- **Context:** Section 4 mandates storing binary bodies as SQLite BLOBs (no external local files), while Section 8 forbids arbitrary default size limits and requires streaming without loading huge payloads into memory. Single SQLite BLOBs cap at ~1–2 GB and cannot stream unknown-length chunked HTTP responses.
- **Proposed Decision:** Store binary bodies in `blobs` + `blob_chunks` (1 MiB chunks, optional Zstd compression for compressible MIME types, BLAKE3 content-addressed) 100% inside SQLite, streamed to the UI via Tauri's `apio-blob://` custom protocol.

---

### ADR-005: GitHub & GitLab Locking Strategy
- **Context:** Creating/deleting a `.lock` file as normal commits on `main` pollutes Git commit history with empty lock/unlock commits.
- **Proposed Decision:** Use an isolated Git ref (`refs/apiooteam/locks/<project-uuid>`) via Git's atomic ref Compare-And-Swap API for locking, and commit synced project JSON/assets as a single clean atomic Git Tree commit on the target branch. (Falls back cleanly to a `.lock` file on a dedicated lock branch if custom refs are restricted by a Git host policy.)
- **Alternative:** Commit/delete the `.lock` file directly on the data branch.

---

### ADR-006: Cloud Provider OAuth Client IDs (Google Drive, OneDrive, Dropbox)
- **Context:** ApiOTeam is an open-source AGPL-3.0 local-first desktop app with no central backend server.
- **Proposed Decision:** Implement OAuth 2.0 Authorization Code + PKCE (loopback redirect) with **Bring-Your-Own OAuth Client ID** fields in provider settings (plus PAT support for GitHub/GitLab). Official verified public PKCE Client IDs can be added later once registered by the project maintainer without changing any sync code.

---

### ADR-007: Secrets in Variables & Linux Keyring Fallback
- **Context:** Section 13 prohibits storing credentials in plaintext and exposing secrets in normal JSON exports.
- **Proposed Decision:**
  1. Add `is_secret: bool` to Project & Collection variables; store secret variable values and all Auth credentials in the OS Credential Store (`keyring`).
  2. Never export secret values by default (emit `"is_secret": true, "value": null, "secret_placeholder": true`).
  3. On headless/minimal Linux desktops without a D-Bus Secret Service daemon, never fall back to plaintext — prompt the user to unlock a passphrase-encrypted local keystore (Argon2id + XChaCha20-Poly1305) or use session-only memory storage.

---

### ADR-008: Naming, Bundle Identifier & Target Packaging Priority
- **Context:** The GitHub repo is `Harveyhase68/apiooteam` (double `o`), while the spec names the application **ApiOTeam** (single `O`). Phase 8 specifically highlights Windows Installer + Portable Build alongside cross-platform support.
- **Proposed Decision:**
  - Product / Window Name: **ApiOTeam**
  - Binary Name: `apioteam` (Windows: `ApiOTeam.exe`)
  - Tauri Bundle Identifier: `dev.apioteam.app` (or `io.github.harveyhase68.apioteam` — please confirm)
  - Rust Crate Prefix: `apio-*`
  - Release Targets: Windows (NSIS Installer + Portable ZIP with portable data mode when `apioteam.portable` marker file sits next to the executable), Linux (AppImage + `.deb`), macOS (`.dmg`).

---

### ADR-009: Frontend Editor & State Libraries
- **Proposed Decision:**
  - Code / JSON / XML / YAML / Body Editor: **CodeMirror 6** (lightweight, fast startup, ideal for custom `{{variable}}` inline hover/click widgets compared to heavy Monaco).
  - Thin UI State Store: **Zustand** (minimal footprint, fine-grained subscriptions).
  - IPC Type Safety: **`ts-rs`** (or `tauri-specta`) to generate TypeScript types directly from Rust structs.
