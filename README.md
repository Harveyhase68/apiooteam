# ApiOTeam

**ApiOTeam** is a modern, lightweight, open-source, cross-platform API development and testing desktop application — built with **Tauri 2**, **Rust**, **React 19**, **TypeScript**, **Tailwind CSS 4**, and **SQLite**.

Local-first and offline-capable by design: **no mandatory accounts, no registration, no cloud lock-in, no proprietary formats, and no Postman Workspaces/Environments clutter.**

---

## Key Features

- **Clean 3-Level Hierarchy:** `Project -> Collection -> Request`, each identified by an immutable **UUIDv7** that never changes on rename or move.
- **No Environments Clutter:** Define `{{variable_name}}` directly on Projects and Collections (Collection overrides Project), with inline hover tooltips and click-to-edit popovers inside CodeMirror 6.
- **100% Local-First SQLite Storage:**
  - WAL mode, foreign keys, versioned auto-healing migrations with automatic pre-migration `VACUUM INTO` backups.
  - Chunked 1 MiB binary BLOBs (`blobs` + `blob_chunks`) with Zstandard compression and BLAKE3/SHA-256 verification — zero external sidecar files.
  - Lossless database relocation from Settings and full **Portable Mode** via an `apioteam.portable` marker file.
  - Crash-safe auto-drafts (`entity_drafts`) with explicit local commits (`Ctrl+S` / Save As) and persistent Undo/Redo.
