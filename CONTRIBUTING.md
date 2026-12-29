# Contributing to ApiOTeam

Thank you for your interest in contributing to **ApiOTeam**!

## Architecture & Workspace Layout

ApiOTeam cleanly separates concerns across modular Rust crates and a thin React 19 UI:

```text
crates/
├── apio-domain/          # Core domain models, UUIDv7 newtypes, canonical BLAKE3 hashing, {{variable}} resolver
├── apio-secrets/         # OS Keyring store (with Windows chunking) & SecretRedactor
├── apio-storage-sqlite/  # SQLite WAL store, versioned migrations, chunked BLOBs, undo/redo, sync metadata
├── apio-http/            # Tokio + reqwest HTTP client, all 8 auth modes, streaming response ingestion
├── apio-repo-format/     # Portable versioned JSON repository serializer/deserializer (format_version: 1)
├── apio-sync/            # Provider-agnostic StorageProvider trait, LockManager, 3-way merge & SyncEngine
└── apio-providers/       # All 8 StorageProvider implementations (FS, NAS, GitHub, GitLab, GDrive, OneDrive, Dropbox, iCloud)
src-tauri/                # Tauri 2 desktop shell, IPC commands, apio-blob:// custom streaming protocol
src/                      # React 19 + TypeScript + Tailwind CSS 4 + CodeMirror 6 + Zustand UI
```

## Mandatory Engineering Principles

1. **No duplicated business logic:** All persistence, HTTP execution, variable resolution, hashing, import/export, and sync logic lives in Rust crates — React components stay thin and presentational.
2. **Never silently discard or overwrite user data:** Always preserve drafts, prompt on uncommitted changes, and persist conflicting sync edits in `sync_conflicts`.
3. **Never store or export plaintext secrets:** Use `SecretStore` (OS Keyring) and `secret_placeholder: true` in portable JSON.
4. **Version all schemas:** Database migrations (`crates/apio-storage-sqlite/migrations/`) and JSON formats (`format_version`) must be strictly versioned and backwards-safe.
5. **Automated tests required:** Every critical feature or bug fix must include automated Rust (`cargo test`) and/or Vitest (`pnpm test`) coverage.

## Local Verification Checklist Before Opening a PR

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo test --workspace
pnpm typecheck
pnpm test
pnpm build
```

## License

By contributing to ApiOTeam, you agree that your contributions will be licensed under the **AGPL-3.0** license (see [LICENSE](LICENSE)).
