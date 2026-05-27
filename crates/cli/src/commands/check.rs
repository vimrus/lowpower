use std::path::PathBuf;

use anyhow::{Context, Result};
use app_core::SourceKind;

use crate::helpers;

pub(crate) fn check_for_updates_command(
    root: PathBuf,
    project_key: String,
    table: Option<String>,
) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    let mut service = helpers::project_service(&project)?;
    let mut progress = vec![];

    if let Some(table_name) = table {
        let result = service
            .check_for_updates(
                &table_name,
                &PathBuf::new(),
                SourceKind::Directory,
                true,
                &mut |p| progress.push(p),
            )
            .context("failed to check for updates")?;
        if result.added_files.is_empty() && result.removed_files.is_empty() {
            println!("table \"{}\": no changes detected", result.table_name);
        } else {
            if !result.added_files.is_empty() {
                println!(
                    "table \"{}\": {} new file(s):",
                    result.table_name,
                    result.added_files.len()
                );
                for f in &result.added_files {
                    println!("  + {f}");
                }
            }
            if !result.removed_files.is_empty() {
                println!(
                    "table \"{}\": {} removed file(s):",
                    result.table_name,
                    result.removed_files.len()
                );
                for f in &result.removed_files {
                    println!("  - {f}");
                }
            }
            helpers::run_analysis_for_table(&root, &project_key, &result.table_name);
        }
    } else {
        println!("checking all watched tables... (not yet implemented)");
    }
    Ok(())
}
