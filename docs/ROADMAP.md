# ApiOTeam — Phased Implementation Roadmap

Development proceeds strictly phase-by-phase. Each phase concludes with automated tests, verified build artifacts, and clean commits pushed to `Harveyhase68/apiooteam` before the next phase begins. No mock/stub functionality is ever presented as complete.

---

## Phase 1 — Foundation
**Goal:** Establish a rock-solid Tauri 2 + Rust Cargo workspace + React 19 + TypeScript + Tailwind CSS 4 + SQLite foundation with core domain models, migrations, and the desktop shell.

### Deliverables
- Cargo workspace (`crates/apio-domain`, `crates/apio-storage-sqlite`, `crates/apio-secrets`, `src-tauri`).
- Frontend scaffold (Vite, React 19, TypeScript strict, Tailwind CSS 4, Vitest, Zustand).
- Complete `apio-domain` core types, UUIDv7 IDs, canonical JSON + BLAKE3 hashing.
- Versioned SQLite migration runner (`0001_initial_schema.sql`), WAL mode, FK enforcement, `bootstrap.json` configurable DB path, and chunked BLOB I/O primitives.
- OS credential store adapter (`apio-secrets`) + log redaction filter.
- Tauri 2 IPC command layer + automated TypeScript DTO type generation + `apio-blob://` custom protocol skeleton.
- Basic desktop 3-region UI shell (Top Toolbar, Left Sidebar, Main Area, Bottom Panel, Status Bar) with Light/Dark/System themes.

### Exit Criteria & Tests
- `cargo test` passes for UUIDv7 monotonicity, canonical hashing stability, SQLite migrations, WAL recovery, and chunked BLOB write/range-read round-trips.
- `pnpm test` passes for UI shell smoke tests and theme switching.
- `tauri dev` / `cargo check` builds cleanly with zero warnings.

---

## Phase 2 — Project Management, Tabs & Safe Persistence
**Goal:** Full local CRUD and desktop workflow for Projects, Collections, Requests, Variables, Tabs, Drafts, Undo/Redo, and lossless DB relocation.

### Deliverables
- Project, Collection, and Request CRUD services in Rust (newest-first default sort, drag-and-drop reordering/reparenting, duplicate with fresh UUIDv7, soft delete + tombstone creation).
- Project & Collection variable management (including `is_secret` -> OS keyring integration) and Collection/Project settings panels.
- Auto-persisted `entity_drafts` layer + `edit_history` Undo/Redo + explicit `CTRL+S` commit & WAL checkpoint.
- Multi-tab workspace (switch, close, reorder, keyboard navigation, restored via `ui_session_state` on launch).
- Unsaved-changes confirmation dialog (Save & Commit / Keep Draft / Discard / Cancel) on tab close, project close, and window quit.
- Live lossless SQLite database relocation (`VACUUM INTO` + integrity check + atomic `bootstrap.json` swap) in Settings.
- Configurable keyboard shortcuts system.

### Exit Criteria & Tests
- Integration tests verifying crash recovery of drafts, `CTRL+S` revision increments, tombstone recording on delete, and lossless DB relocation with data verification.
- Vitest tests for tree navigation, tab management, dirty-state transitions, and shortcut dispatch.

---

## Phase 3 — HTTP Engine, Auth, Bodies & Variables
**Goal:** Production-grade, non-blocking HTTP client supporting all methods, auth schemes, body formats, binary files, and live variable UX.

### Deliverables
- `crates/apio-http` powered by `reqwest` + `tokio` + `rustls` (OS root CAs, custom CA, mTLS client certs, configurable proxy, TLS verification toggle, request cancellation).
- Full HTTP methods: `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, `TRACE`, `CONNECT` (dedicated tunnel probe where applicable), plus arbitrary custom methods.
- URL editor synced bidirectionally with enabled/disabled query params and configurable URL encoding.
- Headers manager: default headers (editable/deletable/toggleable), custom headers, duplicate header support, header import/export.
- Authentication engine:
  - No Auth, Inherit from Collection, API Key (Header/Query), Basic Auth, Bearer Token, JWT Bearer (HS*/RS*/ES* signing), OAuth 1.0, and OAuth 2.0 (Authorization Code + PKCE via safe loopback callback server, Client Credentials, automatic token refresh + keyring cache).
- Request body editors: None, Raw/JSON/XML/Text (CodeMirror 6), Form URL Encoded, Multipart Form Data, Binary (file picker, drag-and-drop, clipboard paste, large file streaming into SQLite `blob_chunks`, interactive HEX editor).
- Variable substitution engine (`Collection` > `Project`) at execution time without mutating stored requests, plus inline `{{var}}` hover preview & click-to-edit popover in UI.
- Automatic secret redaction in logs and saved request snapshots.

### Exit Criteria & Tests
- End-to-end Rust HTTP test suite against local `wiremock` / `axum` test servers covering all HTTP methods, duplicate headers, multipart/binary streaming, variable resolution, JWT signing, OAuth 1.0, OAuth 2.0 PKCE + refresh, proxy, TLS, and log redaction assertions.

---

## Phase 4 — Response Processing, Streaming Viewer & History
**Goal:** Fast, memory-safe response storage, inspection, and history management for payloads of any size.

### Deliverables
- Streaming response ingestion directly from `reqwest::Response::bytes_stream()` into SQLite `blob_chunks` (Zstd compression for compressible types, BLAKE3 hashing, zero arbitrary default size limit).
- Honest client-observed timing instrumentation (`dns_ms`, `ttfb_ms`, `download_ms`, `total_ms` — clearly distinguished from server processing time).
- Response Viewer with auto Content-Type detection & manual mode switcher:
  - Text, JSON, XML, YAML, JavaScript, Markdown, HTML, Images, Binary, and virtualized streaming HEX viewer (`apio-blob://` range reads).
