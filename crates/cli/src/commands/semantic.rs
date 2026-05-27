use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::{Project, SemanticRoleKind, SemanticService};

use crate::helpers;

// ---------------------------------------------------------------------------
// Print helpers
// ---------------------------------------------------------------------------

fn print_semantic_suggestions(suggestions: &[app_core::SemanticSuggestion]) {
    for suggestion in suggestions {
        println!(
            "{} | {} | suggested={} | confirmed={} | reason={}",
            suggestion.column_name,
            suggestion.data_type,
            suggestion.suggested_role,
            suggestion
                .confirmed_role
                .as_ref()
                .map(|role| role.to_string())
                .unwrap_or_else(|| "-".to_owned()),
            suggestion.reason
        );
    }
}

fn parse_semantic_role(role: &str) -> Result<SemanticRoleKind> {
    role.parse().map_err(|error: String| anyhow::anyhow!(error))
}

// ---------------------------------------------------------------------------
// Semantic list
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn semantic_list(root: PathBuf, table: Option<String>) -> Result<()> {
    let project = helpers::load_project(&root)?;
    semantic_list_for_loaded_project(project, table)
}

pub(crate) fn semantic_list_for_project(
    root: PathBuf,
    project_key: String,
    table: Option<String>,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    semantic_list_for_loaded_project(project, table)
}

fn semantic_list_for_loaded_project(project: Project, table: Option<String>) -> Result<()> {
    let service = helpers::project_service(&project)?;
    let (repository, analytics) = service.into_parts();
    let mut service = SemanticService::new(repository, analytics);

    if let Some(table) = table {
        let suggestions = service
            .list_semantic_suggestions(project.id, &table)
            .map_err(anyhow::Error::from)
            .with_context(|| format!("failed to list semantic suggestions for `{table}`"))?;

        println!("table: {table}");
        print_semantic_suggestions(&suggestions);
        return Ok(());
    }

    let catalog = helpers::project_table_profiles(&project)?;
    if catalog.is_empty() {
        anyhow::bail!("no table profiles available for the current project");
    }

    for (index, profile) in catalog.iter().enumerate() {
        let suggestions = service
            .list_semantic_suggestions(project.id, &profile.table_name)
            .map_err(anyhow::Error::from)
            .with_context(|| {
                format!(
                    "failed to list semantic suggestions for `{}`",
                    profile.table_name
                )
            })?;

        if index > 0 {
            println!();
        }
        println!("table: {}", profile.table_name);
        print_semantic_suggestions(&suggestions);
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Semantic confirm
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn semantic_confirm(
    root: PathBuf,
    table: String,
    column: String,
    role: String,
) -> Result<()> {
    let project = helpers::load_project(&root)?;
    semantic_confirm_for_loaded_project(project, table, column, role)
}

pub(crate) fn semantic_confirm_for_project(
    root: PathBuf,
    project_key: String,
    table: String,
    column: String,
    role: String,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    semantic_confirm_for_loaded_project(project, table, column, role)
}

fn semantic_confirm_for_loaded_project(
    project: Project,
    table: String,
    column: String,
    role: String,
) -> Result<()> {
    let service = helpers::project_service(&project)?;
    let (repository, analytics) = service.into_parts();
    let mut service = SemanticService::new(repository, analytics);
    let role = parse_semantic_role(&role)?;
    let role_display = role.to_string();
    service
        .confirm_semantic_role(project.id, &table, &column, role)
        .map_err(anyhow::Error::from)
        .with_context(|| format!("failed to confirm semantic role for {table}.{column}"))?;
    println!("confirmed {}.{} as {}", table, column, role_display);
    Ok(())
}

// ---------------------------------------------------------------------------
// Semantic reject
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn semantic_reject(root: PathBuf, table: String, column: String) -> Result<()> {
    let project = helpers::load_project(&root)?;
    semantic_reject_for_loaded_project(project, table, column)
}

pub(crate) fn semantic_reject_for_project(
    root: PathBuf,
    project_key: String,
    table: String,
    column: String,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    semantic_reject_for_loaded_project(project, table, column)
}

fn semantic_reject_for_loaded_project(
    project: Project,
    table: String,
    column: String,
) -> Result<()> {
    let service = helpers::project_service(&project)?;
    let (repository, analytics) = service.into_parts();
    let mut service = SemanticService::new(repository, analytics);
    service
        .reject_semantic_role(project.id, &table, &column)
        .map_err(anyhow::Error::from)
        .with_context(|| format!("failed to reject semantic role for {table}.{column}"))?;
    println!("rejected {}.{}", table, column);
    Ok(())
}
