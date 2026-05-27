use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

mod commands;
mod bundled_model;
mod helpers;
use commands::*;
#[allow(unused_imports)]
use helpers::*;

#[derive(Debug, Parser)]
#[command(name = "growthing")]
#[command(about = "Offline AI-assisted product data analysis")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Host to bind web server to (when no subcommand is given)
    #[arg(long, default_value = "127.0.0.1", global = true)]
    host: String,

    /// Port to listen on (when no subcommand is given)
    #[arg(long, default_value_t = 3000, global = true)]
    port: u16,

    /// LLM backend: "none" or "api"
    #[arg(long, default_value = "none", global = true)]
    llm: String,

    /// OpenAI-compatible API URL (for --llm api)
    #[arg(long, default_value = "http://127.0.0.1:8080/v1", global = true)]
    api_url: String,

    /// API key
    #[arg(long, default_value = "not-needed", global = true)]
    api_key: String,

    /// API model name
    #[arg(long, default_value = "growthing", global = true)]
    api_model: String,

    /// Static files directory for the web UI (when no subcommand is given)
    #[arg(long, default_value = "web/dist", global = true)]
    static_dir: String,
}

#[derive(Debug, Subcommand)]
enum Command {
    Init,
    Create {
        project: String,
    },
    List,
    Delete {
        project: String,
        #[arg(long)]
        purge: bool,
    },
    Tui {
        #[arg(long)]
        project: String,
    },
    Import {
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: Option<String>,
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        watch: bool,
        #[arg(long)]
        recursive: bool,
        #[arg(long = "no-analyze")]
        no_analyze: bool,
        #[arg(long = "db-type")]
        db_type: Option<String>,
        #[arg(long = "db-host")]
        db_host: Option<String>,
        #[arg(long = "db-port")]
        db_port: Option<u16>,
        #[arg(long = "db-name")]
        db_name: Option<String>,
        #[arg(long = "db-user")]
        db_user: Option<String>,
        #[arg(long = "db-password")]
        db_password: Option<String>,
        #[arg(long = "db-ssl")]
        db_ssl: Option<bool>,
    },
    Check {
        #[arg(long)]
        project: String,
        #[arg(short, long)]
        table: Option<String>,
    },
    Profile {
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: Option<String>,
    },
    DropTable {
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: String,
    },
    Semantic {
        #[command(subcommand)]
        command: SemanticCommand,
    },
    Relation {
        #[command(subcommand)]
        command: RelationCommand,
    },
    Ask {
        #[arg(long)]
        project: String,
        question: String,
    },
    Embed {
        #[arg(long)]
        project: String,
    },
    Sql,
    Llm {
        #[command(subcommand)]
        command: LlmCommand,
    },
    Report {
        #[command(subcommand)]
        command: ReportCommand,
    },
}

#[derive(Debug, Subcommand)]
enum LlmCommand {
    Start,
    Stop,
    Restart,
}

#[derive(Debug, Subcommand)]
enum SemanticCommand {
    List {
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: Option<String>,
    },
    Confirm {
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
        #[arg(long)]
        role: String,
    },
    Reject {
        #[arg(long)]
        project: String,
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
    },
}

#[derive(Debug, Subcommand)]
enum RelationCommand {
    List {
        #[arg(long)]
        project: String,
    },
    Suggest {
        #[arg(long)]
        project: String,
    },
    Confirm {
        #[arg(long)]
        project: String,
        #[arg(long)]
        name: String,
        #[arg(long = "left-table")]
        left_table: String,
        #[arg(long = "left-column")]
        left_column: String,
        #[arg(long = "right-table")]
        right_table: String,
        #[arg(long = "right-column")]
        right_column: String,
        #[arg(long = "join-type")]
        join_type: String,
        #[arg(long)]
        cardinality: String,
    },
}

#[derive(Debug, Subcommand)]
enum ReportCommand {
    Export {
        #[arg(long)]
        project: String,
        #[arg(long, default_value = "report.md")]
        output: PathBuf,
    },
}

