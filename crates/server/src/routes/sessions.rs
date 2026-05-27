use app_core::{ProjectId, SessionMode};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct SessionResponse {
    pub id: String,
    pub project_id: Option<String>,
    pub mode: String,
    pub status: String,
    pub started_at: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects/{project_id}/sessions", post(create_session))
        .route(
            "/projects/{project_id}/sessions/{session_id}",
            get(get_session),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn get_session(
    State(state): State<Arc<AppState>>,
    Path((_project_id, session_id)): Path<(String, String)>,
) -> ApiResult<Json<SessionResponse>> {
    let sid = uuid::Uuid::parse_str(&session_id)
        .map_err(|_| ApiError::bad_request(format!("invalid session id: {session_id}")))?;
    let repo = state.repo.lock().unwrap();
    let session = repo
        .get_session(sid)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found("session not found"))?;
    Ok(Json(SessionResponse {
        id: session.id.to_string(),
        project_id: session.project_id.map(|p| p.to_string()),
        mode: format!("{:?}", session.mode),
        status: format!("{:?}", session.status),
        started_at: session.started_at,
    }))
}

async fn create_session(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<SessionResponse>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let session = repo
        .create_session(Some(id), SessionMode::Web)
        .map_err(ApiError::from)?;
    Ok(Json(SessionResponse {
        id: session.id.to_string(),
        project_id: session.project_id.map(|p| p.to_string()),
        mode: format!("{:?}", session.mode),
        status: format!("{:?}", session.status),
        started_at: session.started_at,
    }))
}
