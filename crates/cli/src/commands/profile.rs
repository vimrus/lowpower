use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use app_core::{AnalyticsEngine, Project, ProjectPaths};
use duckdb::DuckDbAnalyticsEngine;

use crate::helpers;

pub(crate) fn print_table_profile_summary(profile: &app_core::TableProfile) {
    println!(
        "- {} | rows={} | fields={}",
        profile.table_name,
        profile
            .estimated_rows
            .map(|value| value.to_string())
            .unwrap_or_else(|| "-".to_owned()),
        profile.fields.len()
    );
    if !profile.fields.is_empty() {
        let columns = profile
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .take(6)
            .collect::<Vec<_>>()
            .join(", ");
        println!("  columns: {columns}");
    }
}

// ---------------------------------------------------------------------------
// Profile table
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn profile_table(root: PathBuf, table: Option<String>) -> Result<()> {
    let project = helpers::load_project(&root)?;
    profile_loaded_project_table(project, table)
}

pub(crate) fn profile_table_for_project(
    root: PathBuf,
    project_key: String,
    table: Option<String>,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    profile_loaded_project_table(project, table)
}

fn profile_loaded_project_table(project: Project, table: Option<String>) -> Result<()> {
    if let Some(table) = table {
        return profile_loaded_project_table_by_name(project, table);
    }

    let catalog = helpers::project_table_profiles(&project)?;
    if catalog.is_empty() {
        bail!("no table profiles available for the current project");
    }

    println!("project: {}", project.key);
    println!("table profiles:");
    for profile in catalog {
        print_table_profile_summary(&profile);
    }
    Ok(())
}

fn profile_loaded_project_table_by_name(project: Project, table: String) -> Result<()> {
    let paths = ProjectPaths::new(&project.root, project.id);

    if !paths.project_duckdb.exists() {
        bail!("project.duckdb missing: {}", paths.project_duckdb.display());
    }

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
    let profile = analytics
        .profile_table(&table, 10_000)
        .map_err(anyhow::Error::from)
        .with_context(|| format!("failed to profile table `{table}`"))?;

    if profile.fields.is_empty() {
        bail!("table not found: `{table}`");
    }

    println!("table: {}", profile.table_name);
    if let Some(rows) = profile.estimated_rows {
        println!("estimated rows: {rows}");
    }
    for field in profile.fields {
        println!("field: {}", field.name);
        println!("  type: {}", field.data_type);
        if let Some(null_ratio) = field.null_ratio {
            println!("  null ratio: {:.4}", null_ratio);
        }
        if let Some(distinct) = field.estimated_distinct_count {
            println!("  estimated distinct count: {distinct}");
        }
        if !field.top_values.is_empty() {
            println!("  top values: {}", field.top_values.join(", "));
        }
    }

    Ok(())
}
