use app_core::ProjectId;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct AnalysisRunSummary {
    pub id: String,
    pub analysis_type: String,
    pub question: Option<String>,
    pub status: String,
    pub created_at: Option<String>,
    pub result_summary: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects/{project_id}/analyses", get(list_analyses))
        .route(
            "/projects/{project_id}/analyses/{analysis_id}",
            get(get_analysis_detail),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn list_analyses(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<AnalysisRunSummary>>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let mut repo = state.repo.lock().unwrap();
    let svc = app_core::application::ReportService::new(&mut *repo);
    let runs = svc.list_analysis_history(id).map_err(ApiError::from)?;
    let result = runs
        .into_iter()
        .map(|r| AnalysisRunSummary {
            id: r.id.to_string(),
            analysis_type: r.analysis_type.to_string(),
            question: r.question,
            status: format!("{:?}", r.status),
            created_at: r.created_at,
            result_summary: r.result_summary_json,
        })
        .collect();
    Ok(Json(result))
}

async fn get_analysis_detail(
    State(state): State<Arc<AppState>>,
    Path((project_id, analysis_id)): Path<(String, String)>,
) -> ApiResult<Json<serde_json::Value>> {
    use app_core::AppRepository;
    let _pid = parse_pid(&project_id)?;
    let aid = uuid::Uuid::parse_str(&analysis_id)
        .map_err(|_| ApiError::bad_request(format!("invalid analysis id: {analysis_id}")))?;
    let aid = app_core::AnalysisId::from_uuid(aid);

    let repo = state.repo.lock().unwrap();
    let runs = repo.list_analysis_runs(_pid).map_err(ApiError::from)?;
    let run = runs
        .into_iter()
        .find(|r| r.id == aid)
        .ok_or_else(|| ApiError::not_found("analysis not found"))?;

    let sql = repo.get_analysis_sql(aid).map_err(ApiError::from)?;
    let results = repo.list_analysis_results(aid).map_err(ApiError::from)?;
    let warnings = repo.list_analysis_warnings(aid).map_err(ApiError::from)?;

    Ok(Json(serde_json::json!({
        "id": run.id.to_string(),
        "analysis_type": run.analysis_type.to_string(),
        "question": run.question,
        "status": format!("{:?}", run.status),
        "plan_json": run.plan_json,
        "sql": sql.map(|s| s.sql),
        "results": results.iter().map(|r| r.row_json.clone()).collect::<Vec<_>>(),
        "warnings": warnings.iter().map(|w| w.warning.clone()).collect::<Vec<_>>(),
        "created_at": run.created_at,
    })))
}
