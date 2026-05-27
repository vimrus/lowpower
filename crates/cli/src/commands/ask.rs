use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use app_core::application::AskService;
use app_core::domain::AskResult;
use app_core::{
    AnalyticsEngine, LlmClient, LlmStreamEvent, Project, ProjectPaths, SchemaRetriever,
    SmallModelIntentClient, WorkspacePaths,
};
use duckdb::DuckDbAnalyticsEngine;
use sqlite::SqliteAppRepository;

use crate::helpers;

// ---------------------------------------------------------------------------
// Embedding detection (used only by ask)
// ---------------------------------------------------------------------------

fn detect_embedding_for_project(
    root: &Path,
    _app_db: &Path,
) -> Result<Option<Box<dyn SchemaRetriever>>> {
    let models_dir = WorkspacePaths::new(root).models_dir;
    Ok(llm::detect_embedding_provider(&models_dir))
}

// ---------------------------------------------------------------------------
// Ask command
// ---------------------------------------------------------------------------

pub(crate) fn ask(root: PathBuf, project_key: String, question: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let paths = ProjectPaths::new(&project.root, project.id);
    let repository = SqliteAppRepository::new(&paths.app_db);
    let mut analytics = DuckDbAnalyticsEngine::new();
    analytics
        .initialize(&paths)
        .context("failed to initialize analytics engine")?;

    let chat = helpers::detect_chat_provider(&root, &paths.app_db)?;
    let retriever = detect_embedding_for_project(&root, &paths.app_db)?;

    let mut events = |event: LlmStreamEvent| match event {
        LlmStreamEvent::Status(status) => eprintln!("[llm] {status}"),
        LlmStreamEvent::TextChunk(chunk) => print!("{chunk}"),
        _ => {}
    };
    let mut service = AskService::with_analytics(repository, chat, analytics);
    if let Some(r) = retriever {
        service = service.with_retriever(r);
    }
    let outcome = service.ask_project_question_stream(project.id, question, &mut events)?;
    println!();
    print_ask_outcome(&outcome);
    Ok(())
}

// ---------------------------------------------------------------------------
// Test helpers & internal ask API
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) fn ask_with_client<L>(
    project: Project,
    repository: SqliteAppRepository,
    analytics: DuckDbAnalyticsEngine,
    llm: L,
    question: String,
) -> Result<()>
where
    L: LlmClient + SmallModelIntentClient,
{
    let outcome = ask_outcome_with_client(project.id, repository, analytics, llm, question)?;
    print_ask_outcome(&outcome);
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn ask_outcome_with_client<L>(
    project_id: app_core::ProjectId,
    repository: SqliteAppRepository,
    analytics: DuckDbAnalyticsEngine,
    llm: L,
    question: String,
) -> app_core::CoreResult<AskResult>
where
    L: LlmClient + SmallModelIntentClient,
{
    let mut events = |event: LlmStreamEvent| match event {
        LlmStreamEvent::Status(status) => eprintln!("[llm] {status}"),
        LlmStreamEvent::TextChunk(chunk) => print!("{chunk}"),
        _ => {}
    };
    let outcome = run_ask_service(
        repository,
        analytics,
        llm,
        project_id,
        question,
        &mut events,
    )?;
    println!();
    Ok(outcome)
}

#[allow(dead_code)]
fn run_ask_service<L>(
    repository: SqliteAppRepository,
    analytics: DuckDbAnalyticsEngine,
    llm: L,
    project_id: app_core::ProjectId,
    question: String,
    events: &mut dyn FnMut(LlmStreamEvent),
) -> app_core::CoreResult<AskResult>
where
    L: LlmClient + SmallModelIntentClient,
{
    let mut service = AskService::with_analytics(repository, llm, analytics);
    service.ask_project_question_stream(project_id, question, events)
}

// ---------------------------------------------------------------------------
// Output formatting
// ---------------------------------------------------------------------------

fn print_ask_outcome(outcome: &AskResult) {
    match outcome {
        AskResult::Clarification(outcome) => {
            println!("planning status: clarification_required");
            for reason in &outcome.reasons {
                println!("reason: {reason}");
            }
            println!("clarifying question: {}", outcome.clarifying_question);
        }
        AskResult::SqlValidationFailure(outcome) => {
            println!("planning status: sql_validation_failure");
            println!("question: {}", outcome.question);
            if let Some(sql) = &outcome.sql {
                println!("sql: {sql}");
            }
            for reason in &outcome.reasons {
                println!("reason: {reason}");
            }
        }
        AskResult::ExecutionSuccess(outcome) => {
            println!("planning status: execution_success");
            println!("sql: {}", outcome.sql);
            println!("answer_text: {}", outcome.answer.answer_text);
            println!("conclusion_json: {}", outcome.answer.conclusion_json);
        }
        AskResult::HistoricalExplanation(outcome) => {
            println!("planning status: historical_explanation");
            println!("reason: {}", outcome.reason);
            println!("answer_text: {}", outcome.answer.answer_text);
            println!("conclusion_json: {}", outcome.answer.conclusion_json);
        }
    }
}
