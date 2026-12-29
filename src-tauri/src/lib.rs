mod http_commands;
mod repo_commands;
mod sync_commands;

use apio_domain::{
    AppInfo, BlobId, ClientId, Collection, CollectionId, HttpMethod, KeyboardShortcuts, Project,
    ProjectId, Request, RequestDocument, RequestId, SecretRef, ThemePreference, TreeOverview,
    UncommittedDraftSummary, UndoRedoState,
};
use apio_secrets::{OsKeyringStore, SecretStore};
use apio_storage_sqlite::{BootstrapConfig, RelocationReport, SqliteDatabase};
use secrecy::SecretString;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::http::{Response as HttpResponse, StatusCode};
use tauri::{Manager, State};
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub db: Arc<SqliteDatabase>,
    pub secrets: Arc<dyn SecretStore>,
    pub bootstrap_file: PathBuf,
    pub is_portable: bool,
    pub client_id: ClientId,
    pub in_flight: Mutex<HashMap<RequestId, CancellationToken>>,
}

#[tauri::command]
fn get_app_info(state: State<'_, AppState>) -> Result<AppInfo, String> {
    let db_path = state.db.path().map_err(|e| e.to_string())?;
    let theme = state.db.get_theme().map_err(|e| e.to_string())?;
    Ok(AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        database_path: db_path.to_string_lossy().to_string(),
        is_portable: state.is_portable,
        client_id: state.client_id,
        theme,
    })
}

