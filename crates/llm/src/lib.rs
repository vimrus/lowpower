mod embedding;
mod local_http;
mod local_runtime;
mod openai_client;
pub mod protocol_decoder;
mod repair;
pub mod server;
pub mod small_model_prompt;
mod sql_first;

pub use embedding::{ApiEmbeddingProvider, detect_embedding_provider, find_local_model};
pub use local_http::LocalHttpServiceGuard;
pub use local_runtime::{LocalLlmConfig, LocalLlmHandle, local_model_config};
pub use openai_client::{OpenAiAgentPlanner, OpenAiChatClient};
pub use server::{
    LlamaServerGuard, check_server_health, find_llama_server_binary, spawn_llama_server,
    spawn_managed_llama_server, wait_for_server,
};
pub use sql_first::{
    QueryIntentVerificationRequest, QueryIntentVerificationResponse, SqlDraftRequest,
    SqlRepairDraftRequest,
};

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::LlmClient;
    use uuid::Uuid;

    #[test]
    fn openai_client_is_clone() {
        let client =
            OpenAiChatClient::new("http://localhost", "key", "model").expect("create client");
        let _clone = client.clone();
    }

    #[test]
    fn summarise_reports_not_implemented() {
        let client =
            OpenAiChatClient::new("http://localhost", "key", "model").expect("create client");
        let result = client.summarize(
            app_core::LlmSummarizeRequest {
                question: "test".to_owned(),
                context: "test".to_owned(),
            },
            &mut |_| {},
        );
        assert!(result.is_err());
    }

    #[test]
    fn detects_no_local_model_when_dir_empty() {
        let dir = std::env::temp_dir().join(format!("growthing-embed-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let result = crate::embedding::find_local_model(&dir);
        std::fs::remove_dir_all(&dir).ok();
        assert!(result.is_none());
    }

    #[test]
    fn detects_arbitrary_gguf_local_model() {
        let dir = std::env::temp_dir().join(format!("growthing-embed-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = dir.join("Prem-3B-Instruct-Q4.gguf");
        std::fs::write(&model, b"").unwrap();

        let result = crate::embedding::find_local_model(&dir);

        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(result, Some(model));
    }
}
