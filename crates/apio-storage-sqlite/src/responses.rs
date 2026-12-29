use crate::blobs::{BlobMeta, DEFAULT_CHUNK_SIZE, write_blob_from_reader};
use crate::db::SqliteDatabase;
use crate::error::StorageError;
use apio_domain::{
    BlobId, EntityMeta, ProjectId, RequestId, ResponseId, ResponseRecord, ResponseTiming,
};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};
use std::io::Cursor;

impl SqliteDatabase {
    /// Persists a newly received HTTP response record (whose body bytes already live in `blobs`).
    pub fn insert_response(
        &self,
        record: &ResponseRecord,
        redacted_request_snapshot: &serde_json::Value,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO responses (
                    id, request_id, project_id, status_code, status_text, http_version,
                    headers_json, raw_headers, content_type, body_size, body_hash, body_blob_id,
                    timing_json, request_snapshot_json, received_at, is_saved_example, example_name,
                    sync_enabled, revision, updated_at, updated_by, deleted
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, 0)",
                params![
                    record.id.to_string(),
                    record.request_id.to_string(),
                    record.project_id.to_string(),
                    record.status_code as i64,
                    record.status_text,
                    record.http_version,
                    serde_json::to_string(&record.headers)?,
                    record.raw_headers,
                    record.content_type,
                    record.body_size as i64,
                    record.body_hash,
                    record.body_blob_id.map(|b| b.to_string()),
                    serde_json::to_string(&record.timing)?,
                    serde_json::to_string(redacted_request_snapshot)?,
                    record.received_at.to_rfc3339(),
                    if record.is_saved_example { 1i64 } else { 0i64 },
                    record.example_name,
                    if record.sync_enabled { 1i64 } else { 0i64 },
                    record.meta.revision as i64,
                    record.meta.updated_at.to_rfc3339(),
                    record.meta.updated_by.to_string(),
                ],
            )?;
            Ok(())
        })
    }

    /// Loads a single ResponseRecord by UUIDv7.
    pub fn get_response(&self, response_id: ResponseId) -> Result<ResponseRecord, StorageError> {
        self.with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT id, request_id, project_id, status_code, status_text, http_version,
                            headers_json, raw_headers, content_type, body_size, body_hash, body_blob_id,
                            timing_json, received_at, is_saved_example, example_name, sync_enabled,
                            revision, updated_at, updated_by, deleted
                     FROM responses
                     WHERE id = ?1 AND deleted = 0",
                    params![response_id.to_string()],
                    map_response_row,
                )
                .optional()?;

            match row {
                Some(raw) => raw.into_record(),
                None => Err(StorageError::NotFound {
                    entity_type: "response",
                    id: response_id.to_string(),
                }),
            }
        })
    }

    /// Keyset-paginated response history for a Request (latest 10 by default, older loaded via `before_id`).
    pub fn list_request_responses(
        &self,
        request_id: RequestId,
        before_id: Option<ResponseId>,
        limit: usize,
    ) -> Result<Vec<ResponseRecord>, StorageError> {
        let cap = limit.clamp(1, 100) as i64;
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, request_id, project_id, status_code, status_text, http_version,
                        headers_json, raw_headers, content_type, body_size, body_hash, body_blob_id,
                        timing_json, received_at, is_saved_example, example_name, sync_enabled,
                        revision, updated_at, updated_by, deleted
                 FROM responses
                 WHERE request_id = ?1
                   AND deleted = 0
                   AND (?2 IS NULL OR id < ?2)
                 ORDER BY id DESC
                 LIMIT ?3",
            )?;

            let before_str = before_id.map(|id| id.to_string());
            let rows = stmt.query_map(params![request_id.to_string(), before_str, cap], map_response_row)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?.into_record()?);
            }
            Ok(out)
        })
    }

    /// Reads an entire SQLite blob into memory (for uploading request bodies or small previews).
    pub fn read_blob_all(&self, blob_id: BlobId) -> Result<(BlobMeta, Vec<u8>), StorageError> {
        let meta = self.read_blob_meta(blob_id)?.ok_or_else(|| StorageError::NotFound {
            entity_type: "blob",
            id: blob_id.to_string(),
        })?;
        let slice = self.read_blob_range(blob_id, 0, meta.total_size as usize)?;
        Ok((slice.meta, slice.bytes))
    }

    /// Applies an in-place byte patch at `offset` on an existing binary blob, producing a new
    /// content-addressed immutable blob (powers the interactive HEX editor for binary request bodies).
    pub fn patch_blob_bytes(
        &self,
        blob_id: BlobId,
        offset: u64,
        patch: &[u8],
    ) -> Result<BlobMeta, StorageError> {
        let (meta, mut full) = self.read_blob_all(blob_id)?;
        let start = offset as usize;
        let end = start.saturating_add(patch.len());
        if end > full.len() {
            full.resize(end, 0);
        }
        full[start..end].copy_from_slice(patch);

        self.with_conn(|conn| {
            write_blob_from_reader(
                conn,
                Cursor::new(&full),
                meta.mime_type.as_deref(),
                meta.original_filename.as_deref(),
                DEFAULT_CHUNK_SIZE,
            )
        })
    }
}

