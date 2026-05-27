use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use app_core::CoreError;
use async_openai::types::chat::{
    ChatChoice, ChatCompletionResponseMessage, CreateChatCompletionRequest,
    CreateChatCompletionResponse, FinishReason, Role,
};
use async_openai::types::embeddings::{
    CreateEmbeddingRequest, CreateEmbeddingResponse, Embedding, EmbeddingInput, EmbeddingUsage,
};
use llama_cpp_2::context::params::{LlamaContextParams, LlamaPoolingType};
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{AddBos, LlamaChatTemplate, LlamaModel};
use llama_cpp_2::openai::OpenAIChatTemplateParams;
use llama_cpp_2::sampling::LlamaSampler;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct LocalLlmConfig {
    pub model_path: PathBuf,
    pub model_name: String,
    pub n_ctx: u32,
    pub n_gpu_layers: u32,
}

pub struct LocalLlmHandle {
    tx: mpsc::Sender<WorkerRequest>,
    join_handle: Option<thread::JoinHandle<()>>,
}

enum WorkerRequest {
    Chat {
        request: CreateChatCompletionRequest,
        tx: mpsc::Sender<Result<CreateChatCompletionResponse, String>>,
    },
    Embedding {
        request: CreateEmbeddingRequest,
        tx: mpsc::Sender<Result<CreateEmbeddingResponse, String>>,
    },
    Shutdown,
}

struct WorkerState {
    backend: LlamaBackend,
    model: LlamaModel,
    model_name: String,
    n_ctx: u32,
}

impl LocalLlmHandle {
    pub fn start(config: LocalLlmConfig) -> Result<Self, CoreError> {
        let (tx, rx) = mpsc::channel();
        let join_handle = thread::Builder::new()
            .name("growthing-local-llm".to_owned())
            .spawn(move || run_worker(config, rx))
            .map_err(|error| {
                CoreError::Llm(format!("failed to spawn local llm worker: {error}"))
            })?;
        Ok(Self {
            tx,
            join_handle: Some(join_handle),
        })
    }

    pub fn chat(
        &self,
        request: CreateChatCompletionRequest,
    ) -> Result<CreateChatCompletionResponse, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(WorkerRequest::Chat { request, tx })
            .map_err(|error| format!("local llm worker unavailable: {error}"))?;
        rx.recv()
            .map_err(|error| format!("local llm worker dropped response: {error}"))?
    }

    pub fn embedding(
        &self,
        request: CreateEmbeddingRequest,
    ) -> Result<CreateEmbeddingResponse, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(WorkerRequest::Embedding { request, tx })
            .map_err(|error| format!("local llm worker unavailable: {error}"))?;
        rx.recv()
            .map_err(|error| format!("local llm worker dropped response: {error}"))?
    }
}

impl Drop for LocalLlmHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerRequest::Shutdown);
        if let Some(join_handle) = self.join_handle.take() {
            let _ = join_handle.join();
        }
    }
}

fn run_worker(config: LocalLlmConfig, rx: mpsc::Receiver<WorkerRequest>) {
    let mut state = match WorkerState::load(config) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("failed to initialize local llm worker: {error}");
            return;
        }
    };

    for request in rx {
        match request {
            WorkerRequest::Chat { request, tx } => {
                let _ = tx.send(state.handle_chat(request));
            }
            WorkerRequest::Embedding { request, tx } => {
                let _ = tx.send(state.handle_embedding(request));
            }
            WorkerRequest::Shutdown => break,
        }
    }
}

impl WorkerState {
    fn load(config: LocalLlmConfig) -> Result<Self, String> {
        let mut backend = match LlamaBackend::init() {
            Ok(backend) => backend,
            Err(llama_cpp_2::LlamaCppError::BackendAlreadyInitialized) => {
                return Err("llama backend already initialized in another context".to_owned());
            }
            Err(error) => return Err(format!("failed to initialize llama backend: {error}")),
        };
        backend.void_logs();

        let model_params = LlamaModelParams::default().with_n_gpu_layers(config.n_gpu_layers);
        let model = LlamaModel::load_from_file(&backend, &config.model_path, &model_params)
            .map_err(|error| {
                format!(
                    "failed to load model {}: {error}",
                    config.model_path.display()
                )
            })?;

        Ok(Self {
            backend,
            model,
            model_name: config.model_name,
            n_ctx: config.n_ctx,
        })
    }