fn main() -> Result<()> {
    let Cli {
        command,
        host,
        port,
        llm,
        api_url,
        api_key,
        api_model,
        static_dir,
    } = Cli::parse();
    let workspace_root = std::env::current_dir().context("failed to resolve current directory")?;
    bundled_model::ensure_bundled_model(&workspace_root)?;

    match command {
        None => start_server(
            workspace_root,
            host,
            port,
            llm,
            api_url,
            api_key,
            api_model,
            static_dir,
        ),
        Some(Command::Init) => init_workspace(workspace_root),
        Some(Command::Create { project }) => create_project(workspace_root, project).map(|_| ()),
        Some(Command::List) => list_projects(workspace_root),
        Some(Command::Delete { project, purge }) => {
            delete_project_command(workspace_root, project, purge)
        }
        Some(Command::Tui { project }) => tui_command(workspace_root, project),
        Some(Command::Import {
            file,
            project,
            table,
            dir,
            watch,
            recursive,
            no_analyze,
            db_type,
            db_host,
            db_port,
            db_name,
            db_user,
            db_password,
            db_ssl,
        }) => {
            if let Some(dir_path) = dir {
                let table = table
                    .ok_or_else(|| anyhow::anyhow!("--table is required for directory imports"))?;
                import_directory_for_project(
                    workspace_root,
                    project,
                    dir_path,
                    table,
                    watch,
                    recursive,
                    !no_analyze,
                )
            } else if db_type.is_some() || db_host.is_some() {
                let table = table
                    .ok_or_else(|| anyhow::anyhow!("--table is required for database imports"))?;
                let db_type = db_type.ok_or_else(|| anyhow::anyhow!("--db-type is required"))?;
                let db_host = db_host.ok_or_else(|| anyhow::anyhow!("--db-host is required"))?;
                let db_port = db_port.unwrap_or(if db_type == "postgresql" { 5432 } else { 3306 });
                let db_name = db_name.ok_or_else(|| anyhow::anyhow!("--db-name is required"))?;
                let db_user = db_user.ok_or_else(|| anyhow::anyhow!("--db-user is required"))?;
                let db_password = db_password.unwrap_or_default();
                let db_ssl = db_ssl.unwrap_or(true);
                sync_database_for_project(
                    workspace_root,
                    project,
                    table,
                    db_type,
                    db_host,
                    db_port,
                    db_name,
                    db_user,
                    db_password,
                    db_ssl,
                    !no_analyze,
                )
            } else {
                let file =
                    file.ok_or_else(|| anyhow::anyhow!("--file is required for file imports"))?;
                import_file_for_project(workspace_root, project, file, table, watch, !no_analyze)
            }
        }
        Some(Command::Check { project, table }) => {
            check_for_updates_command(workspace_root, project, table)
        }
        Some(Command::Profile { project, table }) => {
            profile_table_for_project(workspace_root, project, table)
        }
        Some(Command::DropTable { project, table }) => {
            drop_table_command(workspace_root, project, table)
        }
        Some(Command::Semantic { command }) => match command {
            SemanticCommand::List { project, table } => {
                semantic_list_for_project(workspace_root, project, table)
            }
            SemanticCommand::Confirm {
                project,
                table,
                column,
                role,
            } => semantic_confirm_for_project(workspace_root, project, table, column, role),
            SemanticCommand::Reject {
                project,
                table,
                column,
            } => semantic_reject_for_project(workspace_root, project, table, column),
        },
        Some(Command::Relation { command }) => match command {
            RelationCommand::List { project } => relation_list_for_project(workspace_root, project),
            RelationCommand::Suggest { project } => {
                relation_suggest_for_project(workspace_root, project)
            }
            RelationCommand::Confirm {
                project,
                name,
                left_table,
                left_column,
                right_table,
                right_column,
                join_type,
                cardinality,
            } => relation_confirm_for_project(
                workspace_root,
                project,
                name,
                left_table,
                left_column,
                right_table,
                right_column,
                join_type,
                cardinality,
            ),
        },
        Some(Command::Ask { project, question }) => ask(workspace_root, project, question),
        Some(Command::Embed { project }) => embed_command(workspace_root, project),
        Some(Command::Sql) => {
            println!("SQL viewer not yet implemented");
            Ok(())
        }
        Some(Command::Llm { command }) => match command {
            LlmCommand::Start => llm::llm_start(workspace_root),
            LlmCommand::Stop => llm::llm_stop(),
            LlmCommand::Restart => llm::llm_restart(workspace_root),
        },
        Some(Command::Report { command }) => match command {
            ReportCommand::Export { project, output } => {
                report_export_for_project(workspace_root, project, output)
            }
        },
    }
}

