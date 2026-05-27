pub mod agent;
pub mod analysis_report;
pub mod application;
pub mod crypto;
pub mod domain;
pub mod hash;
pub mod intent;
pub mod join_path;
pub mod ports;
pub mod relationship_analyzer;
pub mod schema_retrieval;
pub mod semantic_correction;
pub mod sql_first;
pub mod table_analyzer;

pub use agent::{
    AgentBudget, AgentClassification, AgentCompactionPolicy, AgentCompactionResult,
    AgentContextSnapshot, AgentContextSummary, AgentCorrection, AgentCritique, AgentDeltaKind,
    AgentEvent, AgentMessage, AgentMessageRole, AgentPlan, AgentPlanner, AgentPlannerError,
    AgentPlannerResult, AgentRequestKind, AgentResponse, AgentRunner, AgentRunnerConfig,
    AgentStatus, AgentStep, AgentToolCall, AgentToolEvent, AgentToolKind, AgentToolRunner,
    AgentToolSignature, AgentToolStatus, AgentTurnRequest, AgentTurnResult,
    DeterministicAgentRunner, NoopAgentToolRunner, RestrictedAgentToolRunner, ScriptedAgentPlanner,
    SimpleAgentPlanner, compact_context, guard_agent_plan,
};
pub use application::{
    AppContext, AskService, CheckUpdatesRequest, ImportCsvRequest, ImportCsvResponse,
    ImportDirectoryRequest, ImportFileRequest, ProjectBootstrapper, ProjectService,
    RelationshipService, SemanticService, SyncDatabaseRequest, TemplateAnalysisSqlPlan,
};
pub use crypto::{decrypt, encrypt};
pub use domain::{
    AnalysisId, AnalysisIntent, AnalysisPlan, AnalysisResultRow, AnalysisRun, AnalysisSpec,
    AnalysisSql, AnalysisStatus, AnalysisWarning, AskAnswer, AskClarification, AskContextItem,
    AskHistoricalFallback, AskOutcome, AskTemplateExecution, CheckUpdatesResult, DataSource,
    DataSourceId, DbConnectionConfig, DimensionDefinition, DimensionId, FieldProfile,
    FileTrackerRecord, FileType, ImportStatus, IndustryTemplate, JoinCardinality, JoinType,
    LanguageMode, MetricDefinition, MetricId, MetricVersion, MissingSemanticRole,
    MissingSemanticRoleKind, ModelConfig, Project, ProjectConfig, ProjectDataFile, ProjectId,
    ProjectStatus, ReducedSchema, Relationship, RelationshipId, RelationshipSuggestion,
    SchemaEmbedding, SchemaEmbeddingType, SemanticRole, SemanticRoleKind, SemanticSuggestion,
    Session, SessionEvent, SessionMode, SessionStatus, SourceKind, TableInsight, TableProfile,
    TemplateAnalysisKind, TemplateAnalysisPlan, TemplateAnalysisRequest, TimeGrain, UserHint,
    Workspace, normalize_table_name,
};
pub use hash::sha256_file;
pub use intent::{
    IntentAnalysis, IntentAnalyzer, IntentCandidateProtocol, IntentCandidateRequest,
    IntentCandidateResponse, IntentFeedback, IntentNormalizer, IntentRepairRequest,
    IntentRepairResponse, IntentScorer, IntentValidator,
};
pub use ports::{
    AnalyticsEngine, AppRepository, CoreError, CoreResult, ImportProgress, LlmClassification,
    LlmClassifyRequest, LlmClient, LlmNameTableRequest, LlmNameTableResponse, LlmPlanRequest,
    LlmPlanResponse, LlmRepairRequest, LlmRepairResponse, LlmStreamEvent, LlmSummarizeRequest,
    LlmSummary, ProjectPaths, QueryResult, SchemaRetriever, SmallModelIntentCandidateRequest,
    SmallModelIntentCandidateResponse, SmallModelIntentClient, SmallModelIntentRepairRequest,
    SmallModelIntentRepairResponse, SqlPreview, SqlPreviewColumn, WorkspacePaths,
};
pub use schema_retrieval::{
    build_reduced_schema, cosine_similarity, fk_expand_schema, render_catalog_text, retrieve_top_k,
};
pub use semantic_correction::{
    CorrectionContext, CorrectionResult, CorrectionRisk, Critique, ParsedIntent, Rewrite,
    SemanticCorrectionModel, SemanticCorrector, Verification,
};
pub use sql_first::{
    NormalizedAggregation, NormalizedFilter, NormalizedGrouping, NormalizedJoin,
    NormalizedOrdering, NormalizedQueryPlan, NormalizedScan, QueryFilterSource, SortDirection,
    SqlDraftRequest, SqlDraftResponse, SqlIntentReviewRequest, SqlIntentReviewResponse,
    SqlQueryInspection, SqlQueryInspector, SqlRepairRequest, SqlRepairResponse, SqlValidationError,
    SqlValidationErrorKind,
};
