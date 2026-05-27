use app_core::application::ProjectBootstrapper;
use app_core::{Project, ProjectId};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    pub root: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProjectSummary {
    pub id: String,
    pub key: String,
    pub name: String,
    pub root: String,
}

impl From<Project> for ProjectSummary {
    fn from(p: Project) -> Self {
        Self {
            id: p.id.to_string(),
            key: p.key,
            name: p.name,
            root: p.root.display().to_string(),
        }
    }
}

fn parse_pid(s: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(s)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {s}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects", get(list_projects).post(create_project))
        .route(
            "/projects/{project_id}",
            get(get_project).delete(delete_project),
        )
}

async fn list_projects(State(state): State<Arc<AppState>>) -> ApiResult<Json<Vec<ProjectSummary>>> {
    use app_core::AppRepository;
    let repo = state.repo.lock().unwrap();
    let projects = repo
        .list_projects()
        .map_err(ApiError::from)?
        .into_iter()
        .map(ProjectSummary::from)
        .collect();
    Ok(Json(projects))
}

async fn create_project(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateProjectRequest>,
) -> ApiResult<Json<ProjectSummary>> {
    let root = req
        .root
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| state.config.workspace.clone());
    let project = ProjectBootstrapper::build(&req.name, &root);
    let _paths = app_core::ProjectPaths::new(&state.paths.root, project.id);

    let repo = &mut *state.repo.lock().unwrap();
    let duckdb = state.duckdb.clone();
    let mut service = app_core::application::ProjectService::new(repo, duckdb);
    let project = service.init_project(project).map_err(ApiError::from)?;

    Ok(Json(ProjectSummary::from(project)))
}

async fn get_project(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<ProjectSummary>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = state.repo.lock().unwrap();
    let project = repo
        .get_project(id)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found("project not found"))?;
    Ok(Json(ProjectSummary::from(project)))
}

async fn delete_project(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let project = repo
        .get_project(id)
        .map_err(ApiError::from)?
        .ok_or_else(|| ApiError::not_found("project not found"))?;
    repo.delete_project(&project.key).map_err(ApiError::from)?;
    Ok(Json(serde_json::json!({"deleted": true})))
}
