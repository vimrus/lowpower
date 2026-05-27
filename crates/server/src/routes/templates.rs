use crate::state::AppState;
use std::sync::Arc;

use app_core::{AnalyticsEngine, ProjectId, ProjectPaths};
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;

use crate::error::{ApiError, ApiResult};

#[derive(Debug, Deserialize)]
pub struct TemplateRequest {
    pub table_name: String,
    pub metric_key: String,
    pub time_column: String,
    pub subject_id_column: Option<String>,
    pub behavior_column: Option<String>,
    pub dimension_key: Option<String>,
    pub grain: Option<String>,
    pub limit: Option<i64>,
    pub funnel_steps: Option<Vec<String>>,
    pub cohort_value: Option<String>,
    pub return_value: Option<String>,
    pub retention_days: Option<i64>,
    pub max_window_days: Option<i64>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/projects/{project_id}/template/funnel", post(run_funnel))
        .route(
            "/projects/{project_id}/template/retention",
            post(run_retention),
        )
        .route("/projects/{project_id}/template/trend", post(run_trend))
        .route(
            "/projects/{project_id}/template/breakdown",
            post(run_breakdown),
        )
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

fn build_sql(req: &TemplateRequest, kind: &str) -> Result<String, ApiError> {
    let table = &req.table_name;
    let time_col = &req.time_column;

    match kind {
        "trend" => {
            let grain = match req.grain.as_deref().unwrap_or("day") {
                "week" => "week",
                "month" => "month",
                _ => "day",
            };
            Ok(format!(
                "SELECT date_trunc('{grain}', \"{time_col}\") AS bucket, count(*) AS \"{}\" FROM \"{table}\" GROUP BY 1 ORDER BY 1",
                req.metric_key
            ))
        }
        "breakdown" => {
            let dim = req
                .dimension_key
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("dimension_key required"))?;
            let limit = req.limit.unwrap_or(20);
            Ok(format!(
                "SELECT \"{dim}\" AS dimension_value, count(*) AS \"{}\" FROM \"{table}\" GROUP BY 1 ORDER BY 2 DESC LIMIT {limit}",
                req.metric_key
            ))
        }
        "funnel" => {
            let steps = req
                .funnel_steps
                .as_ref()
                .ok_or_else(|| ApiError::bad_request("funnel_steps required"))?;
            if steps.len() < 2 {
                return Err(ApiError::bad_request("at least 2 funnel steps required"));
            }
            let behavior_column = req
                .behavior_column
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("behavior_column required"))?;
            let subject_id_column = req
                .subject_id_column
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("subject_id_column required"))?;
            let step = steps
                .first()
                .ok_or_else(|| ApiError::bad_request("funnel_steps required"))?;
            Ok(format!(
                "SELECT '{}' AS step_label, count(DISTINCT \"{subject_id_column}\") AS users FROM \"{table}\" WHERE \"{behavior_column}\" = '{}'",
                step, step
            ))
        }
        "retention" => {
            let days = req.retention_days.unwrap_or(7);
            let subject_id_column = req
                .subject_id_column
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("subject_id_column required"))?;
            Ok(format!(
                "WITH cohort AS (SELECT DISTINCT \"{subject_id_column}\" AS uid, CAST(\"{time_col}\" AS DATE) AS cohort_date FROM \"{table}\" WHERE \"{subject_id_column}\" IS NOT NULL), \
                 retained AS (SELECT c.cohort_date, count(DISTINCT c.uid) AS cohort_size, count(DISTINCT e.\"{subject_id_column}\") AS retained FROM cohort c LEFT JOIN \"{table}\" e ON e.\"{subject_id_column}\" = c.uid AND e.\"{time_col}\" > c.cohort_date AND CAST(e.\"{time_col}\" AS DATE) <= c.cohort_date + {days} GROUP BY 1) \
                 SELECT cohort_date, cohort_size, retained FROM retained ORDER BY 1"
            ))
        }
        _ => Err(ApiError::bad_request(format!(
            "unknown template kind: {kind}"
        ))),
    }
}

async fn run_template(
    state: &AppState,
    project_id: &str,
    req: TemplateRequest,
    kind: &str,
) -> ApiResult<Json<serde_json::Value>> {
    let id = parse_pid(project_id)?;
    {
        use app_core::AppRepository;
        let repo = state.repo.lock().unwrap();
        let known = repo.list_table_profiles(id).map_err(ApiError::from)?;
        if !known
            .iter()
            .any(|profile| profile.table_name == req.table_name)
        {
            return Err(ApiError::not_found(format!(
                "table not found: {}",
                req.table_name
            )));
        }
    }
    let sql = build_sql(&req, kind)?;
    let sql_for_result = sql.clone();
    let paths = ProjectPaths::new(&state.paths.root, id);

    let mut duckdb = state.duckdb.clone();
    let result = tokio::task::spawn_blocking(move || {
        duckdb.initialize(&paths)?;
        duckdb.validate_readonly_sql(&sql)?;
        duckdb.execute_readonly_sql(&sql)
    })
    .await
    .unwrap()
    .map_err(ApiError::from)?;

    let mut rows = result.rows;
    let mut columns = result.columns;
    if kind == "breakdown" {
        let total: f64 = rows
            .iter()
            .filter_map(|row| row.get(1))
            .filter_map(|value| value.parse::<f64>().ok())
            .sum();
        columns.push("share".to_owned());
        for row in &mut rows {
            let share = row
                .get(1)
                .and_then(|value| value.parse::<f64>().ok())
                .map(|value| if total > 0.0 { value / total } else { 0.0 })
                .unwrap_or(0.0);
            row.push(format!("{share:.6}"));
        }
    } else if kind == "retention" {
        columns.push("retention_rate".to_owned());
        for row in &mut rows {
            let cohort_size = row
                .get(1)
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let retained = row
                .get(2)
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let rate = if cohort_size > 0.0 {
                retained / cohort_size
            } else {
                0.0
            };
            row.push(format!("{rate:.6}"));
        }
    }

    Ok(Json(serde_json::json!({
        "sql": sql_for_result,
        "columns": columns,
        "rows": rows,
    })))
}

async fn run_funnel(
    State(state): State<Arc<AppState>>,
    Path(pid): Path<String>,
    Json(req): Json<TemplateRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    run_template(&state, &pid, req, "funnel").await
}
async fn run_retention(
    State(state): State<Arc<AppState>>,
    Path(pid): Path<String>,
    Json(req): Json<TemplateRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    run_template(&state, &pid, req, "retention").await
}
async fn run_trend(
    State(state): State<Arc<AppState>>,
    Path(pid): Path<String>,
    Json(req): Json<TemplateRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    run_template(&state, &pid, req, "trend").await
}
async fn run_breakdown(
    State(state): State<Arc<AppState>>,
    Path(pid): Path<String>,
    Json(req): Json<TemplateRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    run_template(&state, &pid, req, "breakdown").await
}
