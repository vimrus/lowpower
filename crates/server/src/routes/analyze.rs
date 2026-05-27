use crate::state::AppState;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use app_core::application::AskService;
use app_core::{AnalyticsEngine, LlmStreamEvent, ProjectId, ProjectPaths};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::post;
use serde::Deserialize;
use tokio_stream::wrappers::ReceiverStream;

#[derive(Debug, Deserialize)]
pub struct AskRequest {
    pub question: String,
}

enum StreamEvent {
    Status(String),
    Text(String),
    Done(String),
    Error(String),
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/projects/{project_id}/ask", post(ask_question))
}

fn parse_pid(project_id: &str) -> Result<ProjectId, String> {
    let uuid = uuid::Uuid::parse_str(project_id)
        .map_err(|_| format!("invalid project id: {project_id}"))?;
    Ok(ProjectId::from_uuid(uuid))
}

async fn ask_question(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
    Json(req): Json<AskRequest>,
) -> Sse<impl futures::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let id = match parse_pid(&project_id) {
        Ok(id) => id,
        Err(e) => {
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            let _ = tx.send(Ok(Event::default().data(e).event("error"))).await;
            return Sse::new(ReceiverStream::new(rx));
        }
    };

    let llm = match state.create_llm_client() {
        Ok(c) => c,
        Err(e) => {
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            let _ = tx
                .send(Ok(Event::default().data(e.to_string()).event("error")))
                .await;
            return Sse::new(ReceiverStream::new(rx));
        }
    };

    let (sync_tx, sync_rx) = mpsc::channel::<StreamEvent>();
    let question = req.question;
    let mut duckdb = state.duckdb.clone();
    let paths = ProjectPaths::new(&state.paths.root, id);
    let state2 = state.clone();

    tokio::task::spawn_blocking(move || {
        if let Err(error) = duckdb.initialize(&paths) {
            let _ = sync_tx.send(StreamEvent::Error(error.to_string()));
            return;
        }
        let repo_guard = &mut *state2.repo.lock().unwrap();
        let mut ask = AskService::with_analytics(repo_guard, llm, duckdb);

        let outcome = ask.ask_project_question_stream(id, question, &mut |event| match event {
            LlmStreamEvent::Status(s) => {
                let _ = sync_tx.send(StreamEvent::Status(s));
            }
            LlmStreamEvent::TextChunk(t) => {
                let _ = sync_tx.send(StreamEvent::Text(t));
            }
            LlmStreamEvent::Token(_) => {}
        });

        match outcome {
            Ok(result) => {
                let json = serde_json::to_string(&result).unwrap_or_default();
                let _ = sync_tx.send(StreamEvent::Done(json));
            }
            Err(e) => {
                let _ = sync_tx.send(StreamEvent::Error(e.to_string()));
            }
        }
    });

    let (async_tx, async_rx) =
        tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(256);

    tokio::spawn(async move {
        for event in sync_rx {
            let sse = match event {
                StreamEvent::Status(s) => Ok(Event::default().data(s).event("status")),
                StreamEvent::Text(t) => Ok(Event::default().data(t).event("text")),
                StreamEvent::Done(r) => Ok(Event::default().data(r).event("done")),
                StreamEvent::Error(e) => Ok(Event::default().data(e).event("error")),
            };
            if async_tx.send(sse).await.is_err() {
                break;
            }
        }
    });

    Sse::new(ReceiverStream::new(async_rx))
}
