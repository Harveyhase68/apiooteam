//! Phase 8 Performance & Scale Verification Suite for SQLite Storage:
//! 1. 1,000-request Project Tree load latency (`get_tree_overview`).
//! 2. 150-item Response History keyset pagination (latest 10 + lazy page-2 load).
//! 3. 20 MiB chunked binary BLOB streaming + O(chunk) random-access HEX slice reads.

use apio_domain::{ClientId, EntityMeta, HttpMethod, ResponseId, ResponseRecord, ResponseTiming};
use apio_storage_sqlite::SqliteDatabase;
use chrono::Utc;
use std::time::Instant;
use tempfile::tempdir;

#[test]
fn large_tree_1000_requests_and_keyset_pagination_meet_latency_budgets() {
    let dir = tempdir().unwrap();
    let db = SqliteDatabase::open(dir.path().join("scale_tree.db")).unwrap();
    let cid = ClientId::new_v7();

    let proj = db.create_project("Enterprise Scale API", "", cid).unwrap();
    let mut first_req_id = None;

    // Create 20 collections x 50 requests = 1,000 requests
    for c_idx in 0..20 {
        let col = db
            .create_collection(proj.id, format!("Service Group {c_idx:02}"), "", cid)
            .unwrap();
        for r_idx in 0..50 {
            let req = db
                .create_request(
                    col.id,
                    format!("Endpoint {c_idx:02}-{r_idx:02}"),
                    if r_idx % 2 == 0 {
                        HttpMethod::Get
                    } else {
                        HttpMethod::Post
                    },
                    format!("https://api.example.com/v1/group-{c_idx}/item-{r_idx}"),
                    cid,
                )
                .unwrap();
            if first_req_id.is_none() {
                first_req_id = Some(req.id);
            }
        }
    }

    // Measure full tree load time for 1,000 requests
    let start = Instant::now();
    let tree = db.get_tree_overview().unwrap();
    let elapsed = start.elapsed();

    assert_eq!(tree.projects.len(), 1);
    assert_eq!(tree.projects[0].collections.len(), 20);
    let total_reqs: usize = tree.projects[0]
        .collections
        .iter()
        .map(|c| c.requests.len())
        .sum();
    assert_eq!(total_reqs, 1000);
    assert!(
        elapsed.as_millis() < 1500,
        "1,000-request tree load took {} ms (budget < 1500 ms)",
        elapsed.as_millis()
    );

    // Response History keyset pagination across 150 responses (latest 10 default + cursor next 10)
    let req_id = first_req_id.unwrap();
    for i in 0..150u16 {
        let now = Utc::now();
        let rec = ResponseRecord {
            id: ResponseId::new_v7(),
            request_id: req_id,
            project_id: proj.id,
            status_code: 200 + (i % 5),
            status_text: "OK".to_string(),
            http_version: "HTTP/1.1".to_string(),
            headers: vec![("content-type".into(), "application/json".into())],
            raw_headers: None,
            content_type: Some("application/json".into()),
            body_size: 64,
            body_hash: None,
            body_blob_id: None,
            timing: ResponseTiming {
                total_ms: 42,
                dns_ms: None,
                ttfb_ms: Some(20),
                download_ms: Some(22),
            },
            received_at: now,
            is_saved_example: false,
            example_name: None,
            sync_enabled: false,
            meta: EntityMeta::new(cid),
        };
        db.insert_response(&rec, &serde_json::json!({})).unwrap();
    }

    let p1_start = Instant::now();
    let page1 = db.list_request_responses(req_id, None, 10).unwrap();
    assert_eq!(page1.len(), 10);
    let cursor = page1.last().unwrap().id;
    let page2 = db.list_request_responses(req_id, Some(cursor), 10).unwrap();
    assert_eq!(page2.len(), 10);
    assert_ne!(page1[9].id, page2[0].id);
    assert!(
        p1_start.elapsed().as_millis() < 200,
        "keyset pagination exceeded 200 ms"
    );
}

#[test]
fn streaming_20mib_chunked_blob_and_random_access_hex_slice_reads() {
    let dir = tempdir().unwrap();
    let db = SqliteDatabase::open(dir.path().join("scale_blob.db")).unwrap();

    // Build a deterministic 20 MiB binary buffer with distinct per-MiB byte patterns
    const TOTAL_BYTES: usize = 20 * 1024 * 1024;
    let mut payload = vec![0u8; TOTAL_BYTES];
    for mb in 0..20 {
        let start = mb * 1024 * 1024;
        payload[start..start + 1024 * 1024].fill((mb as u8).wrapping_mul(11).wrapping_add(7));
    }

    let write_start = Instant::now();
    let meta = db
        .write_blob(&payload[..], Some("application/octet-stream"), Some("large.bin"))
        .unwrap();
    let write_ms = write_start.elapsed().as_millis();
    assert_eq!(meta.total_size, TOTAL_BYTES as u64);
    assert_eq!(meta.chunk_count, 20);
    assert!(write_ms < 5000, "20 MiB chunked blob write took {write_ms} ms");

    // Verify O(chunk) random-access HEX viewer slice reads at start, middle (crossing chunk boundary), and EOF
    let slice_start = Instant::now();
    let s0 = db.read_blob_range(meta.id, 0, 256).unwrap();
    assert_eq!(s0.bytes.len(), 256);
    assert!(s0.bytes.iter().all(|&b| b == 7));

    // Read 512 bytes crossing the 10 MiB boundary (last 256 of chunk 9 + first 256 of chunk 10)
    let boundary = 10 * 1024 * 1024 - 256;
    let s_mid = db.read_blob_range(meta.id, boundary as u64, 512).unwrap();
    assert_eq!(s_mid.bytes.len(), 512);
    assert_eq!(&s_mid.bytes[..], &payload[boundary..boundary + 512]);

    let s_eof = db
        .read_blob_range(meta.id, (TOTAL_BYTES - 128) as u64, 256)
        .unwrap();
    assert_eq!(s_eof.bytes.len(), 128);
    assert_eq!(&s_eof.bytes[..], &payload[TOTAL_BYTES - 128..]);

    let slice_ms = slice_start.elapsed().as_millis();
    assert!(
        slice_ms < 250,
        "random-access HEX slice reads on 20 MiB BLOB took {slice_ms} ms"
    );
}
