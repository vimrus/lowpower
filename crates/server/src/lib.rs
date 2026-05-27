pub mod config;
pub mod error;
pub mod routes;
pub mod state;
pub mod streaming;
pub mod ws;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use include_dir::{Dir, include_dir};
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::config::ServerConfig;
use crate::state::{AppState, LlmConfig};

static EMBEDDED_WEB_DIST: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../web/dist");

pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::permissive();

    let api_routes = routes::build_api_router();
    let api = Router::new()
        .merge(api_routes.clone())
        .nest("/api", api_routes)
        .route(
            "/ws/projects/{project_id}/sessions/{session_id}",
            axum::routing::get(ws::ws_upgrade),
        );

    if let Some(ref static_dir) = state.config.static_dir {
        let index_path = static_dir.join("index.html");
        let serve_dir = ServeDir::new(static_dir).not_found_service(ServeFile::new(index_path));

        Router::new()
            .merge(api)
            .fallback_service(serve_dir)
            .layer(TraceLayer::new_for_http())
            .layer(cors)
    } else {
        Router::new()
            .merge(api)
            .route("/", axum::routing::get(embedded_index))
            .route("/assets/{*path}", axum::routing::get(embedded_asset))
            .fallback(axum::routing::get(embedded_spa_fallback))
            .layer(TraceLayer::new_for_http())
            .layer(cors)
    }
    .with_state(state)
}

pub async fn run(
    config: ServerConfig,
    llm_config: LlmConfig,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let state = AppState::new(config.clone(), llm_config)?;

    let state = Arc::new(state);
    let router = build_router(state);

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;

    tracing::info!("listening on http://{addr}");
    tracing::info!("workspace: {}", config.workspace.display());

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    tracing::info!("server stopped");
    Ok(())
}

async fn shutdown_signal() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("received Ctrl+C, shutting down"),
        Err(error) => tracing::warn!("failed to listen for Ctrl+C: {error}"),
    }
}

async fn embedded_index() -> Response<Body> {
    embedded_file_response("index.html")
}

async fn embedded_asset(Path(path): Path<String>) -> Response<Body> {
    let asset_path = format!("assets/{path}");
    embedded_file_response(&asset_path)
}

async fn embedded_spa_fallback() -> Response<Body> {
    embedded_file_response("index.html")
}

fn embedded_file_response(path: &str) -> Response<Body> {
    match EMBEDDED_WEB_DIST.get_file(path) {
        Some(file) => {
            let mime = mime_for_path(path);
            let mut response = Response::new(Body::from(file.contents().to_vec()));
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            response
        }
        None => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NOT_FOUND;
            response
        }
    }
}

fn mime_for_path(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".json") {
        "application/json"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
        "image/jpeg"
    } else if path.ends_with(".woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}
