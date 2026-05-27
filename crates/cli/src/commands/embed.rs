use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::helpers;

pub(crate) fn embed_command(root: PathBuf, project_key: String) -> Result<()> {
    let project = helpers::load_project_by_key(&root, &project_key)?;
    helpers::compute_and_save_embeddings(&project).context("failed to compute schema embeddings")
}
