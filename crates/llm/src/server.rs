use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub struct LlamaServerGuard {
    child: Child,
}

impl LlamaServerGuard {
    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for LlamaServerGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Check whether the llama-server at the given port is alive.
pub fn check_server_health(port: u16) -> bool {
    let url = format!("http://127.0.0.1:{port}/health");
    reqwest::blocking::Client::new()
        .get(&url)
        .timeout(Duration::from_secs(2))
        .send()
        .is_ok_and(|r| r.status().is_success())
}

/// Wait up to `timeout` seconds for the llama-server to become responsive.
pub fn wait_for_server(port: u16, timeout_secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    while Instant::now() < deadline {
        if check_server_health(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    false
}

/// Locate the `llama-server` binary.
///
/// Looks in order:
///   1. Same directory as the model file (bundled distribution)
///   2. `llama-server` on `PATH`
pub fn find_llama_server_binary(model_path: &Path) -> Option<PathBuf> {
    if let Some(dir) = model_path.parent() {
        let bundled = dir.join("llama-server");
        if bundled.exists() {
            return Some(bundled);
        }
    }
    which::which("llama-server").ok()
}

/// Spawn a llama-server process. The server runs independently and
/// outlives this process — the OS cleans it up on parent exit.
/// Use [`wait_for_server`] to block until it is ready.
pub fn spawn_llama_server(
    model_path: &Path,
    port: u16,
    n_ctx: u32,
    n_gpu_layers: u32,
) -> Result<(), String> {
    let binary = find_llama_server_binary(model_path)
        .ok_or_else(|| "llama-server binary not found".to_owned())?;

    let _child = Command::new(&binary)
        .arg("--model")
        .arg(model_path)
        .arg("--port")
        .arg(port.to_string())
        .arg("--ctx-size")
        .arg(n_ctx.to_string())
        .arg("--n-gpu-layers")
        .arg(n_gpu_layers.to_string())
        .arg("--host")
        .arg("127.0.0.1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start llama-server: {e}"))?;

    Ok(())
}

pub fn spawn_managed_llama_server(
    model_path: &Path,
    port: u16,
    n_ctx: u32,
    n_gpu_layers: u32,
) -> Result<LlamaServerGuard, String> {
    let binary = find_llama_server_binary(model_path)
        .ok_or_else(|| "llama-server binary not found".to_owned())?;

    let child = Command::new(&binary)
        .arg("--model")
        .arg(model_path)
        .arg("--port")
        .arg(port.to_string())
        .arg("--ctx-size")
        .arg(n_ctx.to_string())
        .arg("--n-gpu-layers")
        .arg(n_gpu_layers.to_string())
        .arg("--host")
        .arg("127.0.0.1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start llama-server: {e}"))?;

    Ok(LlamaServerGuard { child })
}
