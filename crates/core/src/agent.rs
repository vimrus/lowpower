#[path = "renderer.rs"]
mod renderer;

use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::application::ReportService;
use crate::domain::ProjectId;
use crate::ports::{AnalyticsEngine, AppRepository};
use crate::semantic_correction::CorrectionRisk;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStep {
    Observe,
    Classify,
    Plan,
    Critique,
    Correct,
    Act,
    Respond,
    Persist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    Observe,
    Classify,
    Plan,
    Critique,
    Correct,
    Act,
    Respond,
    Persist,
    WaitingUser,
    Completed,
    Failed,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentDeltaKind {
    Status,
    Response,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentToolKind {
    LoadProjectContext,
    ListAnalysisHistory,
    AskQuestion,
    ExportMarkdownDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMessage {
    pub role: AgentMessageRole,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentMessageRole {
    User,
    Assistant,
    System,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentContextSnapshot {
    pub user_goal: String,
    pub key_facts: Vec<String>,
    pub warnings: Vec<String>,
    pub open_questions: Vec<String>,
    pub session_tail: Vec<AgentMessage>,
}

impl AgentContextSnapshot {
    pub fn should_compact(&self, policy: &AgentCompactionPolicy) -> bool {
        self.session_tail.len() > policy.max_tail_messages
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentContextSummary {
    pub user_goal: String,
    pub key_facts: Vec<String>,
    pub warnings: Vec<String>,
    pub open_questions: Vec<String>,
    pub tail: Vec<AgentMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCompactionPolicy {
    pub max_tail_messages: usize,
}

impl Default for AgentCompactionPolicy {
    fn default() -> Self {
        Self {
            max_tail_messages: 6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCompactionResult {
    pub compacted: bool,
    pub summary: AgentContextSummary,
    pub dropped_tail_messages: usize,
}

pub fn compact_context(
    context: &AgentContextSnapshot,
    policy: &AgentCompactionPolicy,
) -> AgentCompactionResult {
    let compacted = context.should_compact(policy);
    let tail = if compacted {
        let keep_from = context
            .session_tail
            .len()
            .saturating_sub(policy.max_tail_messages);
        context.session_tail[keep_from..].to_vec()
    } else {
        context.session_tail.clone()
    };

    AgentCompactionResult {
        compacted,
        summary: AgentContextSummary {
            user_goal: context.user_goal.clone(),
            key_facts: context.key_facts.clone(),
            warnings: context.warnings.clone(),
            open_questions: context.open_questions.clone(),
            tail,
        },
        dropped_tail_messages: if compacted {
            context
                .session_tail
                .len()
                .saturating_sub(policy.max_tail_messages)
        } else {
            0
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBudget {
    pub step_budget: usize,
    pub tool_budget: usize,
    pub sql_budget: usize,
    pub sql_repair_budget: usize,
}

impl Default for AgentBudget {
    fn default() -> Self {
        Self {
            step_budget: 8,
            tool_budget: 4,
            sql_budget: 2,
            sql_repair_budget: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTurnRequest {
    pub session_id: Uuid,
    pub project_id: Option<ProjectId>,
    pub user_message: String,
    pub context: AgentContextSnapshot,
    pub budget: AgentBudget,
    pub compaction_policy: AgentCompactionPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentClassification {
    pub kind: AgentRequestKind,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentRequestKind {
    Analysis,
    ClarificationReply,
    ReportRequest,
    ProjectStatus,
    Unsupported,
}

impl std::str::FromStr for AgentRequestKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        for segment in value.split('|') {
            let segment = segment.trim();
            match segment {
                "analysis" | "Analysis" => return Ok(AgentRequestKind::Analysis),
                "clarification_reply" | "ClarificationReply" => {
                    return Ok(AgentRequestKind::ClarificationReply);
                }
                "report_request" | "ReportRequest" => return Ok(AgentRequestKind::ReportRequest),
                "project_status" | "ProjectStatus" => return Ok(AgentRequestKind::ProjectStatus),
                "unsupported" | "Unsupported" => return Ok(AgentRequestKind::Unsupported),
                _ => continue,
            }
        }
        Err(format!("unknown request kind: {value}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlan {
    pub goal: String,
    pub facts: Vec<String>,
    pub risks: Vec<String>,
    pub candidate_tools: Vec<AgentToolCall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCritique {
    pub risk_level: CorrectionRisk,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCorrection {
    pub corrections: Vec<String>,
    pub revised_plan: Option<AgentPlan>,
    pub user_visible_question: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentResponse {
    pub summary: String,
    pub facts: Vec<String>,
    pub assumptions: Vec<String>,
    pub warnings: Vec<String>,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToolCall {
    pub name: String,
    pub kind: AgentToolKind,
    pub args_json: String,
}

impl AgentToolCall {
    pub fn signature(&self) -> AgentToolSignature {
        AgentToolSignature {
            name: self.name.clone(),
            kind: self.kind,
            args_json: self.args_json.clone(),
        }
    }

    pub fn new(name: impl Into<String>, kind: AgentToolKind, args_json: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind,
            args_json: args_json.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToolSignature {
    pub name: String,
    pub kind: AgentToolKind,
    pub args_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentToolStatus {
    Completed,
    Failed,
    Blocked,
    WaitingUser,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToolEvent {
    pub call: AgentToolCall,
    pub status: AgentToolStatus,
    pub summary: Option<String>,
    pub output_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentEvent {
    Status {
        step: AgentStep,
        status: AgentStatus,
        message: String,
    },
    Delta {
        kind: AgentDeltaKind,
        content: String,
    },
    Plan {
        plan: AgentPlan,
    },
    Correction {
        correction: AgentCorrection,
    },
    Compaction {
        compaction: AgentCompactionResult,
    },
    ToolStarted {
        call: AgentToolCall,
    },
    ToolCompleted {
        tool: AgentToolEvent,
    },
    ToolFailed {
        tool: AgentToolEvent,
    },
    Completed {
        response: AgentResponse,
    },
    Failed {
        reason: String,
    },
    Interrupted {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTurnResult {
    pub status: AgentStatus,
    pub events: Vec<AgentEvent>,
    pub response: Option<AgentResponse>,
    pub rendered_response_text: Option<String>,
    pub compaction: Option<AgentCompactionResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPlannerError {
    JsonParse(String),
    InvalidPlan(String),
    Other(String),
}

impl AgentPlannerError {
    pub fn is_json_parse(&self) -> bool {
        matches!(self, AgentPlannerError::JsonParse(_))
    }
}

impl std::fmt::Display for AgentPlannerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentPlannerError::JsonParse(message) => {
                write!(f, "json parse error: {message}")
            }
            AgentPlannerError::InvalidPlan(message) => {
                write!(f, "invalid plan: {message}")
            }
            AgentPlannerError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for AgentPlannerError {}

pub type AgentPlannerResult<T> = Result<T, AgentPlannerError>;

pub fn guard_agent_plan(plan: AgentPlan) -> AgentPlannerResult<AgentPlan> {
    if plan.goal.trim().is_empty() {
        return Err(AgentPlannerError::InvalidPlan(
            "plan goal must not be empty".to_owned(),
        ));
    }

    for tool in &plan.candidate_tools {
        if tool.name.trim().is_empty() {
            return Err(AgentPlannerError::InvalidPlan(
                "tool name must not be empty".to_owned(),
            ));
        }
        let parsed: serde_json::Value = serde_json::from_str(&tool.args_json).map_err(|error| {
            AgentPlannerError::InvalidPlan(format!("tool args must be valid json: {error}"))
        })?;
        if !parsed.is_object() {
            return Err(AgentPlannerError::InvalidPlan(
                "tool args must be a json object".to_owned(),
            ));
        }
    }

    Ok(plan)
}

pub trait AgentPlanner {
    fn classify(&mut self, request: &AgentTurnRequest) -> AgentPlannerResult<AgentClassification>;
    fn plan(
        &mut self,
        request: &AgentTurnRequest,
        classification: &AgentClassification,
    ) -> AgentPlannerResult<AgentPlan>;
    fn critique(
        &mut self,
        request: &AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentCritique>;
    fn correct(
        &mut self,
        request: &AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
        critique: &AgentCritique,
    ) -> AgentPlannerResult<AgentCorrection>;
    fn respond(
        &mut self,
        request: &AgentTurnRequest,
        classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentResponse>;
}

pub trait AgentToolRunner: Send {
    fn run_tool(&mut self, request: &AgentTurnRequest, call: &AgentToolCall) -> AgentToolEvent;
}

impl<T: AgentToolRunner + ?Sized> AgentToolRunner for Box<T> {
    fn run_tool(&mut self, request: &AgentTurnRequest, call: &AgentToolCall) -> AgentToolEvent {
        (**self).run_tool(request, call)
    }
}

#[derive(Debug)]
pub struct RestrictedAgentToolRunner<R, A, L> {
    repository: Arc<Mutex<R>>,
    #[allow(dead_code)]
    analytics: Arc<Mutex<A>>,
    llm: L,
}

impl<R, A, L> RestrictedAgentToolRunner<R, A, L> {
    pub fn new(repository: Arc<Mutex<R>>, analytics: Arc<Mutex<A>>, llm: L) -> Self {
        Self {
            repository,
            analytics,
            llm,
        }
    }
}

impl<R, A, L> AgentToolRunner for RestrictedAgentToolRunner<R, A, L>
where
    R: AppRepository + Send + 'static,
    A: AnalyticsEngine + Send + 'static,
    L: crate::ports::SmallModelIntentClient + Send + 'static,
{
    fn run_tool(&mut self, request: &AgentTurnRequest, call: &AgentToolCall) -> AgentToolEvent {
        match call.name.as_str() {
            "load_project_context" => {
                let repo = self.repository.lock().expect("repository mutex");
                match repo.get_project(request.project_id.expect("project id is required")) {
                    Ok(Some(project)) => {
                        let history = repo
                            .list_analysis_runs(project.id)
                            .map(|runs| {
                                serde_json::json!({
                                    "project": {
                                        "id": project.id.to_string(),
                                        "key": project.key,
                                        "name": project.name,
                                    },
                                    "analysis_run_count": runs.len(),
                                })
                            })
                            .ok();
                        AgentToolEvent {
                            call: call.clone(),
                            status: AgentToolStatus::Completed,
                            summary: Some("project context loaded".to_owned()),
                            output_json: history.map(|value| value.to_string()),
                        }
                    }
                    Ok(None) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::WaitingUser,
                        summary: Some("project context unavailable".to_owned()),
                        output_json: None,
                    },
                    Err(error) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::Failed,
                        summary: Some(error.to_string()),
                        output_json: None,
                    },
                }
            }
            "list_analysis_history" => {
                let mut repo = self.repository.lock().expect("repository mutex");
                match request.project_id {
                    Some(project_id) => {
                        let service = ReportService::new(&mut *repo);
                        match service.list_analysis_history(project_id) {
                            Ok(runs) => AgentToolEvent {
                                call: call.clone(),
                                status: AgentToolStatus::Completed,
                                summary: Some(format!("loaded {} analysis runs", runs.len())),
                                output_json: Some(
                                    serde_json::to_string(&runs).expect("serializable runs"),
                                ),
                            },
                            Err(error) => AgentToolEvent {
                                call: call.clone(),
                                status: AgentToolStatus::Failed,
                                summary: Some(error.to_string()),
                                output_json: None,
                            },
                        }
                    }
                    None => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::WaitingUser,
                        summary: Some("project id is required".to_owned()),
                        output_json: None,
                    },
                }
            }
            "ask_question" => {
                let project_id = match request.project_id {
                    Some(id) => id,
                    None => {
                        return AgentToolEvent {
                            call: call.clone(),
                            status: AgentToolStatus::WaitingUser,
                            summary: Some("project id is required".to_owned()),
                            output_json: None,
                        };
                    }
                };
                let question = call
                    .args_json
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(&call.args_json)
                    .to_owned();

                // Build schema context from repository
                let schema_context = {
                    let repo = self.repository.lock().expect("repository mutex");
                    match repo.list_table_profiles(project_id) {
                        Ok(catalog) if !catalog.is_empty() => {
                            let relationships =
                                repo.list_relationships(project_id).unwrap_or_default();
                            crate::schema_retrieval::render_catalog_text(&catalog, &relationships)
                        }
                        _ => String::new(),
                    }
                };

                let prompt = crate::ports::LlmSummarizeRequest {
                    question,
                    context: schema_context,
                };
                let mut events = |_event: crate::ports::LlmStreamEvent| {};
                match self.llm.summarize(prompt, &mut events) {
                    Ok(summary) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::Completed,
                        summary: Some(summary.answer_text),
                        output_json: Some(summary.conclusion_json),
                    },
                    Err(error) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::Failed,
                        summary: Some(error.to_string()),
                        output_json: None,
                    },
                }
            }
            "export_markdown_draft" => {
                let project_id = match request.project_id {
                    Some(project_id) => project_id,
                    None => {
                        return AgentToolEvent {
                            call: call.clone(),
                            status: AgentToolStatus::WaitingUser,
                            summary: Some("project id is required".to_owned()),
                            output_json: None,
                        };
                    }
                };
                let project = {
                    let repo = self.repository.lock().expect("repository mutex");
                    match repo.get_project(project_id) {
                        Ok(Some(project)) => project,
                        Ok(None) => {
                            return AgentToolEvent {
                                call: call.clone(),
                                status: AgentToolStatus::WaitingUser,
                                summary: Some("project not found".to_owned()),
                                output_json: None,
                            };
                        }
                        Err(error) => {
                            return AgentToolEvent {
                                call: call.clone(),
                                status: AgentToolStatus::Failed,
                                summary: Some(error.to_string()),
                                output_json: None,
                            };
                        }
                    }
                };
                let mut repository = self.repository.lock().expect("repository mutex");
                let service = ReportService::new(&mut *repository);
                match service.export_markdown(&project) {
                    Ok(markdown) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::Completed,
                        summary: Some("markdown draft exported".to_owned()),
                        output_json: Some(serde_json::json!({"markdown": markdown}).to_string()),
                    },
                    Err(error) => AgentToolEvent {
                        call: call.clone(),
                        status: AgentToolStatus::Failed,
                        summary: Some(error.to_string()),
                        output_json: None,
                    },
                }
            }
            _ => AgentToolEvent {
                call: call.clone(),
                status: AgentToolStatus::Failed,
                summary: Some("tool not allowed".to_owned()),
                output_json: None,
            },
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopAgentToolRunner;

impl AgentToolRunner for NoopAgentToolRunner {
    fn run_tool(&mut self, _request: &AgentTurnRequest, call: &AgentToolCall) -> AgentToolEvent {
        AgentToolEvent {
            call: call.clone(),
            status: AgentToolStatus::Failed,
            summary: Some("no tool runner configured".to_owned()),
            output_json: None,
        }
    }
}

pub trait AgentRunner {
    fn run_turn(&mut self, request: AgentTurnRequest) -> AgentTurnResult;
}

#[derive(Debug, Clone)]
pub struct AgentRunnerConfig {
    pub budget: AgentBudget,
    pub compaction_policy: AgentCompactionPolicy,
}

impl Default for AgentRunnerConfig {
    fn default() -> Self {
        Self {
            budget: AgentBudget::default(),
            compaction_policy: AgentCompactionPolicy::default(),
        }
    }
}

#[derive(Debug)]
pub struct DeterministicAgentRunner<P, T = NoopAgentToolRunner> {
    planner: P,
    tool_runner: T,
    config: AgentRunnerConfig,
    cancel_flag: Option<Arc<AtomicBool>>,
}

impl<P> DeterministicAgentRunner<P> {
    pub fn new(planner: P) -> Self {
        Self {
            planner,
            tool_runner: NoopAgentToolRunner,
            config: AgentRunnerConfig::default(),
            cancel_flag: None,
        }
    }
}

impl<P, T> DeterministicAgentRunner<P, T> {
    pub fn with_tools(planner: P, tool_runner: T) -> Self {
        Self {
            planner,
            tool_runner,
            config: AgentRunnerConfig::default(),
            cancel_flag: None,
        }
    }

    pub fn into_parts(self) -> (P, T) {
        (self.planner, self.tool_runner)
    }

    pub fn into_inner(self) -> P {
        self.planner
    }

    pub fn set_cancel_flag(&mut self, cancel_flag: Option<Arc<AtomicBool>>) {
        self.cancel_flag = cancel_flag;
    }

    fn retry_json<TValue, F>(
        runtime: &mut AgentRuntimeState,
        events: &mut Vec<AgentEvent>,
        step: AgentStep,
        mut op: F,
    ) -> Result<TValue, AgentTurnResult>
    where
        F: FnMut() -> AgentPlannerResult<TValue>,
    {
        let mut last_error = None;
        for _ in 0..2 {
            match op() {
                Ok(value) => {
                    runtime.consecutive_json_failures = 0;
                    return Ok(value);
                }
                Err(error) if error.is_json_parse() => {
                    runtime.consecutive_json_failures += 1;
                    last_error = Some(error.to_string());
                    if runtime.consecutive_json_failures >= 2 {
                        return Err(Self::finish_failed(
                            events,
                            format!(
                                "{step:?} json parse failed twice: {}",
                                last_error.clone().unwrap_or_default()
                            ),
                            None,
                        ));
                    }
                }
                Err(error) => {
                    return Err(Self::finish_failed(events, error.to_string(), None));
                }
            }
        }

        Err(Self::finish_failed(
            events,
            last_error.unwrap_or_else(|| "json parse failed".to_owned()),
            None,
        ))
    }

    fn enter_step(
        step_budget: usize,
        runtime: &mut AgentRuntimeState,
        events: &mut Vec<AgentEvent>,
        step: AgentStep,
        status: AgentStatus,
    ) -> Result<(), AgentTurnResult> {
        runtime.steps_taken += 1;
        if runtime.steps_taken > step_budget {
            return Err(Self::finish_failed(
                events,
                format!(
                    "step budget exceeded: {} > {}",
                    runtime.steps_taken, step_budget
                ),
                None,
            ));
        }

        events.push(AgentEvent::Status {
            step,
            status,
            message: format!("{status:?}"),
        });
        Ok(())
    }

    fn finish_failed(
        events: &mut Vec<AgentEvent>,
        reason: String,
        compaction: Option<AgentCompactionResult>,
    ) -> AgentTurnResult {
        events.push(AgentEvent::Failed {
            reason: reason.clone(),
        });
        AgentTurnResult {
            status: AgentStatus::Failed,
            events: std::mem::take(events),
            response: None,
            rendered_response_text: None,
            compaction,
        }
    }

    fn finish_interrupted(
        events: &mut Vec<AgentEvent>,
        reason: &str,
        compaction: Option<AgentCompactionResult>,
    ) -> AgentTurnResult {
        events.push(AgentEvent::Interrupted {
            reason: reason.to_owned(),
        });
        AgentTurnResult {
            status: AgentStatus::Interrupted,
            events: std::mem::take(events),
            response: None,
            rendered_response_text: None,
            compaction,
        }
    }

    fn finish_waiting_user(
        events: &mut Vec<AgentEvent>,
        reason: &str,
        compaction: Option<AgentCompactionResult>,
    ) -> AgentTurnResult {
        events.push(AgentEvent::Status {
            step: AgentStep::Critique,
            status: AgentStatus::WaitingUser,
            message: reason.to_owned(),
        });
        events.push(AgentEvent::Interrupted {
            reason: reason.to_owned(),
        });
        AgentTurnResult {
            status: AgentStatus::WaitingUser,
            events: std::mem::take(events),
            response: None,
            rendered_response_text: None,
            compaction,
        }
    }

    fn plan_requires_sql(plan: &AgentPlan) -> bool {
        plan.candidate_tools.iter().any(Self::tool_uses_sql)
    }

    fn tool_uses_sql(tool: &AgentToolCall) -> bool {
        matches!(tool.kind, AgentToolKind::AskQuestion)
    }

    fn consume_sql_budget(
        request: &AgentTurnRequest,
        runtime: &mut AgentRuntimeState,
        events: &mut Vec<AgentEvent>,
        tool: &AgentToolCall,
        compaction: Option<AgentCompactionResult>,
    ) -> Result<(), AgentTurnResult> {
        if !Self::tool_uses_sql(tool) {
            return Ok(());
        }

        if runtime.sql_executions >= request.budget.sql_budget {
            events.push(AgentEvent::ToolFailed {
                tool: AgentToolEvent {
                    call: tool.clone(),
                    status: AgentToolStatus::Blocked,
                    summary: Some(format!(
                        "sql execution budget exceeded: {} >= {}",
                        runtime.sql_executions, request.budget.sql_budget
                    )),
                    output_json: None,
                },
            });
            return Err(Self::finish_failed(
                events,
                format!(
                    "sql execution budget exceeded: {} >= {}",
                    runtime.sql_executions, request.budget.sql_budget
                ),
                compaction,
            ));
        }

        runtime.sql_executions += 1;
        Ok(())
    }

    fn consume_sql_repair_budget(
        request: &AgentTurnRequest,
        runtime: &mut AgentRuntimeState,
        events: &mut Vec<AgentEvent>,
        plan: &AgentPlan,
        compaction: Option<AgentCompactionResult>,
    ) -> Result<(), AgentTurnResult> {
        if !Self::plan_requires_sql(plan) {
            return Ok(());
        }

        if runtime.sql_repairs >= request.budget.sql_repair_budget {
            return Err(Self::finish_failed(
                events,
                format!(
                    "sql repair budget exceeded: {} >= {}",
                    runtime.sql_repairs, request.budget.sql_repair_budget
                ),
                compaction,
            ));
        }

        runtime.sql_repairs += 1;
        Ok(())
    }

    fn check_cancel(
        &self,
        events: &mut Vec<AgentEvent>,
        compaction: &Option<AgentCompactionResult>,
    ) -> Result<(), AgentTurnResult> {
        if self
            .cancel_flag
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
        {
            return Err(Self::finish_interrupted(
                events,
                "turn interrupted by user",
                compaction.clone(),
            ));
        }
        Ok(())
    }
}

impl<P> DeterministicAgentRunner<P, NoopAgentToolRunner> {
    pub fn with_config(planner: P, config: AgentRunnerConfig) -> Self {
        Self {
            planner,
            tool_runner: NoopAgentToolRunner,
            config,
            cancel_flag: None,
        }
    }
}

impl<P, T> AgentRunner for DeterministicAgentRunner<P, T>
where
    P: AgentPlanner,
    T: AgentToolRunner,
{
    fn run_turn(&mut self, mut request: AgentTurnRequest) -> AgentTurnResult {
        request.budget = self.config.budget.clone();
        request.compaction_policy = self.config.compaction_policy.clone();

        let mut events = Vec::new();
        let mut runtime = AgentRuntimeState::default();
        let mut compaction = None;
        let mut context = request.context.clone();

        if context.should_compact(&request.compaction_policy) {
            let compacted = compact_context(&context, &request.compaction_policy);
            context.session_tail = compacted.summary.tail.clone();
            compaction = Some(compacted.clone());
            events.push(AgentEvent::Compaction {
                compaction: compacted,
            });
        }

        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Observe,
            AgentStatus::Observe,
        ) {
            return result;
        }

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Classify,
            AgentStatus::Classify,
        ) {
            self.cancel_flag = None;
            return result;
        }
        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }
        let classification =
            match Self::retry_json(&mut runtime, &mut events, AgentStep::Classify, || {
                self.planner.classify(&request)
            }) {
                Ok(value) => value,
                Err(result) => {
                    self.cancel_flag = None;
                    return result;
                }
            };

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Plan,
            AgentStatus::Plan,
        ) {
            self.cancel_flag = None;
            return result;
        }
        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }
        let mut plan = match Self::retry_json(&mut runtime, &mut events, AgentStep::Plan, || {
            self.planner.plan(&request, &classification)
        }) {
            Ok(value) => value,
            Err(result) => {
                self.cancel_flag = None;
                return result;
            }
        };
        events.push(AgentEvent::Plan { plan: plan.clone() });

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Critique,
            AgentStatus::Critique,
        ) {
            self.cancel_flag = None;
            return result;
        }
        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }
        let mut critique =
            match Self::retry_json(&mut runtime, &mut events, AgentStep::Critique, || {
                self.planner.critique(&request, &classification, &plan)
            }) {
                Ok(value) => value,
                Err(result) => {
                    self.cancel_flag = None;
                    return result;
                }
            };

        if critique.risk_level == CorrectionRisk::High {
            runtime.consecutive_high_risk_critiques += 1;
            if runtime.consecutive_high_risk_critiques >= 2 {
                self.cancel_flag = None;
                return Self::finish_waiting_user(
                    &mut events,
                    "high risk critique repeated twice",
                    compaction,
                );
            }

            if let Err(result) = Self::consume_sql_repair_budget(
                &request,
                &mut runtime,
                &mut events,
                &plan,
                compaction.clone(),
            ) {
                self.cancel_flag = None;
                return result;
            }

            if let Err(result) = Self::enter_step(
                self.config.budget.step_budget,
                &mut runtime,
                &mut events,
                AgentStep::Correct,
                AgentStatus::Correct,
            ) {
                self.cancel_flag = None;
                return result;
            }
            if let Err(result) = self.check_cancel(&mut events, &compaction) {
                self.cancel_flag = None;
                return result;
            }
            let correction =
                match Self::retry_json(&mut runtime, &mut events, AgentStep::Correct, || {
                    self.planner
                        .correct(&request, &classification, &plan, &critique)
                }) {
                    Ok(value) => value,
                    Err(result) => {
                        self.cancel_flag = None;
                        return result;
                    }
                };
            events.push(AgentEvent::Correction {
                correction: correction.clone(),
            });

            if let Some(revised_plan) = correction.revised_plan {
                plan = revised_plan;
            }
            if let Some(question) = correction.user_visible_question {
                events.push(AgentEvent::Interrupted { reason: question });
                self.cancel_flag = None;
                return Self::finish_waiting_user(
                    &mut events,
                    "correction requires user input",
                    compaction,
                );
            }

            if let Err(result) = Self::enter_step(
                self.config.budget.step_budget,
                &mut runtime,
                &mut events,
                AgentStep::Critique,
                AgentStatus::Critique,
            ) {
                self.cancel_flag = None;
                return result;
            }
            if let Err(result) = self.check_cancel(&mut events, &compaction) {
                self.cancel_flag = None;
                return result;
            }
            critique =
                match Self::retry_json(&mut runtime, &mut events, AgentStep::Critique, || {
                    self.planner.critique(&request, &classification, &plan)
                }) {
                    Ok(value) => value,
                    Err(result) => {
                        self.cancel_flag = None;
                        return result;
                    }
                };

            if critique.risk_level == CorrectionRisk::High {
                runtime.consecutive_high_risk_critiques += 1;
                self.cancel_flag = None;
                return Self::finish_waiting_user(
                    &mut events,
                    "high risk critique repeated twice",
                    compaction,
                );
            }
        } else {
            runtime.consecutive_high_risk_critiques = 0;
        }

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Act,
            AgentStatus::Act,
        ) {
            self.cancel_flag = None;
            return result;
        }
        for tool in &plan.candidate_tools {
            if let Err(result) = self.check_cancel(&mut events, &compaction) {
                self.cancel_flag = None;
                return result;
            }
            if runtime.tool_calls >= request.budget.tool_budget {
                self.cancel_flag = None;
                return Self::finish_failed(
                    &mut events,
                    "tool budget exceeded".to_owned(),
                    compaction,
                );
            }

            if let Err(result) = Self::consume_sql_budget(
                &request,
                &mut runtime,
                &mut events,
                tool,
                compaction.clone(),
            ) {
                self.cancel_flag = None;
                return result;
            }

            let signature = tool.signature();
            if runtime
                .last_tool_signature
                .as_ref()
                .is_some_and(|previous| previous == &signature)
            {
                events.push(AgentEvent::ToolFailed {
                    tool: AgentToolEvent {
                        call: tool.clone(),
                        status: AgentToolStatus::Blocked,
                        summary: Some("repeated tool call blocked".to_owned()),
                        output_json: None,
                    },
                });
                self.cancel_flag = None;
                return Self::finish_interrupted(
                    &mut events,
                    "same tool with same args repeated consecutively",
                    compaction,
                );
            }

            runtime.tool_calls += 1;
            runtime.last_tool_signature = Some(signature);
            events.push(AgentEvent::ToolStarted { call: tool.clone() });
            let tool_result = self.tool_runner.run_tool(&request, tool);
            match tool_result.status {
                AgentToolStatus::Completed => {
                    events.push(AgentEvent::ToolCompleted {
                        tool: tool_result.clone(),
                    });
                    if let Err(result) = self.check_cancel(&mut events, &compaction) {
                        self.cancel_flag = None;
                        return result;
                    }
                }
                AgentToolStatus::Failed | AgentToolStatus::Blocked => {
                    events.push(AgentEvent::ToolFailed {
                        tool: tool_result.clone(),
                    });
                    if matches!(tool_result.status, AgentToolStatus::Blocked) {
                        self.cancel_flag = None;
                        return Self::finish_interrupted(
                            &mut events,
                            tool_result
                                .summary
                                .as_deref()
                                .unwrap_or("tool execution blocked"),
                            compaction,
                        );
                    }
                    self.cancel_flag = None;
                    return Self::finish_failed(
                        &mut events,
                        tool_result
                            .summary
                            .clone()
                            .unwrap_or_else(|| "tool execution failed".to_owned()),
                        compaction,
                    );
                }
                AgentToolStatus::WaitingUser => {
                    events.push(AgentEvent::ToolFailed {
                        tool: tool_result.clone(),
                    });
                    self.cancel_flag = None;
                    return Self::finish_waiting_user(
                        &mut events,
                        tool_result.summary.as_deref().unwrap_or("waiting user"),
                        compaction,
                    );
                }
            }
        }

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Respond,
            AgentStatus::Respond,
        ) {
            self.cancel_flag = None;
            return result;
        }
        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }
        let response = match Self::retry_json(&mut runtime, &mut events, AgentStep::Respond, || {
            self.planner.respond(&request, &classification, &plan)
        }) {
            Ok(value) => value,
            Err(result) => {
                self.cancel_flag = None;
                return result;
            }
        };

        let rendered_response_text = renderer::render_agent_response(&response);
        events.push(AgentEvent::Delta {
            kind: AgentDeltaKind::Response,
            content: rendered_response_text.clone(),
        });
        events.push(AgentEvent::Completed {
            response: response.clone(),
        });

        if let Err(result) = Self::enter_step(
            self.config.budget.step_budget,
            &mut runtime,
            &mut events,
            AgentStep::Persist,
            AgentStatus::Persist,
        ) {
            self.cancel_flag = None;
            return result;
        }
        if let Err(result) = self.check_cancel(&mut events, &compaction) {
            self.cancel_flag = None;
            return result;
        }
        events.push(AgentEvent::Status {
            step: AgentStep::Persist,
            status: AgentStatus::Completed,
            message: "turn persisted".to_owned(),
        });

        self.cancel_flag = None;
        AgentTurnResult {
            status: AgentStatus::Completed,
            events,
            response: Some(response),
            rendered_response_text: Some(rendered_response_text),
            compaction,
        }
    }
}

#[derive(Debug, Default)]
struct AgentRuntimeState {
    steps_taken: usize,
    tool_calls: usize,
    sql_executions: usize,
    sql_repairs: usize,
    consecutive_json_failures: usize,
    consecutive_high_risk_critiques: usize,
    last_tool_signature: Option<AgentToolSignature>,
}

#[derive(Debug, Clone)]
pub struct ScriptedAgentPlanner {
    classification: AgentClassification,
    plan: AgentPlannerResult<AgentPlan>,
    critiques: VecDeque<AgentPlannerResult<AgentCritique>>,
    correction: AgentPlannerResult<AgentCorrection>,
    response: AgentPlannerResult<AgentResponse>,
}

impl ScriptedAgentPlanner {
    pub fn new(
        classification: AgentClassification,
        plan: AgentPlannerResult<AgentPlan>,
        critiques: Vec<AgentPlannerResult<AgentCritique>>,
        correction: AgentPlannerResult<AgentCorrection>,
        response: AgentPlannerResult<AgentResponse>,
    ) -> Self {
        Self {
            classification,
            plan,
            critiques: critiques.into(),
            correction,
            response,
        }
    }
}

impl AgentPlanner for ScriptedAgentPlanner {
    fn classify(&mut self, _request: &AgentTurnRequest) -> AgentPlannerResult<AgentClassification> {
        Ok(self.classification.clone())
    }

    fn plan(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
    ) -> AgentPlannerResult<AgentPlan> {
        self.plan.clone()
    }

    fn critique(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
        _plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentCritique> {
        self.critiques.pop_front().unwrap_or_else(|| {
            Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })
        })
    }

    fn correct(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
        _plan: &AgentPlan,
        _critique: &AgentCritique,
    ) -> AgentPlannerResult<AgentCorrection> {
        self.correction.clone()
    }

    fn respond(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
        _plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentResponse> {
        self.response.clone()
    }
}

#[derive(Debug, Default, Clone)]
pub struct SimpleAgentPlanner;

impl AgentPlanner for SimpleAgentPlanner {
    fn classify(&mut self, request: &AgentTurnRequest) -> AgentPlannerResult<AgentClassification> {
        let lower = request.user_message.to_lowercase();
        let kind = if lower.contains("报告") || lower.contains("导出") {
            AgentRequestKind::ReportRequest
        } else if lower.contains("状态") {
            AgentRequestKind::ProjectStatus
        } else {
            AgentRequestKind::Analysis
        };
        Ok(AgentClassification {
            kind,
            notes: vec!["rule-based classification".to_owned()],
        })
    }

    fn plan(
        &mut self,
        request: &AgentTurnRequest,
        classification: &AgentClassification,
    ) -> AgentPlannerResult<AgentPlan> {
        let mut candidate_tools = vec![AgentToolCall::new(
            "load_project_context",
            AgentToolKind::LoadProjectContext,
            serde_json::json!({"project_id": request.project_id.map(|id| id.to_string())})
                .to_string(),
        )];
        candidate_tools.push(AgentToolCall::new(
            "list_analysis_history",
            AgentToolKind::ListAnalysisHistory,
            serde_json::json!({}).to_string(),
        ));
        if matches!(classification.kind, AgentRequestKind::ReportRequest) {
            candidate_tools.push(AgentToolCall::new(
                "export_markdown_draft",
                AgentToolKind::ExportMarkdownDraft,
                serde_json::json!({}).to_string(),
            ));
        }

        Ok(guard_agent_plan(AgentPlan {
            goal: format!("handle {}", request.user_message),
            facts: vec!["rule-based plan".to_owned()],
            risks: vec!["may need user confirmation for missing context".to_owned()],
            candidate_tools,
        })?)
    }

    fn critique(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentCritique> {
        let risk_level = if plan.candidate_tools.is_empty() {
            CorrectionRisk::High
        } else {
            CorrectionRisk::Low
        };
        Ok(AgentCritique {
            risk_level,
            issues: if matches!(risk_level, CorrectionRisk::High) {
                vec!["no tool plan".to_owned()]
            } else {
                Vec::new()
            },
        })
    }

    fn correct(
        &mut self,
        _request: &AgentTurnRequest,
        _classification: &AgentClassification,
        plan: &AgentPlan,
        critique: &AgentCritique,
    ) -> AgentPlannerResult<AgentCorrection> {
        Ok(AgentCorrection {
            corrections: critique.issues.clone(),
            revised_plan: Some(plan.clone()),
            user_visible_question: None,
        })
    }

    fn respond(
        &mut self,
        request: &AgentTurnRequest,
        _classification: &AgentClassification,
        plan: &AgentPlan,
    ) -> AgentPlannerResult<AgentResponse> {
        Ok(AgentResponse {
            summary: format!("已完成对 `{}` 的结构化分析草案。", request.user_message),
            facts: plan.facts.clone(),
            assumptions: vec!["deterministic planner used".to_owned()],
            warnings: plan.risks.clone(),
            next_steps: vec!["review tool outputs".to_owned()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::renderer;
    use super::*;

    #[derive(Debug, Default)]
    struct TestToolRunner;

    impl AgentToolRunner for TestToolRunner {
        fn run_tool(
            &mut self,
            _request: &AgentTurnRequest,
            call: &AgentToolCall,
        ) -> AgentToolEvent {
            AgentToolEvent {
                call: call.clone(),
                status: AgentToolStatus::Completed,
                summary: Some("tool ok".to_owned()),
                output_json: Some("{}".to_owned()),
            }
        }
    }

    fn make_request() -> AgentTurnRequest {
        AgentTurnRequest {
            session_id: Uuid::nil(),
            project_id: None,
            user_message: "show me a trend".to_owned(),
            context: AgentContextSnapshot {
                user_goal: "find weekly active users".to_owned(),
                key_facts: vec!["table users exists".to_owned()],
                warnings: vec!["many-to-many relationship may widen counts".to_owned()],
                open_questions: vec!["which table holds events?".to_owned()],
                session_tail: vec![
                    AgentMessage {
                        role: AgentMessageRole::User,
                        content: "hello".to_owned(),
                    },
                    AgentMessage {
                        role: AgentMessageRole::Assistant,
                        content: "ack".to_owned(),
                    },
                ],
            },
            budget: AgentBudget::default(),
            compaction_policy: AgentCompactionPolicy::default(),
        }
    }

    fn base_planner() -> ScriptedAgentPlanner {
        ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec!["analysis".to_owned()],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec!["fact".to_owned()],
                risks: vec![],
                candidate_tools: Vec::new(),
            }),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })],
            Ok(AgentCorrection {
                corrections: Vec::new(),
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: vec!["fact".to_owned()],
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        )
    }

    #[test]
    fn step_budget_is_enforced() {
        let planner = base_planner();
        let config = AgentRunnerConfig {
            budget: AgentBudget {
                step_budget: 4,
                ..AgentBudget::default()
            },
            compaction_policy: AgentCompactionPolicy::default(),
        };
        let mut runner = DeterministicAgentRunner::with_config(planner, config);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::Failed);
        assert!(matches!(
            result.events.last(),
            Some(AgentEvent::Failed { reason }) if reason.contains("step budget exceeded")
        ));
    }

    #[test]
    fn repeated_tool_call_is_blocked() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec![],
                risks: vec![],
                candidate_tools: vec![
                    AgentToolCall {
                        name: "load_project_context".to_owned(),
                        kind: AgentToolKind::LoadProjectContext,
                        args_json: serde_json::json!({"project_id":"demo"}).to_string(),
                    },
                    AgentToolCall {
                        name: "load_project_context".to_owned(),
                        kind: AgentToolKind::LoadProjectContext,
                        args_json: serde_json::json!({"project_id":"demo"}).to_string(),
                    },
                ],
            }),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })],
            Ok(AgentCorrection {
                corrections: Vec::new(),
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: Vec::new(),
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        );
        let mut runner = DeterministicAgentRunner::with_tools(planner, TestToolRunner);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::Interrupted);
        assert!(matches!(
            result.events.iter().find(|event| matches!(event, AgentEvent::ToolFailed { tool } if tool.status == AgentToolStatus::Blocked)),
            Some(AgentEvent::ToolFailed { .. })
        ));
    }

    #[test]
    #[ignore = "SQL budget test will be re-enabled with unified AskQuestion tool"]
    fn sql_budget_blocks_third_template_analysis() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec![],
                risks: vec![],
                candidate_tools: vec![AgentToolCall::new(
                    "list_analysis_history",
                    AgentToolKind::ListAnalysisHistory,
                    serde_json::json!({}).to_string(),
                )],
            }),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })],
            Ok(AgentCorrection {
                corrections: Vec::new(),
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: Vec::new(),
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        );
        let mut runner = DeterministicAgentRunner::with_tools(planner, TestToolRunner);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::Failed);
        assert_eq!(
            result
                .events
                .iter()
                .filter(|event| matches!(event, AgentEvent::ToolStarted { .. }))
                .count(),
            2
        );
        assert!(matches!(
            result.events.iter().find(|event| matches!(event, AgentEvent::ToolFailed { tool } if tool.summary.as_deref().is_some_and(|summary| summary.contains("sql execution budget exceeded")))),
            Some(AgentEvent::ToolFailed { .. })
        ));
        assert!(matches!(
            result.events.last(),
            Some(AgentEvent::Failed { reason }) if reason.contains("sql execution budget exceeded")
        ));
    }

    #[test]
    fn high_risk_twice_enters_waiting_user() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec![],
                risks: vec!["missing dimension".to_owned()],
                candidate_tools: Vec::new(),
            }),
            vec![
                Ok(AgentCritique {
                    risk_level: CorrectionRisk::High,
                    issues: vec!["dangerous assumption".to_owned()],
                }),
                Ok(AgentCritique {
                    risk_level: CorrectionRisk::High,
                    issues: vec!["still dangerous".to_owned()],
                }),
            ],
            Ok(AgentCorrection {
                corrections: vec!["add clarification".to_owned()],
                revised_plan: Some(AgentPlan {
                    goal: "analyze".to_owned(),
                    facts: vec!["revised".to_owned()],
                    risks: vec!["missing dimension".to_owned()],
                    candidate_tools: Vec::new(),
                }),
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: Vec::new(),
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        );
        let mut runner = DeterministicAgentRunner::new(planner);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::WaitingUser);
        assert!(matches!(
            result.events.last(),
            Some(AgentEvent::Interrupted { reason }) if reason.contains("high risk critique repeated twice")
        ));
    }

    #[test]
    #[ignore = "SQL budget test will be re-enabled with unified AskQuestion tool"]
    fn sql_repair_budget_blocks_correction_for_sql_plan() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec![],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec![],
                risks: vec!["missing dimension".to_owned()],
                candidate_tools: vec![AgentToolCall::new(
                    "list_analysis_history",
                    AgentToolKind::ListAnalysisHistory,
                    serde_json::json!({}).to_string(),
                )],
            }),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::High,
                issues: vec!["dangerous assumption".to_owned()],
            })],
            Ok(AgentCorrection {
                corrections: vec!["add clarification".to_owned()],
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: Vec::new(),
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        );
        let config = AgentRunnerConfig {
            budget: AgentBudget {
                sql_repair_budget: 0,
                ..AgentBudget::default()
            },
            compaction_policy: AgentCompactionPolicy::default(),
        };
        let mut runner = DeterministicAgentRunner::with_config(planner, config);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::Failed);
        assert!(matches!(
            result.events.last(),
            Some(AgentEvent::Failed { reason }) if reason.contains("sql repair budget exceeded")
        ));
        assert!(
            result
                .events
                .iter()
                .all(|event| !matches!(event, AgentEvent::Correction { .. }))
        );
    }

    #[test]
    fn json_parse_failure_twice_terminates_turn() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec![],
            },
            Err(AgentPlannerError::JsonParse("bad plan json".to_owned())),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })],
            Ok(AgentCorrection {
                corrections: Vec::new(),
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "done".to_owned(),
                facts: Vec::new(),
                assumptions: Vec::new(),
                warnings: Vec::new(),
                next_steps: Vec::new(),
            }),
        );
        let mut runner = DeterministicAgentRunner::new(planner);
        let result = runner.run_turn(make_request());

        assert_eq!(result.status, AgentStatus::Failed);
        assert!(matches!(
            result.events.last(),
            Some(AgentEvent::Failed { reason }) if reason.contains("json parse failed twice")
        ));
    }

    #[test]
    fn completed_turn_uses_renderer_output_for_delta_and_result() {
        let planner = ScriptedAgentPlanner::new(
            AgentClassification {
                kind: AgentRequestKind::Analysis,
                notes: vec!["analysis".to_owned()],
            },
            Ok(AgentPlan {
                goal: "analyze".to_owned(),
                facts: vec!["fact".to_owned()],
                risks: vec!["risk".to_owned()],
                candidate_tools: Vec::new(),
            }),
            vec![Ok(AgentCritique {
                risk_level: CorrectionRisk::Low,
                issues: Vec::new(),
            })],
            Ok(AgentCorrection {
                corrections: Vec::new(),
                revised_plan: None,
                user_visible_question: None,
            }),
            Ok(AgentResponse {
                summary: "summary text".to_owned(),
                facts: vec!["fact-a".to_owned()],
                assumptions: vec!["assumption-a".to_owned()],
                warnings: vec!["warning-a".to_owned()],
                next_steps: vec!["step-a".to_owned()],
            }),
        );
        let mut runner = DeterministicAgentRunner::new(planner);
        let result = runner.run_turn(make_request());

        let expected = renderer::render_structured_answer(&renderer::StructuredAnswer {
            summary: "summary text".to_owned(),
            facts: vec!["fact-a".to_owned()],
            assumptions: vec!["assumption-a".to_owned()],
            warnings: vec!["warning-a".to_owned()],
            next_steps: vec!["step-a".to_owned()],
        });

        assert_eq!(result.status, AgentStatus::Completed);
        assert_eq!(
            result.rendered_response_text.as_deref(),
            Some(expected.as_str())
        );
        assert!(matches!(
            result.events.iter().find(|event| matches!(event, AgentEvent::Delta { kind: AgentDeltaKind::Response, content } if content == &expected)),
            Some(AgentEvent::Delta { .. })
        ));
        assert!(matches!(
            result.events.iter().find(|event| matches!(event, AgentEvent::Completed { response } if response.summary == "summary text")),
            Some(AgentEvent::Completed { .. })
        ));
    }

    #[test]
    fn context_compaction_preserves_key_fields() {
        let context = AgentContextSnapshot {
            user_goal: "find weekly active users".to_owned(),
            key_facts: vec!["users table has created_at".to_owned()],
            warnings: vec!["join is many-to-many".to_owned()],
            open_questions: vec!["which metric is authoritative?".to_owned()],
            session_tail: vec![
                AgentMessage {
                    role: AgentMessageRole::User,
                    content: "msg1".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::Assistant,
                    content: "msg2".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::User,
                    content: "msg3".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::Assistant,
                    content: "msg4".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::User,
                    content: "msg5".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::Assistant,
                    content: "msg6".to_owned(),
                },
                AgentMessage {
                    role: AgentMessageRole::User,
                    content: "msg7".to_owned(),
                },
            ],
        };
        let result = compact_context(
            &context,
            &AgentCompactionPolicy {
                max_tail_messages: 3,
            },
        );

        assert!(result.compacted);
        assert_eq!(result.summary.user_goal, context.user_goal);
        assert_eq!(result.summary.key_facts, context.key_facts);
        assert_eq!(result.summary.warnings, context.warnings);
        assert_eq!(result.summary.open_questions, context.open_questions);
        assert_eq!(result.summary.tail.len(), 3);
        assert_eq!(result.dropped_tail_messages, 4);
    }

    #[test]
    fn request_kind_parse_accepts_pipe_separated_value() {
        let kind: AgentRequestKind =
            "analysis|clarification_reply|report_request|project_status|unsupported"
                .parse()
                .expect("pipe-separated should parse");
        assert_eq!(kind, AgentRequestKind::Analysis);

        let kind: AgentRequestKind = "report_request|unsupported"
            .parse()
            .expect("pipe-separated should parse");
        assert_eq!(kind, AgentRequestKind::ReportRequest);

        let kind: AgentRequestKind = "clarification_reply".parse().expect("single");
        assert_eq!(kind, AgentRequestKind::ClarificationReply);
    }

    #[test]
    fn request_kind_parse_rejects_unknown_value() {
        let result: Result<AgentRequestKind, _> = "unknown_kind".parse();
        assert!(result.is_err());
    }
}
