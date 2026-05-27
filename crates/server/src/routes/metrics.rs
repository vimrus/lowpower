use app_core::{DimensionDefinition, MetricDefinition, MetricVersion, ProjectId};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct MetricResponse {
    pub id: String,
    pub key: String,
    pub display_name: String,
    pub expression: Option<String>,
    pub filters: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateMetricRequest {
    pub key: String,
    pub display_name: String,
    pub expression: Option<String>,
    pub filters: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DimensionResponse {
    pub id: String,
    pub key: String,
    pub display_name: String,
    pub source_table: String,
    pub source_column: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDimensionRequest {
    pub key: String,
    pub display_name: String,
    pub source_table: String,
    pub source_column: String,
    pub description: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/projects/{project_id}/metrics",
            get(list_metrics).post(create_metric),
        )
        .route(
            "/projects/{project_id}/dimensions",
            get(list_dimensions).post(create_dimension),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn list_metrics(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<MetricResponse>>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = state.repo.lock().unwrap();
    let metrics = repo.list_metric_definitions(id).map_err(ApiError::from)?;
    let result = metrics
        .into_iter()
        .map(|m| MetricResponse {
            id: m.id.to_string(),
            key: m.key,
            display_name: m.display_name,
            expression: m.current_expression_json,
            filters: m.current_filters_json,
            description: m.current_description,
        })
        .collect();
    Ok(Json(result))
}

async fn create_metric(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Json(req): Json<CreateMetricRequest>,
) -> ApiResult<Json<MetricResponse>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let metric = MetricDefinition {
        id: app_core::MetricId::new(),
        project_id: id,
        key: req.key.clone(),
        display_name: req.display_name.clone(),
        current_version: 1,
        current_expression_json: req.expression.clone(),
        current_filters_json: req.filters.clone(),
        current_time_field_json: None,
        current_description: req.description.clone(),
        current_version_created_at: None,
        created_at: None,
        updated_at: None,
    };

    let repo = &mut *state.repo.lock().unwrap();
    let version = MetricVersion {
        metric_id: metric.id,
        version: 1,
        expression_json: req.expression.unwrap_or_default(),
        filters_json: req.filters.unwrap_or_default(),
        time_field_json: None,
        description: req.description.clone(),
        created_at: None,
    };
    repo.save_metric_definition(id, &metric, &version)
        .map_err(ApiError::from)?;

    Ok(Json(MetricResponse {
        id: metric.id.to_string(),
        key: metric.key,
        display_name: metric.display_name,
        expression: metric.current_expression_json,
        filters: metric.current_filters_json,
        description: metric.current_description,
    }))
}

async fn list_dimensions(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<DimensionResponse>>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let repo = state.repo.lock().unwrap();
    let dims = repo
        .list_dimension_definitions(id)
        .map_err(ApiError::from)?;
    let result = dims
        .into_iter()
        .map(|d| DimensionResponse {
            id: d.id.to_string(),
            key: d.key,
            display_name: d.display_name,
            source_table: d.source_table,
            source_column: d.source_column,
            description: d.description,
        })
        .collect();
    Ok(Json(result))
}

async fn create_dimension(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Json(req): Json<CreateDimensionRequest>,
) -> ApiResult<Json<DimensionResponse>> {
    use app_core::AppRepository;
    let id = parse_pid(&project_id)?;
    let dim = DimensionDefinition {
        id: app_core::DimensionId::new(),
        project_id: id,
        key: req.key.clone(),
        display_name: req.display_name.clone(),
        source_table: req.source_table,
        source_column: req.source_column,
        description: req.description,
        current_version: Some(1),
        created_at: None,
        updated_at: None,
    };

    let repo = &mut *state.repo.lock().unwrap();
    repo.save_dimension_definition(id, &dim)
        .map_err(ApiError::from)?;

    Ok(Json(DimensionResponse {
        id: dim.id.to_string(),
        key: dim.key,
        display_name: dim.display_name,
        source_table: dim.source_table,
        source_column: dim.source_column,
        description: dim.description,
    }))
}
