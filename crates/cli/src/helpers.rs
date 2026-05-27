use std::path::Path;

use anyhow::{Context, Result, bail};
use app_core::{
    AnalyticsEngine, AppRepository, CoreError, LlmClient, LlmNameTableRequest, LlmStreamEvent,
    Project, ProjectPaths, ProjectService, Workspace, WorkspacePaths, analysis_report, decrypt,
    relationship_analyzer,
};
use duckdb::DuckDbAnalyticsEngine;
use sqlite::SqliteAppRepository;

// ---------------------------------------------------------------------------
// Chat client enum with LlmClient + SmallModelIntentClient impls
// ---------------------------------------------------------------------------

pub type ChatClient = llm::OpenAiChatClient;

// ---------------------------------------------------------------------------
// Workspace config
// ---------------------------------------------------------------------------

pub(crate) struct WorkspaceConfig {
    pub(crate) api_url: String,
    pub(crate) api_key: String,
    pub(crate) chat_model: String,
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

pub(crate) fn validate_workspace(root: &Path) -> Result<()> {
    let paths = WorkspacePaths::new(root);
    if !root.exists() {
        bail!("workspace not found: {}", root.display());
    }
    if !paths.app_db.exists() {
        bail!(
            "not a growthing workspace: {}; run `growthing init` explicitly",
            root.display()
        );
    }
    let repository = SqliteAppRepository::new(&paths.app_db);
    repository
        .validate_workspace(&Workspace {
            root: root.to_path_buf(),
        })
        .context("invalid growthing workspace")?;
    Ok(())
}

pub(crate) fn validate_identifier(value: &str, label: &str) -> Result<()> {
    if value.is_empty() {
        bail!("{label} is required");
    }
    let mut chars = value.chars();
    let first = chars
        .next()
        .ok_or_else(|| anyhow::anyhow!("{label} is required"))?;
    if !(first.is_ascii_lowercase() || first == '_') {
        bail!("{label} must start with a lowercase letter or underscore");
    }
    if chars.any(|ch| !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')) {
        bail!("{label} may contain only lowercase letters, digits, and underscores");
    }
    Ok(())
}

pub(crate) fn validate_project_key(project_key: &str) -> Result<()> {
    validate_identifier(project_key, "project key")
}

pub(crate) fn validate_table_name(table_name: &str) -> Result<()> {
    validate_identifier(table_name, "table name")
}

// ---------------------------------------------------------------------------
// Project loading
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) fn load_project(root: &Path) -> Result<Project> {
    if !root.exists() {
        bail!("project not found: {}", root.display());
    }

    let paths = WorkspacePaths::new(root);
    if !paths.app_db.exists() {
        bail!("app.db missing: {}", paths.app_db.display());
    }

    let repository = SqliteAppRepository::new(&paths.app_db);
    repository
        .get_project_by_root(root)
        .context("failed to load project metadata")?
        .ok_or_else(|| anyhow::anyhow!("project not initialized: {}", root.display()))
}

pub(crate) fn load_project_by_key(root: &Path, project_key: &str) -> Result<Project> {
    validate_workspace(root)?;
    let repository = SqliteAppRepository::new(WorkspacePaths::new(root).app_db);
    let project = repository
        .get_project_by_key(project_key)
        .context("failed to load project metadata")?
        .ok_or_else(|| anyhow::anyhow!(CoreError::ProjectNotFound(project_key.to_owned())))?;
    if project.status != app_core::ProjectStatus::Active {
        bail!("project is not active: {project_key}");
    }
    Ok(project)
}

// ---------------------------------------------------------------------------
// Project service
// ---------------------------------------------------------------------------

pub(crate) fn project_service(
    project: &Project,
) -> Result<ProjectService<SqliteAppRepository, DuckDbAnalyticsEngine>> {
    let paths = ProjectPaths::new(&project.root, project.id);
    let repository = SqliteAppRepository::new(&paths.app_db);
    let mut analytics = DuckDbAnalyticsEngine::new();
    analytics
        .initialize(&paths)
        .map_err(anyhow::Error::from)
        .with_context(|| {
            format!(
                "failed to initialize analytics engine for {}",
                paths.project_duckdb.display()
            )
        })?;
    Ok(ProjectService::new(repository, analytics))
}

// ---------------------------------------------------------------------------
// Table name resolution
// ---------------------------------------------------------------------------

pub(crate) fn infer_table_name_from_csv(file: &Path) -> String {
    let stem = file
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("imported_table");
    sanitize_table_name_candidate(stem)
}

pub(crate) fn sanitize_table_name_candidate(candidate: &str) -> String {
    let mut table = String::new();
    let mut last_was_underscore = false;
    for ch in candidate.chars().flat_map(|ch| ch.to_lowercase()) {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            table.push(ch);
            last_was_underscore = false;
        } else if !last_was_underscore {
            table.push('_');
            last_was_underscore = true;
        }
    }
    let table = table.trim_matches('_').to_owned();
    let table = if table.is_empty() {
        "imported_table".to_owned()
    } else {
        table
    };
    if table.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        format!("table_{table}")
    } else {
        table
    }
}

pub(crate) fn resolve_import_table_name(
    project: &Project,
    file: &Path,
    table: Option<String>,
) -> Result<String> {
    resolve_import_table_name_with(project, file, table, |project, file| {
        infer_table_name_with_llm(project, file)
    })
}

