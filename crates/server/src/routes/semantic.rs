use app_core::{AnalyticsEngine, ProjectId, ProjectPaths, SemanticRoleKind};
use axum::extract::{Path, State};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct SemanticRoleResponse {
    pub table_name: String,
    pub column_name: String,
    pub role: String,
    pub confirmed: bool,
}

#[derive(Debug, Deserialize)]
pub struct ConfirmSemanticRoleRequest {
    pub column_name: String,
    pub role: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/projects/{project_id}/tables/{table_name}/semantic-roles",
            get(list_semantic_roles).put(confirm_semantic_role),
        )
        .route(
            "/projects/{project_id}/tables/{table_name}/semantic-roles/{column_name}",
            delete(clear_semantic_role),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn list_semantic_roles(
    State(state): State<Arc<AppState>>,
    Path((project_id, table_name)): Path<(String, String)>,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let mut duckdb = state.duckdb.clone();
    duckdb
        .initialize(&ProjectPaths::new(&state.paths.root, id))
        .map_err(ApiError::from)?;
    let mut svc = app_core::application::SemanticService::new(repo, duckdb);

    let suggestions = svc
        .list_semantic_suggestions(id, &table_name)
        .map_err(ApiError::from)?;

    let result: Vec<serde_json::Value> = suggestions
        .iter()
        .map(|s| {
            serde_json::json!({
                "table_name": s.table_name,
                "column_name": s.column_name,
                "data_type": s.data_type,
                "suggested_role": s.suggested_role.to_string(),
                "confirmed_role": s.confirmed_role.as_ref().map(|r| r.to_string()),
                "confirmed_by_user": s.confirmed_by_user,
                "reason": s.reason,
            })
        })
        .collect();
    Ok(Json(result))
}

async fn confirm_semantic_role(
    State(state): State<Arc<AppState>>,
    Path((project_id, table_name)): Path<(String, String)>,
    Json(req): Json<ConfirmSemanticRoleRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    let id = parse_pid(&project_id)?;
    let role: SemanticRoleKind = req
        .role
        .parse()
        .map_err(|_| ApiError::bad_request(format!("invalid role: {}", req.role)))?;

    let repo = &mut *state.repo.lock().unwrap();
    let mut duckdb = state.duckdb.clone();
    duckdb
        .initialize(&ProjectPaths::new(&state.paths.root, id))
        .map_err(ApiError::from)?;
    let mut svc = app_core::application::SemanticService::new(repo, duckdb);
    svc.confirm_semantic_role(id, &table_name, &req.column_name, role)
        .map_err(ApiError::from)?;

    Ok(Json(serde_json::json!({"confirmed": true})))
}

async fn clear_semantic_role(
    State(state): State<Arc<AppState>>,
    Path((project_id, table_name, column_name)): Path<(String, String, String)>,
) -> ApiResult<Json<serde_json::Value>> {
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let mut duckdb = state.duckdb.clone();
    duckdb
        .initialize(&ProjectPaths::new(&state.paths.root, id))
        .map_err(ApiError::from)?;
    let mut svc = app_core::application::SemanticService::new(repo, duckdb);
    svc.reject_semantic_role(id, &table_name, &column_name)
        .map_err(ApiError::from)?;

    Ok(Json(serde_json::json!({"cleared": true})))
}
