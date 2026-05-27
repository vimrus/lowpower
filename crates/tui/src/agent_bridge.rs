use std::sync::{Arc, atomic::AtomicBool, mpsc::Sender};

use anyhow::Result;
use app_core::{
    AgentBudget, AgentCompactionPolicy, AgentContextSnapshot, AgentDeltaKind,
    AgentEvent as CoreAgentEvent, AgentMessage, AgentMessageRole, AgentPlanner,
    AgentRunner as CoreAgentRunner, AgentStatus, AgentStep, AgentToolEvent, AgentToolRunner,
    AgentTurnRequest as CoreAgentTurnRequest, DeterministicAgentRunner, ProjectId, Session,
    SessionEvent,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiConfig {
    pub project_id: ProjectId,
    pub project_key: String,
    pub project_name: Option<String>,
    pub title: Option<String>,
    pub stream_delay: std::time::Duration,
}

impl TuiConfig {
    pub fn new(project_id: ProjectId, project_key: impl Into<String>) -> Self {
        Self {
            project_id,
            project_key: project_key.into(),
            project_name: None,
            title: None,
            stream_delay: std::time::Duration::from_millis(120),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiSessionContext {
    pub session: Session,
    pub session_short_id: String,
}

pub trait SessionSink {
    fn create_session(&mut self, project_id: Option<ProjectId>) -> Result<Session>;
    fn append_session_event(&mut self, event: &SessionEvent) -> Result<()>;
    fn list_session_events(&self, session_id: Uuid) -> Result<Vec<SessionEvent>>;
    fn end_session(&mut self, session_id: Uuid) -> Result<()>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEventSummary {
    pub event_type: String,
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTurnRequest {
    pub session_id: Uuid,
    pub turn_id: Uuid,
    pub project_id: ProjectId,
    pub project_key: String,
    pub user_message: String,
    pub history_tail: Vec<SessionEventSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentEvent {
    Started {
        turn_id: Uuid,
        content: String,
    },
    Stage {
        turn_id: Uuid,
        step: AgentStep,
        status: AgentStatus,
        message: String,
    },
    AssistantDelta {
        turn_id: Uuid,
        content: String,
    },
    Completed {
        turn_id: Uuid,
        content: String,
    },
    Interrupted {
        turn_id: Uuid,
        reason: String,
    },
    System {
        content: String,
    },
    Correction {
        content: String,
    },
    Compacted {
        content: String,
    },
    Plan {
        turn_id: Uuid,
        content: String,
    },
    ToolStarted {
        turn_id: Uuid,
        content: String,
    },
    ToolCompleted {
        turn_id: Uuid,
        content: String,
    },
    ToolFailed {
        turn_id: Uuid,
        content: String,
    },
}

pub trait AgentRunner {
    fn run_turn(
        &self,
        request: AgentTurnRequest,
        tx: Sender<AgentEvent>,
        cancel: Arc<AtomicBool>,
    ) -> Result<()>;
}

pub struct CoreAgentRunnerAdapter<P, T> {
    runner: std::sync::Mutex<DeterministicAgentRunner<P, T>>,
    turn_id: std::sync::Mutex<Option<Uuid>>,
}

impl<P, T> CoreAgentRunnerAdapter<P, T> {
    pub fn new(runner: DeterministicAgentRunner<P, T>) -> Self {
        Self {
            runner: std::sync::Mutex::new(runner),
            turn_id: std::sync::Mutex::new(None),
        }
    }
}

impl<P, T> AgentRunner for CoreAgentRunnerAdapter<P, T>
where
    P: AgentPlanner,
    T: AgentToolRunner,
{
    fn run_turn(
        &self,
        request: AgentTurnRequest,
        tx: Sender<AgentEvent>,
        cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        {
            let mut turn_id = self.turn_id.lock().expect("turn id mutex");
            *turn_id = Some(request.turn_id);
        }
        let core_request = CoreAgentTurnRequest {
            session_id: request.session_id,
            project_id: Some(request.project_id),
            user_message: request.user_message,
            context: AgentContextSnapshot {
                user_goal: "tui session".to_owned(),
                key_facts: Vec::new(),
                warnings: Vec::new(),
                open_questions: Vec::new(),
                session_tail: request
                    .history_tail
                    .into_iter()
                    .map(|item| AgentMessage {
                        role: match item.event_type.as_str() {
                            "message.user" => AgentMessageRole::User,
                            "message.assistant" => AgentMessageRole::Assistant,
                            "message.system" => AgentMessageRole::System,
                            _ => AgentMessageRole::Tool,
                        },
                        content: item.content.unwrap_or_default(),
                    })
                    .collect(),
            },
            budget: AgentBudget::default(),
            compaction_policy: AgentCompactionPolicy::default(),
        };
        let mut runner = self.runner.lock().expect("core runner mutex");
        runner.set_cancel_flag(Some(cancel));
        let result = CoreAgentRunner::run_turn(&mut *runner, core_request);
        let turn_id = *self.turn_id.lock().expect("turn id mutex");
        for event in result.events {
            let mapped = map_core_event(turn_id, event)?;
            let _ = tx.send(mapped);
        }
        Ok(())
    }
}

fn map_core_event(turn_id: Option<Uuid>, event: CoreAgentEvent) -> Result<AgentEvent> {
    let turn_id = turn_id.unwrap_or_else(Uuid::new_v4);
    Ok(match event {
        CoreAgentEvent::Status {
            step,
            status,
            message,
        } => AgentEvent::Stage {
            turn_id,
            step,
            status,
            message,
        },
        CoreAgentEvent::Plan { plan } => AgentEvent::Plan {
            turn_id,
            content: serde_json::to_string(&plan)?,
        },
        CoreAgentEvent::ToolStarted { call } => AgentEvent::ToolStarted {
            turn_id,
            content: serde_json::to_string(&call)?,
        },
        CoreAgentEvent::ToolCompleted { tool } => AgentEvent::ToolCompleted {
            turn_id,
            content: render_tool_event(&tool)?,
        },
        CoreAgentEvent::ToolFailed { tool } => AgentEvent::ToolFailed {
            turn_id,
            content: render_tool_event(&tool)?,
        },
        CoreAgentEvent::Delta { kind, content } => match kind {
            AgentDeltaKind::Status => AgentEvent::Stage {
                turn_id,
                step: AgentStep::Respond,
                status: AgentStatus::Respond,
                message: content,
            },
            AgentDeltaKind::Response => AgentEvent::AssistantDelta { turn_id, content },
        },
        CoreAgentEvent::Completed { response } => AgentEvent::Completed {
            turn_id,
            content: response.summary,
        },
        CoreAgentEvent::Interrupted { reason } => AgentEvent::Interrupted { turn_id, reason },
        CoreAgentEvent::Failed { reason } => AgentEvent::System { content: reason },
        CoreAgentEvent::Compaction { compaction } => AgentEvent::Compacted {
            content: serde_json::to_string(&compaction)?,
        },
        CoreAgentEvent::Correction { correction } => AgentEvent::Correction {
            content: serde_json::to_string(&correction)?,
        },
    })
}

fn render_tool_event(tool: &AgentToolEvent) -> Result<String> {
    Ok(serde_json::json!({
        "name": tool.call.name,
        "kind": format!("{:?}", tool.call.kind),
        "status": format!("{:?}", tool.status),
        "summary": tool.summary,
        "output_json": tool.output_json,
    })
    .to_string())
}

#[derive(Debug, Clone, Default)]
pub struct FakeAgentRunner {
    pub events: Vec<AgentEvent>,
}

impl AgentRunner for FakeAgentRunner {
    fn run_turn(
        &self,
        _request: AgentTurnRequest,
        tx: Sender<AgentEvent>,
        _cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        for event in &self.events {
            let _ = tx.send(event.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::Ordering, mpsc};

    #[test]
    fn core_adapter_preserves_turn_id() {
        let planner = app_core::ScriptedAgentPlanner::new(
            app_core::AgentClassification {
                kind: app_core::AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(app_core::AgentPlan {
                goal: "goal".to_owned(),
                facts: vec![],
                risks: vec![],
                candidate_tools: vec![],
            }),
            vec![Ok(app_core::AgentCritique {
                risk_level: app_core::CorrectionRisk::Low,
                issues: vec![],
            })],
            Ok(app_core::AgentCorrection {
                corrections: vec![],
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(app_core::AgentResponse {
                summary: "done".to_owned(),
                facts: vec![],
                assumptions: vec![],
                warnings: vec![],
                next_steps: vec![],
            }),
        );
        let runner = DeterministicAgentRunner::new(planner);
        let adapter = CoreAgentRunnerAdapter::new(runner);
        let (tx, rx) = mpsc::channel();
        let turn_id = Uuid::new_v4();
        adapter
            .run_turn(
                AgentTurnRequest {
                    session_id: Uuid::new_v4(),
                    turn_id,
                    project_id: ProjectId::new(),
                    project_key: "demo".to_owned(),
                    user_message: "hello".to_owned(),
                    history_tail: Vec::new(),
                },
                tx,
                Arc::new(AtomicBool::new(false)),
            )
            .expect("run turn");
        let mut saw_turn_id = false;
        for event in rx.try_iter() {
            match event {
                AgentEvent::Plan {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::Completed {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::Stage {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::AssistantDelta {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::Interrupted {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::ToolStarted {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::ToolCompleted {
                    turn_id: event_turn_id,
                    ..
                }
                | AgentEvent::ToolFailed {
                    turn_id: event_turn_id,
                    ..
                } => {
                    assert_ne!(event_turn_id, Uuid::nil());
                    assert_eq!(event_turn_id, turn_id);
                    saw_turn_id = true;
                }
                AgentEvent::Correction { .. } => {}
                AgentEvent::Compacted { .. } => {}
                AgentEvent::System { .. } => {}
                AgentEvent::Started { .. } => {}
            }
        }
        assert!(saw_turn_id);
    }

    #[test]
    fn core_correction_and_compaction_map_to_distinct_tui_events() {
        let correction = map_core_event(
            Some(Uuid::new_v4()),
            CoreAgentEvent::Correction {
                correction: app_core::AgentCorrection {
                    corrections: vec![],
                    revised_plan: None,
                    user_visible_question: None,
                },
            },
        )
        .expect("map correction");
        assert!(matches!(correction, AgentEvent::Correction { .. }));

        let compaction = map_core_event(
            Some(Uuid::new_v4()),
            CoreAgentEvent::Compaction {
                compaction: app_core::AgentCompactionResult {
                    compacted: true,
                    summary: app_core::AgentContextSummary {
                        user_goal: "goal".to_owned(),
                        key_facts: vec![],
                        warnings: vec![],
                        open_questions: vec![],
                        tail: vec![],
                    },
                    dropped_tail_messages: 0,
                },
            },
        )
        .expect("map compaction");
        assert!(matches!(compaction, AgentEvent::Compacted { .. }));
    }

    #[test]
    fn core_delta_kinds_map_to_controlled_tui_events() {
        let turn_id = Uuid::new_v4();

        let stage = map_core_event(
            Some(turn_id),
            CoreAgentEvent::Delta {
                kind: AgentDeltaKind::Status,
                content: "planning".to_owned(),
            },
        )
        .expect("map stage delta");
        match stage {
            AgentEvent::Stage {
                turn_id: mapped_turn_id,
                message,
                ..
            } => {
                assert_eq!(mapped_turn_id, turn_id);
                assert_eq!(message, "planning");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        let body = map_core_event(
            Some(turn_id),
            CoreAgentEvent::Delta {
                kind: AgentDeltaKind::Response,
                content: "safe body".to_owned(),
            },
        )
        .expect("map response delta");
        match body {
            AgentEvent::AssistantDelta {
                turn_id: mapped_turn_id,
                content,
            } => {
                assert_eq!(mapped_turn_id, turn_id);
                assert_eq!(content, "safe body");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn core_adapter_emits_interrupted_when_cancel_flag_is_set() {
        let planner = app_core::ScriptedAgentPlanner::new(
            app_core::AgentClassification {
                kind: app_core::AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(app_core::AgentPlan {
                goal: "goal".to_owned(),
                facts: vec![],
                risks: vec![],
                candidate_tools: vec![],
            }),
            vec![Ok(app_core::AgentCritique {
                risk_level: app_core::CorrectionRisk::Low,
                issues: vec![],
            })],
            Ok(app_core::AgentCorrection {
                corrections: vec![],
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(app_core::AgentResponse {
                summary: "done".to_owned(),
                facts: vec![],
                assumptions: vec![],
                warnings: vec![],
                next_steps: vec![],
            }),
        );
        let runner = DeterministicAgentRunner::new(planner);
        let adapter = CoreAgentRunnerAdapter::new(runner);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(true));
        let turn_id = Uuid::new_v4();

        adapter
            .run_turn(
                AgentTurnRequest {
                    session_id: Uuid::new_v4(),
                    turn_id,
                    project_id: ProjectId::new(),
                    project_key: "demo".to_owned(),
                    user_message: "hello".to_owned(),
                    history_tail: Vec::new(),
                },
                tx,
                Arc::clone(&cancel),
            )
            .expect("run turn");

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Interrupted { turn_id: event_turn_id, reason }
                if *event_turn_id == turn_id && reason == "turn interrupted by user"
        )));
        assert!(!cancel.load(Ordering::SeqCst) || !events.is_empty());
    }
}
