use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::{AnalyticsEngine, ProjectPaths};
use duckdb::DuckDbAnalyticsEngine;

use crate::helpers;

pub(crate) fn drop_table_command(root: PathBuf, project_key: String, table: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let paths = ProjectPaths::new(&project.root, project.id);
    let mut analytics = DuckDbAnalyticsEngine::new();
    analytics
        .initialize(&paths)
        .context("failed to initialize analytics engine")?;
    analytics
        .drop_table(&table)
        .context("failed to drop table")?;
    println!("dropped table `{table}` from project `{project_key}`");
    Ok(())
}
