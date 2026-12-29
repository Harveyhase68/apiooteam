use crate::error::StorageError;
use apio_domain::BlobId;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::io::Read;

/// 1 MiB uncompressed chunk size — balances SQLite page efficiency and O(1 MiB) streaming RAM.
pub const DEFAULT_CHUNK_SIZE: usize = 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobMeta {
    pub id: BlobId,
    pub blake3_hash: String,
    pub sha256_hash: Option<String>,
    pub total_size: u64,
    pub stored_size: u64,
    pub chunk_size: usize,
    pub chunk_count: u64,
    pub compression: String,
    pub mime_type: Option<String>,
    pub original_filename: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobRangeSlice {
    pub meta: BlobMeta,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// Decides whether Zstd compression is beneficial based on MIME type.
pub fn should_compress_mime(mime_type: Option<&str>) -> bool {
    let Some(raw) = mime_type else {
        return true;
    };
    let mime = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    !matches!(
        mime.as_str(),
        "image/png"
            | "image/jpeg"
            | "image/jpg"
            | "image/webp"
            | "image/avif"
            | "image/gif"
            | "application/zip"
            | "application/gzip"
            | "application/x-gzip"
            | "application/zstd"
            | "application/x-xz"
            | "application/x-bzip2"
            | "application/pdf"
    ) && !mime.starts_with("video/")
        && !mime.starts_with("audio/")
}

/// Streams an arbitrarily large payload from `reader` into SQLite `blobs` + `blob_chunks`
/// using bounded O(chunk_size) RAM, computing BLAKE3 and SHA-256 on uncompressed bytes.
pub fn write_blob_from_reader<R: Read>(
    conn: &mut Connection,
    mut reader: R,
    mime_type: Option<&str>,
    original_filename: Option<&str>,
    chunk_size: usize,
) -> Result<BlobMeta, StorageError> {
    assert!(chunk_size > 0, "chunk_size must be positive");

    let blob_id = BlobId::new_v7();
    let created_at = Utc::now();
    let compress = should_compress_mime(mime_type);
    let compression_str = if compress { "zstd" } else { "none" };

    let tx = conn.transaction()?;

    // Insert placeholder row first so FK constraint on blob_chunks is satisfied while streaming.
    tx.execute(
        "INSERT INTO blobs (
            id, blake3_hash, sha256_hash, total_size, stored_size,
            chunk_size, chunk_count, compression, mime_type, original_filename, created_at
        ) VALUES (?1, '', NULL, 0, 0, ?2, 0, ?3, ?4, ?5, ?6)",
        params![
            blob_id.to_string(),
            chunk_size as i64,
            compression_str,
            mime_type,
            original_filename,
            created_at.to_rfc3339(),
        ],
    )?;

    let mut blake3_hasher = blake3::Hasher::new();
    let mut sha256_hasher = Sha256::new();
    let mut buf = vec![0u8; chunk_size];
    let mut chunk_index: i64 = 0;
    let mut total_size: u64 = 0;
    let mut stored_size: u64 = 0;

    {
        let mut insert_chunk = tx.prepare(
            "INSERT INTO blob_chunks (blob_id, chunk_index, uncompressed_size, data)
             VALUES (?1, ?2, ?3, ?4)",
        )?;

        loop {
            let filled = read_full_chunk(&mut reader, &mut buf)?;
            if filled == 0 {
                break;
            }
            let slice = &buf[..filled];
            blake3_hasher.update(slice);
            sha256_hasher.update(slice);
            total_size += filled as u64;

            let stored_bytes = if compress {
                zstd::bulk::compress(slice, ZSTD_LEVEL)
                    .map_err(|e| StorageError::Compression(e.to_string()))?
            } else {
                slice.to_vec()
            };
            stored_size += stored_bytes.len() as u64;

            insert_chunk.execute(params![
                blob_id.to_string(),
                chunk_index,
                filled as i64,
                stored_bytes,
            ])?;
            chunk_index += 1;
        }
    }

    let blake3_hex = blake3_hasher.finalize().to_hex().to_string();
    let sha256_hex = format!("{:x}", sha256_hasher.finalize());

    tx.execute(
        "UPDATE blobs
         SET blake3_hash = ?2,
             sha256_hash = ?3,
             total_size = ?4,
             stored_size = ?5,
             chunk_count = ?6
         WHERE id = ?1",
        params![
            blob_id.to_string(),
            blake3_hex,
            sha256_hex,
            total_size as i64,
            stored_size as i64,
            chunk_index,
        ],
    )?;

    tx.commit()?;

    Ok(BlobMeta {
        id: blob_id,
        blake3_hash: blake3_hex,
        sha256_hash: Some(sha256_hex),
        total_size,
        stored_size,
        chunk_size,
        chunk_count: chunk_index as u64,
        compression: compression_str.to_string(),
        mime_type: mime_type.map(ToOwned::to_owned),
        original_filename: original_filename.map(ToOwned::to_owned),
        created_at,
    })
}

fn read_full_chunk<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<usize, std::io::Error> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

pub fn read_blob_meta(conn: &Connection, blob_id: BlobId) -> Result<Option<BlobMeta>, StorageError> {
    let row = conn
        .query_row(
            "SELECT id, blake3_hash, sha256_hash, total_size, stored_size,
                    chunk_size, chunk_count, compression, mime_type, original_filename, created_at
             FROM blobs WHERE id = ?1",
            params![blob_id.to_string()],
            |row| {
                let id_str: String = row.get(0)?;
                let created_str: String = row.get(10)?;
                Ok((
                    id_str,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    created_str,
                ))
            },
        )
        .optional()?;

    let Some((
        id_str,
        blake3_hash,
        sha256_hash,
        total_size,
        stored_size,
        chunk_size,
        chunk_count,
        compression,
        mime_type,
        original_filename,
        created_str,
    )) = row
    else {
        return Ok(None);
    };

    Ok(Some(BlobMeta {
        id: id_str.parse()?,
        blake3_hash,
        sha256_hash,
        total_size: total_size as u64,
        stored_size: stored_size as u64,
        chunk_size: chunk_size as usize,
        chunk_count: chunk_count as u64,
        compression,
        mime_type,
        original_filename,
        created_at: DateTime::parse_from_rfc3339(&created_str)?.with_timezone(&Utc),
    }))
}

/// Reads an arbitrary byte range `[offset .. offset + len]` directly from `blob_chunks`,
/// touching ONLY the chunks overlapping the requested window.
pub fn read_blob_range(
    conn: &Connection,
    blob_id: BlobId,
    offset: u64,
    len: usize,
) -> Result<BlobRangeSlice, StorageError> {
    let meta = read_blob_meta(conn, blob_id)?.ok_or_else(|| StorageError::NotFound {
        entity_type: "blob",
        id: blob_id.to_string(),
    })?;

    if offset >= meta.total_size || len == 0 {
        return Ok(BlobRangeSlice {
            meta,
            offset,
            bytes: Vec::new(),
        });
    }

    let available = (meta.total_size - offset) as usize;
    let to_read = len.min(available);
    let end_exclusive = offset + to_read as u64;

    let chunk_size = meta.chunk_size as u64;
    let start_chunk = (offset / chunk_size) as i64;
    let end_chunk = ((end_exclusive - 1) / chunk_size) as i64;

    let mut stmt = conn.prepare(
        "SELECT chunk_index, uncompressed_size, data
         FROM blob_chunks
         WHERE blob_id = ?1 AND chunk_index BETWEEN ?2 AND ?3
         ORDER BY chunk_index ASC",
    )?;

    let mut out = Vec::with_capacity(to_read);
    let compressed = meta.compression == "zstd";

    let mut rows = stmt.query(params![blob_id.to_string(), start_chunk, end_chunk])?;
    while let Some(row) = rows.next()? {
        let idx: i64 = row.get(0)?;
        let uncompressed_size: i64 = row.get(1)?;
        let raw_data: Vec<u8> = row.get(2)?;

        let chunk_bytes = if compressed {
            zstd::bulk::decompress(&raw_data, uncompressed_size as usize)
                .map_err(|e| StorageError::Compression(e.to_string()))?
        } else {
            raw_data
        };

        let chunk_start_global = (idx as u64) * chunk_size;
        let slice_start = offset.saturating_sub(chunk_start_global) as usize;
        let chunk_end_global = chunk_start_global + chunk_bytes.len() as u64;
        let slice_end = (end_exclusive.min(chunk_end_global) - chunk_start_global) as usize;

        if slice_start < slice_end {
            out.extend_from_slice(&chunk_bytes[slice_start..slice_end]);
        }
    }

    Ok(BlobRangeSlice {
        meta,
        offset,
        bytes: out,
    })
}