fn start_server(
    workspace_root: PathBuf,
    host: String,
    port: u16,
    llm: String,
    api_url: String,
    api_key: String,
    api_model: String,
    static_dir: String,
) -> Result<()> {
    tracing_subscriber::fmt()
        .compact()
        .with_env_filter(
            EnvFilter::from_default_env().add_directive("server=info".parse().unwrap()),
        )
        .init();

    let static_dir_path = PathBuf::from(&static_dir);
    let static_dir = if static_dir_path.exists() {
        Some(static_dir_path)
    } else {
        tracing::warn!("static dir not found: {static_dir}, using embedded web UI");
        None
    };

    let config = server::config::ServerConfig {
        host,
        port,
        workspace: workspace_root.clone(),
        static_dir,
    };

    let (llm_config, _llama_guard) = match llm.as_str() {
        "api" => (
            server::state::LlmConfig::Api {
                api_url,
                api_key,
                model_name: api_model,
            },
            None,
        ),
        _ => resolve_server_llm_config(&workspace_root, api_model)?,
    };

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .context("failed to create tokio runtime")?;

    println!(
        "Growthing server starting at http://{}:{}",
        config.host, config.port
    );
    println!("Press Ctrl+C to stop");

    let result = rt.block_on(server::run(config, llm_config));

    result.map_err(|e| anyhow::anyhow!("server error: {e}"))?;

    Ok(())
}

