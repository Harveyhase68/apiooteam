//! Phase 8 Incremental Synchronization Scale Test:
//! Verifies that synchronizing a 250-request project uploads all entities on initial sync,
//! and modifying 1 single request performs a true incremental sync pushing ONLY 1 entity!

use apio_domain::{ClientId, HttpMethod, RepositoryId};
use apio_providers::LocalFsProvider;
use apio_storage_sqlite::{
    ConflictPolicy, ProjectSyncBindingRecord, ProviderKind, ProviderMode, SqliteDatabase,
    StorageProviderRecord, SyncPolicy,
};
use apio_sync::{StorageProvider, SyncEngine, SyncOptions};
use chrono::Utc;
use std::sync::Arc;
use std::time::Instant;
use tempfile::tempdir;

#[tokio::test]
async fn incremental_sync_of_250_request_project_uploads_only_single_changed_entity() {
    let tmp = tempdir().unwrap();
    let db = SqliteDatabase::open(tmp.path().join("scale_sync.db")).unwrap();
    let repo_dir = tmp.path().join("remote_repo");
    let provider: Arc<dyn StorageProvider> = Arc::new(LocalFsProvider::new("fs-scale", &repo_dir));

    let client_id = ClientId::new_v7();
    let repo_id = RepositoryId::new_v7();

    db.upsert_storage_provider(&StorageProviderRecord {
        id: "fs-scale".to_string(),
        name: "Scale FS".to_string(),
        provider_type: ProviderKind::LocalFs,
        mode: ProviderMode::Sync,
        config_json: serde_json::json!({ "root_path": repo_dir }).to_string(),
        credential_ref: None,
        is_default: true,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    })
    .unwrap();

    let proj = db.create_project("Scale Sync Project", "", client_id).unwrap();
    let mut target_req_id = None;
    for c in 0..10 {
        let col = db
            .create_collection(proj.id, format!("Col {c:02}"), "", client_id)
            .unwrap();
        for r in 0..25 {
            let req = db
                .create_request(
                    col.id,
                    format!("Req {c:02}-{r:02}"),
                    HttpMethod::Get,
                    format!("https://api.example.com/v1/{c}/{r}"),
                    client_id,
                )
                .unwrap();
            if c == 5 && r == 12 {
                target_req_id = Some(req.id);
            }
        }
    }

    let mut binding = ProjectSyncBindingRecord {
        project_id: proj.id,
        provider_id: "fs-scale".to_string(),
        repository_id: repo_id,
        remote_root_path: String::new(),
        last_synced_revision: 0,
        last_synced_at: None,
        sync_responses: false,
        sync_policy: SyncPolicy::Manual,
        conflict_policy: ConflictPolicy::Prompt,
        last_error: None,
    };
    db.upsert_project_sync_binding(&binding).unwrap();

    let opts = SyncOptions {
        heartbeat_interval_secs: None,
        ..SyncOptions::default()
    };

    // 1. Initial sync: 1 project + 10 collections + 250 requests = 261 entities
    let r1 = SyncEngine::sync_project(
        &db,
        Arc::clone(&provider),
        &binding,
        client_id,
        "Bench-Client",
        &opts,
    )
    .await
    .unwrap();
    assert_eq!(r1.pushed_entities, 261);
    assert_eq!(r1.new_revision, 1);

    // 2. Modify exactly ONE request out of 250
    let mut doc = db
        .get_request_document(target_req_id.unwrap())
        .unwrap()
        .request;
    doc.url = "https://api.example.com/v2/updated-single".to_string();
    db.commit_request(doc, client_id).unwrap();

    binding = db.get_project_sync_binding(proj.id).unwrap().unwrap();
    let inc_start = Instant::now();
    let r2 = SyncEngine::sync_project(
        &db,
        Arc::clone(&provider),
        &binding,
        client_id,
        "Bench-Client",
        &opts,
    )
    .await
    .unwrap();
    let inc_ms = inc_start.elapsed().as_millis();

    assert_eq!(
        r2.pushed_entities, 1,
        "incremental sync must push ONLY the 1 modified request, not all 261 entities"
    );
    assert_eq!(r2.new_revision, 2);
    assert!(
        inc_ms < 2000,
        "incremental sync of 250-request project took {inc_ms} ms"
    );

    // 3. No-op sync immediately afterward pushes 0 entities and keeps revision at 2
    binding = db.get_project_sync_binding(proj.id).unwrap().unwrap();
    let r3 = SyncEngine::sync_project(
        &db,
        Arc::clone(&provider),
        &binding,
        client_id,
        "Bench-Client",
        &opts,
    )
    .await
    .unwrap();
    assert_eq!(r3.pushed_entities, 0);
    assert_eq!(r3.pulled_entities, 0);
    assert_eq!(r3.new_revision, 2);
}
