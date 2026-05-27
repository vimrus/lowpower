mod agent_bridge;
mod app;
mod event;
mod history;
mod input;
mod render;
mod sql_command;
mod sql_render;
mod terminal;

use anyhow::Result;
use app_core::{CoreResult, SessionEvent, SqlPreview};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

pub use agent_bridge::{
    AgentEvent, AgentRunner, AgentTurnRequest, CoreAgentRunnerAdapter, FakeAgentRunner,
    SessionEventSummary, SessionSink, TuiConfig, TuiSessionContext,
};
pub use app::{App, AppModel, AppState, KeyAction};
pub use event::UiEvent;
pub use history::{HistoryCell, HistoryCellKind, HistoryCellStatus, HistoryState};
pub use input::{Composer, ComposerAction};
pub use render::{LayoutSnapshot, compute_layout};
pub use sql_command::{SlashCommand, parse_slash_command};
pub use sql_render::render_sql_preview;
pub use terminal::TerminalGuard;

pub trait SessionStore {
    fn append_session_event(&mut self, event: &SessionEvent) -> CoreResult<()>;
    fn list_session_events(&self, session_id: Uuid) -> CoreResult<Vec<SessionEvent>>;
    fn end_session(&mut self, session_id: Uuid) -> CoreResult<()>;
}

pub trait SqlExecutor {
    fn preview_sql(&self, sql: &str, limit: usize) -> CoreResult<SqlPreview>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInput {
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SessionStartedPayload {
    pub project_id: Option<String>,
    pub project_key: Option<String>,
    pub session_short_id: Option<String>,
}

pub(crate) fn session_started_payload(
    project_id: Option<String>,
    project_key: Option<String>,
    session_short_id: Option<String>,
) -> SessionStartedPayload {
    SessionStartedPayload {
        project_id,
        project_key,
        session_short_id,
    }
}

pub fn build_session_started_event(
    session: Uuid,
    event_index: i64,
    project_id: Option<String>,
) -> SessionEvent {
    let payload = session_started_payload(project_id, None, None);
    SessionEvent {
        id: Uuid::new_v4(),
        session_id: session,
        event_index,
        event_type: "session.started".to_owned(),
        payload_json: serde_json::to_string(&payload).expect("serializable session payload"),
        created_at: None,
    }
}

pub fn build_session_ended_event(session: Uuid, event_index: i64) -> SessionEvent {
    SessionEvent {
        id: Uuid::new_v4(),
        session_id: session,
        event_index,
        event_type: "session.ended".to_owned(),
        payload_json: json!({}).to_string(),
        created_at: None,
    }
}

pub fn build_message_user_event(session: Uuid, event_index: i64, content: String) -> SessionEvent {
    SessionEvent {
        id: Uuid::new_v4(),
        session_id: session,
        event_index,
        event_type: "message.user".to_owned(),
        payload_json: json!({
            "role": "user",
            "content": content,
        })
        .to_string(),
        created_at: None,
    }
}

pub fn build_message_system_event(
    session: Uuid,
    event_index: i64,
    content: String,
) -> SessionEvent {
    SessionEvent {
        id: Uuid::new_v4(),
        session_id: session,
        event_index,
        event_type: "message.system".to_owned(),
        payload_json: json!({
            "role": "system",
            "content": content,
        })
        .to_string(),
        created_at: None,
    }
}

pub fn validate_model_available(model_path: &std::path::Path) -> CoreResult<()> {
    if model_path.exists() {
        Ok(())
    } else {
        Err(app_core::CoreError::InvalidInput(format!(
            "model file missing: {}",
            model_path.display()
        )))
    }
}

pub fn run_interactive_tui<S, R, X>(
    config: TuiConfig,
    session: app_core::Session,
    sink: S,
    runner: R,
    sql_executor: X,
) -> Result<()>
where
    S: SessionSink,
    R: AgentRunner + Send + Sync + 'static,
    X: SqlExecutor + Send + Sync + 'static,
{
    app::run_tui(config, session, sink, runner, sql_executor)
}
