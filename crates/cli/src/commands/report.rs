use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::application::ReportService;
use app_core::{Project, ProjectPaths};
use sqlite::SqliteAppRepository;

use crate::helpers;

#[cfg(test)]
pub(crate) fn report_export(root: PathBuf, output: PathBuf) -> Result<()> {
    let project = helpers::load_project(&root)?;
    report_export_loaded_project(project, output)
}

pub(crate) fn report_export_for_project(
    root: PathBuf,
    project_key: String,
    output: PathBuf,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    report_export_loaded_project(project, output)
}

fn report_export_loaded_project(project: Project, output: PathBuf) -> Result<()> {
    let repository = SqliteAppRepository::new(ProjectPaths::new(&project.root, project.id).app_db);
    let service = ReportService::new(repository);
    let markdown = service
        .export_markdown(&project)
        .map_err(anyhow::Error::from)
        .context("failed to render report markdown")?;
    if let Some(parent) = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output dir {}", parent.display()))?;
    }
    std::fs::write(&output, markdown)
        .with_context(|| format!("failed to write {}", output.display()))?;
    println!("exported report to {}", output.display());
    Ok(())
}
