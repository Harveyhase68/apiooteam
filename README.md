# ApiOTeam

**ApiOTeam** is a modern, lightweight, cross-platform, local-first desktop application for API development and testing.

Inspired by Postman and Bruno, ApiOTeam focuses on a clear and predictable user interface, automatic local SQLite persistence, transparent versioned JSON repository exports, and explicit, provider-independent synchronization — with **no mandatory accounts, cloud lock-in, or proprietary data formats**.

## Core Principles

- **Local-First & Offline-Capable:** Everything works locally out of the box with zero sign-up.
- **Simple Hierarchy:** `Project -> Collection -> Request` (no Workspaces, no separate Postman Environments).
- **Permanent Identity:** Every entity uses an immutable **UUIDv7** identifier.
- **SQLite Primary Store:** WAL-mode SQLite database with chunked BLOB storage for arbitrarily large binary payloads and full crash recovery.
- **Portable JSON Repository Format:** Human-readable, versioned JSON files with content-addressed binary assets and safe tombstone tracking.
- **Explicit Synchronization:** Provider-agnostic sync engine supporting Local Filesystem, NAS/Network Shares, GitHub, GitLab, Google Drive, OneDrive, iCloud Drive, and Dropbox. Sync is always initiated explicitly by the user.
- **Security by Default:** OS credential store integration, automatic secret redaction in logs, and secret exclusion from normal exports.

## Technology Stack

| Layer | Technology |
|---|---|
| Desktop Shell | Tauri 2 |
| Backend | Rust + Tokio |
| Frontend | React 19 + TypeScript + Tailwind CSS 4 |
| Local Database | SQLite (WAL mode, versioned migrations) |
| HTTP Engine | `reqwest` (with custom timing/TLS instrumentation) |
| Serialization | `serde` / `serde_json` |
| Compression & Hashing | Zstandard (`zstd`), BLAKE3, SHA-256 |
| Testing | Rust unit/integration tests + Vitest |

---

## Getting Started (Local Development)

### 1. Prerequisites

- **Rust** (stable toolchain via [rustup.rs](https://rustup.rs/))
- **Node.js 22+** (includes `npm` and `npx`)
- **pnpm** (Package Manager — install once via one of the following methods):
  ```bash
  # Option A (recommended if Node.js is installed):
  npm install -g pnpm

  # Option B (via Node Corepack):
  corepack enable
  corepack prepare pnpm@latest --activate

  # Option C (run without global install using npx):
  npx pnpm install
  npx pnpm tauri dev
  ```
- **Platform build tools for Tauri 2:**
  - **Windows:** [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (Desktop development with C++) + WebView2 (preinstalled on Windows 10/11).
  - **Linux (Ubuntu / Debian):**
    ```bash
    sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev pkg-config build-essential
    ```
  - **macOS:** Xcode Command Line Tools (`xcode-select --install`).

### 2. Install Dependencies & Start the Desktop App

```bash
git clone https://github.com/Harveyhase68/apiooteam.git
cd apiooteam

# Install frontend dependencies
pnpm install

# Launch ApiOTeam desktop app in development mode (compiles Rust + starts Vite dev server)
pnpm tauri dev
```

*(If you did not install `pnpm` globally, prefix the commands with `npx`, e.g. `npx pnpm install` and `npx pnpm tauri dev`.)*

### 3. Run Tests & Production Checks

```bash
# Rust unit & integration tests across all workspace crates
cargo test --workspace

# Frontend unit tests (Vitest)
pnpm test

# TypeScript type-check & Vite frontend production build
pnpm build

# Build native desktop installer / bundle (Tauri 2)
pnpm tauri build
```

---

## Architecture Documentation

1. [System Overview & Architectural Risks](docs/architecture/01-system-overview-and-risks.md) — Specification analysis, workspace/crate boundaries, and identified contradictions & mitigations.
2. [SQLite Database Schema](docs/architecture/02-database-schema.md) — Tables, indexes, migrations, chunked BLOB streaming, draft vs. committed state, and safe database relocation.
3. [Rust Domain Models](docs/architecture/03-domain-models.md) — Strongly typed Rust domain definitions, UUIDv7 newtypes, auth/secret references, and canonical hashing.
4. [Portable JSON Repository Format](docs/architecture/04-repository-format.md) — Directory layout, manifest schema, entity JSON schemas, binary assets, tombstones, and import/export conflict handling.
5. [Synchronization Protocol & Storage Providers](docs/architecture/05-sync-and-storage-providers.md) — `StorageProvider` trait, capability matrix, lock protocol, 3-way merge engine, and tombstone retention.
6. [Application UI Architecture](docs/architecture/06-ui-architecture.md) — Desktop 3-region layout, ApiOTeam visual design language, state management, variable popover UX, and virtualized binary/HEX viewing.
7. [Phased Implementation Roadmap](docs/ROADMAP.md) — Phases 1–8 deliverables, exit criteria, and verification strategy.
8. [Architectural Decision Records (Confirmed)](docs/DECISIONS.md) — Confirmed technical decisions governing Phases 1–8.

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE](LICENSE) for full details.
