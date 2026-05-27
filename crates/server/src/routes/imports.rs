use std::path::PathBuf;

use app_core::application::{ImportFileRequest, ProjectService};
use app_core::{AnalyticsEngine, ProjectId, ProjectPaths, SourceKind, normalize_table_name};
use axum::extract::{Multipart, Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct LocalImportRequest {
    pub path: String,
    pub table: String,
}

#[derive(Debug, Serialize)]
pub struct ImportResponse {
    pub table_name: String,
    pub row_count: Option<u64>,
    pub status: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects/{project_id}/import-local", post(import_local))
        .route("/projects/{project_id}/import", post(import_upload))
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn import_local(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Json(req): Json<LocalImportRequest>,
) -> ApiResult<Json<ImportResponse>> {
    let id = parse_pid(&project_id)?;
    let table = normalize_table_name(&req.table).map_err(|e| ApiError::bad_request(e.0))?;
    let path = PathBuf::from(&req.path);

    let state2 = state.clone();
    let paths = ProjectPaths::new(&state.paths.root, id);
    let result = tokio::task::spawn_blocking(move || {
        let repo = &mut *state2.repo.lock().unwrap();
        let mut duckdb = state2.duckdb.clone();
        duckdb.initialize(&paths)?;
        let mut service = ProjectService::new(repo, duckdb);

        let import_req = ImportFileRequest {
            project_id: id,
            table_name: table.clone(),
            source_path: path,
            source_kind: SourceKind::File,
            is_watched: false,
        };
        service.import_file(import_req, &mut |_p| {})
    })
    .await
    .unwrap()
    .map_err(ApiError::from)?;

    Ok(Json(ImportResponse {
        table_name: result.source.table_name,
        row_count: result.source.row_count,
        status: format!("{:?}", result.source.status),
    }))
}

async fn import_upload(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    mut multipart: Multipart,
) -> ApiResult<Json<ImportResponse>> {
    let id = parse_pid(&project_id)?;
    let mut table_name = String::new();
    let mut file_path = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "table" {
            table_name = field.text().await.unwrap_or_default();
        } else if name == "file" {
            let data = field.bytes().await.unwrap_or_default();
            let filename = format!("/tmp/growthing-upload-{}", uuid::Uuid::new_v4());
            std::fs::write(&filename, &data)
                .map_err(|e| ApiError::internal(format!("failed to save upload: {e}")))?;
            file_path = Some(PathBuf::from(filename));
        }
    }

    let path = file_path.ok_or_else(|| ApiError::bad_request("no file uploaded"))?;
    let table = normalize_table_name(&table_name).map_err(|e| ApiError::bad_request(e.0))?;

    let state2 = state.clone();
    let paths = ProjectPaths::new(&state.paths.root, id);
    let result = tokio::task::spawn_blocking(move || {
        let repo = &mut *state2.repo.lock().unwrap();
        let mut duckdb = state2.duckdb.clone();
        duckdb.initialize(&paths)?;
        let mut service = ProjectService::new(repo, duckdb);

        let import_req = ImportFileRequest {
            project_id: id,
            table_name: table.clone(),
            source_path: path,
            source_kind: SourceKind::File,
            is_watched: false,
        };
        service.import_file(import_req, &mut |_p| {})
    })
    .await
    .unwrap()
    .map_err(ApiError::from)?;

    Ok(Json(ImportResponse {
        table_name: result.source.table_name,
        row_count: result.source.row_count,
        status: format!("{:?}", result.source.status),
    }))
}
