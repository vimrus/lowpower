use app_core::ProjectId;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct ReportExportResponse {
    pub markdown: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/projects/{project_id}/reports/export", post(export_report))
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn export_report(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<ReportExportResponse>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let mut repo = state.repo.lock().unwrap();
    let project = repo
        .get_project(id)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found("project not found"))?;

    let svc = app_core::application::ReportService::new(&mut *repo);
    let markdown = svc.export_markdown(&project).map_err(ApiError::from)?;

    Ok(Json(ReportExportResponse { markdown }))
}