- **Complete HTTP Engine (`reqwest` + Rustls):**
  - All standard HTTP methods (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`, `TRACE`, `CONNECT`) plus custom methods.
  - Default editable/toggleable/deletable headers, duplicate header support, query parameter syncing, and TLS/Proxy overrides.
  - All 8 Auth modes: No Auth, Inherit from Collection, API Key, Basic Auth, Bearer Token, JWT Bearer (HS/RS/ES), OAuth 1.0, and OAuth 2.0 (Authorization Code + PKCE loopback & Client Credentials + auto-refresh).
  - Request bodies: None, Raw (JSON/XML/Text), Binary (drag & drop + interactive HEX editor), Form URL Encoded, and Multipart Form Data.
- **Flexible Response Viewer & History:**
  - Auto-detected and manually switchable views: JSON, XML, YAML, JavaScript, Markdown (source + safe preview), HTML (source + sandboxed preview), Text, Image (zoom + dimensions), Binary (download), and streaming HEX viewer.
  - Latest 10 responses shown by default with cursor-based infinite scroll, Save as Example, Export/Import, and opt-in sync.
- **Transparent Portable JSON Repository (`format_version: 1`):**
  - Export/Import complete Projects, single Collections, single Requests, or single Responses.
  - Secrets are **stripped by default** (`secret_placeholder: true`); binary payloads are stored separately under content-addressed `assets/` (never Base64 in JSON).
  - Safe Preflight UUID & tombstone collision detector (`Skip`, `Import as Copy`, `Overwrite`).
- **Provider-Agnostic Explicit Synchronization (8 Storage Providers):**
  - Always explicitly user-triggered (`Ctrl+S` saves locally to SQLite and never triggers surprise cloud uploads).
  - Never-synced local scratch requests are deleted cleanly without creating remote tombstone "ghosts".
  - Field-level 3-way merge, preserved `sync_conflicts` with side-by-side Base/Local/Remote resolver (`Keep Local`, `Keep Remote`, `Custom Merge`, `Keep Both`), project-level locking with heartbeat renewal, and One-Way Backup snapshots.

### Supported Storage Providers & Locking Guarantees

| Provider | Authentication | Lock Mechanism | Lock Guarantee |
|---|---|---|---|
| **Local Filesystem** | Local OS permissions | `O_CREAT \| O_EXCL` + atomic rename + BLAKE3 ETag CAS | `StrongExclusive` |
| **Local NAS / Network Share** | Mounted SMB / NFS share | `O_CREAT \| O_EXCL` + mandatory post-write read-back | `OptimisticCas` |
| **GitHub** | PAT (OS Keyring) | Isolated Git ref CAS (`refs/apiooteam/locks/<uuid>`) + atomic Git Tree commits | `StrongExclusive` |
| **GitLab** | PAT (OS Keyring, self-hosted supported) | `last_commit_id` CAS + atomic multi-action commits | `StrongExclusive` |
| **Google Drive** | OAuth 2.0 PKCE (BYO Client ID) | Drive v3 `If-Match`/version CAS + post-create duplicate-lock guard | `OptimisticCas` |
| **Microsoft OneDrive** | OAuth 2.0 PKCE (BYO Client ID) | Graph API `conflictBehavior=fail` + `If-Match` eTag CAS | `StrongExclusive` |
| **Dropbox** | OAuth 2.0 PKCE (BYO App Key) | API v2 `WriteMode::Add` + `rev` CAS + `parent_rev` delete | `StrongExclusive` |
| **Apple iCloud Drive** | Local synced iCloud folder | Local `O_EXCL` + built-in conflict-copy & `.icloud` stub scanner | `BestEffortEventual` |

---

## Getting Started (Development)

### Prerequisites

1. **Rust** (stable, edition 2024): <https://rustup.rs>
2. **Node.js 22+**: <https://nodejs.org>
3. **pnpm** (if `pnpm` is not yet installed globally, install it via Node's `corepack` or `npm`/`npx`):
   ```bash
   # Option A (recommended via npm)
   npm install -g pnpm

   # Option B (via corepack)
   corepack enable

   # Option C (run once via npx without global install)
   npx pnpm install
   ```
4. **Linux only:** Install WebKitGTK & Tauri 2 system libraries:
   ```bash
   sudo apt-get update && sudo apt-get install -y \
     libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libdbus-1-dev libssl-dev pkg-config
   ```

### Run ApiOTeam in Development Mode

```bash
git clone https://github.com/Harveyhase68/apiooteam.git
cd apiooteam
pnpm install
pnpm tauri dev
```

### Run All Automated Tests

```bash
# Rust workspace unit, integration, cloud contract, and performance/scale tests
cargo test --workspace

# Rust Clippy lints
cargo clippy --workspace --all-targets

# Frontend TypeScript check, Vitest suite, and Vite production build
pnpm typecheck
pnpm test
pnpm build
```

---

## Building Installers & Portable Mode

### Standard Native Installers (NSIS / MSI / AppImage / `.deb` / `.dmg`)

```bash
pnpm tauri build
```

### Windows Portable Build

```powershell
pnpm tauri build --no-bundle
.\scripts\package-portable.ps1 -Version 0.1.0
```

This creates `dist-portable/ApiOTeam-0.1.0-windows-x64-portable.zip` containing `ApiOTeam.exe`, `apioteam.portable`, `LICENSE`, and `README.md`.

Whenever a file named `apioteam.portable` exists next to the executable, ApiOTeam automatically stores its SQLite database and configuration inside `./data/` next to the binary instead of the OS AppData directory — ideal for USB drives or zero-install enterprise environments.

### Creating a GitHub Release

Push a version tag (e.g. `git tag v0.1.0 && git push origin v0.1.0`) or trigger the **Release** workflow manually in GitHub Actions to build Windows NSIS/MSI installers, Windows Portable ZIP, Linux `.deb`/`.AppImage`/Portable `.tar.gz`, macOS `.dmg`, and `SHA256SUMS.txt`.

---

## Documentation

- [User Guide & Sync Provider Setup](docs/USER_GUIDE.md)
- [Security Architecture & Credential Handling](docs/SECURITY.md)
- [Architecture Specifications & Decisions](docs/DECISIONS.md)
- [Development Roadmap](docs/ROADMAP.md)
- [Contributing Guide](CONTRIBUTING.md)

---

## License

ApiOTeam is free and open-source software licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE](LICENSE) for details.
