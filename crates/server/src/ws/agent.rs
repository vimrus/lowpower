//! WebSocket handler for agent sessions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::ws::{Message, WebSocket};
use futures::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tracing::{error, info};

const AGENT_EVENT_BUFFER: usize = 256;

pub async fn handle_agent_ws(ws: WebSocket, project_id: String, session_id: String) {
    info!(%project_id, %session_id, "agent WebSocket connected");

    let (event_tx, mut event_rx) = mpsc::channel::<String>(AGENT_EVENT_BUFFER);
    let cancel = Arc::new(AtomicBool::new(false));

    let (mut ws_sender, mut ws_receiver) = ws.split();

    let mut write_handle = tokio::spawn(async move {
        while let Some(json) = event_rx.recv().await {
            if ws_sender.send(Message::Text(json.into())).await.is_err() {
                break;
            }
        }
        info!("agent WebSocket writer closed");
    });

    while let Some(msg) = ws_receiver.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                let text = text.to_string();
                if text.contains("cancel") || text.contains("__cancel__") {
                    info!("agent turn cancelled by client");
                    cancel.store(true, Ordering::SeqCst);
                    let _ = event_tx
                        .send(
                            serde_json::json!({"type":"cancelled","message":"cancelled by user"})
                                .to_string(),
                        )
                        .await;
                } else {
                    let _ = event_tx.send(
                        serde_json::json!({"type":"status","step":"received","message":"message received"}).to_string()
                    ).await;
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(Message::Ping(_)) => {}
            Ok(Message::Pong(_)) => {}
            Err(e) => {
                error!("agent WebSocket error: {e}");
                break;
            }
            _ => {}
        }
    }

    cancel.store(true, Ordering::SeqCst);
    write_handle.abort();
    info!(%project_id, %session_id, "agent WebSocket disconnected");
}