pub(crate) fn resolve_import_table_name_with<F>(
    project: &Project,
    file: &Path,
    table: Option<String>,
    infer_table_name: F,
) -> Result<String>
where
    F: FnOnce(&Project, &Path) -> Result<String>,
{
    if let Some(table) = table {
        return Ok(table);
    }

    match infer_table_name(project, file) {
        Ok(table) => {
            let table = sanitize_table_name_candidate(&table);
            if table.is_empty() {
                Ok(infer_table_name_from_csv(file))
            } else {
                Ok(table)
            }
        }
        _ => Ok(infer_table_name_from_csv(file)),
    }
}

pub(crate) fn infer_table_name_with_llm(project: &Project, file: &Path) -> Result<String> {
    let paths = ProjectPaths::new(&project.root, project.id);
    let chat = detect_chat_provider(&project.root, &paths.app_db)?;
    let mut events = |_event: LlmStreamEvent| {};
    let response = chat
        .name_table(
            LlmNameTableRequest {
                table_name: file
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .map(ToOwned::to_owned),
                fields: vec![],
                context: Some(format!(
                    "file_name={}",
                    file.file_name()
                        .and_then(|value| value.to_str())
                        .unwrap_or_default()
                )),
            },
            &mut events,
        )
        .context("failed to infer table name with llm")?;

    let table_name = response.table_name.trim().to_owned();
    if table_name.is_empty() {
        bail!("llm returned empty table name");
    }
    Ok(table_name)
}

// ---------------------------------------------------------------------------
// Embeddings
// ---------------------------------------------------------------------------

pub(crate) fn compute_and_save_embeddings(project: &Project) -> Result<()> {
    let paths = ProjectPaths::new(&project.root, project.id);
    let workspace_paths = WorkspacePaths::new(&project.root);
    let provider = match llm::detect_embedding_provider(&workspace_paths.models_dir) {
        Some(p) => p,
        None => return Ok(()),
    };
    let mut repository = SqliteAppRepository::new(&paths.app_db);
    let catalog = repository
        .list_table_profiles(project.id)
        .context("failed to load catalog for embedding")?;
    if catalog.is_empty() {
        return Ok(());
    }
    let relationships = repository
        .list_relationships(project.id)
        .context("failed to load relationships for embedding")?;
    let embeddings = provider
        .compute_schema_embeddings(&catalog, &relationships)
        .context("failed to compute schema embeddings")?;
    repository
        .save_schema_embeddings(project.id, &embeddings)
        .context("failed to save schema embeddings")?;
    println!("computed {} schema embeddings", embeddings.len());
    Ok(())
}

// ---------------------------------------------------------------------------
// LLM / config
// ---------------------------------------------------------------------------

pub(crate) fn load_workspace_config(app_db: &Path) -> Result<WorkspaceConfig> {
    let connection = rusqlite::Connection::open(app_db).context("failed to open app db")?;
    let api_url: String = connection
        .query_row(
            "SELECT value FROM app_metadata WHERE key = 'api_url'",
            [],
            |row| row.get(0),
        )
        .unwrap_or_default();
    let api_key: String = connection
        .query_row(
            "SELECT value FROM app_metadata WHERE key = 'api_key'",
            [],
            |row| row.get(0),
        )
        .unwrap_or_default();
    let chat_model: String = connection
        .query_row(
            "SELECT value FROM app_metadata WHERE key = 'chat_model'",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| "gpt-4o-mini".to_owned());
    Ok(WorkspaceConfig {
        api_url,
        api_key,
        chat_model,
    })
}

pub(crate) fn detect_chat_provider(root: &Path, app_db: &Path) -> Result<ChatClient> {
    let config = load_workspace_config(app_db)?;
    let models_dir = WorkspacePaths::new(root).models_dir;

    // 1. API configured
    if !config.api_url.is_empty() && !config.api_key.is_empty() {
        let api_key =
            decrypt(&config.api_key).map_err(|e| anyhow::anyhow!("decrypt api key: {e}"))?;
        return Ok(llm::OpenAiChatClient::new(
            &config.api_url,
            &api_key,
            &config.chat_model,
        )?);
    }

    // 2. Embedded local HTTP LLM already running on localhost
    if llm::check_server_health(8080) {
        return Ok(llm::OpenAiChatClient::new(
            "http://127.0.0.1:8080/v1",
            "not-needed",
            &config.chat_model,
        )?);
    }

    // 3. Local model exists, but this entry point no longer auto-spawns a second binary.
    if llm::find_local_model(&models_dir).is_some() {
        bail!(
            "local model found, but embedded local HTTP LLM is not running; start `growthing` first"
        );
    }

    bail!(
        "no API config or local model found; run 'growthing init' to configure or place a GGUF in models/"
    )
}

// ---------------------------------------------------------------------------
// Table profiles
// ---------------------------------------------------------------------------

pub(crate) fn project_table_profiles(project: &Project) -> Result<Vec<app_core::TableProfile>> {
    let repository = SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
    repository
        .list_table_profiles(project.id)
        .context("failed to load table profiles")
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

pub(crate) fn run_analysis_for_table(root: &Path, project_key: &str, table_name: &str) {
    let project = match load_project_by_key(root, project_key) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("analysis skipped: {e}");
            return;
        }
    };
    let service = match project_service(&project) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("analysis skipped: {e}");
            return;
        }
    };

    match service.analyze_table(table_name, project.id, None) {
        Ok(table_report) => {
            let rel_report = service
                .analyze_relationships(project.id, None)
                .unwrap_or_else(|_| relationship_analyzer::RelationshipAnalysisReport {
                    suggestions: Vec::new(),
                });
            let report = analysis_report::format_analysis_report(&[table_report], &rel_report);
            println!("\n{report}");
        }
        Err(e) => eprintln!("analysis failed: {e}"),
    }
}
