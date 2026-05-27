use crate::state::AppState;
use std::sync::Arc;

use app_core::application::RelationshipService;
use app_core::{JoinCardinality, JoinType, ProjectId, Relationship, RelationshipId};
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult};

fn join_type_str(jt: &JoinType) -> &str {
    match jt {
        JoinType::Inner => "inner",
        JoinType::Left => "left",
    }
}

fn parse_join_type(s: &str) -> Option<JoinType> {
    match s {
        "inner" => Some(JoinType::Inner),
        "left" => Some(JoinType::Left),
        _ => None,
    }
}

fn cardinality_str(jc: &JoinCardinality) -> &str {
    match jc {
        JoinCardinality::OneToOne => "one_to_one",
        JoinCardinality::OneToMany => "one_to_many",
        JoinCardinality::ManyToOne => "many_to_one",
        JoinCardinality::ManyToMany => "many_to_many",
    }
}

fn parse_cardinality(s: &str) -> Option<JoinCardinality> {
    match s {
        "one_to_one" => Some(JoinCardinality::OneToOne),
        "one_to_many" => Some(JoinCardinality::OneToMany),
        "many_to_one" => Some(JoinCardinality::ManyToOne),
        "many_to_many" => Some(JoinCardinality::ManyToMany),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct RelationshipResponse {
    pub id: String,
    pub name: String,
    pub left_table: String,
    pub left_column: String,
    pub right_table: String,
    pub right_column: String,
    pub join_type: String,
    pub cardinality: String,
    pub confirmed: bool,
}

impl From<Relationship> for RelationshipResponse {
    fn from(r: Relationship) -> Self {
        Self {
            id: r.id.to_string(),
            name: r.name,
            left_table: r.left_table,
            left_column: r.left_column,
            right_table: r.right_table,
            right_column: r.right_column,
            join_type: join_type_str(&r.join_type).into(),
            cardinality: cardinality_str(&r.cardinality).into(),
            confirmed: r.confirmed_by_user,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateRelationshipRequest {
    pub name: Option<String>,
    pub left_table: String,
    pub left_column: String,
    pub right_table: String,
    pub right_column: String,
    pub join_type: Option<String>,
    pub cardinality: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JoinPathQuery {
    pub from: String,
    pub to: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/projects/{project_id}/relationships",
            get(list_relationships).post(create_relationship),
        )
        .route(
            "/projects/{project_id}/relationships/suggestions",
            get(get_suggestions),
        )
        .route("/projects/{project_id}/join-path", get(resolve_join_path))
}

fn parse_pid(project_id: &str) -> ApiResult<ProjectId> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| ApiError::bad_request(format!("invalid project id: {project_id}")))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn list_relationships(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<RelationshipResponse>>> {
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let svc = RelationshipService::new(repo);
    let rels = svc.list_relationships(id).map_err(ApiError::from)?;
    Ok(Json(
        rels.into_iter().map(RelationshipResponse::from).collect(),
    ))
}

async fn create_relationship(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Json(req): Json<CreateRelationshipRequest>,
) -> ApiResult<Json<RelationshipResponse>> {
    let id = parse_pid(&project_id)?;
    let rel = Relationship {
        id: RelationshipId::new(),
        name: req
            .name
            .unwrap_or_else(|| format!("{}_{}", req.left_table, req.right_table)),
        left_table: req.left_table,
        left_column: req.left_column,
        right_table: req.right_table,
        right_column: req.right_column,
        join_type: req
            .join_type
            .as_deref()
            .and_then(parse_join_type)
            .unwrap_or(JoinType::Inner),
        cardinality: req
            .cardinality
            .as_deref()
            .and_then(parse_cardinality)
            .unwrap_or(JoinCardinality::ManyToOne),
        confirmed_by_user: true,
    };

    let repo = &mut *state.repo.lock().unwrap();
    let mut svc = RelationshipService::new(repo);
    svc.confirm_relationship(id, rel.clone())
        .map_err(ApiError::from)?;
    Ok(Json(RelationshipResponse::from(rel)))
}

async fn get_suggestions(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let svc = RelationshipService::new(repo);
    let suggestions = svc.suggest_relationships(id).map_err(ApiError::from)?;
    let result: Vec<serde_json::Value> = suggestions
        .iter()
        .map(|s| {
            serde_json::json!({
                "relationship": RelationshipResponse::from(s.relationship.clone()),
                "reason": s.reason,
            })
        })
        .collect();
    Ok(Json(result))
}

async fn resolve_join_path(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Query(q): Query<JoinPathQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let id = parse_pid(&project_id)?;
    let repo = &mut *state.repo.lock().unwrap();
    let svc = RelationshipService::new(repo);
    let path = svc
        .resolve_join_path(id, &q.from, &q.to)
        .map_err(|e| match e {
            app_core::CoreError::NoJoinPath(_) => {
                ApiError::not_found(format!("no join path from {} to {}", q.from, q.to))
            }
            other => ApiError::from(other),
        })?;
    let steps: Vec<serde_json::Value> = path
        .steps
        .iter()
        .map(|step| {
            serde_json::json!({
                "relationship": step.relationship.name,
                "from_table": step.relationship.left_table,
                "from_column": step.relationship.left_column,
                "to_table": step.relationship.right_table,
                "to_column": step.relationship.right_column,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "steps": steps,
        "warnings": path.warnings,
    })))
}
