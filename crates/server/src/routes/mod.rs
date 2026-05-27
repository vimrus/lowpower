use std::sync::Arc;

use axum::Router;

use crate::state::AppState;

mod analyses;
mod analyze;
mod imports;
mod metrics;
mod projects;
mod relationships;
mod reports;
mod semantic;
mod sessions;
mod system;
mod tables;
mod templates;

pub fn build_api_router() -> Router<Arc<AppState>> {
    Router::new()
        .merge(projects::router())
        .merge(tables::router())
        .merge(imports::router())
        .merge(semantic::router())
        .merge(relationships::router())
        .merge(metrics::router())
        .merge(analyze::router())
        .merge(analyses::router())
        .merge(templates::router())
        .merge(reports::router())
        .merge(sessions::router())
        .merge(system::router())
}
