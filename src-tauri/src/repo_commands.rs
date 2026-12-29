use crate::AppState;
use apio_domain::{CollectionId, ProjectId, RequestId};
use apio_repo_format::{
    CollisionStrategy, ExportOptions, ExportSummary, ImportOptions, ImportPreflightReport,
    ImportSummary, execute_import, export_collection_package, export_project_repository,
    export_request_package, inspect_import_source,
};
use apio_storage_sqlite::ResponseExportScope;
use tauri::State;

fn parse_response_scope(raw: &str) -> ResponseExportScope {
    match raw {
        "all" => ResponseExportScope::All,
        "synced_only" => ResponseExportScope::SyncedOnly,
        "saved_examples_only" => ResponseExportScope::SavedExamplesOnly,
        _ => ResponseExportScope::None,
    }
}

#[tauri::command]
pub fn export_project_to_dir(
    state: State<'_, AppState>,
    project_id: ProjectId,
    target_dir: String,
    include_responses: String,
    compress_assets: bool,
) -> Result<ExportSummary, String> {
    let opts = ExportOptions {
        include_responses: parse_response_scope(&include_responses),
        compress_assets,
    };
    export_project_repository(&state.db, project_id, target_dir.trim(), &opts)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_collection_to_dir(
    state: State<'_, AppState>,
    collection_id: CollectionId,
    target_dir: String,
    include_responses: String,
    compress_assets: bool,
) -> Result<ExportSummary, String> {
    let opts = ExportOptions {
        include_responses: parse_response_scope(&include_responses),
        compress_assets,
    };
    export_collection_package(&state.db, collection_id, target_dir.trim(), &opts)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_request_to_dir(
    state: State<'_, AppState>,
    request_id: RequestId,
    target_dir: String,
    include_responses: String,
    compress_assets: bool,
) -> Result<ExportSummary, String> {
    let opts = ExportOptions {
        include_responses: parse_response_scope(&include_responses),
        compress_assets,
    };
    export_request_package(&state.db, request_id, target_dir.trim(), &opts)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn inspect_import_path(
    state: State<'_, AppState>,
    source_path: String,
) -> Result<ImportPreflightReport, String> {
    inspect_import_source(&state.db, source_path.trim()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn execute_import_path(
    state: State<'_, AppState>,
    source_path: String,
    collision_strategy: CollisionStrategy,
    target_project_id: Option<ProjectId>,
    target_collection_id: Option<CollectionId>,
) -> Result<ImportSummary, String> {
    let opts = ImportOptions {
        collision_strategy,
        target_project_id,
        target_collection_id,
    };
    execute_import(&state.db, source_path.trim(), &opts).map_err(|e| e.to_string())
}
