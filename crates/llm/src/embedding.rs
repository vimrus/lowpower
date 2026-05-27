use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_core::{
    CoreError, CoreResult, Relationship, SchemaEmbedding, SchemaEmbeddingType, SchemaRetriever,
    TableProfile,
};
use async_openai::Client;
use async_openai::config::OpenAIConfig;
use async_openai::types::embeddings::{CreateEmbeddingRequestArgs, EmbeddingInput};

/// Embedding provider using OpenAI-compatible /v1/embeddings.
/// Works with both real API endpoints and the embedded local HTTP service.
#[derive(Debug, Clone)]
pub struct ApiEmbeddingProvider {
    client: Arc<Client<OpenAIConfig>>,
    model_name: Arc<str>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl ApiEmbeddingProvider {
    pub fn new(api_url: &str, api_key: &str, model_name: &str) -> CoreResult<Self> {
        let config = OpenAIConfig::default()
            .with_api_base(api_url)
            .with_api_key(api_key);
        let client = Client::with_config(config);
        let runtime = tokio::runtime::Runtime::new()
            .map_err(|error| CoreError::Llm(format!("failed to create tokio runtime: {error}")))?;
        Ok(Self {
            client: Arc::new(client),
            model_name: Arc::from(model_name),
            runtime: Arc::new(runtime),
        })
    }

    fn embed_text_api(&self, text: &str) -> CoreResult<Vec<f32>> {
        let request = CreateEmbeddingRequestArgs::default()
            .model(self.model_name.as_ref())
            .input(EmbeddingInput::String(text.to_owned()))
            .build()
            .map_err(|e| CoreError::Llm(format!("build embedding request: {e}")))?;
        let client = self.client.clone();
        let response = self
            .runtime
            .block_on(async move { client.embeddings().create(request).await })
            .map_err(|error| CoreError::Llm(format!("embedding API error: {error}")))?;
        let vec = response
            .data
            .into_iter()
            .next()
            .map(|d| d.embedding)
            .unwrap_or_default();
        Ok(vec.into_iter().map(|f| f as f32).collect())
    }
}

impl SchemaRetriever for ApiEmbeddingProvider {
    fn embed_text(&self, text: &str) -> CoreResult<Vec<f32>> {
        self.embed_text_api(text)
    }

    fn compute_schema_embeddings(
        &self,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> CoreResult<Vec<SchemaEmbedding>> {
        let mut embeddings = Vec::new();
        for table in catalog {
            let table_text = format!("table {}", table.table_name);
            let vector = self.embed_text_api(&table_text)?;
            embeddings.push(SchemaEmbedding {
                embedding_key: format!("table:{}", table.table_name),
                embedding_text: table_text,
                vector,
                embedding_type: SchemaEmbeddingType::Table,
            });
            for field in &table.fields {
                let field_text = format!(
                    "field {} {} {}",
                    table.table_name, field.name, field.data_type
                );
                let vector = self.embed_text_api(&field_text)?;
                embeddings.push(SchemaEmbedding {
                    embedding_key: format!("field:{}.{}", table.table_name, field.name),
                    embedding_text: field_text,
                    vector,
                    embedding_type: SchemaEmbeddingType::Field,
                });
            }
        }
        for rel in relationships {
            let rel_text = format!(
                "relationship {}.{} -> {}.{}",
                rel.left_table, rel.left_column, rel.right_table, rel.right_column
            );
            let vector = self.embed_text_api(&rel_text)?;
            embeddings.push(SchemaEmbedding {
                embedding_key: format!("relationship:{}", rel.name),
                embedding_text: rel_text,
                vector,
                embedding_type: SchemaEmbeddingType::Table,
            });
        }
        Ok(embeddings)
    }
}

pub fn find_local_model(models_dir: &Path) -> Option<PathBuf> {
    let mut candidates = vec![models_dir.to_path_buf()];
    if let Some(root) = models_dir.parent() {
        candidates.push(root.join("debug").join("models"));
    }

    for dir in candidates {
        if !dir.exists() {
            continue;
        }
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".gguf") {
                return Some(entry.path());
            }
        }
    }
    None
}

pub fn detect_embedding_provider(models_dir: &Path) -> Option<Box<dyn SchemaRetriever>> {
    let _ = models_dir;
    if crate::server::check_server_health(8080) {
        return ApiEmbeddingProvider::new("http://127.0.0.1:8080/v1", "not-needed", "embedding")
            .ok()
            .map(|p| Box::new(p) as Box<dyn SchemaRetriever>);
    }
    None
}
