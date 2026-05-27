use app_core::ProjectId;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct TableInfo {
    pub table_name: String,
    pub estimated_rows: Option<u64>,
    pub field_count: usize,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects/{project_id}/tables", get(list_tables))
        .route(
            "/projects/{project_id}/tables/{table_name}/profile",
            get(get_table_profile),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn list_tables(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<TableInfo>>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = state.repo.lock().unwrap();
    let profiles = repo.list_table_profiles(id).map_err(ApiError::from)?;
    let tables = profiles
        .into_iter()
        .map(|p| TableInfo {
            table_name: p.table_name,
            estimated_rows: p.estimated_rows,
            field_count: p.fields.len(),
        })
        .collect();
    Ok(Json(tables))
}

async fn get_table_profile(
    State(state): State<Arc<AppState>>,
    Path((project_id, table_name)): Path<(String, String)>,
) -> ApiResult<Json<serde_json::Value>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = state.repo.lock().unwrap();
    let profiles = repo.list_table_profiles(id).map_err(ApiError::from)?;
    let profile = profiles
        .into_iter()
        .find(|p| p.table_name == table_name)
        .ok_or_else(|| ApiError::not_found(format!("table not found: {table_name}")))?;
    Ok(Json(serde_json::to_value(profile).unwrap_or_default()))
}