struct RawResponseRow {
    id: String,
    request_id: String,
    project_id: String,
    status_code: i64,
    status_text: String,
    http_version: String,
    headers_json: String,
    raw_headers: Option<String>,
    content_type: Option<String>,
    body_size: i64,
    body_hash: Option<String>,
    body_blob_id: Option<String>,
    timing_json: String,
    received_at: String,
    is_saved_example: i64,
    example_name: Option<String>,
    sync_enabled: i64,
    revision: i64,
    updated_at: String,
    updated_by: String,
    deleted: i64,
}

impl RawResponseRow {
    fn into_record(self) -> Result<ResponseRecord, StorageError> {
        let received_at = DateTime::parse_from_rfc3339(&self.received_at)?.with_timezone(&Utc);
        let updated_at = DateTime::parse_from_rfc3339(&self.updated_at)?.with_timezone(&Utc);
        let timing: ResponseTiming = serde_json::from_str(&self.timing_json)?;
        let headers: Vec<(String, String)> = serde_json::from_str(&self.headers_json)?;
        let body_blob_id: Option<BlobId> = match self.body_blob_id {
            Some(s) => Some(s.parse()?),
            None => None,
        };
        let project_id: ProjectId = self.project_id.parse()?;

        Ok(ResponseRecord {
            id: self.id.parse()?,
            request_id: self.request_id.parse()?,
            project_id,
            status_code: self.status_code as u16,
            status_text: self.status_text,
            http_version: self.http_version,
            headers,
            raw_headers: self.raw_headers,
            content_type: self.content_type,
            body_size: self.body_size as u64,
            body_hash: self.body_hash,
            body_blob_id,
            timing,
            received_at,
            is_saved_example: self.is_saved_example != 0,
            example_name: self.example_name,
            sync_enabled: self.sync_enabled != 0,
            meta: EntityMeta {
                revision: self.revision as u64,
                created_at: received_at,
                updated_at,
                updated_by: self.updated_by.parse()?,
                deleted: self.deleted != 0,
            },
        })
    }
}

fn map_response_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawResponseRow> {
    Ok(RawResponseRow {
        id: r.get(0)?,
        request_id: r.get(1)?,
        project_id: r.get(2)?,
        status_code: r.get(3)?,
        status_text: r.get(4)?,
        http_version: r.get(5)?,
        headers_json: r.get(6)?,
        raw_headers: r.get(7)?,
        content_type: r.get(8)?,
        body_size: r.get(9)?,
        body_hash: r.get(10)?,
        body_blob_id: r.get(11)?,
        timing_json: r.get(12)?,
        received_at: r.get(13)?,
        is_saved_example: r.get(14)?,
        example_name: r.get(15)?,
        sync_enabled: r.get(16)?,
        revision: r.get(17)?,
        updated_at: r.get(18)?,
        updated_by: r.get(19)?,
        deleted: r.get(20)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use tempfile::tempdir;

    #[test]
    fn migration_heals_crlf_checksum_and_backs_up_on_upgrade() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("upgrade.db");

        // Simulate a Phase 1 Windows DB where migration 1 was stored with a CRLF checksum
        {
            let conn = Connection::open(&db_path).unwrap();
            let v1_sql = include_str!("../migrations/0001_initial_schema.sql");
            let crlf_sql = v1_sql.replace("\r\n", "\n").replace('\n', "\r\n");
            let crlf_checksum = blake3::hash(crlf_sql.as_bytes()).to_hex().to_string();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    checksum TEXT NOT NULL,
                    applied_at TEXT NOT NULL
                );",
            )
            .unwrap();
            conn.execute_batch(v1_sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, name, checksum, applied_at)
                 VALUES (1, '0001_initial_schema', ?1, '2026-12-29T00:00:00Z')",
                params![crlf_checksum],
            )
            .unwrap();
        }

        // Opening with latest SqliteDatabase must heal v1 checksum, create a v1 backup, and apply v2!
        let db = SqliteDatabase::open(&db_path).unwrap();
        assert_eq!(db.schema_version().unwrap(), 2);

        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".bak-v1-"))
            .collect();
        assert_eq!(backups.len(), 1, "must create pre-migration backup on upgrade");
    }

    #[test]
    fn hex_blob_patching_creates_new_verified_blob() {
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("hex.db")).unwrap();
        let orig = db
            .write_blob(Cursor::new(b"Hello World"), Some("application/octet-stream"), Some("test.bin"))
            .unwrap();

        let patched = db.patch_blob_bytes(orig.id, 6, b"Rust!").unwrap();
        assert_ne!(patched.id, orig.id);
        let (_, bytes) = db.read_blob_all(patched.id).unwrap();
        assert_eq!(bytes, b"Hello Rust!");
    }
}