    fn handle_chat(
        &mut self,
        request: CreateChatCompletionRequest,
    ) -> Result<CreateChatCompletionResponse, String> {
        let messages_json = serde_json::to_string(&request.messages)
            .map_err(|error| format!("serialize messages: {error}"))?;
        let template = self
            .model
            .chat_template(None)
            .or_else(|_| {
                LlamaChatTemplate::new("chatml")
                    .map_err(|error| format!("fallback chat template: {error}"))
            })
            .map_err(|error| format!("load chat template: {error}"))?;
        let rendered = self
            .model
            .apply_chat_template_oaicompat(
                &template,
                &OpenAIChatTemplateParams {
                    messages_json: &messages_json,
                    tools_json: None,
                    tool_choice: None,
                    json_schema: None,
                    grammar: None,
                    reasoning_format: None,
                    chat_template_kwargs: Some("{}"),
                    add_generation_prompt: true,
                    use_jinja: true,
                    parallel_tool_calls: false,
                    enable_thinking: false,
                    add_bos: false,
                    add_eos: false,
                    parse_tool_calls: false,
                },
            )
            .map_err(|error| format!("apply chat template: {error}"))?;

        let prompt = format!("{}{}", rendered.prompt, rendered.generation_prompt);
        let prompt_tokens = self
            .model
            .str_to_token(&prompt, AddBos::Never)
            .map_err(|error| format!("tokenize prompt: {error}"))?;
        let completion_limit = request
            .max_completion_tokens
            .or(request.max_tokens)
            .unwrap_or(512)
            .min(1024) as usize;
        let generated = self.generate_text(
            &prompt_tokens,
            completion_limit,
            request.temperature,
            request.top_p,
        )?;

        Ok(CreateChatCompletionResponse {
            id: format!("chatcmpl-{}", Uuid::new_v4().simple()),
            object: "chat.completion".to_owned(),
            created: unix_timestamp(),
            model: self.model_name.clone(),
            service_tier: None,
            system_fingerprint: None,
            choices: vec![ChatChoice {
                index: 0,
                message: ChatCompletionResponseMessage {
                    content: Some(generated.text.clone()),
                    refusal: None,
                    tool_calls: None,
                    annotations: None,
                    role: Role::Assistant,
                    function_call: None,
                    audio: None,
                },
                finish_reason: Some(generated.finish_reason),
                logprobs: None,
            }],
            usage: Some(async_openai::types::chat::CompletionUsage {
                prompt_tokens: prompt_tokens.len() as u32,
                completion_tokens: generated.tokens as u32,
                total_tokens: (prompt_tokens.len() + generated.tokens) as u32,
                prompt_tokens_details: None,
                completion_tokens_details: None,
            }),
        })
    }

    fn handle_embedding(
        &mut self,
        request: CreateEmbeddingRequest,
    ) -> Result<CreateEmbeddingResponse, String> {
        let texts = match request.input {
            EmbeddingInput::String(text) => vec![text],
            EmbeddingInput::StringArray(texts) => texts,
            _ => return Err("only string embedding inputs are supported".to_owned()),
        };

        let mut data = Vec::with_capacity(texts.len());
        let mut total_tokens = 0usize;
        for (index, text) in texts.into_iter().enumerate() {
            let tokens = self
                .model
                .str_to_token(&text, AddBos::Always)
                .map_err(|error| format!("tokenize embedding input: {error}"))?;
            total_tokens += tokens.len();
            let embedding = self.embed_tokens(&tokens)?;
            data.push(Embedding {
                index: index as u32,
                object: "embedding".to_owned(),
                embedding,
            });
        }

        Ok(CreateEmbeddingResponse {
            object: "list".to_owned(),
            model: self.model_name.clone(),
            data,
            usage: EmbeddingUsage {
                prompt_tokens: total_tokens as u32,
                total_tokens: total_tokens as u32,
            },
        })
    }

