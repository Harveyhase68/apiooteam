# ApiOTeam

**ApiOTeam** is a modern, lightweight, cross-platform, local-first desktop application for API development and testing.

Inspired by Postman and Bruno, ApiOTeam focuses on a clear and predictable user interface, automatic local SQLite persistence, transparent versioned JSON repository exports, and explicit, provider-independent synchronization — with **no mandatory accounts, cloud lock-in, or proprietary data formats**.

## Core Principles

- **Local-First & Offline-Capable:** Everything works locally out of the box with zero sign-up.
- **Simple Hierarchy:** `Project -> Collection -> Request` (no Workspaces, no separate Postman Environments).
- **Permanent Identity:** Every entity uses an immutable **UUIDv7** identifier.
- **SQLite Primary Store:** WAL-mode SQLite database with chunked BLOB storage for arbitrarily large binary payloads and full crash recovery.
- **Portable JSON Repository Format:** Human-readable, versioned JSON files with content-addressed binary assets and safe tombstone tracking.
- **Explicit Synchronization:** Provider-agnostic sync engine supporting Local Filesystem, NAS/Network Shares, GitHub, GitLab, Google Drive, OneDrive, iCloud Drive, and Dropbox.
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

## Architecture Documentation

This repository is currently in the **Architecture & Design** phase (pre-implementation):

1. [System Overview & Architectural Risks](docs/architecture/01-system-overview-and-risks.md) — Specification analysis, workspace/crate boundaries, and identified contradictions & mitigations.
2. [SQLite Database Schema](docs/architecture/02-database-schema.md) — Tables, indexes, migrations, chunked BLOB streaming, draft vs. committed state, and safe database relocation.
3. [Rust Domain Models](docs/architecture/03-domain-models.md) — Strongly typed Rust domain definitions, UUIDv7 newtypes, auth/secret references, and canonical hashing.
4. [Portable JSON Repository Format](docs/architecture/04-repository-format.md) — Directory layout, manifest schema, entity JSON schemas, binary assets, tombstones, and import/export conflict handling.
5. [Synchronization Protocol & Storage Providers](docs/architecture/05-sync-and-storage-providers.md) — `StorageProvider` trait, capability matrix, lock protocol, 3-way merge engine, and tombstone retention.
6. [Application UI Architecture](docs/architecture/06-ui-architecture.md) — Desktop 3-region layout, ApiOTeam visual design language, state management, variable popover UX, and virtualized binary/HEX viewing.
7. [Phased Implementation Roadmap](docs/ROADMAP.md) — Phases 1–8 deliverables, exit criteria, and verification strategy.
8. [Open Technical Decisions](docs/DECISIONS.md) — Architectural Decision Records (ADRs) requiring confirmation before Phase 1 begins.

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE](LICENSE) for full details.
