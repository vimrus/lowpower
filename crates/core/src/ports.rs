use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::domain::{
    AnalysisPlan, AnalysisResultRow, AnalysisRun, AnalysisSql, AnalysisWarning, CheckUpdatesResult,
    DataSource, DataSourceId, DbConnectionConfig, DimensionDefinition, FieldProfile,
    FileTrackerRecord, IndustryTemplate, MetricDefinition, MetricVersion, Project, ProjectDataFile,
    ProjectId, Relationship, ReportFragment, SchemaEmbedding, SemanticRole, SemanticSuggestion,
    Session, SessionEvent, SessionMode, SourceKind, TableInsight, TableProfile, UserHint,
    Workspace,
};
use crate::sql_first::{
    SqlDraftRequest, SqlDraftResponse, SqlIntentReviewRequest, SqlIntentReviewResponse,
    SqlRepairRequest, SqlRepairResponse,
};

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("project not found: {0}")]
    ProjectNotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("no join path: {0}")]
    NoJoinPath(String),
    #[error("ambiguous join path: {0}")]
    AmbiguousJoinPath(String),
    #[error("unconfirmed relationship: {0}")]
    UnconfirmedRelationship(String),
    #[error("missing semantic role: {0}")]
    MissingSemanticRole(String),
    #[error("repository error: {0}")]
    Repository(String),
    #[error("analytics engine error: {0}")]
    Analytics(String),
    #[error("llm error: {0}")]
    Llm(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePaths {
    pub root: PathBuf,
    pub app_db: PathBuf,
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
}

impl WorkspacePaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            app_db: root.join("app.db"),
            data_dir: root.join("data"),
            models_dir: root.join("models"),
            root,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPaths {
    pub root: PathBuf,
    pub project_id: ProjectId,
    pub app_db: PathBuf,
    pub data_dir: PathBuf,
    pub project_dir: PathBuf,
    pub project_duckdb: PathBuf,
    pub imports_dir: PathBuf,
    pub reports_dir: PathBuf,
    pub models_dir: PathBuf,
}

impl ProjectPaths {
    pub fn new(root: impl Into<PathBuf>, project_id: ProjectId) -> Self {
        let root = root.into();
        let data_dir = root.join("data");
        let project_dir = data_dir.join(project_id.to_string());
        Self {
            app_db: root.join("app.db"),
            data_dir: data_dir.clone(),
            project_dir: project_dir.clone(),
            project_duckdb: project_dir.join("project.duckdb"),
            imports_dir: project_dir.join("imports"),
            reports_dir: project_dir.join("reports"),
            models_dir: root.join("models"),
            root,
            project_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgress {
    pub stage: String,
    pub message: String,
    pub rows_processed: Option<u64>,
}

pub trait AppRepository {
    fn initialize_workspace(&mut self, workspace: &Workspace) -> CoreResult<()> {
        let _ = workspace;
        Ok(())
    }
    fn validate_workspace(&self, workspace: &Workspace) -> CoreResult<()> {
        let _ = workspace;
        Ok(())
    }
    fn initialize_project(
        &mut self,
        project: &Project,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        let _ = (project, data_file);
        Ok(())
    }
    fn save_project(&mut self, project: &Project) -> CoreResult<()>;
    fn list_projects(&self) -> CoreResult<Vec<Project>> {
        let _ = self;
        Ok(Vec::new())
    }
    fn get_project(&self, id: ProjectId) -> CoreResult<Option<Project>>;
    fn get_project_by_root(&self, root: &std::path::Path) -> CoreResult<Option<Project>>;
    fn get_project_by_key(&self, key: &str) -> CoreResult<Option<Project>> {
        let _ = key;
        Ok(None)
    }
    fn delete_project(&mut self, key: &str) -> CoreResult<()> {
        let _ = key;
        Ok(())
    }
    fn purge_project(&mut self, key: &str) -> CoreResult<()> {
        let _ = key;
        Ok(())
    }
    fn save_project_data_file(
        &mut self,
        project_id: ProjectId,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        let _ = (project_id, data_file);
        Ok(())
    }
    fn list_project_data_files(&self, project_id: ProjectId) -> CoreResult<Vec<ProjectDataFile>> {
        let _ = project_id;
        Ok(Vec::new())
    }
    fn save_data_source(&mut self, project_id: ProjectId, source: &DataSource) -> CoreResult<()>;
    fn save_table_profile(
        &mut self,
        project_id: ProjectId,
        profile: &TableProfile,
    ) -> CoreResult<()>;
    fn list_table_profiles(&self, project_id: ProjectId) -> CoreResult<Vec<TableProfile>>;
    fn list_semantic_roles(
        &self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<SemanticRole>>;
    fn list_semantic_roles_for_project(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<SemanticRole>> {
        let _ = project_id;
        Err(CoreError::Repository(
            "project semantic role listing not implemented".to_owned(),
        ))
    }
    fn upsert_semantic_role(
        &mut self,
        project_id: ProjectId,
        role: &SemanticRole,
    ) -> CoreResult<()>;
    fn clear_semantic_role(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
        column_name: &str,
    ) -> CoreResult<()>;
    fn save_relationship(
        &mut self,
        project_id: ProjectId,
        relationship: &Relationship,
    ) -> CoreResult<()>;
    fn list_relationships(&self, project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
        let _ = project_id;
        Err(CoreError::Repository(
            "relationship listing not implemented".to_owned(),
        ))
    }
    fn save_schema_embeddings(
        &mut self,
        project_id: ProjectId,
        embeddings: &[SchemaEmbedding],
    ) -> CoreResult<()> {
        let _ = (project_id, embeddings);
        Err(CoreError::Repository(
            "save_schema_embeddings not implemented".to_owned(),
        ))
    }
    fn list_schema_embeddings(&self, project_id: ProjectId) -> CoreResult<Vec<SchemaEmbedding>> {
        let _ = project_id;
        Err(CoreError::Repository(
            "list_schema_embeddings not implemented".to_owned(),
        ))
    }
    fn clear_schema_embeddings(&mut self, project_id: ProjectId) -> CoreResult<()> {
        let _ = project_id;
        Err(CoreError::Repository(
            "clear_schema_embeddings not implemented".to_owned(),
        ))
    }
    fn list_templates(&self, project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>>;
    fn save_metric_definition(
        &mut self,
        project_id: ProjectId,
        metric: &MetricDefinition,
        version: &MetricVersion,
    ) -> CoreResult<()>;
    fn list_metric_definitions(&self, project_id: ProjectId) -> CoreResult<Vec<MetricDefinition>>;
    fn save_dimension_definition(
        &mut self,
        project_id: ProjectId,
        dimension: &DimensionDefinition,
    ) -> CoreResult<()>;
    fn list_dimension_definitions(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<DimensionDefinition>>;
    fn save_analysis_run(
        &mut self,
        run: &AnalysisRun,
        sql: Option<&AnalysisSql>,
        results: &[AnalysisResultRow],
        warnings: &[AnalysisWarning],
    ) -> CoreResult<()>;
    fn list_analysis_runs(&self, project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>>;
    fn list_analysis_results(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Vec<AnalysisResultRow>>;
    fn get_analysis_sql(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Option<AnalysisSql>>;
    fn list_analysis_warnings(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Vec<AnalysisWarning>>;
    fn save_report_fragment(&mut self, fragment: &ReportFragment) -> CoreResult<()>;
    fn list_report_fragments(&self, project_id: ProjectId) -> CoreResult<Vec<ReportFragment>>;
    fn create_session(
        &mut self,
        project_id: Option<ProjectId>,
        mode: SessionMode,
    ) -> CoreResult<Session> {
        let _ = (project_id, mode);
        Err(CoreError::Repository(
            "session creation not implemented".to_owned(),
        ))
    }
    fn append_session_event(&mut self, event: &SessionEvent) -> CoreResult<()> {
        let _ = event;
        Ok(())
    }
    fn save_db_connection(
        &mut self,
        project_id: ProjectId,
        config: &DbConnectionConfig,
    ) -> CoreResult<()> {
        let _ = (project_id, config);
        Ok(())
    }
    fn list_db_connections(&self, project_id: ProjectId) -> CoreResult<Vec<DbConnectionConfig>> {
        let _ = project_id;
        Ok(Vec::new())
    }
    fn delete_db_connection(
        &mut self,
        project_id: ProjectId,
        connection_id: DataSourceId,
    ) -> CoreResult<()> {
        let _ = (project_id, connection_id);
        Ok(())
    }
    fn save_user_hint(&mut self, project_id: ProjectId, hint: &UserHint) -> CoreResult<()> {
        let _ = (project_id, hint);
        Ok(())
    }
    fn list_user_hints(
        &self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<UserHint>> {
        let _ = (project_id, table_name);
        Ok(Vec::new())
    }
    fn delete_user_hint(&mut self, project_id: ProjectId, hint_id: &str) -> CoreResult<()> {
        let _ = (project_id, hint_id);
        Ok(())
    }
    fn save_table_insight(
        &mut self,
        project_id: ProjectId,
        insight: &TableInsight,
    ) -> CoreResult<()> {
        let _ = (project_id, insight);
        Ok(())
    }
    fn list_table_insights(
        &self,
        project_id: ProjectId,
        table_name: &str,
        status_filter: Option<&str>,
    ) -> CoreResult<Vec<TableInsight>> {
        let _ = (project_id, table_name, status_filter);
        Ok(Vec::new())
    }
    fn end_session(&mut self, session_id: uuid::Uuid) -> CoreResult<()> {
        let _ = session_id;
        Ok(())
    }
    fn list_session_events(&self, session_id: uuid::Uuid) -> CoreResult<Vec<SessionEvent>> {
        let _ = session_id;
        Ok(Vec::new())
    }
}

impl<T> AppRepository for &mut T
where
    T: AppRepository + ?Sized,
{
    fn initialize_workspace(&mut self, workspace: &Workspace) -> CoreResult<()> {
        (**self).initialize_workspace(workspace)
    }

    fn validate_workspace(&self, workspace: &Workspace) -> CoreResult<()> {
        (**self).validate_workspace(workspace)
    }

    fn initialize_project(
        &mut self,
        project: &Project,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        (**self).initialize_project(project, data_file)
    }

    fn save_project(&mut self, project: &Project) -> CoreResult<()> {
        (**self).save_project(project)
    }

    fn list_projects(&self) -> CoreResult<Vec<Project>> {
        (**self).list_projects()
    }

    fn get_project(&self, id: ProjectId) -> CoreResult<Option<Project>> {
        (**self).get_project(id)
    }

    fn get_project_by_root(&self, root: &std::path::Path) -> CoreResult<Option<Project>> {
        (**self).get_project_by_root(root)
    }

    fn get_project_by_key(&self, key: &str) -> CoreResult<Option<Project>> {
        (**self).get_project_by_key(key)
    }

    fn delete_project(&mut self, key: &str) -> CoreResult<()> {
        (**self).delete_project(key)
    }

    fn purge_project(&mut self, key: &str) -> CoreResult<()> {
        (**self).purge_project(key)
    }

    fn save_project_data_file(
        &mut self,
        project_id: ProjectId,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        (**self).save_project_data_file(project_id, data_file)
    }

    fn list_project_data_files(&self, project_id: ProjectId) -> CoreResult<Vec<ProjectDataFile>> {
        (**self).list_project_data_files(project_id)
    }

    fn save_data_source(&mut self, project_id: ProjectId, source: &DataSource) -> CoreResult<()> {
        (**self).save_data_source(project_id, source)
    }

    fn save_table_profile(
        &mut self,
        project_id: ProjectId,
        profile: &TableProfile,
    ) -> CoreResult<()> {
        (**self).save_table_profile(project_id, profile)
    }

    fn list_table_profiles(&self, project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
        (**self).list_table_profiles(project_id)
    }

    fn list_semantic_roles(
        &self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<SemanticRole>> {
        (**self).list_semantic_roles(project_id, table_name)
    }

    fn list_semantic_roles_for_project(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<SemanticRole>> {
        (**self).list_semantic_roles_for_project(project_id)
    }

    fn upsert_semantic_role(
        &mut self,
        project_id: ProjectId,
        role: &SemanticRole,
    ) -> CoreResult<()> {
        (**self).upsert_semantic_role(project_id, role)
    }

    fn clear_semantic_role(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
        column_name: &str,
    ) -> CoreResult<()> {
        (**self).clear_semantic_role(project_id, table_name, column_name)
    }

    fn save_relationship(
        &mut self,
        project_id: ProjectId,
        relationship: &Relationship,
    ) -> CoreResult<()> {
        (**self).save_relationship(project_id, relationship)
    }

    fn list_relationships(&self, project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
        (**self).list_relationships(project_id)
    }

    fn save_schema_embeddings(
        &mut self,
        project_id: ProjectId,
        embeddings: &[SchemaEmbedding],
    ) -> CoreResult<()> {
        (**self).save_schema_embeddings(project_id, embeddings)
    }

    fn list_schema_embeddings(&self, project_id: ProjectId) -> CoreResult<Vec<SchemaEmbedding>> {
        (**self).list_schema_embeddings(project_id)
    }

    fn clear_schema_embeddings(&mut self, project_id: ProjectId) -> CoreResult<()> {
        (**self).clear_schema_embeddings(project_id)
    }

    fn list_templates(&self, project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>> {
        (**self).list_templates(project_id)
    }

    fn save_metric_definition(
        &mut self,
        project_id: ProjectId,
        metric: &MetricDefinition,
        version: &MetricVersion,
    ) -> CoreResult<()> {
        (**self).save_metric_definition(project_id, metric, version)
    }

    fn list_metric_definitions(&self, project_id: ProjectId) -> CoreResult<Vec<MetricDefinition>> {
        (**self).list_metric_definitions(project_id)
    }

    fn save_dimension_definition(
        &mut self,
        project_id: ProjectId,
        dimension: &DimensionDefinition,
    ) -> CoreResult<()> {
        (**self).save_dimension_definition(project_id, dimension)
    }

    fn list_dimension_definitions(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<DimensionDefinition>> {
        (**self).list_dimension_definitions(project_id)
    }

    fn save_analysis_run(
        &mut self,
        run: &AnalysisRun,
        sql: Option<&AnalysisSql>,
        results: &[AnalysisResultRow],
        warnings: &[AnalysisWarning],
    ) -> CoreResult<()> {
        (**self).save_analysis_run(run, sql, results, warnings)
    }

    fn list_analysis_runs(&self, project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
        (**self).list_analysis_runs(project_id)
    }

    fn list_analysis_results(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Vec<AnalysisResultRow>> {
        (**self).list_analysis_results(analysis_id)
    }

    fn get_analysis_sql(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Option<AnalysisSql>> {
        (**self).get_analysis_sql(analysis_id)
    }

    fn list_analysis_warnings(
        &self,
        analysis_id: crate::domain::AnalysisId,
    ) -> CoreResult<Vec<AnalysisWarning>> {
        (**self).list_analysis_warnings(analysis_id)
    }

    fn save_report_fragment(&mut self, fragment: &ReportFragment) -> CoreResult<()> {
        (**self).save_report_fragment(fragment)
    }

    fn list_report_fragments(&self, project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
        (**self).list_report_fragments(project_id)
    }

    fn create_session(
        &mut self,
        project_id: Option<ProjectId>,
        mode: SessionMode,
    ) -> CoreResult<Session> {
        (**self).create_session(project_id, mode)
    }

    fn append_session_event(&mut self, event: &SessionEvent) -> CoreResult<()> {
        (**self).append_session_event(event)
    }

    fn list_session_events(&self, session_id: uuid::Uuid) -> CoreResult<Vec<SessionEvent>> {
        (**self).list_session_events(session_id)
    }

    fn save_table_insight(
        &mut self,
        project_id: ProjectId,
        insight: &TableInsight,
    ) -> CoreResult<()> {
        (**self).save_table_insight(project_id, insight)
    }
    fn list_table_insights(
        &self,
        project_id: ProjectId,
        table_name: &str,
        status_filter: Option<&str>,
    ) -> CoreResult<Vec<TableInsight>> {
        (**self).list_table_insights(project_id, table_name, status_filter)
    }

    fn end_session(&mut self, session_id: uuid::Uuid) -> CoreResult<()> {
        (**self).end_session(session_id)
    }
}

pub trait AnalyticsEngine {
    fn initialize(&mut self, paths: &ProjectPaths) -> CoreResult<()>;
    fn import_csv(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        self.import_file(table_name, source, progress)
    }
    fn import_file(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        self.import_csv(table_name, source, progress)
    }
    fn import_directory(
        &mut self,
        table_name: &str,
        dir: &Path,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource>;
    fn sync_database(
        &mut self,
        table_name: &str,
        config: &DbConnectionConfig,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource>;
    fn check_for_updates(
        &mut self,
        table_name: &str,
        source_path: &Path,
        source_kind: SourceKind,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<CheckUpdatesResult>;
    fn save_file_tracker(
        &mut self,
        table_name: &str,
        records: &[FileTrackerRecord],
    ) -> CoreResult<()>;
    fn list_file_trackers(&self, table_name: &str) -> CoreResult<Vec<FileTrackerRecord>>;
    fn remove_file_tracker(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()>;
    fn clear_file_trackers(&mut self, table_name: &str) -> CoreResult<()>;
    fn drop_table(&mut self, table_name: &str) -> CoreResult<()> {
        let _ = table_name;
        Err(CoreError::Analytics(
            "drop_table not implemented".to_owned(),
        ))
    }
    fn remove_source_file(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()> {
        let _ = (table_name, file_hash);
        Err(CoreError::Analytics(
            "remove_source_file not implemented".to_owned(),
        ))
    }
    fn check_value_overlap(
        &self,
        left_table: &str,
        left_column: &str,
        right_table: &str,
        right_column: &str,
    ) -> CoreResult<Option<f64>> {
        let _ = (left_table, left_column, right_table, right_column);
        Ok(None)
    }
    fn profile_table(&self, table_name: &str, sample_rows: u64) -> CoreResult<TableProfile>;
    fn suggest_semantic_roles(&self, table_name: &str) -> CoreResult<Vec<SemanticSuggestion>>;
    fn validate_readonly_sql(&self, sql: &str) -> CoreResult<()>;
    fn execute_readonly_sql(&self, sql: &str) -> CoreResult<QueryResult>;
    fn preview_sql(&self, sql: &str, limit: usize) -> CoreResult<SqlPreview>;
}

impl<T> AnalyticsEngine for &mut T
where
    T: AnalyticsEngine + ?Sized,
{
    fn initialize(&mut self, paths: &ProjectPaths) -> CoreResult<()> {
        (**self).initialize(paths)
    }

    fn import_csv(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        (**self).import_csv(table_name, source, progress)
    }

    fn import_file(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        (**self).import_file(table_name, source, progress)
    }

    fn import_directory(
        &mut self,
        table_name: &str,
        dir: &Path,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        (**self).import_directory(table_name, dir, recursive, progress)
    }

    fn sync_database(
        &mut self,
        table_name: &str,
        config: &DbConnectionConfig,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        (**self).sync_database(table_name, config, progress)
    }

    fn check_for_updates(
        &mut self,
        table_name: &str,
        source_path: &Path,
        source_kind: SourceKind,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<CheckUpdatesResult> {
        (**self).check_for_updates(table_name, source_path, source_kind, recursive, progress)
    }

    fn save_file_tracker(
        &mut self,
        table_name: &str,
        records: &[FileTrackerRecord],
    ) -> CoreResult<()> {
        (**self).save_file_tracker(table_name, records)
    }

    fn list_file_trackers(&self, table_name: &str) -> CoreResult<Vec<FileTrackerRecord>> {
        (**self).list_file_trackers(table_name)
    }

    fn remove_file_tracker(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()> {
        (**self).remove_file_tracker(table_name, file_hash)
    }

    fn clear_file_trackers(&mut self, table_name: &str) -> CoreResult<()> {
        (**self).clear_file_trackers(table_name)
    }
    fn drop_table(&mut self, table_name: &str) -> CoreResult<()> {
        (**self).drop_table(table_name)
    }
    fn remove_source_file(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()> {
        (**self).remove_source_file(table_name, file_hash)
    }

    fn check_value_overlap(
        &self,
        left_table: &str,
        left_column: &str,
        right_table: &str,
        right_column: &str,
    ) -> CoreResult<Option<f64>> {
        (**self).check_value_overlap(left_table, left_column, right_table, right_column)
    }

    fn profile_table(&self, table_name: &str, sample_rows: u64) -> CoreResult<TableProfile> {
        (**self).profile_table(table_name, sample_rows)
    }

    fn suggest_semantic_roles(&self, table_name: &str) -> CoreResult<Vec<SemanticSuggestion>> {
        (**self).suggest_semantic_roles(table_name)
    }

    fn validate_readonly_sql(&self, sql: &str) -> CoreResult<()> {
        (**self).validate_readonly_sql(sql)
    }

    fn execute_readonly_sql(&self, sql: &str) -> CoreResult<QueryResult> {
        (**self).execute_readonly_sql(sql)
    }

    fn preview_sql(&self, sql: &str, limit: usize) -> CoreResult<SqlPreview> {
        (**self).preview_sql(sql, limit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlPreviewColumn {
    pub name: String,
    pub duckdb_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlPreview {
    pub columns: Vec<SqlPreviewColumn>,
    pub rows: Vec<Vec<String>>,
    pub displayed_rows: usize,
    pub total_rows: Option<usize>,
    pub truncated: bool,
    pub elapsed_ms: u128,
}

pub trait LlmClient {
    fn classify(
        &self,
        request: LlmClassifyRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmClassification> {
        let _ = (request, events);
        Err(CoreError::Llm("llm classify is not implemented".to_owned()))
    }

    fn plan(
        &self,
        request: LlmPlanRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmPlanResponse> {
        let _ = (request, events);
        Err(CoreError::Llm("llm plan is not implemented".to_owned()))
    }

    fn summarize(
        &self,
        request: LlmSummarizeRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmSummary> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "llm summarize is not implemented".to_owned(),
        ))
    }

    fn name_table(
        &self,
        request: LlmNameTableRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmNameTableResponse> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "llm name_table is not implemented".to_owned(),
        ))
    }

    fn repair(
        &self,
        request: LlmRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmRepairResponse> {
        let _ = (request, events);
        Err(CoreError::Llm("llm repair is not implemented".to_owned()))
    }

    fn generate_sql_draft(
        &self,
        request: SqlDraftRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlDraftResponse> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "sql draft generation is not implemented".to_owned(),
        ))
    }

    fn repair_sql_draft(
        &self,
        request: SqlRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlRepairResponse> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "sql draft repair is not implemented".to_owned(),
        ))
    }

    fn verify_query_intent(
        &self,
        request: SqlIntentReviewRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlIntentReviewResponse> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "sql intent verification is not implemented".to_owned(),
        ))
    }
}

impl<T> LlmClient for &T
where
    T: LlmClient + ?Sized,
{
    fn classify(
        &self,
        request: LlmClassifyRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmClassification> {
        (**self).classify(request, events)
    }

    fn plan(
        &self,
        request: LlmPlanRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmPlanResponse> {
        (**self).plan(request, events)
    }

    fn summarize(
        &self,
        request: LlmSummarizeRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmSummary> {
        (**self).summarize(request, events)
    }

    fn name_table(
        &self,
        request: LlmNameTableRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmNameTableResponse> {
        (**self).name_table(request, events)
    }

    fn repair(
        &self,
        request: LlmRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<LlmRepairResponse> {
        (**self).repair(request, events)
    }

    fn generate_sql_draft(
        &self,
        request: SqlDraftRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlDraftResponse> {
        (**self).generate_sql_draft(request, events)
    }

    fn repair_sql_draft(
        &self,
        request: SqlRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlRepairResponse> {
        (**self).repair_sql_draft(request, events)
    }

    fn verify_query_intent(
        &self,
        request: SqlIntentReviewRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SqlIntentReviewResponse> {
        (**self).verify_query_intent(request, events)
    }
}

pub trait SmallModelIntentClient: LlmClient {
    fn candidate_intent(
        &self,
        request: SmallModelIntentCandidateRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentCandidateResponse> {
        let _ = (request, events);
        Err(CoreError::Llm(
            "small model intent candidate is not implemented".to_owned(),
        ))
    }

    fn repair_intent(
        &self,
        request: SmallModelIntentRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentRepairResponse> {
        let response = self.repair(
            LlmRepairRequest {
                raw_output: request.previous_output,
                schema: request.context,
                errors: vec![request.feedback],
            },
            events,
        )?;
        Ok(SmallModelIntentRepairResponse {
            repaired: response.repaired,
            payload: response.payload,
        })
    }
}

impl<T> SmallModelIntentClient for &T
where
    T: SmallModelIntentClient + ?Sized,
{
    fn candidate_intent(
        &self,
        request: SmallModelIntentCandidateRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentCandidateResponse> {
        (**self).candidate_intent(request, events)
    }

    fn repair_intent(
        &self,
        request: SmallModelIntentRepairRequest,
        events: &mut dyn FnMut(LlmStreamEvent),
    ) -> CoreResult<SmallModelIntentRepairResponse> {
        (**self).repair_intent(request, events)
    }
}

pub trait SchemaRetriever {
    fn embed_text(&self, text: &str) -> CoreResult<Vec<f32>>;

    fn compute_schema_embeddings(
        &self,
        catalog: &[TableProfile],
        relationships: &[Relationship],
    ) -> CoreResult<Vec<SchemaEmbedding>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmClassifyRequest {
    pub user_message: String,
    pub project_id: Option<ProjectId>,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmClassification {
    pub kind: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmPlanRequest {
    pub question: String,
    pub catalog: Vec<TableProfile>,
    pub fields: Vec<FieldProfile>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmPlanResponse {
    pub plan: AnalysisPlan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmSummarizeRequest {
    pub question: String,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmSummary {
    pub answer_text: String,
    pub conclusion_json: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmNameTableRequest {
    pub table_name: Option<String>,
    pub fields: Vec<FieldProfile>,
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmNameTableResponse {
    pub table_name: String,
    pub rationale: String,
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmRepairRequest {
    pub raw_output: String,
    pub schema: String,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmRepairResponse {
    pub repaired: bool,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallModelIntentCandidateRequest {
    pub question: String,
    pub context: String,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallModelIntentCandidateResponse {
    pub raw_output: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallModelIntentRepairRequest {
    pub question: String,
    pub context: String,
    pub previous_output: String,
    pub feedback: String,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallModelIntentRepairResponse {
    pub repaired: bool,
    pub payload: String,
}

impl From<LlmPlanResponse> for AnalysisPlan {
    fn from(value: LlmPlanResponse) -> Self {
        value.plan
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmStreamEvent {
    TextChunk(String),
    Status(String),
    #[deprecated(note = "use TextChunk")]
    Token(String),
}
