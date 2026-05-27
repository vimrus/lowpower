use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::{
    AnalyticsEngine, AppRepository, DeterministicAgentRunner, Project, ProjectPaths,
    RestrictedAgentToolRunner, SessionEvent, SessionMode, WorkspacePaths,
};
use duckdb::DuckDbAnalyticsEngine;
use sqlite::SqliteAppRepository;
use std::sync::{Arc, Mutex};
use tui::{
    CoreAgentRunnerAdapter, SessionSink as TuiSessionSink, SqlExecutor as TuiSqlExecutor,
    TuiConfig, run_interactive_tui,
};
use uuid::Uuid;

use crate::helpers;

// ---------------------------------------------------------------------------
// TUI command
// ---------------------------------------------------------------------------

fn run_startup_analysis(
    repository: &SqliteAppRepository,
    analytics: &DuckDbAnalyticsEngine,
    project: &Project,
) -> Result<String> {
    let catalog = repository.list_table_profiles(project.id)?;
    if catalog.is_empty() {
        return Ok(String::new());
    }

    // Use clones of repository/analytics since ProjectService takes ownership
    let service = app_core::ProjectService::new(repository.clone(), analytics.clone());
    let tables: Vec<_> = catalog
        .iter()
        .filter_map(|t| service.analyze_table(&t.table_name, project.id, None).ok())
        .collect();
    let relationships = service
        .analyze_relationships(project.id, None)
        .unwrap_or_else(
            |_| app_core::relationship_analyzer::RelationshipAnalysisReport {
                suggestions: Vec::new(),
            },
        );

    Ok(app_core::analysis_report::format_analysis_report(
        &tables,
        &relationships,
    ))
}

pub(crate) fn tui_command(root: PathBuf, project_key: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let mut repository = SqliteAppRepository::new(WorkspacePaths::new(&root).app_db);
    let session = repository
        .create_session(Some(project.id), SessionMode::Tui)
        .context("failed to create tui session")?;
    let config = TuiConfig::new(project.id, project.key.clone());
    let mut analytics = DuckDbAnalyticsEngine::new();
    let project_paths = ProjectPaths::new(&project.root, project.id);
    analytics
        .initialize(&project_paths)
        .map_err(anyhow::Error::from)
        .with_context(|| {
            format!(
                "failed to initialize analytics engine for {}",
                project_paths.project_duckdb.display()
            )
        })?;
    let shared_repository = Arc::new(Mutex::new(repository.clone()));
    let shared_analytics = Arc::new(Mutex::new(analytics));
    let chat = helpers::detect_chat_provider(&root, &project_paths.app_db)?;
    let planner = llm::OpenAiAgentPlanner::new(chat.clone());
    let tool_runner = RestrictedAgentToolRunner::new(
        Arc::clone(&shared_repository),
        Arc::clone(&shared_analytics),
        chat.clone(),
    );
    let runner =
        CoreAgentRunnerAdapter::new(DeterministicAgentRunner::with_tools(planner, tool_runner));
    let sql_executor = ProjectSqlExecutor::new(Arc::clone(&shared_analytics));
    let session_store = CliSessionStore::new(repository.clone());

    // Run startup analysis and inject results as a session event
    {
        let mut analytics_guard = shared_analytics.lock().expect("analytics mutex");
        if let Ok(report) = run_startup_analysis(&mut repository, &mut *analytics_guard, &project) {
            if !report.is_empty() {
                let _ = repository.append_session_event(&SessionEvent {
                    id: Uuid::new_v4(),
                    session_id: session.id,
                    event_index: 1,
                    event_type: "analysis.report".to_owned(),
                    payload_json: serde_json::json!({ "content": report }).to_string(),
                    created_at: None,
                });
            }
        }
    }

    run_interactive_tui(config, session.clone(), session_store, runner, sql_executor)
        .context("failed to run tui session")?;
    println!("entered tui session {}", session.id);
    println!("project: {}", project.key);
    println!("tui entry completed");
    Ok(())
}

// ---------------------------------------------------------------------------
// ProjectSqlExecutor
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct ProjectSqlExecutor {
    analytics: Arc<Mutex<DuckDbAnalyticsEngine>>,
}

impl ProjectSqlExecutor {
    pub(crate) fn new(analytics: Arc<Mutex<DuckDbAnalyticsEngine>>) -> Self {
        Self { analytics }
    }
}

impl TuiSqlExecutor for ProjectSqlExecutor {
    fn preview_sql(&self, sql: &str, limit: usize) -> app_core::CoreResult<app_core::SqlPreview> {
        self.analytics
            .lock()
            .expect("analytics mutex")
            .preview_sql(sql, limit)
    }
}

// ---------------------------------------------------------------------------
// CliSessionStore
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct CliSessionStore {
    repository: SqliteAppRepository,
}

impl CliSessionStore {
    pub(crate) fn new(repository: SqliteAppRepository) -> Self {
        Self { repository }
    }
}

impl TuiSessionSink for CliSessionStore {
    fn create_session(
        &mut self,
        project_id: Option<app_core::ProjectId>,
    ) -> Result<app_core::Session> {
        self.repository
            .create_session(project_id, SessionMode::Tui)
            .context("failed to create session")
    }

    fn append_session_event(&mut self, event: &SessionEvent) -> Result<()> {
        self.repository
            .append_session_event(event)
            .context("failed to append session event")
    }

    fn list_session_events(&self, session_id: Uuid) -> Result<Vec<SessionEvent>> {
        self.repository
            .list_session_events(session_id)
            .context("failed to list session events")
    }

    fn end_session(&mut self, session_id: Uuid) -> Result<()> {
        self.repository
            .end_session(session_id)
            .context("failed to end session")
    }
}
