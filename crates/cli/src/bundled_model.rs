use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use app_core::WorkspacePaths;

include!(concat!(env!("OUT_DIR"), "/bundled_model.rs"));

pub(crate) fn ensure_bundled_model(root: &Path) -> Result<()> {
    let Some(model_name) = BUNDLED_MODEL_NAME else {
        return Ok(());
    };
    let Some(model_bytes) = BUNDLED_MODEL_BYTES else {
        return Ok(());
    };

    let models_dir = WorkspacePaths::new(root).models_dir;
    if llm::find_local_model(&models_dir).is_some() {
        return Ok(());
    }

    fs::create_dir_all(&models_dir)
        .with_context(|| format!("create models directory {}", models_dir.display()))?;

    let model_path = models_dir.join(model_name);
    if model_path.is_file() {
        return Ok(());
    }

    let partial_path = model_path.with_extension("gguf.part");
    fs::write(&partial_path, model_bytes)
        .with_context(|| format!("write bundled model {}", partial_path.display()))?;
    fs::rename(&partial_path, &model_path).with_context(|| {
        format!(
            "move bundled model into place {} -> {}",
            partial_path.display(),
            model_path.display()
        )
    })?;
    println!("Restored bundled GGUF to {}", model_path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn ensure_bundled_model_restores_when_present() {
        let root = temp_root();
        ensure_bundled_model(&root).unwrap();
        let models_dir = WorkspacePaths::new(&root).models_dir;
        if let Some(model_name) = BUNDLED_MODEL_NAME {
            assert!(models_dir.join(model_name).is_file());
        } else {
            assert!(!models_dir.exists());
        }
        std::fs::remove_dir_all(root).ok();
    }

    fn temp_root() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "growthing-cli-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
}