- Parsed + raw response headers view with copy actions.
- Response History panel (bottom region): latest 10 responses by default, keyset-paginated infinite scroll, open, delete, save as reusable named example, export/import response, toggle sync inclusion.

### Exit Criteria & Tests
- Automated streaming test with a large synthetic binary payload (e.g., 100+ MiB) proving bounded memory usage, exact BLAKE3 integrity, and sub-millisecond metadata history queries.
- Frontend tests for response viewer format switching, HEX virtualized windowing, and history pagination.

---

## Phase 5 — Portable JSON Repository Format & Import/Export
**Goal:** Transparent, versioned, secret-safe JSON repository serialization and safe import/export workflows.

### Deliverables
- `crates/apio-repo-format`: serializer/deserializer for `format_version: 1` (`repository.json`, `manifest.json`, `project.json`, `collections/`, `requests/`, `responses/`, `assets/`, `tombstones/`).
- Content-addressed binary asset export/import (no Base64 inlining for large bodies; optional Zstd compression explicitly declared in metadata).
- Secret stripping by default (`is_secret: true, value: null, secret_placeholder: true`).
- Export & Import UI for: Complete Project, Single Collection, Single Request, Single Response, with optional response history inclusion.
- Preflight duplicate-UUID and tombstone collision detector with explicit user resolution (Skip / Import as Copy with remapped UUIDv7s / Merge).

### Exit Criteria & Tests
- Round-trip property & golden-file tests (SQLite -> JSON Repo -> clean SQLite) verifying zero data loss, zero secret leakage, exact BLAKE3 asset matching, and deterministic duplicate-UUID conflict handling.

---

## Phase 6 — Synchronization Engine, Locks & Core Providers (FS, NAS, GitHub, GitLab)
**Goal:** Complete provider-agnostic synchronization engine with safe locking, 3-way merge, conflict preservation, and the first 4 providers.

### Deliverables
- `crates/apio-sync`: `StorageProvider` trait, capability model, Lock Manager (acquire, heartbeat renewal, expired-lock verification & takeover, owner-only release), 3-way merge engine, `sync_conflicts` persistence, tombstone retention & stale-client reconciliation.
- Conflict Resolution UI (Base / Local / Remote comparison; Keep Local / Keep Remote / Custom Merge / Keep Both).
- `crates/apio-providers` (Batch 1):
  - Local Filesystem provider (`O_CREAT | O_EXCL` + atomic rename).
  - Local NAS / Network Share provider (read-back verification + lease checks).
  - GitHub provider (PAT + OAuth PKCE, atomic Git Tree commits, ref CAS locking).
  - GitLab provider (PAT + OAuth PKCE, self-hosted URL support, atomic multi-action commits).
- Backup-only mode and manual/on-save/periodic sync policies.

### Exit Criteria & Tests
- Deterministic multi-client synchronization test harness simulating two independent SQLite DBs syncing concurrently against a shared provider:
  - Disjoint edits merge cleanly.
  - Conflicting edits produce preserved `sync_conflicts` (zero silent overwrites).
  - Active lock blocks concurrent writer; expired lock triggers re-check + takeover; crashed writer never corrupts manifest.
  - Offline client deletion propagation via tombstones + stale-client horizon guard.

---

## Phase 7 — Cloud Storage Providers (Google Drive, OneDrive, iCloud Drive, Dropbox)
**Goal:** Complete the full set of 8 storage providers with honest locking semantics and secure OAuth2 PKCE authentication.

### Deliverables
- `crates/apio-providers` (Batch 2):
  - Google Drive v3 provider (OAuth2 PKCE + BYO Client ID, ETag `If-Match` + duplicate-lock verification).
  - Microsoft OneDrive / Graph API provider (OAuth2 PKCE + BYO Client ID, `conflictBehavior=fail` + `If-Match` ETag CAS).
  - Dropbox API v2 provider (OAuth2 PKCE + BYO Client ID, `WriteMode::Add` + `rev` CAS).
  - Apple iCloud Drive provider (macOS/Windows synced folder integration, conflict-copy detector, explicit UI notice of eventual-consistency lock limits).
- Unified Provider Setup & Diagnostics UI (connection health check, capability badge showing lock guarantee, quota/size warnings).

### Exit Criteria & Tests
- Shared `StorageProvider` contract test suite passing against mock HTTP APIs for Google Drive, OneDrive, and Dropbox (including lock race, precondition failure, and streaming upload tests) + filesystem simulation tests for iCloud conflict-copy detection.

---

## Phase 8 — Quality, Performance, Documentation & Release Automation
**Goal:** Harden for production open-source release under AGPL-3.0.

### Deliverables
- Full automated test coverage audit (unit, integration, sync chaos tests, frontend Vitest suite).
- Performance benchmarks (startup time, 10,000-request tree load, 500 MiB response streaming & HEX scrolling, incremental sync of 1,000-request project).
- Comprehensive error handling audit (no panics in production paths, clear actionable error messages).
- User & contributor documentation (installation, sync provider setup guides, repository format spec, security model, AGPL-3.0 compliance).
- Cross-platform packaging & GitHub Actions CI/CD:
  - Continuous checks on PR/push (`cargo fmt`, `cargo clippy`, `cargo test`, `pnpm lint`, `pnpm test`).
  - Release workflow building:
    - **Windows:** NSIS/MSI installer + **Portable build** (standalone ZIP/EXE with relative portable DB option).
    - **Linux:** AppImage & `.deb`.
    - **macOS:** `.dmg` (universal / arm64 + x64).
  - Automated GitHub Releases with SHA-256 checksums.
