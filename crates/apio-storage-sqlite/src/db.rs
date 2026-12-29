use crate::blobs::{BlobMeta, BlobRangeSlice, DEFAULT_CHUNK_SIZE};
use crate::error::StorageError;
use apio_domain::{BlobId, ClientId, KeyboardShortcuts, ThemePreference};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_initial_schema",
        sql: include_str!("../migrations/0001_initial_schema.sql"),
    },
    Migration {
        version: 2,
        name: "0002_edit_history_cursors",
        sql: include_str!("../migrations/0002_edit_history_cursors.sql"),
    },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelocationReport {
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub verified_projects: i64,
    pub verified_collections: i64,
    pub verified_requests: i64,
    pub verified_blobs: i64,
}

struct DbInner {
    path: PathBuf,
    conn: Connection,
}

/// Thread-safe handle to ApiOTeam's local SQLite database.
pub struct SqliteDatabase {
    inner: Mutex<DbInner>,
}

impl SqliteDatabase {
    /// Opens (or creates) the SQLite database at `path`, applies WAL/FK pragmas,
    /// and executes all pending versioned migrations inside transactions.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut conn = Connection::open(&path)?;
        configure_connection(&conn)?;
        run_migrations(&mut conn, &path)?;

        Ok(Self {
            inner: Mutex::new(DbInner { path, conn }),
        })
    }

    /// Returns the currently applied SQLite schema migration version.
    pub fn schema_version(&self) -> Result<i64, StorageError> {
        self.with_conn(|conn| {
            let ver: Option<i64> = conn.query_row(
                "SELECT MAX(version) FROM schema_migrations",
                [],
                |r| r.get(0),
            )?;
            Ok(ver.unwrap_or(0))
        })
    }

    /// Returns the active database file path.
    pub fn path(&self) -> Result<PathBuf, StorageError> {
        let guard = self.inner.lock().map_err(|_| StorageError::LockPoisoned)?;
        Ok(guard.path.clone())
    }

    /// Executes a read/write closure against the underlying SQLite connection.
    pub(crate) fn with_conn<T, F>(&self, f: F) -> Result<T, StorageError>
    where
        F: FnOnce(&mut Connection) -> Result<T, StorageError>,
    {
        let mut guard = self.inner.lock().map_err(|_| StorageError::LockPoisoned)?;
        f(&mut guard.conn)
    }

    /// Triggers a non-blocking WAL checkpoint (`CTRL+S` flush guarantee).
    pub fn checkpoint_passive(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);")?;
            Ok(())
        })
    }

    /// Losslessly relocates the live SQLite database to `dest_path` using `VACUUM INTO`,
    /// verifies `PRAGMA integrity_check` and row counts, and swaps the active handle.
    pub fn relocate_to(&self, dest_path: impl AsRef<Path>) -> Result<RelocationReport, StorageError> {
        let dest = dest_path.as_ref().to_path_buf();
        if dest.exists() {
            return Err(StorageError::InvalidRelocationTarget(format!(
                "destination already exists: {}",
                dest.display()
            )));
        }
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut guard = self.inner.lock().map_err(|_| StorageError::LockPoisoned)?;
        let old_path = guard.path.clone();

        let src_counts = count_core_rows(&guard.conn)?;
        guard.conn.execute("VACUUM INTO ?1", params![dest.to_string_lossy().as_ref()])?;

        // Verify the newly produced database before switching over.
        let new_conn = Connection::open(&dest)?;
        configure_connection(&new_conn)?;

        let integrity: String =
            new_conn.query_row("PRAGMA integrity_check;", [], |row| row.get(0))?;
        if integrity != "ok" {
            return Err(StorageError::IntegrityCheckFailed(integrity));
        }

        let dst_counts = count_core_rows(&new_conn)?;
        if src_counts != dst_counts {
            return Err(StorageError::IntegrityCheckFailed(format!(
                "row count mismatch: source={src_counts:?}, destination={dst_counts:?}"
            )));
        }

        guard.conn = new_conn;
        guard.path = dest.clone();

        Ok(RelocationReport {
            old_path,
            new_path: dest,
            verified_projects: dst_counts.0,
            verified_collections: dst_counts.1,
            verified_requests: dst_counts.2,
            verified_blobs: dst_counts.3,
        })
    }

    /// Returns the persistent local `ClientId` (UUIDv7), generating and storing one on first launch.
    pub fn ensure_client_id(&self) -> Result<ClientId, StorageError> {
        self.with_conn(|conn| {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT value_json FROM app_settings WHERE key = 'client_id'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;

            if let Some(json) = existing {
                let id: ClientId = serde_json::from_str(&json)?;
                return Ok(id);
            }

            let client_id = ClientId::new_v7();
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO app_settings (key, value_json, updated_at) VALUES ('client_id', ?1, ?2)",
                params![serde_json::to_string(&client_id)?, now],
            )?;
            Ok(client_id)
        })
    }

    pub fn get_theme(&self) -> Result<ThemePreference, StorageError> {
        self.with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT value_json FROM app_settings WHERE key = 'theme'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            match raw {
                Some(v) => Ok(serde_json::from_str(&v)?),
                None => Ok(ThemePreference::System),
            }
        })
    }

    pub fn set_theme(&self, theme: ThemePreference) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES ('theme', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![serde_json::to_string(&theme)?, Utc::now().to_rfc3339()],
            )?;
            Ok(())
        })
    }

    pub fn get_shortcuts(&self) -> Result<KeyboardShortcuts, StorageError> {
        self.with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT value_json FROM app_settings WHERE key = 'keyboard_shortcuts'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            match raw {
                Some(v) => Ok(serde_json::from_str(&v)?),
                None => Ok(KeyboardShortcuts::default()),
            }
        })
    }

    pub fn save_shortcuts(&self, shortcuts: &KeyboardShortcuts) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES ('keyboard_shortcuts', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![serde_json::to_string(shortcuts)?, Utc::now().to_rfc3339()],
            )?;
            Ok(())
        })
    }

    pub fn get_ui_session(&self) -> Result<Option<serde_json::Value>, StorageError> {
        self.with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT state_json FROM ui_session_state WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            match raw {
                Some(v) => Ok(Some(serde_json::from_str(&v)?)),
                None => Ok(None),
            }
        })
    }

    pub fn save_ui_session(&self, state: &serde_json::Value) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ui_session_state (id, state_json, updated_at)
                 VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET state_json = excluded.state_json, updated_at = excluded.updated_at",
                params![serde_json::to_string(state)?, Utc::now().to_rfc3339()],
            )?;
            Ok(())
        })
    }

    pub fn write_blob<R: Read>(
        &self,
        reader: R,
        mime_type: Option<&str>,
        original_filename: Option<&str>,
    ) -> Result<BlobMeta, StorageError> {
        self.write_blob_with_chunk_size(reader, mime_type, original_filename, DEFAULT_CHUNK_SIZE)
    }

    pub fn write_blob_with_chunk_size<R: Read>(
        &self,
        reader: R,
        mime_type: Option<&str>,
        original_filename: Option<&str>,
        chunk_size: usize,
    ) -> Result<BlobMeta, StorageError> {
        self.with_conn(|conn| {
            crate::blobs::write_blob_from_reader(
                conn,
                reader,
                mime_type,
                original_filename,
                chunk_size,
            )
        })
    }

    pub fn read_blob_range(
        &self,
        blob_id: BlobId,
        offset: u64,
        len: usize,
    ) -> Result<BlobRangeSlice, StorageError> {
        self.with_conn(|conn| crate::blobs::read_blob_range(conn, blob_id, offset, len))
    }

    pub fn read_blob_meta(&self, blob_id: BlobId) -> Result<Option<BlobMeta>, StorageError> {
        self.with_conn(|conn| crate::blobs::read_blob_meta(conn, blob_id))
    }
}

