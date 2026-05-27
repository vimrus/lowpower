//! SSE streaming bridge for import progress.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use app_core::application::{ImportFileRequest, ProjectService};
use app_core::{AnalyticsEngine, ImportProgress, ProjectId, ProjectPaths, SourceKind};
use axum::response::sse::{Event, KeepAlive, Sse};
use tokio_stream::wrappers::ReceiverStream;

use crate::state::AppState;

enum ImportStreamEvent {
    Progress(ImportProgress),
    Done(serde_json::Value),
    Error(String),
}

pub fn import_sse(
    state: std::sync::Arc<AppState>,
    project_id: ProjectId,
    table_name: String,
    source_path: PathBuf,
) -> Sse<ReceiverStream<Result<Event, std::convert::Infallible>>> {
    let (sync_tx, sync_rx) = mpsc::channel::<ImportStreamEvent>();
    let mut duckdb = state.duckdb.clone();
    let paths = ProjectPaths::new(&state.paths.root, project_id);
    let state2 = state.clone();

    tokio::task::spawn_blocking(move || {
        if let Err(error) = duckdb.initialize(&paths) {
            let _ = sync_tx.send(ImportStreamEvent::Error(error.to_string()));
            return;
        }
        let guard = &mut *state2.repo.lock().unwrap();
        let mut svc = ProjectService::new(guard, duckdb);

        let request = ImportFileRequest {
            project_id,
            table_name,
            source_path,
            source_kind: SourceKind::File,
            is_watched: false,
        };

        let result = svc.import_file(request, &mut |p| {
            let _ = sync_tx.send(ImportStreamEvent::Progress(p));
        });

        match result {
            Ok(response) => {
                let json = serde_json::json!({
                    "table_name": response.source.table_name,
                    "row_count": response.source.row_count,
                });
                let _ = sync_tx.send(ImportStreamEvent::Done(json));
            }
            Err(e) => {
                let _ = sync_tx.send(ImportStreamEvent::Error(e.to_string()));
            }
        }
    });

    let (async_tx, async_rx) =
        tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(256);

    tokio::spawn(async move {
        for event in sync_rx {
            let sse_event = match event {
                ImportStreamEvent::Progress(p) => {
                    let json = serde_json::json!({
                        "stage": p.stage, "message": p.message, "rows_processed": p.rows_processed,
                    });
                    Ok(Event::default().data(json.to_string()).event("progress"))
                }
                ImportStreamEvent::Done(json) => {
                    Ok(Event::default().data(json.to_string()).event("done"))
                }
                ImportStreamEvent::Error(e) => Ok(Event::default().data(e).event("error")),
            };
            if async_tx.send(sse_event).await.is_err() {
                break;
            }
        }
    });

    Sse::new(ReceiverStream::new(async_rx))
}
