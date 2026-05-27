use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use app_core::{
    AppRepository, CoreError, Project, ProjectBootstrapper, ProjectPaths, ProjectService,
    WorkspacePaths, encrypt,
};
use duckdb::DuckDbAnalyticsEngine;
use sqlite::SqliteAppRepository;

use crate::helpers;

// ---------------------------------------------------------------------------
// User prompts
// ---------------------------------------------------------------------------

pub(crate) fn prompt(msg: &str) -> String {
    use std::io::{self, Write};
    print!("{msg}");
    let _ = io::stdout().flush();
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input);
    input.trim().to_owned()
}

pub(crate) fn prompt_with_default(msg: &str, default: &str) -> String {
    use std::io::{self, Write};
    print!("{msg} [{default}]: ");
    let _ = io::stdout().flush();
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input);
    let trimmed = input.trim().to_owned();
    if trimmed.is_empty() {
        default.to_owned()
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// Workspace initialization
// ---------------------------------------------------------------------------

pub(crate) fn init_workspace(root: PathBuf) -> Result<()> {
    std::fs::create_dir_all(&root)
        .with_context(|| format!("failed to create workspace root {}", root.display()))?;

    let workspace_paths = WorkspacePaths::new(&root);
    if workspace_paths.app_db.exists() {
        bail!(
            "workspace already initialized: {}",
            workspace_paths.app_db.display()
        );
    }

    std::fs::create_dir_all(&workspace_paths.data_dir).with_context(|| {
        format!(
            "failed to create data dir {}",
            workspace_paths.data_dir.display()
        )
    })?;
    std::fs::create_dir_all(&workspace_paths.models_dir).with_context(|| {
        format!(
            "failed to create models dir {}",
            workspace_paths.models_dir.display()
        )
    })?;

    let mut repository = SqliteAppRepository::new(&workspace_paths.app_db);
    repository
        .initialize_workspace(&app_core::Workspace { root: root.clone() })
        .context("failed to initialize workspace metadata")?;

    println!();
    println!("Choose model backend:");
    println!("  [1] API (OpenAI-compatible service)");
    println!("  [2] Local model (GGUF)");
    let choice = prompt("Enter 1 or 2: ");

    match choice.trim() {
        "2" => setup_local_backend(&workspace_paths.models_dir)?,
        _ => setup_api_backend(&workspace_paths.app_db)?,
    }

    println!();
    println!("initialized workspace at {}", root.display());
    println!("app database: {}", workspace_paths.app_db.display());
    println!("data directory: {}", workspace_paths.data_dir.display());
    println!("models directory: {}", workspace_paths.models_dir.display());
    Ok(())
}

fn setup_api_backend(app_db: &Path) -> Result<()> {
    let api_url = prompt("API URL (e.g. https://api.openai.com/v1): ");
    let api_key = prompt("API Key: ");
    if api_url.is_empty() || api_key.is_empty() {
        println!("API config skipped -- no backend configured.");
        return Ok(());
    }
    let chat_model = prompt_with_default("Chat Model", "gpt-4o-mini");
    save_workspace_config(app_db, &api_url, &api_key, &chat_model)?;
    println!("API configuration saved.");
    Ok(())
}

fn setup_local_backend(models_dir: &Path) -> Result<()> {
    println!();
    println!("Local backend requires a GGUF model file in:");
    println!("  {}", models_dir.display());
    println!();
    println!("Recommended models (Q4_K_M quantization):");
    println!("  Qwen3-4B-Instruct-2507 / Gemma 4 E4B");
    println!();
    let _ = prompt("Download the model, then press Enter to continue...");

    match llm::find_local_model(models_dir) {
        Some(path) => println!(
            "  ✓ model: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ),
        None => bail!(
            "No .gguf model found in {} -- download a GGUF file and re-run init.",
            models_dir.display()
        ),
    }
    println!("Local backend ready.");
    Ok(())
}

pub(crate) fn save_workspace_config(
    app_db: &Path,
    api_url: &str,
    api_key: &str,
    chat_model: &str,
) -> Result<()> {
    let connection = rusqlite::Connection::open(app_db).context("failed to open app db")?;
    let encrypted_key = encrypt(api_key);
    for (key, value) in [
        ("api_url", api_url),
        ("api_key", &encrypted_key),
        ("chat_model", chat_model),
    ] {
        connection
            .execute(
                "INSERT INTO app_metadata (key, value, updated_at) VALUES (?1, ?2, CURRENT_TIMESTAMP)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = CURRENT_TIMESTAMP",
                rusqlite::params![key, value],
            )
            .context("failed to save api config")?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Project management
// ---------------------------------------------------------------------------

pub(crate) fn create_project(root: PathBuf, project_key: String) -> Result<Project> {
    helpers::validate_project_key(&project_key)?;
    helpers::validate_workspace(&root)?;

    let workspace_paths = WorkspacePaths::new(&root);
    let repository = SqliteAppRepository::new(&workspace_paths.app_db);
    if repository
        .get_project_by_key(&project_key)
        .context("failed to check project key")?
        .is_some()
    {
        bail!("project already exists: {project_key}");
    }

    let project = ProjectBootstrapper::build(project_key.clone(), &root);
    let paths = ProjectPaths::new(&root, project.id);
    std::fs::create_dir_all(&paths.imports_dir).with_context(|| {
        format!(
            "failed to create imports dir {}",
            paths.imports_dir.display()
        )
    })?;
    std::fs::create_dir_all(&paths.reports_dir).with_context(|| {
        format!(
            "failed to create reports dir {}",
            paths.reports_dir.display()
        )
    })?;

    let analytics = DuckDbAnalyticsEngine::new();
    let mut service = ProjectService::new(repository, analytics);
    let project = service
        .init_project(project)
        .map_err(anyhow::Error::from)
        .context("failed to initialize project services")?;

    println!("created project `{}`", project.key);
    println!("analytics database: {}", paths.project_duckdb.display());
    Ok(project)
}

pub(crate) fn list_projects(root: PathBuf) -> Result<()> {
    helpers::validate_workspace(&root)?;
    let repository = SqliteAppRepository::new(WorkspacePaths::new(&root).app_db);
    let projects = repository
        .list_projects()
        .context("failed to load project list")?;
    for project in projects {
        println!("{} | {} | {}", project.key, project.id, project.name);
    }
    Ok(())
}

pub(crate) fn delete_project_command(
    root: PathBuf,
    project_key: String,
    purge: bool,
) -> Result<()> {
    helpers::validate_workspace(&root)?;
    let mut repository = SqliteAppRepository::new(WorkspacePaths::new(&root).app_db);
    let project = repository
        .get_project_by_key(&project_key)
        .context("failed to load project")?
        .ok_or_else(|| anyhow::anyhow!(CoreError::ProjectNotFound(project_key.clone())))?;
    if purge {
        repository
            .purge_project(&project_key)
            .context("failed to purge project")?;
        let paths = ProjectPaths::new(&root, project.id);
        if paths.project_dir.exists() {
            std::fs::remove_dir_all(&paths.project_dir).with_context(|| {
                format!(
                    "failed to remove project data dir {}",
                    paths.project_dir.display()
                )
            })?;
        }
        println!("purged project `{project_key}`");
    } else {
        repository
            .delete_project(&project_key)
            .context("failed to delete project")?;
        println!("deleted project `{project_key}`");
    }
    Ok(())
}
