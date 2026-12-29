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

    /// Marks (or updates) a response as a reusable named example and optionally opts it into sync.
    pub fn save_response_as_example(
        &self,
        response_id: ResponseId,
        example_name: impl Into<String>,
        sync_enabled: bool,
        client_id: apio_domain::ClientId,
    ) -> Result<ResponseRecord, StorageError> {
        let name = example_name.into();
        self.with_conn(|conn| {
            let changed = conn.execute(
                "UPDATE responses
                 SET is_saved_example = 1,
                     example_name = ?2,
                     sync_enabled = ?3,
                     revision = revision + 1,
                     updated_at = ?4,
                     updated_by = ?5
                 WHERE id = ?1 AND deleted = 0",
                params![
                    response_id.to_string(),
                    name,
                    if sync_enabled { 1i64 } else { 0i64 },
                    Utc::now().to_rfc3339(),
                    client_id.to_string(),
                ],
            )?;
            if changed == 0 {
                return Err(StorageError::NotFound {
                    entity_type: "response",
                    id: response_id.to_string(),
                });
            }
            Ok(())
        })?;
        self.checkpoint_passive()?;
        self.get_response(response_id)
    }

    /// Toggles whether a saved response is included in project synchronization (Section 8).
    pub fn set_response_sync_enabled(
        &self,
        response_id: ResponseId,
        sync_enabled: bool,
        client_id: apio_domain::ClientId,
    ) -> Result<ResponseRecord, StorageError> {
        self.with_conn(|conn| {
            let changed = conn.execute(
                "UPDATE responses
                 SET sync_enabled = ?2,
                     revision = revision + 1,
                     updated_at = ?3,
                     updated_by = ?4
                 WHERE id = ?1 AND deleted = 0",
                params![
                    response_id.to_string(),
                    if sync_enabled { 1i64 } else { 0i64 },
                    Utc::now().to_rfc3339(),
                    client_id.to_string(),
                ],
            )?;
            if changed == 0 {
                return Err(StorageError::NotFound {
                    entity_type: "response",
                    id: response_id.to_string(),
                });
            }
            Ok(())
        })?;
        self.get_response(response_id)
    }

    /// Deletes a response record. Records a tombstone ONLY if previously synced (ADR-003).
    pub fn delete_response(
        &self,
        response_id: ResponseId,
        client_id: apio_domain::ClientId,
    ) -> Result<bool, StorageError> {
        self.with_conn(|conn| {
            let row: Option<(String, i64)> = conn
                .query_row(
                    "SELECT project_id, revision FROM responses WHERE id = ?1 AND deleted = 0",
                    params![response_id.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let Some((project_id, rev)) = row else {
                return Err(StorageError::NotFound {
                    entity_type: "response",
                    id: response_id.to_string(),
                });
            };

            let tx = conn.transaction()?;
            let was_synced: bool = tx
                .query_row(
                    "SELECT 1 FROM sync_entity_baselines WHERE entity_type = 'response' AND entity_id = ?1 LIMIT 1",
                    params![response_id.to_string()],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);

            if was_synced {
                tx.execute(
                    "INSERT OR REPLACE INTO tombstones (
                        entity_id, entity_type, project_id, deleted_at, deleted_by, deleted_revision, synced
                    ) VALUES (?1, 'response', ?2, ?3, ?4, ?5, 0)",
                    params![
                        response_id.to_string(),
                        project_id,
                        Utc::now().to_rfc3339(),
                        client_id.to_string(),
                        rev,
                    ],
                )?;
            }

            tx.execute(
                "DELETE FROM responses WHERE id = ?1",
                params![response_id.to_string()],
            )?;
            tx.commit()?;
            Ok(was_synced)
        })
    }

    /// Exports a single Response as a portable, versioned (`format_version: 1`) JSON document.
    pub fn export_response_json(&self, response_id: ResponseId) -> Result<String, StorageError> {
        use base64::Engine as _;
        let record = self.get_response(response_id)?;
        let (body_encoding, body_payload) = match record.body_blob_id {
            Some(blob_id) => {
                let (_, bytes) = self.read_blob_all(blob_id)?;
                if !bytes.contains(&0) {
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        ("utf8", Some(text.to_string()))
                    } else {
                        ("base64", Some(base64::engine::general_purpose::STANDARD.encode(&bytes)))
                    }
                } else {
                    ("base64", Some(base64::engine::general_purpose::STANDARD.encode(&bytes)))
                }
            }
            None => ("none", None),
        };

        let doc = serde_json::json!({
            "format_version": 1,
            "entity_type": "response",
            "id": record.id,
            "status_code": record.status_code,
            "status_text": record.status_text,
            "http_version": record.http_version,
            "headers": record.headers,
            "raw_headers": record.raw_headers,
            "content_type": record.content_type,
            "body_size": record.body_size,
            "body_hash": record.body_hash,
            "timing": record.timing,
            "received_at": record.received_at,
            "is_saved_example": record.is_saved_example,
            "example_name": record.example_name,
            "body_encoding": body_encoding,
            "body": body_payload,
        });

        Ok(serde_json::to_string_pretty(&doc)?)
    }

    /// Imports a portable versioned response JSON document into `request_id`'s history with a fresh UUIDv7.
    pub fn import_response_json(
        &self,
        request_id: RequestId,
        raw_json: &str,
        client_id: apio_domain::ClientId,
    ) -> Result<ResponseRecord, StorageError> {
        use base64::Engine as _;
        let val: serde_json::Value = serde_json::from_str(raw_json)?;
        let project_id: ProjectId = self.with_conn(|conn| {
            let pid_str: String = conn
                .query_row(
                    "SELECT project_id FROM requests WHERE id = ?1 AND deleted = 0",
                    params![request_id.to_string()],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound {
                    entity_type: "request",
                    id: request_id.to_string(),
                })?;
            Ok(pid_str.parse()?)
        })?;

        let content_type = val
            .get("content_type")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let encoding = val
            .get("body_encoding")
            .and_then(|v| v.as_str())
            .unwrap_or("none");

        let body_bytes: Option<Vec<u8>> = match (encoding, val.get("body").and_then(|v| v.as_str()))
        {
            ("utf8", Some(text)) => Some(text.as_bytes().to_vec()),
            ("base64", Some(b64)) => {
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| {
                        StorageError::InvalidRelocationTarget(format!("invalid base64 body: {e}"))
                    })?;
                Some(decoded)
            }
            _ => None,
        };

        let blob_meta = match body_bytes {
            Some(bytes) if !bytes.is_empty() => {
                Some(self.write_blob(Cursor::new(bytes), content_type.as_deref(), None)?)
            }
            _ => None,
        };

        let status_code = val
            .get("status_code")
            .and_then(|v| v.as_u64())
            .unwrap_or(200) as u16;
        let status_text = val
            .get("status_text")
            .and_then(|v| v.as_str())
            .unwrap_or("OK")
            .to_string();
        let http_version = val
            .get("http_version")
            .and_then(|v| v.as_str())
            .unwrap_or("HTTP/1.1")
            .to_string();
        let headers: Vec<(String, String)> = val
            .get("headers")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let raw_headers = val
            .get("raw_headers")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let timing: ResponseTiming = val
            .get("timing")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(ResponseTiming {
                dns_ms: None,
                ttfb_ms: None,
                download_ms: None,
                total_ms: 0,
            });
        let example_name = val
            .get("example_name")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);

        let now = Utc::now();
        let record = ResponseRecord {
            id: ResponseId::new_v7(),
            request_id,
            project_id,
            status_code,
            status_text,
            http_version,
            headers,
            raw_headers,
            content_type,
            body_size: blob_meta.as_ref().map(|m| m.total_size).unwrap_or(0),
            body_hash: blob_meta.as_ref().map(|m| m.blake3_hash.clone()),
            body_blob_id: blob_meta.as_ref().map(|m| m.id),
            timing,
            received_at: now,
            is_saved_example: example_name.is_some(),
            example_name,
            sync_enabled: false,
            meta: EntityMeta::new(client_id),
        };

        self.insert_response(&record, &serde_json::json!({ "imported": true }))?;
        Ok(record)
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

    #[test]
    fn default_headers_and_response_example_export_import_delete_and_large_stream() {
        let dir = tempdir().unwrap();
        let db = SqliteDatabase::open(dir.path().join("phase4.db")).unwrap();
        let cid = db.ensure_client_id().unwrap();

        let p = db.create_project("RespProj", "", cid).unwrap();
        let c = db.create_collection(p.id, "Col", "", cid).unwrap();
        let r = db
            .create_request(c.id, "Get Data", apio_domain::HttpMethod::Get, "https://example.test", cid)
            .unwrap();

        // Newly created request automatically gets editable/deletable default headers
        assert!(r.headers.iter().any(|h| h.name == "Accept" && h.is_default));
        assert!(r.headers.iter().any(|h| h.name == "User-Agent" && h.is_default));

        // Large synthetic 6 MiB binary payload streams across 6 x 1 MiB SQLite chunks cleanly
        let big_payload: Vec<u8> = (0..(6 * 1024 * 1024))
            .map(|i| ((i * 31) & 0xFF) as u8)
            .collect();
        let expected_hash = blake3::hash(&big_payload).to_hex().to_string();
        let big_blob = db
            .write_blob(
                Cursor::new(&big_payload),
                Some("application/octet-stream"),
                Some("big.bin"),
            )
            .unwrap();
        assert_eq!(big_blob.chunk_count, 6);
        assert_eq!(big_blob.blake3_hash, expected_hash);

        // Random-access slice near the 5.5 MiB mark reads accurately without loading full blob
        let slice = db
            .read_blob_range(big_blob.id, 5 * 1024 * 1024 + 123, 512)
            .unwrap();
        assert_eq!(
            slice.bytes,
            big_payload[(5 * 1024 * 1024 + 123)..(5 * 1024 * 1024 + 123 + 512)]
        );

        // Save response as reusable example, toggle sync, export, import, and delete
        let small_blob = db
            .write_blob(Cursor::new(b"{\"ok\":true}"), Some("application/json"), None)
            .unwrap();
        let rec = ResponseRecord {
            id: ResponseId::new_v7(),
            request_id: r.id,
            project_id: p.id,
            status_code: 200,
            status_text: "OK".into(),
            http_version: "HTTP/1.1".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            raw_headers: Some("HTTP/1.1 200 OK\r\ncontent-type: application/json".into()),
            content_type: Some("application/json".into()),
            body_size: small_blob.total_size,
            body_hash: Some(small_blob.blake3_hash),
            body_blob_id: Some(small_blob.id),
            timing: ResponseTiming {
                dns_ms: None,
                ttfb_ms: Some(12),
                download_ms: Some(3),
                total_ms: 15,
            },
            received_at: Utc::now(),
            is_saved_example: false,
            example_name: None,
            sync_enabled: false,
            meta: EntityMeta::new(cid),
        };
        db.insert_response(&rec, &serde_json::json!({})).unwrap();

        let saved = db
            .save_response_as_example(rec.id, "Happy Path 200", true, cid)
            .unwrap();
        assert!(saved.is_saved_example);
        assert_eq!(saved.example_name.as_deref(), Some("Happy Path 200"));
        assert!(saved.sync_enabled);

        let exported_json = db.export_response_json(saved.id).unwrap();
        let imported = db.import_response_json(r.id, &exported_json, cid).unwrap();
        assert_ne!(imported.id, saved.id);
        assert_eq!(imported.status_code, 200);
        assert_eq!(imported.body_size, saved.body_size);

        // Delete unsynced response -> cleanly removed with no tombstone
        let tombstone_created = db.delete_response(imported.id, cid).unwrap();
        assert!(!tombstone_created);
        assert_eq!(db.list_request_responses(r.id, None, 10).unwrap().len(), 1);
    }
}