fn configure_connection(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;",
    )?;
    Ok(())
}

fn normalize_sql_newlines(sql: &str) -> String {
    sql.replace("\r\n", "\n").replace('\r', "\n")
}

fn run_migrations(conn: &mut Connection, db_path: &Path) -> Result<(), StorageError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            checksum   TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )?;

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let has_pending = MIGRATIONS.iter().any(|m| m.version > current_version);

    // Before upgrading an existing database to a newer schema version, create a crash-safe backup.
    if current_version > 0 && has_pending && db_path.exists() {
        let ts = Utc::now().format("%Y%m%dT%H%M%SZ");
        let backup_name = format!(
            "{}.bak-v{}-{}",
            db_path
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| "apioteam.db".to_string()),
            current_version,
            ts
        );
        let backup_path = db_path.with_file_name(backup_name);
        if !backup_path.exists() {
            let _ = conn.execute(
                "VACUUM INTO ?1",
                params![backup_path.to_string_lossy().as_ref()],
            );
        }
    }

    for migration in MIGRATIONS {
        let normalized_sql = normalize_sql_newlines(migration.sql);
        let normalized_checksum = blake3::hash(normalized_sql.as_bytes()).to_hex().to_string();
        let raw_checksum = blake3::hash(migration.sql.as_bytes()).to_hex().to_string();
        let crlf_sql = normalized_sql.replace('\n', "\r\n");
        let crlf_checksum = blake3::hash(crlf_sql.as_bytes()).to_hex().to_string();

        let existing: Option<String> = conn
            .query_row(
                "SELECT checksum FROM schema_migrations WHERE version = ?1",
                params![migration.version],
                |row| row.get(0),
            )
            .optional()?;

        if let Some(stored_checksum) = existing {
            if stored_checksum == normalized_checksum {
                continue;
            }
            // Transparently accept & heal legacy CRLF/LF checksums across Windows/Linux/macOS checkouts
            if stored_checksum == raw_checksum || stored_checksum == crlf_checksum {
                conn.execute(
                    "UPDATE schema_migrations SET checksum = ?2 WHERE version = ?1",
                    params![migration.version, normalized_checksum],
                )?;
                continue;
            }
            return Err(StorageError::MigrationChecksumMismatch {
                version: migration.version,
                name: migration.name.to_string(),
            });
        }

        let tx = conn.transaction()?;
        tx.execute_batch(&normalized_sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                migration.version,
                migration.name,
                normalized_checksum,
                Utc::now().to_rfc3339()
            ],
        )?;
        tx.commit()?;
    }

    Ok(())
}

fn count_core_rows(conn: &Connection) -> Result<(i64, i64, i64, i64), StorageError> {
    let projects: i64 = conn.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
    let collections: i64 = conn.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
    let requests: i64 = conn.query_row("SELECT COUNT(*) FROM requests", [], |r| r.get(0))?;
    let blobs: i64 = conn.query_row("SELECT COUNT(*) FROM blobs", [], |r| r.get(0))?;
    Ok((projects, collections, requests, blobs))
}