    fn generate_text(
        &mut self,
        prompt_tokens: &[llama_cpp_2::token::LlamaToken],
        completion_limit: usize,
        temperature: Option<f32>,
        top_p: Option<f32>,
    ) -> Result<GeneratedText, String> {
        let mut context = self
            .model
            .new_context(
                &self.backend,
                LlamaContextParams::default()
                    .with_n_ctx(NonZeroU32::new(self.n_ctx))
                    .with_n_batch(self.n_ctx),
            )
            .map_err(|error| format!("create llama context: {error}"))?;
        self.decode_tokens(&mut context, prompt_tokens, 0, false, "prompt")?;

        let temp = temperature.unwrap_or(0.2).max(0.0);
        let nucleus = top_p.unwrap_or(0.95).clamp(0.0, 1.0);
        let mut sampler = if temp <= 0.0 {
            LlamaSampler::greedy()
        } else {
            LlamaSampler::chain_simple([
                LlamaSampler::temp(temp),
                LlamaSampler::top_p(nucleus, 1),
                LlamaSampler::dist(42),
            ])
        };

        let mut decoder = encoding_rs::UTF_8.new_decoder();
        let mut output = String::new();
        let mut generated_tokens = 0usize;
        let mut finish_reason = FinishReason::Length;

        for _ in 0..completion_limit {
            let token = sampler.sample(&context, -1);
            sampler.accept(token);
            if self.model.is_eog_token(token) {
                finish_reason = FinishReason::Stop;
                break;
            }

            let piece = self
                .model
                .token_to_piece(token, &mut decoder, false, None)
                .map_err(|error| format!("decode token: {error}"))?;
            output.push_str(&piece);
            generated_tokens += 1;

            self.decode_tokens(
                &mut context,
                &[token],
                prompt_tokens.len() + generated_tokens - 1,
                true,
                "generation token",
            )?;
        }

        Ok(GeneratedText {
            text: output.trim().to_owned(),
            tokens: generated_tokens,
            finish_reason,
        })
    }

    fn embed_tokens(
        &mut self,
        tokens: &[llama_cpp_2::token::LlamaToken],
    ) -> Result<Vec<f32>, String> {
        let mut context = self
            .model
            .new_context(
                &self.backend,
                LlamaContextParams::default()
                    .with_n_ctx(NonZeroU32::new(self.n_ctx))
                    .with_n_batch(self.n_ctx)
                    .with_pooling_type(LlamaPoolingType::Last)
                    .with_embeddings(true),
            )
            .map_err(|error| format!("create embedding context: {error}"))?;
        self.decode_tokens(&mut context, tokens, 0, true, "embedding batch")?;

        match context.embeddings_seq_ith(0) {
            Ok(embedding) => Ok(embedding.to_vec()),
            Err(seq_error) => {
                let last_index = i32::try_from(tokens.len().saturating_sub(1))
                    .map_err(|error| format!("embedding token index overflow: {error}"))?;
                context
                    .embeddings_ith(last_index)
                    .map(|embedding| embedding.to_vec())
                    .map_err(|token_error| {
                        format!(
                            "read embedding: {seq_error}; fallback last-token embedding failed: {token_error}"
                        )
                    })
            }
        }
    }

    fn decode_tokens(
        &self,
        context: &mut llama_cpp_2::context::LlamaContext<'_>,
        tokens: &[llama_cpp_2::token::LlamaToken],
        start_pos: usize,
        logits_all: bool,
        label: &str,
    ) -> Result<(), String> {
        if tokens.is_empty() {
            return Err(format!("cannot decode empty {label} batch"));
        }

        let mut batch = LlamaBatch::new(tokens.len().max(8), 1);
        for (index, token) in tokens.iter().enumerate() {
            let pos = i32::try_from(start_pos + index)
                .map_err(|error| format!("{label} batch position overflow: {error}"))?;
            let logits = logits_all || index + 1 == tokens.len();
            batch
                .add(*token, pos, &[0], logits)
                .map_err(|error| format!("build {label} batch: {error}"))?;
        }

        context
            .decode(&mut batch)
            .map_err(|error| format!("decode {label}: {error}"))?;
        Ok(())
    }
}

struct GeneratedText {
    text: String,
    tokens: usize,
    finish_reason: FinishReason,
}

fn unix_timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as u32)
        .unwrap_or_default()
}

pub fn local_model_config(
    model_path: impl AsRef<Path>,
    model_name: impl Into<String>,
) -> LocalLlmConfig {
    LocalLlmConfig {
        model_path: model_path.as_ref().to_path_buf(),
        model_name: model_name.into(),
        n_ctx: 4096,
        n_gpu_layers: 0,
    }
}