fn resolve_server_llm_config(
    workspace_root: &std::path::Path,
    model_name: String,
) -> Result<(
    server::state::LlmConfig,
    Option<::llm::LocalHttpServiceGuard>,
)> {
    const LLAMA_SERVER_PORT: u16 = 8080;

    if ::llm::check_server_health(LLAMA_SERVER_PORT) {
        println!("Using existing llama-server at http://127.0.0.1:{LLAMA_SERVER_PORT}");
        return Ok((
            server::state::LlmConfig::Api {
                api_url: format!("http://127.0.0.1:{LLAMA_SERVER_PORT}/v1"),
                api_key: "not-needed".to_owned(),
                model_name,
            },
            None,
        ));
    }

    let models_dir = app_core::WorkspacePaths::new(workspace_root).models_dir;
    if let Some(model_path) = ::llm::find_local_model(&models_dir) {
        println!(
            "Starting embedded local LLM HTTP on port {LLAMA_SERVER_PORT} with {}",
            model_path.display()
        );
        let guard = ::llm::LocalHttpServiceGuard::start(
            ::llm::local_model_config(&model_path, model_name.clone()),
            LLAMA_SERVER_PORT,
        )?;
        if !::llm::wait_for_server(LLAMA_SERVER_PORT, 30) {
            anyhow::bail!("embedded local LLM HTTP did not become ready within 30s");
        }
        println!("embedded local LLM HTTP ready on port {LLAMA_SERVER_PORT}");
        return Ok((
            server::state::LlmConfig::Api {
                api_url: format!("http://127.0.0.1:{LLAMA_SERVER_PORT}/v1"),
                api_key: "not-needed".to_owned(),
                model_name,
            },
            Some(guard),
        ));
    }

    Ok((server::state::LlmConfig::None, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::domain::AskResult;
    use app_core::{
        AnalysisId, AnalysisIntent, AnalysisPlan, AnalysisStatus, AnalyticsEngine, AppRepository,
        DeterministicAgentRunner, LlmClassification, LlmClassifyRequest, LlmClient, LlmPlanRequest,
        LlmPlanResponse, LlmStreamEvent, LlmSummarizeRequest, LlmSummary, ProjectPaths,
        RelationshipService, RestrictedAgentToolRunner, SemanticRoleKind, SemanticService,
        SessionEvent, SessionMode, SessionStatus, SmallModelIntentCandidateRequest,
        SmallModelIntentCandidateResponse, SmallModelIntentClient, SmallModelIntentRepairRequest,
        SmallModelIntentRepairResponse, WorkspacePaths,
    };
    use duckdb::DuckDbAnalyticsEngine;
    use ::llm::{OpenAiAgentPlanner, OpenAiChatClient};
    use sqlite::SqliteAppRepository;
    use std::fs;
    use std::fs::File;
    use std::io::Write;
    use std::path::Path;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use tui::{AgentEvent as TuiAgentEvent, build_session_started_event};
    use uuid::Uuid;

    fn init_project(root: PathBuf, name: String) -> Result<()> {
        if !WorkspacePaths::new(&root).app_db.exists() {
            init_workspace(root.clone())?;
        }
        create_project(root, name).map(|_| ())
    }

    struct FakeAskLlm {
        plan: AnalysisPlan,
        answer: LlmSummary,
        label: &'static str,
    }

    impl LlmClient for FakeAskLlm {
        fn classify(
            &self,
            request: LlmClassifyRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<LlmClassification> {
            Ok(LlmClassification {
                kind: if request.user_message.contains("有哪些表")
                    || request.user_message.contains("哪些表")
                    || request.user_message.contains("表结构")
                    || request.user_message.contains("当前项目")
                {
                    "project_status".to_owned()
                } else if self.plan.intent == AnalysisIntent::OpenQuestion {
                    "open_question".to_owned()
                } else {
                    "analysis".to_owned()
                },
                notes: vec![],
            })
        }

        fn plan(
            &self,
            _request: LlmPlanRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<LlmPlanResponse> {
            Ok(LlmPlanResponse {
                plan: self.plan.clone(),
            })
        }

        fn summarize(
            &self,
            request: LlmSummarizeRequest,
            events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<LlmSummary> {
            events(LlmStreamEvent::Status(format!("fake llm {}", self.label)));
            events(LlmStreamEvent::TextChunk("partial".to_owned()));
            let conclusion_json = if request.context.contains("table=") {
                if self.plan.intent == AnalysisIntent::OpenQuestion {
                    r#"{"intent":"open_question","metric":"","dimension":"","time_range":"","filters":[],"unknown_terms":[],"need_clarify":true,"clarify_question":"which metric?","confidence":0.2,"warnings":["need clarification"]}"#
                        .to_owned()
                } else if self.plan.intent == AnalysisIntent::Trend {
                    r#"{"intent":"trend","metric":"event_count","dimension":"","time_range":"30d","filters":[],"unknown_terms":[],"need_clarify":false,"clarify_question":null,"confidence":0.9,"warnings":[]}"#
                        .to_owned()
                } else if self.plan.intent == AnalysisIntent::Breakdown {
                    r#"{"intent":"breakdown","metric":"event_count","dimension":"channel","time_range":"30d","filters":[],"unknown_terms":[],"need_clarify":false,"clarify_question":null,"confidence":0.9,"warnings":[]}"#
                        .to_owned()
                } else {
                    r#"{"intent":"funnel","metric":"event_count","dimension":"","time_range":"30d","filters":["signup","purchase"],"unknown_terms":[],"need_clarify":false,"clarify_question":null,"confidence":0.8,"warnings":[]}"#
                        .to_owned()
                }
            } else {
                self.answer.conclusion_json.clone()
            };
            Ok(LlmSummary {
                answer_text: self.answer.answer_text.clone(),
                conclusion_json,
            })
        }

        fn generate_sql_draft(
            &self,
            _request: app_core::sql_first::SqlDraftRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<app_core::sql_first::SqlDraftResponse> {
            Ok(app_core::sql_first::SqlDraftResponse {
                sql: "select count(*) as total from events".to_owned(),
            })
        }

        fn repair_sql_draft(
            &self,
            _request: app_core::sql_first::SqlRepairRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<app_core::sql_first::SqlRepairResponse> {
            Ok(app_core::sql_first::SqlRepairResponse {
                repaired: true,
                sql: "select count(*) as total from events".to_owned(),
            })
        }

        fn verify_query_intent(
            &self,
            request: app_core::sql_first::SqlIntentReviewRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<app_core::sql_first::SqlIntentReviewResponse> {
            Ok(app_core::sql_first::SqlIntentReviewResponse {
                intent_match: !request.question.contains("clarify"),
                reason: if request.question.contains("clarify") {
                    "need clarification".to_owned()
                } else {
                    String::new()
                },
                needs_clarification: request.question.contains("clarify"),
                question: if request.question.contains("clarify") {
                    "which metric?".to_owned()
                } else {
                    String::new()
                },
            })
        }
    }

    impl SmallModelIntentClient for FakeAskLlm {
        fn candidate_intent(
            &self,
            request: SmallModelIntentCandidateRequest,
            events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<SmallModelIntentCandidateResponse> {
            Ok(SmallModelIntentCandidateResponse {
                raw_output: self
                    .summarize(
                        LlmSummarizeRequest {
                            question: request.question,
                            context: request.context,
                        },
                        events,
                    )?
                    .conclusion_json,
            })
        }

        fn repair_intent(
            &self,
            _request: SmallModelIntentRepairRequest,
            _events: &mut dyn FnMut(LlmStreamEvent),
        ) -> app_core::CoreResult<SmallModelIntentRepairResponse> {
            Ok(SmallModelIntentRepairResponse {
                repaired: false,
                payload: String::new(),
            })
        }
    }

    static TEST_DIR_SEQ: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn import_resolves_table_name_from_llm_when_available() {
        let root = unique_test_dir("cli-import-llm-success");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project(&root).expect("load project");
        let csv = root.join("sales.csv");

        let table = resolve_import_table_name_with(&project, &csv, None, |_project, _file| {
            Ok("llm_sales".to_owned())
        })
        .expect("resolve llm table");

        assert_eq!(table, "llm_sales");
    }

    #[test]
    fn import_normalizes_llm_table_name_before_validation() {
        let root = unique_test_dir("cli-import-llm-normalize");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project(&root).expect("load project");
        let csv = root.join("2026 Sales.csv");

        let table = resolve_import_table_name_with(&project, &csv, None, |_project, _file| {
            Ok("Sales Orders".to_owned())
        })
        .expect("resolve normalized table");

        assert_eq!(table, "sales_orders");
    }

    #[test]
    fn import_falls_back_to_deterministic_name_when_llm_fails() {
        let root = unique_test_dir("cli-import-llm-fallback");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project(&root).expect("load project");
        let csv = root.join("sales-report.csv");

        let table = resolve_import_table_name_with(&project, &csv, None, |_project, _file| {
            Err(anyhow::anyhow!("llm unavailable"))
        })
        .expect("resolve fallback table");

        assert_eq!(table, "sales_report");
    }

    #[test]
    fn report_export_writes_markdown_from_analysis() {
        let root = unique_test_dir("cli-report-export");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "created_at,event_count").expect("write header");
        writeln!(file, "2026-01-01,1").expect("write row");
        writeln!(file, "2026-01-02,2").expect("write row");
        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");

        let output = root.join("reports").join("report.md");
        report_export(root, output.clone()).expect("export report");
        let markdown = fs::read_to_string(output).expect("read report");

        assert!(markdown.contains("# demo"));
        assert!(markdown.contains("## 问题"));
        assert!(markdown.contains("## 分析计划"));
        assert!(markdown.contains("## 指标口径"));
        assert!(markdown.contains("## SQL"));
        assert!(markdown.contains("## 结果"));
        assert!(markdown.contains("## 结论"));
        assert!(markdown.contains("### 数据支持"));
        assert!(markdown.contains("## 警告"));
    }

    #[test]
    fn profile_without_table_prints_catalog_summary() {
        let root = unique_test_dir("cli-profile-catalog");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "created_at,event_count").expect("write header");
        writeln!(file, "2026-01-01,1").expect("write row");
        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");

        profile_table(root, None).expect("profile catalog summary");
    }

    #[test]
    fn semantic_list_without_table_lists_project_catalog() {
        let root = unique_test_dir("cli-semantic-catalog");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "created_at,event_count").expect("write header");
        writeln!(file, "2026-01-01,1").expect("write row");
        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");

        semantic_list(root, None).expect("semantic catalog list");
    }

    #[test]
    fn load_project_fails_without_app_database() {
        let root = unique_test_dir("cli-missing-app-db");
        fs::create_dir_all(&root).expect("create root");

        let error = load_project(&root).expect_err("missing app db should fail");
        assert!(error.to_string().contains("app.db missing"));
    }

    #[test]
    fn init_creates_analytics_database() {
        let root = unique_test_dir("cli-init");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        assert!(root.join("app.db").exists());
        let project = load_project(&root).expect("load project");
        assert!(
            root.join("data")
                .join(project.id.to_string())
                .join("project.duckdb")
                .exists()
        );
    }

    #[test]
    fn profile_after_import_reports_real_table_profile() {
        let root = unique_test_dir("cli-profile");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("sample.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "user_id,event_type,amount").expect("write header");
        writeln!(file, "u1,signup,10").expect("write row");
        writeln!(file, "u2,purchase,20").expect("write row");

        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");
        profile_table(root, Some("events".to_owned())).expect("profile table");
    }

    #[test]
    fn relation_confirm_and_list_round_trip() {
        let root = unique_test_dir("cli-relation");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        relation_confirm(
            root.clone(),
            "orders_users".to_owned(),
            "orders".to_owned(),
            "user_id".to_owned(),
            "users".to_owned(),
            "id".to_owned(),
            "inner".to_owned(),
            "many-to-one".to_owned(),
        )
        .expect("confirm relation");

        relation_list(root).expect("list relations");
    }

    #[test]
    fn relation_suggest_parse_and_output_round_trip() {
        let cli = Cli::parse_from(["growthing", "relation", "suggest", "--project", "demo"]);

        match cli.command {
            Some(Command::Relation {
                command: RelationCommand::Suggest { project },
            }) => assert_eq!(project, "demo"),
            other => panic!("unexpected command: {other:?}"),
        }

        let root = unique_test_dir("cli-relation-suggest");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("relations.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "user_id,channel").expect("write header");
        writeln!(file, "u1,web").expect("write row");
        writeln!(file, "u2,app").expect("write row");

        import_csv(root.clone(), csv, "orders".to_owned()).expect("import orders");

        let users_csv = root.join("users.csv");
        let mut users_file = File::create(&users_csv).expect("create users csv");
        writeln!(users_file, "id,channel").expect("write header");
        writeln!(users_file, "u1,web").expect("write row");
        writeln!(users_file, "u2,app").expect("write row");

        import_csv(root.clone(), users_csv, "users".to_owned()).expect("import users");

        let project = load_project(&root).expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let service = RelationshipService::new(repository);
        let suggestions = service
            .suggest_relationships(project.id)
            .expect("suggest relationships");
        let output = crate::commands::relation::format_relationship_suggestions(&suggestions);

        assert!(output.contains("orders.user_id -> users.id"));
        assert!(output.contains("reason=foreign key style match"));
    }

    #[test]
    fn semantic_confirm_and_reject_round_trip() {
        let root = unique_test_dir("cli-semantic");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "user_id,event_type").expect("write header");
        writeln!(file, "u1,signup").expect("write row");
        writeln!(file, "u2,purchase").expect("write row");

        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");
        profile_table(root.clone(), Some("events".to_owned())).expect("profile table");

        semantic_list(root.clone(), Some("events".to_owned())).expect("list semantic suggestions");

        semantic_confirm(
            root.clone(),
            "events".to_owned(),
            "user_id".to_owned(),
            "SubjectId".to_owned(),
        )
        .expect("confirm semantic role");

        let project = load_project(&root).expect("reload project");
        let service = project_service(&project).expect("project service");
        let (repository, analytics) = service.into_parts();
        let mut semantic_service = SemanticService::new(repository, analytics);
        let suggestions = semantic_service
            .list_semantic_suggestions(project.id, "events")
            .expect("list suggestions after confirm");
        assert!(suggestions.iter().any(|suggestion| {
            suggestion.column_name == "user_id"
                && suggestion.confirmed_by_user
                && suggestion.confirmed_role == Some(SemanticRoleKind::SubjectId)
        }));

        semantic_reject(root.clone(), "events".to_owned(), "user_id".to_owned())
            .expect("reject semantic role");

        let project = load_project(&root).expect("reload project");
        let service = project_service(&project).expect("project service");
        let (repository, analytics) = service.into_parts();
        let mut semantic_service = SemanticService::new(repository, analytics);
        let suggestions = semantic_service
            .list_semantic_suggestions(project.id, "events")
            .expect("list suggestions after reject");
        assert!(suggestions.iter().any(|suggestion| {
            suggestion.column_name == "user_id"
                && !suggestion.confirmed_by_user
                && suggestion.confirmed_role.is_none()
        }));
    }

    #[test]
    fn report_export_writes_markdown_file() {
        let root = unique_test_dir("cli-report-export");
        init_project(root.clone(), "demo".to_owned()).expect("init project");

        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "created_at,event_count").expect("write header");
        writeln!(file, "2026-01-01,1").expect("write row");
        import_csv(root.clone(), csv, "events".to_owned()).expect("import csv");

        let output = root.join("report.md");
        report_export(root, output.clone()).expect("export report");
        let markdown = fs::read_to_string(output).expect("read markdown");

        assert!(markdown.contains("# demo"));
        assert!(markdown.contains("## 问题"));
        assert!(markdown.contains("## SQL"));
        assert!(markdown.contains("## 结论"));
    }

    #[test]
    fn tui_session_events_round_trip_without_ask_events() {
        let root = unique_test_dir("cli-tui-session-events");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project(&root).expect("load project");
        let mut repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let session = repository
            .create_session(Some(project.id), SessionMode::Tui)
            .expect("create session");

        repository
            .append_session_event(&build_session_started_event(
                session.id,
                0,
                Some(project.key.clone()),
            ))
            .expect("append started");
        repository
            .append_session_event(&SessionEvent {
                id: Uuid::new_v4(),
                session_id: session.id,
                event_index: 1,
                event_type: "message.user".to_owned(),
                payload_json: r#"{"role":"user","content":"为什么下降？"}"#.to_owned(),
                created_at: None,
            })
            .expect("append user");
        repository
            .append_session_event(&SessionEvent {
                id: Uuid::new_v4(),
                session_id: session.id,
                event_index: 2,
                event_type: "message.system".to_owned(),
                payload_json: r#"{"role":"system","content":"model missing"}"#.to_owned(),
                created_at: None,
            })
            .expect("append system");
        repository.end_session(session.id).expect("end session");

        let events = repository
            .list_session_events(session.id)
            .expect("list events");
        let event_types: Vec<_> = events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect();
        assert_eq!(
            event_types,
            vec!["session.started", "message.user", "message.system"]
        );
        assert!(
            !event_types
                .iter()
                .any(|event_type| event_type.starts_with("ask"))
        );
        assert_eq!(
            repository
                .get_session(session.id)
                .expect("get session")
                .expect("session exists")
                .status,
            SessionStatus::Ended
        );
        assert!(
            repository
                .get_session(session.id)
                .expect("get session")
                .expect("session exists")
                .ended_at
                .is_some()
        );
    }

    #[test]
    fn default_tui_runner_reports_missing_model_as_system_event() {
        use tui::AgentRunner;
        let root = unique_test_dir("cli-tui-missing-model");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project_by_key(&root, "demo").expect("load project");

        let repository = Arc::new(Mutex::new(SqliteAppRepository::new(
            WorkspacePaths::new(&root).app_db,
        )));
        let analytics = Arc::new(Mutex::new(DuckDbAnalyticsEngine::new()));
        let llm = OpenAiChatClient::new("https://api.openai.com/v1", "test-key", "gpt-4o-mini")
            .expect("create test client");
        let planner = OpenAiAgentPlanner::new(llm.clone());
        let tool_runner =
            RestrictedAgentToolRunner::new(Arc::clone(&repository), Arc::clone(&analytics), llm);
        let runner = tui::CoreAgentRunnerAdapter::new(DeterministicAgentRunner::with_tools(
            planner,
            tool_runner,
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        let turn_id = Uuid::new_v4();
        runner
            .run_turn(
                tui::AgentTurnRequest {
                    session_id: Uuid::new_v4(),
                    turn_id,
                    project_id: project.id,
                    project_key: project.key.clone(),
                    user_message: "why did retention drop?".to_owned(),
                    history_tail: vec![],
                },
                tx,
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
            .expect("run turn");

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|event| matches!(
            event,
            TuiAgentEvent::System { content } if content.contains("model file not found")
        )));
    }

    #[test]
    fn ask_with_project_uses_project_lookup_and_streams_answer() {
        let root = unique_test_dir("cli-ask-project");
        seed_ask_project(&root).expect("seed project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: open_question_plan(),
            answer: answer_response("answer", false),
            label: "answering",
        };

        let outcome = ask_outcome_with_client(
            project.id,
            repository,
            analytics,
            llm,
            "为什么下降？".to_owned(),
        )
        .expect("ask project question");

        match outcome {
            AskResult::HistoricalExplanation(_)
            | AskResult::ExecutionSuccess(_)
            | AskResult::Clarification(_)
            | AskResult::SqlValidationFailure(_) => {}
        }
    }

    #[test]
    fn ask_reports_no_catalog_error_without_table_profiles() {
        let root = unique_test_dir("cli-ask-empty");
        init_project(root.clone(), "demo".to_owned()).expect("init project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: open_question_plan(),
            answer: answer_response("answer", false),
            label: "answering",
        };
        let error = ask_with_client(project, repository, analytics, llm, "why".to_owned())
            .expect_err("ask should fail without catalog");
        assert!(
            error
                .to_string()
                .contains("no table profiles available for the current project")
        );
    }

    #[test]
    fn ask_reports_clarification_path() {
        let root = unique_test_dir("cli-ask-clarify");
        seed_ask_project(&root).expect("seed project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: open_question_plan(),
            answer: answer_response("answer", false),
            label: "clarifying",
        };
        let outcome =
            ask_outcome_with_client(project.id, repository, analytics, llm, "clarify".to_owned())
                .expect("clarification");
        match outcome {
            AskResult::Clarification(outcome) => {
                assert_eq!(outcome.reasons.len(), 1);
                assert!(!outcome.clarifying_question.is_empty());
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn ask_answers_from_existing_analysis_history() {
        let root = unique_test_dir("cli-ask-success");
        seed_ask_project(&root).expect("seed project");

        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let mut analytics = DuckDbAnalyticsEngine::new();
        analytics
            .initialize(&ProjectPaths::new(&project.root, project.id))
            .expect("initialize analytics");
        let llm = FakeAskLlm {
            plan: trend_plan(),
            answer: answer_response("trend increased", false),
            label: "template",
        };
        let outcome = ask_outcome_with_client(
            project.id,
            repository,
            analytics,
            llm,
            "show trend".to_owned(),
        )
        .expect("ask outcome");
        match outcome {
            AskResult::ExecutionSuccess(outcome) => {
                assert!(outcome.sql.contains("count(*)"));
                assert!(outcome.answer.answer_text.contains("执行查询"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn ask_reports_historical_fallback_path() {
        let root = unique_test_dir("cli-ask-history");
        seed_ask_project(&root).expect("seed project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: funnel_plan(),
            answer: answer_response("fallback answer", false),
            label: "fallback",
        };
        let outcome = ask_outcome_with_client(
            project.id,
            repository,
            analytics,
            llm,
            "why did it change".to_owned(),
        )
        .expect("ask outcome");
        match outcome {
            AskResult::HistoricalExplanation(outcome) => {
                assert_eq!(outcome.answer.answer_text, "fallback answer");
                assert!(outcome.reason.contains("historical"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn ask_answers_catalog_questions_directly() {
        let root = unique_test_dir("cli-ask-catalog");
        seed_ask_project(&root).expect("seed project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: open_question_plan(),
            answer: answer_response("unused", false),
            label: "catalog",
        };
        let outcome = ask_outcome_with_client(
            project.id,
            repository,
            analytics,
            llm,
            "现在都有哪些表？".to_owned(),
        )
        .expect("catalog answer");
        match outcome {
            AskResult::HistoricalExplanation(outcome) => {
                assert!(outcome.reason.contains("project"));
                assert!(outcome.answer.answer_text.contains("张表"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn ask_routes_project_status_questions_before_intent_analysis() {
        let root = unique_test_dir("cli-ask-project-status");
        seed_ask_project(&root).expect("seed project");
        let project = load_project_by_key(&root, "demo").expect("load project");
        let repository =
            SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
        let analytics = DuckDbAnalyticsEngine::new();
        let llm = FakeAskLlm {
            plan: open_question_plan(),
            answer: answer_response("unused", false),
            label: "project-status",
        };
        let outcome = ask_outcome_with_client(
            project.id,
            repository,
            analytics,
            llm,
            "当前项目是什么情况，有哪些表？".to_owned(),
        )
        .expect("project status answer");
        match outcome {
            AskResult::HistoricalExplanation(outcome) => {
                assert!(outcome.reason.contains("project status"));
                assert!(outcome.answer.answer_text.contains("项目状态"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    fn unique_test_dir(prefix: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        std::env::temp_dir().join(format!("{prefix}-{seq}-{pid}"))
    }

    fn add_history(root: &Path) -> Result<()> {
        let csv = root.join("events.csv");
        let mut file = File::create(&csv).expect("create csv");
        writeln!(file, "created_at,event_count").expect("write header");
        writeln!(file, "2026-01-01,1").expect("write row");
        import_csv(root.to_path_buf(), csv, "events".to_owned()).expect("import csv");
        Ok(())
    }

    fn seed_ask_project(root: &Path) -> Result<()> {
        init_project(root.to_path_buf(), "demo".to_owned()).expect("init project");
        add_history(root)?;
        Ok(())
    }

    fn open_question_plan() -> AnalysisPlan {
        AnalysisPlan {
            id: AnalysisId::new(),
            question: "planned".to_owned(),
            language: app_core::LanguageMode::Bilingual,
            status: AnalysisStatus::Planned,
            intent: AnalysisIntent::OpenQuestion,
            clarifying_questions: vec!["which metric?".to_owned()],
            analysis_spec: app_core::AnalysisSpec::default(),
            generated_sql: None,
            expected_chart: None,
            risk_notes: vec![],
        }
    }

    fn trend_plan() -> AnalysisPlan {
        let mut plan = open_question_plan();
        plan.intent = AnalysisIntent::Trend;
        plan.clarifying_questions.clear();
        plan.analysis_spec.metric = Some("event_count".to_owned());
        plan.analysis_spec.join_path = vec!["created_at".to_owned()];
        plan
    }

    fn funnel_plan() -> AnalysisPlan {
        let mut plan = open_question_plan();
        plan.intent = AnalysisIntent::Funnel;
        plan.clarifying_questions.clear();
        plan.analysis_spec.metric = Some("event_count".to_owned());
        plan
    }

    fn answer_response(answer_text: &str, _include_status_event: bool) -> LlmSummary {
        let conclusion_json =
            "{\"answer_type\":\"analysis_summary\",\"facts\":[],\"interpretations\":[],\"hypotheses\":[],\"next_steps\":[],\"warnings\":[]}"
                .to_owned();
        LlmSummary {
            answer_text: answer_text.to_owned(),
            conclusion_json,
        }
    }
}
