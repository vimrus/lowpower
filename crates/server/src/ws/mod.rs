pub mod agent;

use std::sync::Arc;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, State};
use axum::response::Response;
use tracing::info;

use crate::state::AppState;

/// Axum handler for WebSocket upgrade requests.
pub async fn ws_upgrade(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Path((project_id, session_id)): Path<(String, String)>,
) -> Response {
    info!(%project_id, %session_id, "WebSocket upgrade request");
    ws.on_upgrade(move |socket| agent::handle_agent_ws(socket, project_id, session_id))
}
