//! SSE streaming bridge for the Ask flow.

use std::sync::mpsc;
use std::time::Duration;

use app_core::{AnalyticsEngine, LlmStreamEvent, ProjectId, ProjectPaths};
use axum::response::sse::{Event, KeepAlive, Sse};
use tokio_stream::wrappers::ReceiverStream;

use crate::state::AppState;

pub enum AskStreamEvent {
    Status(String),
    Text(String),
    Sql(String),
    Done(serde_json::Value),
    Error(String),
}

pub fn ask_sse(
    state: std::sync::Arc<AppState>,
    project_id: ProjectId,
    question: String,
) -> Sse<impl futures::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let (tx, rx) = mpsc::channel::<AskStreamEvent>();
    let mut duckdb = state.duckdb.clone();
    let paths = ProjectPaths::new(&state.paths.root, project_id);
    let state2 = state.clone();

    let Ok(llm) = state2.create_llm_client() else {
        let (tx2, rx2) = tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(1);
        let _ = tx2.try_send(Ok(Event::default()
            .data("no LLM configured")
            .event("error")));
        return Sse::new(ReceiverStream::new(rx2));
    };

    tokio::task::spawn_blocking(move || {
        if let Err(error) = duckdb.initialize(&paths) {
            let _ = tx.send(AskStreamEvent::Error(error.to_string()));
            return;
        }
        let repo_guard = &mut *state2.repo.lock().unwrap();
        let mut svc = app_core::application::AskService::with_analytics(repo_guard, llm, duckdb);

        let result =
            svc.ask_project_question_stream(project_id, question, &mut |event| match event {
                LlmStreamEvent::Status(s) => {
                    let _ = tx.send(AskStreamEvent::Status(s));
                }
                LlmStreamEvent::TextChunk(t) => {
                    let _ = tx.send(AskStreamEvent::Text(t));
                }
                LlmStreamEvent::Token(_) => {}
            });

        match result {
            Ok(ask_result) => {
                let json = serde_json::to_value(&ask_result).unwrap_or_default();
                let _ = tx.send(AskStreamEvent::Done(json));
            }
            Err(e) => {
                let _ = tx.send(AskStreamEvent::Error(e.to_string()));
            }
        }
    });

    let (async_tx, async_rx) =
        tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(256);

    tokio::spawn(async move {
        for event in rx {
            let sse_event = match event {
                AskStreamEvent::Status(s) => Ok(Event::default().data(s).event("status")),
                AskStreamEvent::Text(t) => Ok(Event::default().data(t).event("text")),
                AskStreamEvent::Sql(sql) => Ok(Event::default().data(sql).event("sql")),
                AskStreamEvent::Done(json) => {
                    Ok(Event::default().data(json.to_string()).event("done"))
                }
                AskStreamEvent::Error(e) => Ok(Event::default().data(e).event("error")),
            };
            if async_tx.send(sse_event).await.is_err() {
                break;
            }
        }
    });

    Sse::new(ReceiverStream::new(async_rx))
}
