use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;

use app_core::CoreError;
use async_openai::types::chat::{CreateChatCompletionRequest, CreateChatCompletionResponse};
use async_openai::types::embeddings::{CreateEmbeddingRequest, CreateEmbeddingResponse};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use tokio::runtime::Builder;
use tokio::sync::oneshot;

use crate::local_runtime::{LocalLlmConfig, LocalLlmHandle};

pub struct LocalHttpServiceGuard {
    shutdown_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    join_handle: Option<thread::JoinHandle<()>>,
}

#[derive(Clone)]
struct LocalHttpState {
    llm: Arc<LocalLlmHandle>,
    shutdown_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl LocalHttpServiceGuard {
    pub fn start(config: LocalLlmConfig, port: u16) -> Result<Self, CoreError> {
        let llm = Arc::new(LocalLlmHandle::start(config)?);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let shutdown_tx = Arc::new(Mutex::new(Some(shutdown_tx)));
        let shutdown_tx_for_thread = shutdown_tx.clone();
        let join_handle = thread::Builder::new()
            .name("growthing-local-llm-http".to_owned())
            .spawn(move || run_local_http(llm, shutdown_tx_for_thread, port, shutdown_rx))
            .map_err(|error| {
                CoreError::Llm(format!("failed to spawn local http server: {error}"))
            })?;

        Ok(Self {
            shutdown_tx,
            join_handle: Some(join_handle),
        })
    }
}

impl Drop for LocalHttpServiceGuard {
    fn drop(&mut self) {
        if let Some(shutdown_tx) = self
            .shutdown_tx
            .lock()
            .expect("local http shutdown mutex")
            .take()
        {
            let _ = shutdown_tx.send(());
        }
        if let Some(join_handle) = self.join_handle.take() {
            let _ = join_handle.join();
        }
    }
}

fn run_local_http(
    llm: Arc<LocalLlmHandle>,
    shutdown_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    port: u16,
    shutdown_rx: oneshot::Receiver<()>,
) {
    let runtime = match Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("failed to build local llm http runtime: {error}");
            return;
        }
    };

    runtime.block_on(async move {
        let state = LocalHttpState { llm, shutdown_tx };
        let router = Router::new()
            .route("/health", get(health))
            .route("/v1/chat/completions", post(chat_completions))
            .route("/v1/embeddings", post(embeddings))
            .route("/v1/shutdown", post(shutdown))
            .with_state(state);
        let addr: SocketAddr = format!("127.0.0.1:{port}")
            .parse()
            .expect("local llm http bind addr");
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("failed to bind local llm http server at {addr}: {error}");
                return;
            }
        };

        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        if let Err(error) = server.await {
            eprintln!("local llm http server error: {error}");
        }
    });
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn chat_completions(
    State(state): State<LocalHttpState>,
    Json(request): Json<CreateChatCompletionRequest>,
) -> Result<Json<CreateChatCompletionResponse>, (StatusCode, Json<ErrorBody>)> {
    state.llm.chat(request).map(Json).map_err(internal_error)
}

async fn embeddings(
    State(state): State<LocalHttpState>,
    Json(request): Json<CreateEmbeddingRequest>,
) -> Result<Json<CreateEmbeddingResponse>, (StatusCode, Json<ErrorBody>)> {
    state
        .llm
        .embedding(request)
        .map(Json)
        .map_err(internal_error)
}

async fn shutdown(State(state): State<LocalHttpState>) -> Json<serde_json::Value> {
    if let Some(shutdown_tx) = state
        .shutdown_tx
        .lock()
        .expect("local http shutdown mutex")
        .take()
    {
        let _ = shutdown_tx.send(());
    }
    Json(serde_json::json!({ "status": "ok" }))
}

fn internal_error(error: String) -> (StatusCode, Json<ErrorBody>) {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(ErrorBody { error }))
}
