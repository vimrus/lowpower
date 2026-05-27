//! Import and data management commands.
//!
//! Provides CLI functions for importing CSV files, directories, syncing
//! databases, and related utilities.

use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::{
    AppRepository, DataSourceId, DbConnectionConfig, ImportCsvRequest, ImportDirectoryRequest,
    ImportFileRequest, ImportProgress, Project, SourceKind, SyncDatabaseRequest, WorkspacePaths,
};
use sqlite::SqliteAppRepository;

use crate::helpers;

// ---------------------------------------------------------------------------
// Import CSV (test only)
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn import_csv(root: PathBuf, file: PathBuf, table: String) -> Result<()> {
    let project = helpers::load_project(&root)?;
    import_csv_for_loaded_project(project, file, table)
}

// ---------------------------------------------------------------------------
// Import CSV for project
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) fn import_csv_for_project(
    root: PathBuf,
    project_key: String,
    file: PathBuf,
    table: Option<String>,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let table = helpers::resolve_import_table_name(&project, &file, table)?;
    helpers::validate_table_name(&table)?;
    import_csv_for_loaded_project(project, file, table)
}

pub(crate) fn import_csv_for_loaded_project(
    project: Project,
    file: PathBuf,
    table: String,
) -> Result<()> {
    let mut service = helpers::project_service(&project)?;
    let request = ImportCsvRequest {
        project_id: project.id,
        source_path: file,
        table_name: table,
    };

    let mut progress = |event: ImportProgress| {
        println!("[{}] {}", event.stage, event.message);
    };

    match service.import_csv(request, &mut progress) {
        Ok(response) => {
            println!(
                "import registered for table `{}`",
                response.source.table_name
            );
            if let Err(error) = helpers::compute_and_save_embeddings(&project) {
                eprintln!("warning: failed to compute schema embeddings: {error}");
            }
            Ok(())
        }
        Err(error) => Err(error).context("failed to import CSV"),
    }
}

// ---------------------------------------------------------------------------
// Import file
// ---------------------------------------------------------------------------

pub(crate) fn import_file_for_project(
    root: PathBuf,
    project_key: String,
    file: PathBuf,
    table: Option<String>,
    watch: bool,
    run_analyze: bool,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let table = helpers::resolve_import_table_name(&project, &file, table)?;
    helpers::validate_table_name(&table)?;
    import_file_for_loaded_project(project, file, table.clone(), watch)?;
    if run_analyze {
        helpers::run_analysis_for_table(&root, &project_key, &table);
    }
    Ok(())
}

pub(crate) fn import_file_for_loaded_project(
    project: Project,
    file: PathBuf,
    table: String,
    watch: bool,
) -> Result<()> {
    let mut service = helpers::project_service(&project)?;
    let request = ImportFileRequest {
        project_id: project.id,
        source_path: file,
        table_name: table,
        source_kind: SourceKind::File,
        is_watched: watch,
    };
    let mut progress = vec![];
    let response = service
        .import_file(request, &mut |p| progress.push(p))
        .context("failed to import file")?;
    println!(
        "imported {} rows into table \"{}\"{}",
        response
            .source
            .row_count
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".to_owned()),
        response.source.table_name,
        if watch { " (watching)" } else { "" },
    );
    if watch {
        println!(
            "use `growthing check --table {}` to detect changes",
            response.source.table_name
        );
    }
    helpers::compute_and_save_embeddings(&project)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Import directory
// ---------------------------------------------------------------------------

pub(crate) fn import_directory_for_project(
    root: PathBuf,
    project_key: String,
    dir: PathBuf,
    table: String,
    watch: bool,
    recursive: bool,
    run_analyze: bool,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    helpers::validate_table_name(&table)?;

    let mut service = helpers::project_service(&project)?;
    let request = ImportDirectoryRequest {
        project_id: project.id,
        dir_path: dir,
        table_name: table.clone(),
        recursive,
        is_watched: watch,
    };
    let mut progress = vec![];
    let response = service
        .import_directory(request, &mut |p| progress.push(p))
        .context("failed to import directory")?;
    println!(
        "imported {} rows into table \"{}\"{}",
        response
            .source
            .row_count
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".to_owned()),
        response.source.table_name,
        if watch { " (watching)" } else { "" },
    );
    if watch {
        println!(
            "use `growthing check --table {}` to detect changes",
            response.source.table_name
        );
    }
    helpers::compute_and_save_embeddings(&project)?;
    if run_analyze {
        helpers::run_analysis_for_table(&root, &project_key, &table);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sync database
// ---------------------------------------------------------------------------

pub(crate) fn sync_database_for_project(
    root: PathBuf,
    project_key: String,
    table: String,
    db_type: String,
    db_host: String,
    db_port: u16,
    db_name: String,
    db_user: String,
    db_password: String,
    db_ssl: bool,
    run_analyze: bool,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    helpers::validate_table_name(&table)?;

    let encrypted_password = app_core::encrypt(&db_password);
    let config = DbConnectionConfig {
        id: DataSourceId::new(),
        table_name: table.clone(),
        db_type,
        host: db_host,
        port: db_port,
        database_name: db_name,
        username: db_user,
        password_encrypted: encrypted_password,
        ssl: db_ssl,
        created_at: None,
        updated_at: None,
    };

    let mut service = helpers::project_service(&project)?;
    let request = SyncDatabaseRequest {
        project_id: project.id,
        table_name: table.clone(),
        config: config.clone(),
    };
    let mut progress = vec![];
    let response = service
        .sync_database(request, &mut |p| progress.push(p))
        .context("failed to sync database")?;
    println!(
        "synced {} rows into table \"{}\"",
        response
            .source
            .row_count
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".to_owned()),
        response.source.table_name,
    );

    let mut repository = SqliteAppRepository::new(&WorkspacePaths::new(&root).app_db);
    repository
        .save_db_connection(project.id, &config)
        .context("failed to save db connection config")?;

    helpers::compute_and_save_embeddings(&project)?;
    if run_analyze {
        helpers::run_analysis_for_table(&root, &project_key, &table);
    }
    Ok(())
}
