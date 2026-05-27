use std::path::PathBuf;

use anyhow::{Result, bail};

const SERVER_PORT: u16 = 8080;

fn find_model(root: &std::path::Path) -> Result<PathBuf> {
    let models_dir = app_core::WorkspacePaths::new(root).models_dir;
    llm::find_local_model(&models_dir)
        .ok_or_else(|| anyhow::anyhow!("no GGUF model found in {}", models_dir.display()))
}

pub(crate) fn llm_start(root: PathBuf) -> Result<()> {
    if llm::check_server_health(SERVER_PORT) {
        println!("embedded local LLM HTTP is already running on port {SERVER_PORT}");
        return Ok(());
    }

    if find_model(&root).is_ok() {
        bail!(
            "embedded local LLM HTTP only starts inside the main growthing process; run `growthing`"
        );
    }
    bail!("no GGUF model found in workspace models directory")
}

pub(crate) fn llm_stop() -> Result<()> {
    if !llm::check_server_health(SERVER_PORT) {
        println!("embedded local LLM HTTP is not running");
        return Ok(());
    }

    let client = reqwest::blocking::Client::new();
    match client
        .post(format!("http://127.0.0.1:{SERVER_PORT}/v1/shutdown"))
        .timeout(std::time::Duration::from_secs(5))
        .send()
    {
        Ok(_) => {
            println!("shutdown request sent to embedded local LLM HTTP");
        }
        Err(_) => {
            bail!("failed to send shutdown request to embedded local LLM HTTP");
        }
    }
    Ok(())
}

pub(crate) fn llm_restart(root: PathBuf) -> Result<()> {
    llm_stop()?;
    std::thread::sleep(std::time::Duration::from_secs(2));
    llm_start(root)
}
