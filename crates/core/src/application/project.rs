use std::path::{Path, PathBuf};

use crate::domain::{
    CheckUpdatesResult, DataSource, DataSourceId, FileTrackerRecord, Project, ProjectDataFile,
    ProjectId, SourceKind, Workspace, normalize_table_name,
};
use crate::ports::{
    AnalyticsEngine, AppRepository, CoreError, CoreResult, ImportProgress, LlmClient, ProjectPaths,
};

pub struct ProjectService<R, A> {
    repository: R,
    analytics: A,
}

impl<R, A> ProjectService<R, A>
where
    R: AppRepository,
    A: AnalyticsEngine,
{
    pub fn new(repository: R, analytics: A) -> Self {
        Self {
            repository,
            analytics,
        }
    }

    pub fn init_project(&mut self, project: Project) -> CoreResult<Project> {
        let workspace = Workspace {
            root: project.root.clone(),
        };
        let paths = ProjectPaths::new(&project.root, project.id);
        self.repository.initialize_workspace(&workspace)?;
        self.repository.save_project(&project)?;
        self.repository.initialize_project(
            &project,
            &ProjectDataFile {
                id: DataSourceId::new(),
                project_id: project.id,
                kind: "duckdb_main".to_owned(),
                relative_path: format!("data/{}/project.duckdb", project.id),
            },
        )?;
        self.analytics.initialize(&paths)?;
        Ok(project)
    }

    pub fn import_csv(
        &mut self,
        request: ImportCsvRequest,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<ImportCsvResponse> {
        if request.table_name.trim().is_empty() {
            return Err(CoreError::InvalidInput("table name is required".to_owned()));
        }

        let source =
            self.analytics
                .import_csv(&request.table_name, &request.source_path, progress)?;
        self.repository
            .save_data_source(request.project_id, &source)?;

        let profile = self.analytics.profile_table(&request.table_name, 10_000)?;
        self.repository
            .save_table_profile(request.project_id, &profile)?;

        Ok(ImportCsvResponse { source })
    }

    pub fn import_file(
        &mut self,
        request: ImportFileRequest,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<ImportCsvResponse> {
        let table_name =
            normalize_table_name(&request.table_name).map_err(|e| CoreError::InvalidInput(e.0))?;

        let mut source = self
            .analytics
            .import_file(&table_name, &request.source_path, progress)?;
        source.source_kind = request.source_kind;
        source.is_watched = request.is_watched;

        self.repository
            .save_data_source(request.project_id, &source)?;

        if request.is_watched {
            let file_size = std::fs::metadata(&request.source_path)
                .map(|m| m.len())
                .unwrap_or(0);
            let file_hash = crate::hash::sha256_file(&request.source_path)?;
            self.analytics.save_file_tracker(
                &table_name,
                &[FileTrackerRecord {
                    table_name: table_name.clone(),
                    file_hash,
                    file_path: request.source_path.display().to_string(),
                    file_size,
                    imported_at: String::new(),
                }],
            )?;
        }

        let profile = self.analytics.profile_table(&table_name, 10_000)?;
        self.repository
            .save_table_profile(request.project_id, &profile)?;

        Ok(ImportCsvResponse { source })
    }

    pub fn import_directory(
        &mut self,
        request: ImportDirectoryRequest,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<ImportCsvResponse> {
        let table_name =
            normalize_table_name(&request.table_name).map_err(|e| CoreError::InvalidInput(e.0))?;

        let mut source = self.analytics.import_directory(
            &table_name,
            &request.dir_path,
            request.recursive,
            progress,
        )?;
        source.source_kind = SourceKind::Directory;
        source.is_watched = request.is_watched;

        self.repository
            .save_data_source(request.project_id, &source)?;

        if request.is_watched {
            let records = Self::collect_files_for_tracking(
                &table_name,
                &request.dir_path,
                request.recursive,
            )?;
            if !records.is_empty() {
                self.analytics.save_file_tracker(&table_name, &records)?;
            }
        }

        let profile = self.analytics.profile_table(&table_name, 10_000)?;
        self.repository
            .save_table_profile(request.project_id, &profile)?;

        Ok(ImportCsvResponse { source })
    }

    pub fn sync_database(
        &mut self,
        request: SyncDatabaseRequest,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<ImportCsvResponse> {
        let source =
            self.analytics
                .sync_database(&request.table_name, &request.config, progress)?;
        self.repository
            .save_data_source(request.project_id, &source)?;

        let profile = self.analytics.profile_table(&request.table_name, 10_000)?;
        self.repository
            .save_table_profile(request.project_id, &profile)?;

        Ok(ImportCsvResponse { source })
    }

    pub fn check_for_updates(
        &mut self,
        table_name: &str,
        source_path: &Path,
        source_kind: SourceKind,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<CheckUpdatesResult> {
        self.analytics
            .check_for_updates(table_name, source_path, source_kind, recursive, progress)
    }

    fn collect_files_for_tracking(
        table_name: &str,
        dir: &Path,
        recursive: bool,
    ) -> CoreResult<Vec<FileTrackerRecord>> {
        let mut records = Vec::new();
        let entries = std::fs::read_dir(dir)
            .map_err(|e| CoreError::InvalidInput(format!("cannot read directory: {e}")))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "csv" | "tsv" | "parquet" | "json" | "jsonl"
                    ) {
                        let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        if let Ok(file_hash) = crate::hash::sha256_file(&path) {
                            records.push(FileTrackerRecord {
                                table_name: table_name.to_owned(),
                                file_hash,
                                file_path: path.display().to_string(),
                                file_size,
                                imported_at: String::new(),
                            });
                        }
                    }
                }
            } else if path.is_dir() && recursive {
                records.extend(Self::collect_files_for_tracking(
                    table_name, &path, recursive,
                )?);
            }
        }
        Ok(records)
    }

    pub fn analyze_table(
        &self,
        table_name: &str,
        project_id: ProjectId,
        llm: Option<&dyn LlmClient>,
    ) -> CoreResult<crate::table_analyzer::TableAnalysisReport> {
        let profile = self.analytics.profile_table(table_name, 10_000)?;
        let hints = self.repository.list_user_hints(project_id, table_name)?;
        Ok(crate::table_analyzer::analyze_table(&profile, &hints, llm))
    }

    pub fn analyze_relationships(
        &self,
        project_id: ProjectId,
        llm: Option<&dyn LlmClient>,
    ) -> CoreResult<crate::relationship_analyzer::RelationshipAnalysisReport> {
        let catalog = self.repository.list_table_profiles(project_id)?;
        let relationships = self.repository.list_relationships(project_id)?;
        let embeddings = self.repository.list_schema_embeddings(project_id).ok();
        let report = crate::relationship_analyzer::analyze_relationships(
            &catalog,
            &relationships,
            llm,
            None,
            embeddings.as_deref(),
        );
        Ok(report)
    }

    pub fn into_parts(self) -> (R, A) {
        (self.repository, self.analytics)
    }
}

// ---------------------------------------------------------------------------
// Request / response types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCsvRequest {
    pub project_id: ProjectId,
    pub source_path: PathBuf,
    pub table_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCsvResponse {
    pub source: DataSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFileRequest {
    pub project_id: ProjectId,
    pub source_path: PathBuf,
    pub table_name: String,
    pub source_kind: SourceKind,
    pub is_watched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDirectoryRequest {
    pub project_id: ProjectId,
    pub dir_path: PathBuf,
    pub table_name: String,
    pub recursive: bool,
    pub is_watched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncDatabaseRequest {
    pub project_id: ProjectId,
    pub table_name: String,
    pub config: crate::domain::DbConnectionConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckUpdatesRequest {
    pub project_id: ProjectId,
    pub table_name: String,
}