#[tauri::command]
fn get_tree_overview(state: State<'_, AppState>) -> Result<TreeOverview, String> {
    state.db.get_tree_overview().map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Project CRUD & Settings
// -----------------------------------------------------------------------------

#[tauri::command]
fn create_project(
    state: State<'_, AppState>,
    name: String,
    description: Option<String>,
) -> Result<Project, String> {
    state
        .db
        .create_project(name, description.unwrap_or_default(), state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_project(state: State<'_, AppState>, project_id: ProjectId) -> Result<Project, String> {
    state.db.get_project(project_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn update_project(state: State<'_, AppState>, project: Project) -> Result<Project, String> {
    state
        .db
        .update_project(project, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_project(
    state: State<'_, AppState>,
    project_id: ProjectId,
    new_name: String,
) -> Result<Project, String> {
    state
        .db
        .rename_project(project_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn duplicate_project(
    state: State<'_, AppState>,
    project_id: ProjectId,
    new_name: String,
) -> Result<Project, String> {
    state
        .db
        .duplicate_project(project_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_project(state: State<'_, AppState>, project_id: ProjectId) -> Result<usize, String> {
    state
        .db
        .delete_project(project_id, state.client_id)
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Collection CRUD, Settings & Ordering
// -----------------------------------------------------------------------------

#[tauri::command]
fn create_collection(
    state: State<'_, AppState>,
    project_id: ProjectId,
    name: String,
    description: Option<String>,
) -> Result<Collection, String> {
    state
        .db
        .create_collection(
            project_id,
            name,
            description.unwrap_or_default(),
            state.client_id,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_collection(
    state: State<'_, AppState>,
    collection_id: CollectionId,
) -> Result<Collection, String> {
    state
        .db
        .get_collection(collection_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn update_collection(
    state: State<'_, AppState>,
    collection: Collection,
) -> Result<Collection, String> {
    state
        .db
        .update_collection(collection, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_collection(
    state: State<'_, AppState>,
    collection_id: CollectionId,
    new_name: String,
) -> Result<Collection, String> {
    state
        .db
        .rename_collection(collection_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn duplicate_collection(
    state: State<'_, AppState>,
    collection_id: CollectionId,
    new_name: String,
) -> Result<Collection, String> {
    state
        .db
        .duplicate_collection(collection_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reorder_collections(
    state: State<'_, AppState>,
    project_id: ProjectId,
    ordered_ids: Vec<CollectionId>,
) -> Result<(), String> {
    state
        .db
        .reorder_collections(project_id, &ordered_ids, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_collection(
    state: State<'_, AppState>,
    collection_id: CollectionId,
) -> Result<usize, String> {
    state
        .db
        .delete_collection(collection_id, state.client_id)
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Request CRUD, Drafts, Commit, Save As, Undo/Redo, Move & Reorder
// -----------------------------------------------------------------------------

#[tauri::command]
fn create_request(
    state: State<'_, AppState>,
    collection_id: CollectionId,
    name: String,
    method: Option<String>,
    url: Option<String>,
) -> Result<Request, String> {
    let parsed_method = method
        .as_deref()
        .map(HttpMethod::from_method_str)
        .unwrap_or(HttpMethod::Get);
    state
        .db
        .create_request(
            collection_id,
            name,
            parsed_method,
            url.unwrap_or_default(),
            state.client_id,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_request_document(
    state: State<'_, AppState>,
    request_id: RequestId,
) -> Result<RequestDocument, String> {
    state
        .db
        .get_request_document(request_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_request_draft(
    state: State<'_, AppState>,
    request: Request,
) -> Result<UndoRedoState, String> {
    state
        .db
        .save_request_draft(&request)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn commit_request(state: State<'_, AppState>, request: Request) -> Result<Request, String> {
    state
        .db
        .commit_request(request, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_request_as(
    state: State<'_, AppState>,
    request: Request,
    target_collection_id: CollectionId,
    new_name: String,
) -> Result<Request, String> {
    state
        .db
        .save_request_as(request, target_collection_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_request(
    state: State<'_, AppState>,
    request_id: RequestId,
    new_name: String,
) -> Result<Request, String> {
    state
        .db
        .rename_request(request_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn duplicate_request(
    state: State<'_, AppState>,
    request_id: RequestId,
    new_name: String,
) -> Result<Request, String> {
    state
        .db
        .duplicate_request(request_id, new_name, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn move_request(
    state: State<'_, AppState>,
    request_id: RequestId,
    target_collection_id: CollectionId,
) -> Result<Request, String> {
    state
        .db
        .move_request(request_id, target_collection_id, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reorder_requests(
    state: State<'_, AppState>,
    collection_id: CollectionId,
    ordered_ids: Vec<RequestId>,
) -> Result<(), String> {
    state
        .db
        .reorder_requests(collection_id, &ordered_ids, state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn undo_request_draft(
    state: State<'_, AppState>,
    request_id: RequestId,
) -> Result<RequestDocument, String> {
    state
        .db
        .undo_request_draft(request_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn redo_request_draft(
    state: State<'_, AppState>,
    request_id: RequestId,
) -> Result<RequestDocument, String> {
    state
        .db
        .redo_request_draft(request_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn discard_request_draft(
    state: State<'_, AppState>,
    request_id: RequestId,
) -> Result<(), String> {
    state
        .db
        .discard_request_draft(request_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_uncommitted_drafts(
    state: State<'_, AppState>,
) -> Result<Vec<UncommittedDraftSummary>, String> {
    state
        .db
        .list_uncommitted_drafts()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn commit_all_drafts(state: State<'_, AppState>) -> Result<usize, String> {
    state
        .db
        .commit_all_drafts(state.client_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn discard_all_drafts(state: State<'_, AppState>) -> Result<(), String> {
    state.db.discard_all_drafts().map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_request(state: State<'_, AppState>, request_id: RequestId) -> Result<bool, String> {
    state
        .db
        .delete_request(request_id, state.client_id)
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Secret Credential Store Commands (OS Keyring)
// -----------------------------------------------------------------------------

#[tauri::command]
fn set_secret_value(
    state: State<'_, AppState>,
    secret_ref: SecretRef,
    value: String,
) -> Result<(), String> {
    state
        .secrets
        .set(&secret_ref, SecretString::from(value))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn has_secret_value(
    state: State<'_, AppState>,
    secret_ref: SecretRef,
) -> Result<bool, String> {
    state
        .secrets
        .get(&secret_ref)
        .map(|opt| opt.is_some())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_secret_value(
    state: State<'_, AppState>,
    secret_ref: SecretRef,
) -> Result<Option<String>, String> {
    state
        .secrets
        .get(&secret_ref)
        .map(|opt| opt.map(|s| secrecy::ExposeSecret::expose_secret(&s).to_string()))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_secret_value(
    state: State<'_, AppState>,
    secret_ref: SecretRef,
) -> Result<(), String> {
    state
        .secrets
        .delete(&secret_ref)
        .map_err(|e| e.to_string())
}

// -----------------------------------------------------------------------------
// Database Maintenance, Relocation, Theme, Shortcuts & UI Session
// -----------------------------------------------------------------------------

#[tauri::command]
fn checkpoint_database(state: State<'_, AppState>) -> Result<(), String> {
    state.db.checkpoint_passive().map_err(|e| e.to_string())
}

#[tauri::command]
fn relocate_database(
    state: State<'_, AppState>,
    new_path: String,
    delete_old: bool,
) -> Result<RelocationReport, String> {
    let dest = PathBuf::from(new_path.trim());
    if dest.as_os_str().is_empty() {
        return Err("Target database path cannot be empty.".to_string());
    }
    let report = state.db.relocate_to(&dest).map_err(|e| e.to_string())?;

    let bootstrap = BootstrapConfig {
        format_version: apio_storage_sqlite::bootstrap::BOOTSTRAP_FORMAT_VERSION,
        database_path: report.new_path.clone(),
        previous_database_path: Some(report.old_path.clone()),
    };
    bootstrap
        .save_atomic(&state.bootstrap_file)
        .map_err(|e| e.to_string())?;

    if delete_old && report.old_path != report.new_path {
        let _ = std::fs::remove_file(&report.old_path);
        let wal = PathBuf::from(format!("{}-wal", report.old_path.to_string_lossy()));
        let shm = PathBuf::from(format!("{}-shm", report.old_path.to_string_lossy()));
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
    }

    Ok(report)
}

#[tauri::command]
fn set_theme_preference(
    state: State<'_, AppState>,
    theme: ThemePreference,
) -> Result<(), String> {
    state.db.set_theme(theme).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_keyboard_shortcuts(state: State<'_, AppState>) -> Result<KeyboardShortcuts, String> {
    state.db.get_shortcuts().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_keyboard_shortcuts(
    state: State<'_, AppState>,
    shortcuts: KeyboardShortcuts,
) -> Result<(), String> {
    state
        .db
        .save_shortcuts(&shortcuts)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_ui_session(state: State<'_, AppState>) -> Result<Option<serde_json::Value>, String> {
    state.db.get_ui_session().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_ui_session(state: State<'_, AppState>, session: serde_json::Value) -> Result<(), String> {
    state
        .db
        .save_ui_session(&session)
        .map_err(|e| e.to_string())
}

/// Parses `apio-blob://localhost/<blob_id>?offset=0&len=65536` for zero-copy streaming of SQLite
/// chunked BLOB slices to the WebView (used for images, HEX viewer, and large previews).
fn handle_blob_protocol(
    db: &SqliteDatabase,
    uri: &tauri::http::Uri,
) -> HttpResponse<Vec<u8>> {
    let raw_id = uri.path().trim_start_matches('/');
    let Ok(blob_id) = raw_id.parse::<BlobId>() else {
        return HttpResponse::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(b"invalid blob id".to_vec())
            .unwrap();
    };

    let mut offset: u64 = 0;
    let mut len: usize = 65_536;
    if let Some(query) = uri.query() {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "offset" => {
                        if let Ok(parsed) = v.parse::<u64>() {
                            offset = parsed;
                        }
                    }
                    "len" => {
                        if let Ok(parsed) = v.parse::<usize>() {
                            // Cap single window to 4 MiB to protect WebView memory
                            len = parsed.min(4 * 1024 * 1024);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    match db.read_blob_range(blob_id, offset, len) {
        Ok(slice) => {
            let content_type = slice
                .meta
                .mime_type
                .unwrap_or_else(|| "application/octet-stream".to_string());
            HttpResponse::builder()
                .status(StatusCode::OK)
                .header("Content-Type", content_type)
                .header("X-Apio-Total-Size", slice.meta.total_size.to_string())
                .header("X-Apio-Offset", slice.offset.to_string())
                .header("Cache-Control", "no-store")
                .body(slice.bytes)
                .unwrap()
        }
        Err(_) => HttpResponse::builder()
            .status(StatusCode::NOT_FOUND)
            .body(b"blob not found".to_vec())
            .unwrap(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tauri::Builder::default()
        .register_uri_scheme_protocol("apio-blob", |ctx, request| {
            let state = ctx.app_handle().state::<AppState>();
            handle_blob_protocol(&state.db, request.uri())
        })
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()));

            let location = BootstrapConfig::resolve(&config_dir, &data_dir, exe_dir.as_deref())
                .map_err(|e| format!("failed to resolve database location: {e}"))?;

            let db = Arc::new(
                SqliteDatabase::open(&location.database_path)
                    .map_err(|e| format!("failed to open SQLite database: {e}"))?,
            );
            let client_id = db
                .ensure_client_id()
                .map_err(|e| format!("failed to initialize client_id: {e}"))?;

            let secrets: Arc<dyn SecretStore> = Arc::new(OsKeyringStore::default());

            app.manage(AppState {
                db,
                secrets,
                bootstrap_file: location.bootstrap_file,
                is_portable: location.is_portable,
                client_id,
                in_flight: Mutex::new(HashMap::new()),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            get_tree_overview,
            create_project,
            get_project,
            update_project,
            rename_project,
            duplicate_project,
            delete_project,
            create_collection,
            get_collection,
            update_collection,
            rename_collection,
            duplicate_collection,
            reorder_collections,
            delete_collection,
            create_request,
            get_request_document,
            save_request_draft,
            commit_request,
            save_request_as,
            rename_request,
            duplicate_request,
            move_request,
            reorder_requests,
            undo_request_draft,
            redo_request_draft,
            discard_request_draft,
            list_uncommitted_drafts,
            commit_all_drafts,
            discard_all_drafts,
            delete_request,
            set_secret_value,
            has_secret_value,
            reveal_secret_value,
            delete_secret_value,
            checkpoint_database,
            relocate_database,
            set_theme_preference,
            get_keyboard_shortcuts,
            save_keyboard_shortcuts,
            get_ui_session,
            save_ui_session,
            http_commands::execute_http_request,
            http_commands::cancel_http_request,
            http_commands::list_request_responses,
            http_commands::get_response_preview,
            http_commands::save_response_as_example,
            http_commands::set_response_sync_enabled,
            http_commands::delete_response,
            http_commands::export_response_json,
            http_commands::import_response_json,
            http_commands::read_blob_bytes_capped,
            http_commands::upload_binary_blob,
            http_commands::read_blob_window,
            http_commands::patch_binary_blob,
            http_commands::get_effective_variables,
            http_commands::upsert_inline_variable,
            http_commands::delete_inline_variable,
            http_commands::oauth2_fetch_client_credentials,
            http_commands::oauth2_start_auth_code_pkce,
            http_commands::oauth2_get_token_status,
            http_commands::oauth2_clear_token_cache,
            repo_commands::export_project_to_dir,
            repo_commands::export_collection_to_dir,
            repo_commands::export_request_to_dir,
            repo_commands::inspect_import_path,
            repo_commands::execute_import_path,
            sync_commands::list_storage_providers,
            sync_commands::save_storage_provider,
            sync_commands::delete_storage_provider,
            sync_commands::test_storage_provider,
            sync_commands::list_project_sync_bindings,
            sync_commands::bind_project_to_provider,
            sync_commands::unbind_project_from_provider,
            sync_commands::list_remote_repository_projects,
            sync_commands::pull_remote_project_now,
            sync_commands::sync_project_now,
            sync_commands::backup_project_now,
            sync_commands::list_project_conflicts,
            sync_commands::resolve_sync_conflict,
            sync_commands::default_icloud_drive_path,
            sync_commands::start_provider_oauth2_pkce,
            sync_commands::get_provider_oauth2_status,
            sync_commands::scan_icloud_conflicts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ApiOTeam");
}
