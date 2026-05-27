use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use app_core::{CoreError, CoreResult, ProjectId, WorkspacePaths};
use app_core::{
    LlmClassification, LlmClassifyRequest, LlmClient, LlmNameTableRequest, LlmNameTableResponse,
    LlmPlanRequest, LlmPlanResponse, LlmRepairRequest, LlmRepairResponse, LlmStreamEvent,
    LlmSummarizeRequest, LlmSummary,
};
use app_core::{
    SmallModelIntentCandidateRequest, SmallModelIntentCandidateResponse, SmallModelIntentClient,
};
use app_core::{
    SqlDraftRequest, SqlDraftResponse, SqlIntentReviewRequest, SqlIntentReviewResponse,
    SqlRepairRequest, SqlRepairResponse,
};
use duckdb::DuckDbAnalyticsEngine;
use sqlite::SqliteAppRepository;
use tokio::sync::Mutex as TokioMutex;

use crate::config::ServerConfig;

#[derive(Debug, Clone)]
pub enum LlmConfig {
    None,
    Api {
        api_url: String,
        api_key: String,
        model_name: String,
    },
}

pub enum ChatClient {
    None,
    Api(llm::OpenAiChatClient),
}

impl ChatClient {
    pub fn from_config(config: &LlmConfig) -> CoreResult<Self> {
        match config {
            LlmConfig::None => Ok(Self::None),
            LlmConfig::Api {
                api_url,
                api_key,
                model_name,
            } => Ok(Self::Api(llm::OpenAiChatClient::new(
                api_url, api_key, model_name,
            )?)),
        }
    }
}

macro_rules! dispatch {
    ($self:expr, $method:ident, $request:expr, $events:expr) => {
        match $self {
            ChatClient::Api(c) => c.$method($request, $events),
            ChatClient::None => Err(CoreError::Llm("no LLM configured".into())),
        }
    };
}

impl LlmClient for ChatClient {
    fn classify(
        &self,
        r: LlmClassifyRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmClassification> {
        dispatch!(self, classify, r, e)
    }
    fn plan(
        &self,
        r: LlmPlanRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmPlanResponse> {
        dispatch!(self, plan, r, e)
    }
    fn summarize(
        &self,
        r: LlmSummarizeRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmSummary> {
        dispatch!(self, summarize, r, e)
    }
    fn name_table(
        &self,
        r: LlmNameTableRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmNameTableResponse> {
        dispatch!(self, name_table, r, e)
    }
    fn repair(
        &self,
        r: LlmRepairRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmRepairResponse> {
        dispatch!(self, repair, r, e)
    }
    fn generate_sql_draft(
        &self,
        r: SqlDraftRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlDraftResponse> {
        dispatch!(self, generate_sql_draft, r, e)
    }
    fn repair_sql_draft(
        &self,
        r: SqlRepairRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlRepairResponse> {
        dispatch!(self, repair_sql_draft, r, e)
    }
    fn verify_query_intent(
        &self,
        r: SqlIntentReviewRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlIntentReviewResponse> {
        dispatch!(self, verify_query_intent, r, e)
    }
}

impl SmallModelIntentClient for ChatClient {
    fn candidate_intent(
        &self,
        r: SmallModelIntentCandidateRequest,
        e: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentCandidateResponse> {
        dispatch!(self, candidate_intent, r, e)
    }
}

pub struct AppState {
    pub config: ServerConfig,
    pub paths: WorkspacePaths,
    pub repo: Mutex<SqliteAppRepository>,
    pub duckdb: DuckDbAnalyticsEngine,
    pub llm_config: LlmConfig,
    pub project_locks: TokioMutex<HashMap<ProjectId, Arc<TokioMutex<()>>>>,
}

impl AppState {
    pub fn new(config: ServerConfig, llm_config: LlmConfig) -> CoreResult<Self> {
        let paths = WorkspacePaths::new(&config.workspace);
        let repo = SqliteAppRepository::new(&paths.app_db);

        let mut duckdb = DuckDbAnalyticsEngine::default();

        // Load GeoIP database: prefer external file (updatable), fall back to embedded
        let geoip_path = paths.root.join("geoip").join("GeoLite2-City.mmdb");
        if geoip_path.exists() {
            match geoip::load_mmdb(&geoip_path) {
                Ok(reader) => {
                    tracing::info!("GeoIP loaded from {}", geoip_path.display());
                    duckdb.init_geoip(reader);
                }
                Err(e) => {
                    tracing::warn!("Failed to load external GeoIP, using embedded: {e}");
                    duckdb.init_geoip(geoip::embedded_reader());
                }
            }
        } else {
            duckdb.init_geoip(geoip::embedded_reader());
            tracing::info!("GeoIP loaded from embedded database");
        }

        Ok(Self {
            config,
            paths,
            repo: Mutex::new(repo),
            duckdb,
            llm_config,
            project_locks: TokioMutex::new(HashMap::new()),
        })
    }

    pub fn create_llm_client(&self) -> CoreResult<ChatClient> {
        ChatClient::from_config(&self.llm_config)
    }

    pub async fn with_project_lock<F, T>(&self, project_id: ProjectId, f: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        let lock = {
            let mut map = self.project_locks.lock().await;
            map.entry(project_id)
                .or_insert_with(|| Arc::new(TokioMutex::new(())))
                .clone()
        };
        let _guard = lock.lock().await;
        f.await
    }
}
