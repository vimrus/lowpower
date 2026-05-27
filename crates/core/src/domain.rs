use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProjectId(Uuid);

impl ProjectId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl Default for ProjectId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DataSourceId(Uuid);

impl DataSourceId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl fmt::Display for DataSourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Default for DataSourceId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RelationshipId(Uuid);

impl RelationshipId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl Default for RelationshipId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for RelationshipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for MetricId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for DimensionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for AnalysisId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MetricId(Uuid);

impl MetricId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl Default for MetricId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DimensionId(Uuid);

impl DimensionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl Default for DimensionId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnalysisId(Uuid);

impl AnalysisId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

impl Default for AnalysisId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub key: String,
    pub name: String,
    pub root: PathBuf,
    pub status: ProjectStatus,
    pub deleted_at: Option<String>,
    pub config: ProjectConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectStatus {
    Active,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDataFile {
    pub id: DataSourceId,
    pub project_id: ProjectId,
    pub kind: String,
    pub relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub project_id: Option<ProjectId>,
    pub mode: SessionMode,
    pub status: SessionStatus,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionMode {
    Tui,
    Web,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    Active,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub id: Uuid,
    pub session_id: Uuid,
    pub event_index: i64,
    pub event_type: String,
    pub payload_json: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub default_language: LanguageMode,
    pub offline: bool,
    pub model: ModelConfig,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            default_language: LanguageMode::Bilingual,
            offline: true,
            model: ModelConfig::qwen_default("models/Qwen-0.8B.gguf"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageMode {
    Chinese,
    English,
    Bilingual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelConfig {
    pub model_name: String,
    pub model_path: PathBuf,
    pub quantization: String,
}

impl ModelConfig {
    pub fn qwen_default(model_path: impl Into<PathBuf>) -> Self {
        Self {
            model_name: "Qwen-0.8B".to_owned(),
            model_path: model_path.into(),
            quantization: "UD-Q4_K_XL".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    File,
    Directory,
    Database,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    Csv,
    Parquet,
    Json,
}

impl Default for SourceKind {
    fn default() -> Self {
        Self::File
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataSource {
    pub id: DataSourceId,
    pub table_name: String,
    pub source_path: PathBuf,
    pub status: ImportStatus,
    pub row_count: Option<u64>,
    pub source_kind: SourceKind,
    #[serde(default)]
    pub is_watched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTrackerRecord {
    pub table_name: String,
    pub file_hash: String,
    pub file_path: String,
    pub file_size: u64,
    pub imported_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbConnectionConfig {
    pub id: DataSourceId,
    pub table_name: String,
    pub db_type: String,
    pub host: String,
    pub port: u16,
    pub database_name: String,
    pub username: String,
    pub password_encrypted: String,
    pub ssl: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckUpdatesResult {
    pub table_name: String,
    pub source_kind: SourceKind,
    pub added_files: Vec<String>,
    pub removed_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserHint {
    pub id: String,
    pub table_name: Option<String>,
    pub column_name: Option<String>,
    pub hint_type: String,
    pub content: String,
    pub evidence_strength: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableInsight {
    pub id: String,
    pub table_name: String,
    pub column_name: Option<String>,
    pub insight_type: String, // 'semantic_role', 'relationship', 'data_quality', 'trend', 'anomaly'
    pub confidence: f64,      // 0.0 .. 1.0
    pub content: String,      // human-readable insight text
    pub evidence: String,     // inference basis / supporting data
    pub status: String,       // 'confirmed', 'pending', 'dismissed'
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableNameError(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportStatus {
    Pending,
    Running,
    Completed,
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableProfile {
    pub table_name: String,
    pub estimated_rows: Option<u64>,
    pub fields: Vec<FieldProfile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldProfile {
    pub name: String,
    pub data_type: String,
    pub null_ratio: Option<f64>,
    pub estimated_distinct_count: Option<u64>,
    pub top_values: Vec<String>,
    pub semantic_role: Option<SemanticRoleKind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchemaEmbedding {
    pub embedding_key: String,
    pub embedding_text: String,
    pub vector: Vec<f32>,
    pub embedding_type: SchemaEmbeddingType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaEmbeddingType {
    Table,
    Field,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReducedSchema {
    pub catalog: Vec<TableProfile>,
    pub relationships: Vec<Relationship>,
    pub fk_expanded_columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticRole {
    pub table_name: String,
    pub column_name: String,
    pub role: SemanticRoleKind,
    pub confirmed_by_user: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticSuggestion {
    pub table_name: String,
    pub column_name: String,
    pub data_type: String,
    pub suggested_role: SemanticRoleKind,
    pub confirmed_role: Option<SemanticRoleKind>,
    pub confirmed_by_user: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SemanticRoleKind {
    SubjectId,
    Time,
    Behavior,
    State,
    NumericMeasure,
    CategoricalDimension,
    Unknown,
}

impl fmt::Display for SemanticRoleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SemanticRoleKind::SubjectId => "SubjectId",
            SemanticRoleKind::Time => "Time",
            SemanticRoleKind::Behavior => "Behavior",
            SemanticRoleKind::State => "State",
            SemanticRoleKind::NumericMeasure => "NumericMeasure",
            SemanticRoleKind::CategoricalDimension => "CategoricalDimension",
            SemanticRoleKind::Unknown => "Unknown",
        })
    }
}

impl FromStr for SemanticRoleKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "SubjectId" => Ok(SemanticRoleKind::SubjectId),
            "Time" => Ok(SemanticRoleKind::Time),
            "Behavior" => Ok(SemanticRoleKind::Behavior),
            "State" => Ok(SemanticRoleKind::State),
            "NumericMeasure" => Ok(SemanticRoleKind::NumericMeasure),
            "CategoricalDimension" => Ok(SemanticRoleKind::CategoricalDimension),
            "Unknown" => Ok(SemanticRoleKind::Unknown),
            other => Err(format!("unknown semantic role: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relationship {
    pub id: RelationshipId,
    pub name: String,
    pub left_table: String,
    pub left_column: String,
    pub right_table: String,
    pub right_column: String,
    pub join_type: JoinType,
    pub cardinality: JoinCardinality,
    pub confirmed_by_user: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationshipSuggestion {
    pub relationship: Relationship,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinType {
    Inner,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinCardinality {
    OneToOne,
    OneToMany,
    ManyToOne,
    ManyToMany,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndustryTemplate {
    pub key: String,
    pub display_name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisPlan {
    pub id: AnalysisId,
    pub question: String,
    pub language: LanguageMode,
    pub status: AnalysisStatus,
    pub intent: AnalysisIntent,
    pub clarifying_questions: Vec<String>,
    pub analysis_spec: AnalysisSpec,
    pub generated_sql: Option<String>,
    pub expected_chart: Option<String>,
    pub risk_notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalysisIntent {
    Trend,
    Breakdown,
    Funnel,
    Retention,
    OpenQuestion,
}

impl fmt::Display for AnalysisIntent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AnalysisIntent::Trend => "trend",
            AnalysisIntent::Breakdown => "breakdown",
            AnalysisIntent::Funnel => "funnel",
            AnalysisIntent::Retention => "retention",
            AnalysisIntent::OpenQuestion => "open_question",
        })
    }
}

impl FromStr for AnalysisIntent {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "trend" | "Trend" => Ok(AnalysisIntent::Trend),
            "breakdown" | "Breakdown" => Ok(AnalysisIntent::Breakdown),
            "funnel" | "Funnel" | "funnel_analysis" => Ok(AnalysisIntent::Funnel),
            "retention" | "Retention" => Ok(AnalysisIntent::Retention),
            "open_question" | "OpenQuestion" => Ok(AnalysisIntent::OpenQuestion),
            other => Err(format!("unknown analysis intent: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AnalysisSpec {
    pub metric: Option<String>,
    pub time_range: Option<String>,
    pub dimensions: Vec<String>,
    pub steps: Vec<String>,
    pub join_path: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalysisStatus {
    Planned,
    SqlGenerated,
    Running,
    Completed,
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateAnalysisKind {
    Trend,
    Breakdown,
    Funnel,
    Retention,
}

impl fmt::Display for TemplateAnalysisKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TemplateAnalysisKind::Trend => "trend",
            TemplateAnalysisKind::Breakdown => "breakdown",
            TemplateAnalysisKind::Funnel => "funnel",
            TemplateAnalysisKind::Retention => "retention",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissingSemanticRoleKind {
    SubjectId,
    Time,
}

impl fmt::Display for MissingSemanticRoleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MissingSemanticRoleKind::SubjectId => "subject_id",
            MissingSemanticRoleKind::Time => "time",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingSemanticRole {
    pub kind: MissingSemanticRoleKind,
    pub table_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricDefinition {
    pub id: MetricId,
    pub project_id: ProjectId,
    pub key: String,
    pub display_name: String,
    pub current_version: i64,
    pub current_expression_json: Option<String>,
    pub current_filters_json: Option<String>,
    pub current_time_field_json: Option<String>,
    pub current_description: Option<String>,
    pub current_version_created_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricVersion {
    pub metric_id: MetricId,
    pub version: i64,
    pub expression_json: String,
    pub filters_json: String,
    pub time_field_json: Option<String>,
    pub description: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DimensionDefinition {
    pub id: DimensionId,
    pub project_id: ProjectId,
    pub key: String,
    pub display_name: String,
    pub source_table: String,
    pub source_column: String,
    pub description: Option<String>,
    pub current_version: Option<i64>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisRun {
    pub id: AnalysisId,
    pub project_id: ProjectId,
    pub session_id: Option<Uuid>,
    pub analysis_type: TemplateAnalysisKind,
    pub question: Option<String>,
    pub status: AnalysisStatus,
    pub plan_json: String,
    pub result_summary_json: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskContextItem {
    pub analysis_id: AnalysisId,
    pub analysis_type: TemplateAnalysisKind,
    pub plan_json: String,
    pub sql: Option<String>,
    pub result_rows: Vec<String>,
    pub result_summary_json: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskAnswer {
    pub answer_text: String,
    pub conclusion_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskStructuredConclusion {
    pub answer_type: String,
    pub facts: Vec<String>,
    pub interpretations: Vec<String>,
    pub hypotheses: Vec<String>,
    pub next_steps: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskClarification {
    pub question: String,
    pub plan: Option<AnalysisPlan>,
    pub reasons: Vec<String>,
    pub clarifying_questions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskTemplateExecution {
    pub question: String,
    pub answer: AskAnswer,
    pub plan: AnalysisPlan,
    pub template_plan: TemplateAnalysisPlan,
    pub analysis_run: AnalysisRun,
    pub sql: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskHistoricalFallback {
    pub question: String,
    pub plan: Option<AnalysisPlan>,
    pub reason: String,
    pub answer: AskAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskOutcome {
    Clarification(AskClarification),
    TemplateExecution(AskTemplateExecution),
    HistoricalFallback(AskHistoricalFallback),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskSqlValidationFailure {
    pub question: String,
    pub sql: Option<String>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskExecutionSuccess {
    pub question: String,
    pub sql: String,
    pub answer: AskAnswer,
    pub conclusion: AskStructuredConclusion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskHistoricalExplanation {
    pub question: String,
    pub reason: String,
    pub answer: AskAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskClarificationResult {
    pub question: String,
    pub reasons: Vec<String>,
    pub clarifying_question: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskResult {
    Clarification(AskClarificationResult),
    SqlValidationFailure(AskSqlValidationFailure),
    ExecutionSuccess(AskExecutionSuccess),
    HistoricalExplanation(AskHistoricalExplanation),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportFragment {
    pub analysis_id: AnalysisId,
    pub project_id: ProjectId,
    pub session_id: Option<Uuid>,
    pub analysis_type: TemplateAnalysisKind,
    pub issue: String,
    pub analysis_plan: String,
    pub metric_scope: String,
    pub sql: String,
    pub results: String,
    pub conclusion: String,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub interpretations: Vec<String>,
    #[serde(default)]
    pub hypotheses: Vec<String>,
    #[serde(default)]
    pub next_steps: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub sort_key: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateAnalysisPlan {
    pub analysis_kind: TemplateAnalysisKind,
    pub table_name: Option<String>,
    pub metric_key: Option<String>,
    pub dimension_key: Option<String>,
    pub subject_id_column: Option<String>,
    pub time_column: Option<String>,
    pub behavior_column: Option<String>,
    pub funnel_steps: Vec<String>,
    pub cohort_value: Option<String>,
    pub return_value: Option<String>,
    pub retention_days: Option<u32>,
    pub max_window_days: Option<u32>,
    pub grain: Option<TimeGrain>,
    pub limit: Option<u32>,
    pub warnings: Vec<String>,
    pub sql: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisSql {
    pub analysis_id: AnalysisId,
    pub sql: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisResultRow {
    pub analysis_id: AnalysisId,
    pub row_index: i64,
    pub row_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisWarning {
    pub analysis_id: AnalysisId,
    pub warning: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateAnalysisRequest {
    pub project_id: ProjectId,
    pub session_id: Option<Uuid>,
    pub analysis_kind: TemplateAnalysisKind,
    pub table_name: Option<String>,
    pub metric_key: Option<String>,
    pub dimension_key: Option<String>,
    pub subject_id_column: Option<String>,
    pub time_column: Option<String>,
    pub behavior_column: Option<String>,
    pub funnel_steps: Vec<String>,
    pub cohort_value: Option<String>,
    pub return_value: Option<String>,
    pub retention_days: Option<u32>,
    pub max_window_days: Option<u32>,
    pub grain: Option<TimeGrain>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeGrain {
    Day,
    Week,
    Month,
}

impl fmt::Display for TimeGrain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TimeGrain::Day => "day",
            TimeGrain::Week => "week",
            TimeGrain::Month => "month",
        })
    }
}

/// Normalize a table name to `[a-z0-9][a-z0-9_-]*`, lowercase only, max 128 chars.
pub fn normalize_table_name(raw: &str) -> Result<String, TableNameError> {
    let normalized: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' => c,
            _ => '_',
        })
        .collect();

    let normalized = normalized
        .trim_matches('_')
        .chars()
        .fold(String::new(), |mut acc, c| {
            if c == '_' && acc.ends_with('_') {
                acc
            } else {
                acc.push(c);
                acc
            }
        });

    if normalized.is_empty() {
        return Err(TableNameError(
            "table name is empty after normalization".to_owned(),
        ));
    }

    let first = normalized.chars().next().unwrap();
    let normalized = if first == '-' || first == '_' {
        format!("t{}", normalized)
    } else {
        normalized
    };

    if normalized.len() > 128 {
        return Err(TableNameError(format!(
            "table name exceeds 128 characters: {normalized}"
        )));
    }

    Ok(normalized)
}

#[cfg(test)]
mod table_name_tests {
    use super::*;

    #[test]
    fn normalizes_mixed_case_and_spaces() {
        assert_eq!(normalize_table_name("My Table").unwrap(), "my_table");
    }

    #[test]
    fn allows_hyphens() {
        assert_eq!(normalize_table_name("order-items").unwrap(), "order-items");
    }

    #[test]
    fn prefixes_non_alphanumeric_start() {
        assert_eq!(normalize_table_name("-abc").unwrap(), "t-abc");
    }

    #[test]
    fn allows_digit_start() {
        assert_eq!(normalize_table_name("123abc").unwrap(), "123abc");
    }

    #[test]
    fn collapses_multiple_underscores() {
        assert_eq!(normalize_table_name("a__b").unwrap(), "a_b");
    }

    #[test]
    fn rejects_empty_name() {
        assert!(normalize_table_name("").is_err());
    }

    #[test]
    fn trims_leading_trailing_underscores() {
        assert_eq!(normalize_table_name("__test__").unwrap(), "test");
    }
}
