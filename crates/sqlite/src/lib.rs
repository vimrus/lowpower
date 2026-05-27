mod repository;

use std::convert::TryFrom;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use app_core::domain::ReportFragment;
use app_core::domain::{
    ProjectDataFile, ProjectStatus, Session, SessionMode, SessionStatus, Workspace,
};
use app_core::{
    AnalysisId, AnalysisResultRow, AnalysisSql, AnalysisStatus, AnalysisWarning, AppRepository,
    CoreError, CoreResult, FieldProfile, JoinCardinality, JoinType, LanguageMode, Project,
    ProjectConfig, ProjectId, SchemaEmbedding, SchemaEmbeddingType, SemanticRoleKind, TableInsight,
    TableProfile, TemplateAnalysisKind,
};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

const SCHEMA_VERSION: i64 = 10;
const APPLICATION_ID: i64 = 0x47524f57; // "GROW"
const MIN_COMPATIBLE_SCHEMA_VERSION: i64 = SCHEMA_VERSION;

#[derive(Debug, Clone)]
pub struct SqliteAppRepository {
    database_path: PathBuf,
}

impl SqliteAppRepository {
    pub fn new(database_path: impl Into<PathBuf>) -> Self {
        Self {
            database_path: database_path.into(),
        }
    }

    pub fn initialize(&mut self, project: &Project) -> CoreResult<()> {
        let workspace = Workspace {
            root: project.root.clone(),
        };
        let data_file = ProjectDataFile {
            id: app_core::DataSourceId::new(),
            project_id: project.id,
            kind: "duckdb_main".to_owned(),
            relative_path: format!("data/{}/project.duckdb", project.id),
        };
        self.initialize_workspace(&workspace)?;
        self.save_project(project)?;
        self.initialize_project(project, &data_file)
    }

    pub fn database_path(&self) -> &PathBuf {
        &self.database_path
    }

    pub fn get_session(&self, session_id: Uuid) -> CoreResult<Option<Session>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .query_row(
                "
                SELECT id, project_id, mode, status, started_at, ended_at
                FROM sessions
                WHERE id = ?1
                ",
                params![session_id.to_string()],
                |row| {
                    let id: String = row.get(0)?;
                    let project_id: Option<String> = row.get(1)?;
                    let mode: String = row.get(2)?;
                    let status: String = row.get(3)?;
                    let started_at: Option<String> = row.get(4)?;
                    let ended_at: Option<String> = row.get(5)?;
                    Ok((id, project_id, mode, status, started_at, ended_at))
                },
            )
            .optional()
            .map_err(|error| CoreError::Repository(format!("failed to query session: {error}")))?
            .map(|(id, project_id, mode, status, started_at, ended_at)| {
                let id = Uuid::parse_str(&id).map_err(|error| {
                    CoreError::Repository(format!(
                        "invalid session id stored in sqlite `{id}`: {error}"
                    ))
                })?;
                let project_id = project_id
                    .map(|value| {
                        Uuid::parse_str(&value)
                            .map(ProjectId::from_uuid)
                            .map_err(|error| {
                                CoreError::Repository(format!(
                                    "invalid project id stored in sqlite `{value}`: {error}"
                                ))
                            })
                    })
                    .transpose()?;
                Ok(Session {
                    id,
                    project_id,
                    mode: match mode.as_str() {
                        "Tui" => SessionMode::Tui,
                        "Web" => SessionMode::Web,
                        other => {
                            return Err(CoreError::Repository(format!(
                                "invalid session mode stored in sqlite `{other}`"
                            )));
                        }
                    },
                    status: match status.as_str() {
                        "Active" => SessionStatus::Active,
                        "Ended" => SessionStatus::Ended,
                        other => {
                            return Err(CoreError::Repository(format!(
                                "invalid session status stored in sqlite `{other}`"
                            )));
                        }
                    },
                    started_at,
                    ended_at,
                })
            })
            .transpose()
    }

    fn open_connection(&self) -> CoreResult<Connection> {
        if let Some(parent) = self.database_path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                CoreError::Repository(format!(
                    "failed to create sqlite directory {}: {error}",
                    parent.display()
                ))
            })?;
        }

        Connection::open(&self.database_path).map_err(|error| {
            CoreError::Repository(format!(
                "failed to open sqlite database {}: {error}",
                self.database_path.display()
            ))
        })
    }

    fn run_migrations(connection: &Connection) -> CoreResult<()> {
        connection
            .execute_batch(
                "
                PRAGMA foreign_keys = ON;

                CREATE TABLE IF NOT EXISTS schema_migrations (
                    version INTEGER PRIMARY KEY,
                    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS projects (
                    id TEXT PRIMARY KEY,
                    key TEXT NOT NULL UNIQUE,
                    display_name TEXT NOT NULL,
                    root TEXT NOT NULL,
                    status TEXT NOT NULL DEFAULT 'Active',
                    deleted_at TEXT,
                    default_language TEXT NOT NULL,
                    offline INTEGER NOT NULL,
                    model_name TEXT NOT NULL,
                    model_path TEXT NOT NULL,
                    quantization TEXT NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS app_metadata (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                );

                CREATE TABLE IF NOT EXISTS project_data_files (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    relative_path TEXT NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE(project_id, kind),
                    FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS industry_templates (
                    project_id TEXT NOT NULL,
                    key TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    enabled INTEGER NOT NULL,
                    PRIMARY KEY (project_id, key),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS data_sources (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    source_path TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    status TEXT NOT NULL,
                    row_count INTEGER,
                    error_message TEXT,
                    imported_at TEXT,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, table_name),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS tables (
                    project_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    description TEXT,
                    estimated_rows INTEGER,
                    profile_updated_at TEXT,
                    PRIMARY KEY (project_id, name),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS columns (
                    project_id TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    name TEXT NOT NULL,
                    data_type TEXT NOT NULL,
                    null_ratio REAL,
                    estimated_distinct_count INTEGER,
                    top_values_json TEXT NOT NULL DEFAULT '[]',
                    min_value TEXT,
                    max_value TEXT,
                    description TEXT,
                    semantic_role TEXT,
                    semantic_confirmed INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (project_id, table_name, name),
                    FOREIGN KEY (project_id, table_name) REFERENCES tables(project_id, name) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS semantic_roles (
                    project_id TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    column_name TEXT NOT NULL,
                    role TEXT NOT NULL,
                    subject_type TEXT,
                    confidence REAL,
                    confirmed_by_user INTEGER NOT NULL,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    PRIMARY KEY (project_id, table_name, column_name, role)
                );

                CREATE TABLE IF NOT EXISTS relationships (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    left_table TEXT NOT NULL,
                    left_column TEXT NOT NULL,
                    right_table TEXT NOT NULL,
                    right_column TEXT NOT NULL,
                    join_type TEXT NOT NULL,
                    cardinality TEXT NOT NULL,
                    description TEXT,
                    confirmed_by_user INTEGER NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, name),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS metrics (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    key TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    current_version INTEGER NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, key),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS metric_versions (
                    metric_id TEXT NOT NULL,
                    version INTEGER NOT NULL,
                    expression_json TEXT NOT NULL,
                    filters_json TEXT NOT NULL DEFAULT '[]',
                    time_field_json TEXT,
                    description TEXT,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    PRIMARY KEY (metric_id, version),
                    FOREIGN KEY (metric_id) REFERENCES metrics(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS dimensions (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    key TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    source_table TEXT NOT NULL,
                    source_column TEXT NOT NULL,
                    description TEXT,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, key),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS analyses (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    session_id TEXT,
                    question TEXT,
                    analysis_type TEXT NOT NULL,
                    status TEXT NOT NULL,
                    plan_json TEXT NOT NULL,
                    result_summary_json TEXT,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS analysis_sql (
                    analysis_id TEXT PRIMARY KEY,
                    sql TEXT NOT NULL,
                    FOREIGN KEY (analysis_id) REFERENCES analyses(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS analysis_results (
                    analysis_id TEXT NOT NULL,
                    row_index INTEGER NOT NULL,
                    row_json TEXT NOT NULL,
                    PRIMARY KEY (analysis_id, row_index),
                    FOREIGN KEY (analysis_id) REFERENCES analyses(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS analysis_warnings (
                    analysis_id TEXT NOT NULL,
                    warning TEXT NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    FOREIGN KEY (analysis_id) REFERENCES analyses(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS report_fragments (
                    analysis_id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    session_id TEXT,
                    analysis_type TEXT NOT NULL,
                    issue TEXT NOT NULL,
                    analysis_plan TEXT NOT NULL,
                    metric_scope TEXT NOT NULL,
                    metric_snapshot TEXT NOT NULL DEFAULT '',
                    dimension_snapshot TEXT NOT NULL DEFAULT '',
                    sql TEXT NOT NULL,
                    results TEXT NOT NULL,
                    conclusion TEXT NOT NULL,
                    facts_json TEXT NOT NULL DEFAULT '[]',
                    interpretations_json TEXT NOT NULL DEFAULT '[]',
                    hypotheses_json TEXT NOT NULL DEFAULT '[]',
                    next_steps_json TEXT NOT NULL DEFAULT '[]',
                    warnings_json TEXT NOT NULL,
                    sort_key TEXT NOT NULL DEFAULT '',
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
                    FOREIGN KEY (analysis_id) REFERENCES analyses(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS sessions (
                    id TEXT PRIMARY KEY,
                    project_id TEXT,
                    mode TEXT NOT NULL,
                    status TEXT NOT NULL,
                    started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    ended_at TEXT,
                    FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS session_events (
                    id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    event_index INTEGER NOT NULL,
                    event_type TEXT NOT NULL,
                    payload_json TEXT NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE(session_id, event_index),
                    FOREIGN KEY(session_id) REFERENCES sessions(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS schema_embeddings (
                    project_id TEXT NOT NULL,
                    embedding_key TEXT NOT NULL,
                    embedding_text TEXT NOT NULL,
                    embedding_type TEXT NOT NULL,
                    vector_blob BLOB NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    PRIMARY KEY (project_id, embedding_key),
                    FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS db_connections (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    db_type TEXT NOT NULL,
                    host TEXT NOT NULL,
                    port INTEGER NOT NULL,
                    database_name TEXT NOT NULL,
                    username TEXT NOT NULL,
                    password_encrypted TEXT NOT NULL,
                    ssl INTEGER NOT NULL DEFAULT 0,
                    remote_table TEXT NOT NULL DEFAULT '',
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, table_name),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS user_hints (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    table_name TEXT,
                    column_name TEXT,
                    hint_type TEXT NOT NULL,
                    content TEXT NOT NULL,
                    evidence_strength TEXT NOT NULL DEFAULT 'user_stated',
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    UNIQUE (project_id, table_name, column_name, hint_type),
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );

                CREATE TABLE IF NOT EXISTS table_insights (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    column_name TEXT,
                    insight_type TEXT NOT NULL,
                    confidence REAL NOT NULL DEFAULT 0.0,
                    content TEXT NOT NULL,
                    evidence TEXT NOT NULL DEFAULT '',
                    status TEXT NOT NULL DEFAULT 'pending',
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
                );
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to run sqlite migrations: {error}"))
            })?;

        Self::add_nullable_column(connection, "analyses", "session_id", "TEXT")?;
        Self::add_nullable_column(connection, "report_fragments", "session_id", "TEXT")?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "facts_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "interpretations_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "hypotheses_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "next_steps_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "sort_key",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "metric_snapshot",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        Self::add_nullable_column(
            connection,
            "report_fragments",
            "dimension_snapshot",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        Self::add_nullable_column(
            connection,
            "data_sources",
            "source_kind",
            "TEXT NOT NULL DEFAULT 'file'",
        )?;
        Self::add_nullable_column(
            connection,
            "data_sources",
            "is_watched",
            "INTEGER NOT NULL DEFAULT 0",
        )?;

        connection
            .execute(
                "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?1)",
                params![SCHEMA_VERSION],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to record schema version: {error}"))
            })?;

        Ok(())
    }

    fn add_nullable_column(
        connection: &Connection,
        table: &str,
        column: &str,
        column_type: &str,
    ) -> CoreResult<()> {
        let exists = connection
            .query_row(
                &format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1 LIMIT 1"),
                params![column],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to inspect sqlite schema for {table}.{column}: {error}"
                ))
            })?
            .is_some();

        if !exists {
            connection
                .execute(
                    &format!("ALTER TABLE {table} ADD COLUMN {column} {column_type}"),
                    [],
                )
                .map_err(|error| {
                    CoreError::Repository(format!(
                        "failed to add sqlite column {table}.{column}: {error}"
                    ))
                })?;
        }

        Ok(())
    }

    fn seed_templates(connection: &Connection, project_id: ProjectId) -> CoreResult<()> {
        let templates = [
            ("ecommerce", "E-commerce"),
            ("content", "Content"),
            ("saas", "SaaS"),
            ("gaming", "Gaming"),
        ];

        for (key, display_name) in templates {
            connection
                .execute(
                    "
                    INSERT OR IGNORE INTO industry_templates (
                        project_id,
                        key,
                        display_name,
                        enabled
                    ) VALUES (?1, ?2, ?3, 0)
                    ",
                    params![project_id.to_string(), key, display_name],
                )
                .map_err(|error| {
                    CoreError::Repository(format!(
                        "failed to seed industry template `{key}`: {error}"
                    ))
                })?;
        }

        Ok(())
    }

    fn parse_language_mode(value: &str) -> CoreResult<LanguageMode> {
        match value {
            "Chinese" => Ok(LanguageMode::Chinese),
            "English" => Ok(LanguageMode::English),
            "Bilingual" => Ok(LanguageMode::Bilingual),
            other => Err(CoreError::Repository(format!(
                "unknown language mode stored in sqlite: {other}"
            ))),
        }
    }

    fn parse_project_status(value: &str) -> ProjectStatus {
        match value {
            "Deleted" => ProjectStatus::Deleted,
            _ => ProjectStatus::Active,
        }
    }

    fn decode_project_row(
        project_id: String,
        key: String,
        name: String,
        root: String,
        status: String,
        deleted_at: Option<String>,
        language: String,
        offline: i64,
        model_name: String,
        model_path: String,
        quantization: String,
    ) -> CoreResult<Project> {
        let parsed_id = Uuid::parse_str(&project_id).map_err(|error| {
            CoreError::Repository(format!(
                "invalid project id stored in sqlite `{project_id}`: {error}"
            ))
        })?;

        Ok(Project {
            id: ProjectId::from_uuid(parsed_id),
            key,
            name,
            root: PathBuf::from(root),
            status: Self::parse_project_status(&status),
            deleted_at,
            config: ProjectConfig {
                default_language: Self::parse_language_mode(&language)?,
                offline: offline != 0,
                model: app_core::ModelConfig {
                    model_name,
                    model_path: PathBuf::from(model_path),
                    quantization,
                },
            },
        })
    }

    fn project_select_sql(where_clause: &str) -> String {
        format!(
            "
            SELECT
                id,
                key,
                display_name,
                root,
                status,
                deleted_at,
                default_language,
                offline,
                model_name,
                model_path,
                quantization
            FROM projects
            {where_clause}
            "
        )
    }

    fn parse_semantic_role(value: &str) -> CoreResult<SemanticRoleKind> {
        SemanticRoleKind::from_str(value).map_err(|error| {
            CoreError::Repository(format!("unknown semantic role stored in sqlite: {error}"))
        })
    }

    fn parse_top_values_json(value: &str) -> CoreResult<Vec<String>> {
        serde_json::from_str(value).map_err(|error| {
            CoreError::Repository(format!(
                "failed to decode top values stored in sqlite: {error}"
            ))
        })
    }

    fn parse_join_type(value: &str) -> CoreResult<JoinType> {
        match value {
            "Inner" => Ok(JoinType::Inner),
            "Left" => Ok(JoinType::Left),
            other => Err(CoreError::Repository(format!(
                "unknown join type stored in sqlite: {other}"
            ))),
        }
    }

    fn parse_join_cardinality(value: &str) -> CoreResult<JoinCardinality> {
        match value {
            "OneToOne" => Ok(JoinCardinality::OneToOne),
            "OneToMany" => Ok(JoinCardinality::OneToMany),
            "ManyToOne" => Ok(JoinCardinality::ManyToOne),
            "ManyToMany" => Ok(JoinCardinality::ManyToMany),
            other => Err(CoreError::Repository(format!(
                "unknown join cardinality stored in sqlite: {other}"
            ))),
        }
    }
    fn parse_analysis_status(value: &str) -> CoreResult<AnalysisStatus> {
        match value {
            "Planned" => Ok(AnalysisStatus::Planned),
            "SqlGenerated" => Ok(AnalysisStatus::SqlGenerated),
            "Running" => Ok(AnalysisStatus::Running),
            "Completed" => Ok(AnalysisStatus::Completed),
            other if other.starts_with("Failed") => Ok(AnalysisStatus::Failed {
                message: other.to_owned(),
            }),
            other => Err(CoreError::Repository(format!(
                "unknown analysis status stored in sqlite: {other}"
            ))),
        }
    }

    pub fn list_table_profiles(&self, project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT
                    t.name,
                    t.estimated_rows,
                    c.name,
                    c.data_type,
                    c.null_ratio,
                    c.estimated_distinct_count,
                    c.top_values_json,
                    c.semantic_role
                FROM tables t
                LEFT JOIN columns c
                    ON c.project_id = t.project_id
                   AND c.table_name = t.name
                WHERE t.project_id = ?1
                ORDER BY t.name, c.name
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to prepare table profile query: {error}"))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<f64>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query table profiles: {error}"))
            })?;

        let mut profiles = Vec::new();
        let mut current_profile: Option<TableProfile> = None;
        let mut current_table_name: Option<String> = None;

        for row in rows {
            let (
                table_name,
                estimated_rows,
                column_name,
                data_type,
                null_ratio,
                estimated_distinct_count,
                top_values_json,
                semantic_role,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode table profile row: {error}"))
            })?;

            if current_table_name.as_deref() != Some(table_name.as_str()) {
                if let Some(profile) = current_profile.take() {
                    profiles.push(profile);
                }
                current_table_name = Some(table_name.clone());
                current_profile = Some(TableProfile {
                    table_name,
                    estimated_rows: estimated_rows
                        .map(|value| {
                            u64::try_from(value).map_err(|error| {
                                CoreError::Repository(format!(
                                    "negative estimated row count stored in sqlite: {error}"
                                ))
                            })
                        })
                        .transpose()?,
                    fields: Vec::new(),
                });
            }

            if let Some(column_name) = column_name {
                let data_type = data_type.ok_or_else(|| {
                    CoreError::Repository(
                        "missing column data type while loading table profile".to_owned(),
                    )
                })?;
                let top_values_json = top_values_json.ok_or_else(|| {
                    CoreError::Repository(
                        "missing top values while loading table profile".to_owned(),
                    )
                })?;

                let field = FieldProfile {
                    name: column_name,
                    data_type,
                    null_ratio,
                    estimated_distinct_count: estimated_distinct_count
                        .map(|value| {
                            u64::try_from(value).map_err(|error| {
                                CoreError::Repository(format!(
                                    "negative estimated distinct count stored in sqlite: {error}"
                                ))
                            })
                        })
                        .transpose()?,
                    top_values: Self::parse_top_values_json(&top_values_json)?,
                    semantic_role: semantic_role
                        .as_deref()
                        .map(Self::parse_semantic_role)
                        .transpose()?,
                };

                if let Some(profile) = current_profile.as_mut() {
                    profile.fields.push(field);
                }
            }
        }

        if let Some(profile) = current_profile {
            profiles.push(profile);
        }

        Ok(profiles)
    }

    fn parse_template_analysis_kind(value: &str) -> CoreResult<TemplateAnalysisKind> {
        match value {
            "trend" | "Trend" => Ok(TemplateAnalysisKind::Trend),
            "breakdown" | "Breakdown" => Ok(TemplateAnalysisKind::Breakdown),
            "funnel" | "Funnel" => Ok(TemplateAnalysisKind::Funnel),
            "retention" | "Retention" => Ok(TemplateAnalysisKind::Retention),
            other => Err(CoreError::Repository(format!(
                "unknown analysis type stored in sqlite: {other}"
            ))),
        }
    }

    fn save_analysis_sql(
        tx: &rusqlite::Transaction<'_>,
        analysis_id: AnalysisId,
        sql: Option<&AnalysisSql>,
    ) -> CoreResult<()> {
        match sql {
            Some(sql) => {
                tx.execute(
                    "
                    INSERT INTO analysis_sql (analysis_id, sql)
                    VALUES (?1, ?2)
                    ON CONFLICT(analysis_id) DO UPDATE SET sql = excluded.sql
                    ",
                    params![analysis_id.to_string(), sql.sql],
                )
                .map_err(|error| {
                    CoreError::Repository(format!("failed to save analysis sql: {error}"))
                })?;
            }
            None => {
                tx.execute(
                    "DELETE FROM analysis_sql WHERE analysis_id = ?1",
                    params![analysis_id.to_string()],
                )
                .map_err(|error| {
                    CoreError::Repository(format!("failed to clear analysis sql: {error}"))
                })?;
            }
        }

        Ok(())
    }

    fn save_analysis_results(
        tx: &rusqlite::Transaction<'_>,
        analysis_id: AnalysisId,
        rows: &[AnalysisResultRow],
    ) -> CoreResult<()> {
        tx.execute(
            "DELETE FROM analysis_results WHERE analysis_id = ?1",
            params![analysis_id.to_string()],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to clear analysis results: {error}"))
        })?;

        let mut statement = tx
            .prepare(
                "
                INSERT INTO analysis_results (analysis_id, row_index, row_json)
                VALUES (?1, ?2, ?3)
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare analysis results insert: {error}"
                ))
            })?;

        for row in rows {
            statement
                .execute(params![
                    analysis_id.to_string(),
                    row.row_index,
                    row.row_json
                ])
                .map_err(|error| {
                    CoreError::Repository(format!(
                        "failed to save analysis result row {}: {error}",
                        row.row_index
                    ))
                })?;
        }

        Ok(())
    }

    fn save_analysis_warnings(
        tx: &rusqlite::Transaction<'_>,
        analysis_id: AnalysisId,
        warnings: &[AnalysisWarning],
    ) -> CoreResult<()> {
        tx.execute(
            "DELETE FROM analysis_warnings WHERE analysis_id = ?1",
            params![analysis_id.to_string()],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to clear analysis warnings: {error}"))
        })?;

        let mut statement = tx
            .prepare(
                "
                INSERT INTO analysis_warnings (analysis_id, warning)
                VALUES (?1, ?2)
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare analysis warnings insert: {error}"
                ))
            })?;

        for warning in warnings {
            statement
                .execute(params![analysis_id.to_string(), warning.warning])
                .map_err(|error| {
                    CoreError::Repository(format!("failed to save analysis warning: {error}"))
                })?;
        }

        Ok(())
    }

    fn save_report_fragment_row(
        tx: &rusqlite::Transaction<'_>,
        fragment: &ReportFragment,
    ) -> CoreResult<()> {
        let warnings_json = serde_json::to_string(&fragment.warnings).map_err(|error| {
            CoreError::Repository(format!("failed to serialize report warnings: {error}"))
        })?;
        let facts_json = serde_json::to_string(&fragment.facts).map_err(|error| {
            CoreError::Repository(format!("failed to serialize report facts: {error}"))
        })?;
        let interpretations_json =
            serde_json::to_string(&fragment.interpretations).map_err(|error| {
                CoreError::Repository(format!(
                    "failed to serialize report interpretations: {error}"
                ))
            })?;
        let hypotheses_json = serde_json::to_string(&fragment.hypotheses).map_err(|error| {
            CoreError::Repository(format!("failed to serialize report hypotheses: {error}"))
        })?;
        let next_steps_json = serde_json::to_string(&fragment.next_steps).map_err(|error| {
            CoreError::Repository(format!("failed to serialize report next steps: {error}"))
        })?;

        tx.execute(
            "
            INSERT INTO report_fragments (
                analysis_id,
                project_id,
                session_id,
                analysis_type,
                issue,
                analysis_plan,
                metric_scope,
                sql,
                results,
                conclusion,
                facts_json,
                interpretations_json,
                hypotheses_json,
                next_steps_json,
                warnings_json,
                sort_key
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(analysis_id) DO UPDATE SET
                project_id = excluded.project_id,
                session_id = excluded.session_id,
                analysis_type = excluded.analysis_type,
                issue = excluded.issue,
                analysis_plan = excluded.analysis_plan,
                metric_scope = excluded.metric_scope,
                sql = excluded.sql,
                results = excluded.results,
                conclusion = excluded.conclusion,
                facts_json = excluded.facts_json,
                interpretations_json = excluded.interpretations_json,
                hypotheses_json = excluded.hypotheses_json,
                next_steps_json = excluded.next_steps_json,
                warnings_json = excluded.warnings_json,
                sort_key = excluded.sort_key
            ",
            params![
                fragment.analysis_id.to_string(),
                fragment.project_id.to_string(),
                fragment.session_id.map(|session_id| session_id.to_string()),
                fragment.analysis_type.to_string(),
                fragment.issue,
                fragment.analysis_plan,
                fragment.metric_scope,
                fragment.sql,
                fragment.results,
                fragment.conclusion,
                facts_json,
                interpretations_json,
                hypotheses_json,
                next_steps_json,
                warnings_json,
                fragment.sort_key.clone().unwrap_or_default(),
            ],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to save report fragment: {error}"))
        })?;

        Ok(())
    }

    fn fetch_analysis_results(
        &self,
        analysis_id: AnalysisId,
    ) -> CoreResult<Vec<AnalysisResultRow>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT row_index, row_json
                FROM analysis_results
                WHERE analysis_id = ?1
                ORDER BY row_index
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to prepare analysis results query: {error}"))
            })?;

        let rows = statement
            .query_map(params![analysis_id.to_string()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query analysis results: {error}"))
            })?;

        let mut results = Vec::new();
        for row in rows {
            let (row_index, row_json) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode analysis result row: {error}"))
            })?;
            results.push(AnalysisResultRow {
                analysis_id,
                row_index,
                row_json,
            });
        }

        Ok(results)
    }

    fn fetch_analysis_warnings(&self, analysis_id: AnalysisId) -> CoreResult<Vec<AnalysisWarning>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT warning
                FROM analysis_warnings
                WHERE analysis_id = ?1
                ORDER BY rowid
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare analysis warnings query: {error}"
                ))
            })?;

        let rows = statement
            .query_map(params![analysis_id.to_string()], |row| {
                Ok(row.get::<_, String>(0)?)
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query analysis warnings: {error}"))
            })?;

        let mut warnings = Vec::new();
        for row in rows {
            let warning = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode analysis warning row: {error}"))
            })?;
            warnings.push(AnalysisWarning {
                analysis_id,
                warning,
            });
        }

        Ok(warnings)
    }

    fn fetch_report_fragments(&self, project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT analysis_id, session_id, analysis_type, issue, analysis_plan, metric_scope, sql, results, conclusion, facts_json, interpretations_json, hypotheses_json, next_steps_json, warnings_json, sort_key, created_at
                FROM report_fragments
                WHERE project_id = ?1
                ORDER BY sort_key DESC, created_at DESC, analysis_id DESC
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare report fragment query: {error}"
                ))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, Option<String>>(15)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query report fragments: {error}"))
            })?;

        let mut fragments = Vec::new();
        for row in rows {
            let (
                analysis_id,
                session_id,
                analysis_type,
                issue,
                analysis_plan,
                metric_scope,
                sql,
                results,
                conclusion,
                facts_json,
                interpretations_json,
                hypotheses_json,
                next_steps_json,
                warnings_json,
                sort_key,
                created_at,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode report fragment row: {error}"))
            })?;
            let analysis_id = Uuid::parse_str(&analysis_id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid analysis id stored in report fragments `{analysis_id}`: {error}"
                ))
            })?;
            let warnings = serde_json::from_str(&warnings_json).map_err(|error| {
                CoreError::Repository(format!("failed to decode report warnings: {error}"))
            })?;
            let facts = decode_string_vec(facts_json, "report facts")?;
            let interpretations =
                decode_string_vec(interpretations_json, "report interpretations")?;
            let hypotheses = decode_string_vec(hypotheses_json, "report hypotheses")?;
            let next_steps = decode_string_vec(next_steps_json, "report next steps")?;
            fragments.push(ReportFragment {
                analysis_id: AnalysisId::from_uuid(analysis_id),
                project_id,
                session_id: session_id
                    .map(|value| {
                        Uuid::parse_str(&value)
                            .map_err(|error| {
                                CoreError::Repository(format!(
                                    "invalid report session id stored in sqlite `{value}`: {error}"
                                ))
                            })
                            .map(Some)
                    })
                    .transpose()?
                    .flatten(),
                analysis_type: Self::parse_template_analysis_kind(&analysis_type)?,
                issue,
                analysis_plan,
                metric_scope,
                sql,
                results,
                conclusion,
                facts,
                interpretations,
                hypotheses,
                next_steps,
                warnings,
                sort_key: Some(sort_key).filter(|value| !value.is_empty()),
                created_at,
            });
        }

        Ok(fragments)
    }
}

pub(crate) fn map_insight_row(row: &rusqlite::Row<'_>) -> Result<TableInsight, rusqlite::Error> {
    Ok(TableInsight {
        id: row.get(0)?,
        table_name: row.get(1)?,
        column_name: row.get(2)?,
        insight_type: row.get(3)?,
        confidence: row.get(4)?,
        content: row.get(5)?,
        evidence: row.get(6)?,
        status: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn decode_string_vec(value: String, label: &str) -> CoreResult<Vec<String>> {
    if value.trim().is_empty() {
        return Ok(Vec::new());
    }

    serde_json::from_str(&value)
        .map_err(|error| CoreError::Repository(format!("failed to decode {label}: {error}")))
}

impl SqliteAppRepository {
    pub fn save_schema_embeddings(
        &mut self,
        project_id: ProjectId,
        embeddings: &[SchemaEmbedding],
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "INSERT OR REPLACE INTO schema_embeddings
                 (project_id, embedding_key, embedding_text, embedding_type, vector_blob)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|error| CoreError::Repository(format!("prepare embedding insert: {error}")))?;
        for embedding in embeddings {
            let blob = serialize_f32_vector(&embedding.vector);
            let etype = match embedding.embedding_type {
                SchemaEmbeddingType::Table => "Table",
                SchemaEmbeddingType::Field => "Field",
            };
            statement
                .execute(params![
                    project_id.to_string(),
                    embedding.embedding_key,
                    embedding.embedding_text,
                    etype,
                    blob,
                ])
                .map_err(|error| CoreError::Repository(format!("save embedding: {error}")))?;
        }
        Ok(())
    }

    pub fn list_schema_embeddings(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<SchemaEmbedding>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "SELECT embedding_key, embedding_text, embedding_type, vector_blob
                 FROM schema_embeddings WHERE project_id = ?1",
            )
            .map_err(|error| CoreError::Repository(format!("prepare embedding list: {error}")))?;
        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                let key: String = row.get(0)?;
                let text: String = row.get(1)?;
                let etype_str: String = row.get(2)?;
                let blob: Vec<u8> = row.get(3)?;
                Ok((key, text, etype_str, deserialize_f32_vector(&blob)))
            })
            .map_err(|error| CoreError::Repository(format!("list embeddings: {error}")))?;
        let mut embeddings = Vec::new();
        for row in rows {
            let (key, text, etype_str, vector) =
                row.map_err(|error| CoreError::Repository(format!("read embedding row: {error}")))?;
            let embedding_type = match etype_str.as_str() {
                "Table" => SchemaEmbeddingType::Table,
                _ => SchemaEmbeddingType::Field,
            };
            embeddings.push(SchemaEmbedding {
                embedding_key: key,
                embedding_text: text,
                vector,
                embedding_type,
            });
        }
        Ok(embeddings)
    }

    pub fn clear_schema_embeddings(&mut self, project_id: ProjectId) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "DELETE FROM schema_embeddings WHERE project_id = ?1",
                params![project_id.to_string()],
            )
            .map_err(|error| CoreError::Repository(format!("clear embeddings: {error}")))?;
        Ok(())
    }
}

fn serialize_f32_vector(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn deserialize_f32_vector(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|chunk| f32::from_le_bytes(chunk.try_into().unwrap()))
        .collect()
}
#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use app_core::{
        AnalysisRun, DataSource, DataSourceId, FieldProfile, ImportStatus, JoinCardinality,
        JoinType, ModelConfig, ProjectBootstrapper, ProjectId, Relationship, RelationshipId,
        SemanticRole, SemanticRoleKind, SessionEvent, SourceKind, TableProfile,
    };
    use rusqlite::Connection;

    use super::*;

    #[test]
    fn initialize_and_round_trip_project() {
        let temp_root = unique_test_dir("sqlite-repo-project");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize(&project)
            .expect("initialize repository");
        repository.save_project(&project).expect("save project");

        let loaded = repository
            .get_project(project.id)
            .expect("load project")
            .expect("project exists");

        assert_eq!(loaded.name, project.name);
        assert_eq!(loaded.root, project.root);
        assert_eq!(loaded.config.model, project.config.model);
        assert_eq!(
            loaded.config.default_language,
            project.config.default_language
        );
        assert!(app_db.exists());

        let connection = Connection::open(&app_db).expect("open sqlite db");
        let application_id: i64 = connection
            .query_row("PRAGMA application_id", [], |row| row.get(0))
            .expect("read application id");
        assert_eq!(application_id, APPLICATION_ID);
        let user_version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("read user version");
        assert_eq!(user_version, SCHEMA_VERSION);
        let schema_version: String = connection
            .query_row(
                "SELECT value FROM app_metadata WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .expect("read schema version metadata");
        assert_eq!(schema_version, SCHEMA_VERSION.to_string());
        let workspace_root: String = connection
            .query_row(
                "SELECT value FROM app_metadata WHERE key = 'workspace_root'",
                [],
                |row| row.get(0),
            )
            .expect("read workspace root metadata");
        assert_eq!(workspace_root, temp_root.display().to_string());
    }

    #[test]
    fn workspace_project_data_file_and_session_round_trip() {
        let temp_root = unique_test_dir("sqlite-repo-workspace");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);
        let data_file = ProjectDataFile {
            id: DataSourceId::new(),
            project_id: project.id,
            kind: "duckdb_main".to_owned(),
            relative_path: format!("data/{}/project.duckdb", project.id),
        };

        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("initialize workspace");
        repository
            .validate_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("validate workspace");
        repository.save_project(&project).expect("save project");
        repository
            .initialize_project(&project, &data_file)
            .expect("initialize project");

        let projects = repository.list_projects().expect("list projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].key, "demo");
        let loaded = repository
            .get_project_by_key("demo")
            .expect("load by key")
            .expect("project exists");
        assert_eq!(loaded.id, project.id);

        let files = repository
            .list_project_data_files(project.id)
            .expect("list data files");
        assert_eq!(files, vec![data_file]);

        let session = repository
            .create_session(Some(project.id), SessionMode::Tui)
            .expect("create session");
        let event = SessionEvent {
            id: Uuid::new_v4(),
            session_id: session.id,
            event_index: 0,
            event_type: "input".to_owned(),
            payload_json: "{\"text\":\"hello\"}".to_owned(),
            created_at: None,
        };
        repository
            .append_session_event(&event)
            .expect("append event");
        let events = repository
            .list_session_events(session.id)
            .expect("list events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "input");
        let duplicate = SessionEvent {
            id: Uuid::new_v4(),
            session_id: session.id,
            event_index: 0,
            event_type: "input.duplicate".to_owned(),
            payload_json: "{\"text\":\"world\"}".to_owned(),
            created_at: None,
        };
        let error = repository
            .append_session_event(&duplicate)
            .expect_err("duplicate event index should fail");
        assert!(error.to_string().contains("failed to append session event"));
        let events = repository
            .list_session_events(session.id)
            .expect("list events after duplicate");
        assert_eq!(events.len(), 1);
        repository.end_session(session.id).expect("end session");
        let ended = repository
            .get_session(session.id)
            .expect("get ended session")
            .expect("session exists");
        assert_eq!(ended.status, SessionStatus::Ended);
        assert!(ended.ended_at.is_some());
        let ended_event = SessionEvent {
            id: Uuid::new_v4(),
            session_id: session.id,
            event_index: 1,
            event_type: "message.user".to_owned(),
            payload_json: "{\"text\":\"after end\"}".to_owned(),
            created_at: None,
        };
        let error = repository
            .append_session_event(&ended_event)
            .expect_err("ended session should reject events");
        assert!(
            error
                .to_string()
                .contains("cannot append event to ended session")
        );

        repository
            .delete_project("demo")
            .expect("soft delete project");
        assert!(
            repository
                .list_projects()
                .expect("list active projects")
                .is_empty()
        );
        assert_eq!(
            repository
                .get_project_by_key("demo")
                .expect("load deleted project")
                .expect("deleted project exists")
                .status,
            ProjectStatus::Deleted
        );
        repository.purge_project("demo").expect("purge project");
        assert!(
            repository
                .get_project_by_key("demo")
                .expect("load purged project")
                .is_none()
        );
    }

    #[test]
    fn validate_workspace_rejects_wrong_application_id() {
        let temp_root = unique_test_dir("sqlite-repo-invalid-application-id");
        fs::create_dir_all(&temp_root).expect("create test root");

        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("initialize workspace");

        let connection = Connection::open(&app_db).expect("open sqlite db");
        connection
            .execute_batch("PRAGMA application_id = 0;")
            .expect("clear application id");

        let error = repository
            .validate_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect_err("invalid application id should fail");
        assert!(
            error
                .to_string()
                .contains("not a Growthing workspace database")
        );
    }

    #[test]
    fn validate_workspace_rejects_wrong_schema_version() {
        let temp_root = unique_test_dir("sqlite-repo-invalid-schema-version");
        fs::create_dir_all(&temp_root).expect("create test root");

        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("initialize workspace");

        let connection = Connection::open(&app_db).expect("open sqlite db");
        connection
            .execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION - 1))
            .expect("downgrade schema version");

        let error = repository
            .validate_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect_err("invalid schema version should fail");
        assert!(error.to_string().contains("schema version"));
        assert!(error.to_string().contains("not compatible"));
    }

    #[test]
    fn validate_workspace_rejects_missing_schema_metadata() {
        let temp_root = unique_test_dir("sqlite-repo-missing-schema-metadata");
        fs::create_dir_all(&temp_root).expect("create test root");

        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("initialize workspace");

        let connection = Connection::open(&app_db).expect("open sqlite db");
        connection
            .execute("DELETE FROM app_metadata WHERE key = 'schema_version'", [])
            .expect("delete schema metadata");

        let error = repository
            .validate_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect_err("missing schema metadata should fail");
        assert!(
            error
                .to_string()
                .contains("missing schema version metadata")
        );
    }

    #[test]
    fn validate_workspace_rejects_mismatched_workspace_root() {
        let temp_root = unique_test_dir("sqlite-repo-mismatched-workspace-root");
        let other_root = unique_test_dir("sqlite-repo-mismatched-workspace-root-other");
        fs::create_dir_all(&temp_root).expect("create test root");
        fs::create_dir_all(&other_root).expect("create other root");

        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("initialize workspace");

        let connection = Connection::open(&app_db).expect("open sqlite db");
        connection
            .execute(
                "UPDATE app_metadata SET value = ?1 WHERE key = 'workspace_root'",
                params![other_root.display().to_string()],
            )
            .expect("override workspace metadata");

        let error = repository
            .validate_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect_err("mismatched workspace root should fail");
        assert!(error.to_string().contains("app.db belongs to workspace"));
    }

    #[test]
    fn analysis_and_report_round_trip_session_id() {
        let temp_root = unique_test_dir("sqlite-analysis-session-id");
        fs::create_dir_all(&temp_root).expect("create test root");
        let project = ProjectBootstrapper::build("demo", &temp_root);
        let mut repository = SqliteAppRepository::new(temp_root.join("app.db"));
        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("init workspace");
        repository.save_project(&project).expect("save project");

        let analysis_id = AnalysisId::new();
        let session_id = Uuid::new_v4();
        let run = AnalysisRun {
            id: analysis_id,
            project_id: project.id,
            session_id: Some(session_id),
            analysis_type: app_core::TemplateAnalysisKind::Trend,
            question: Some("question".to_owned()),
            status: AnalysisStatus::Completed,
            plan_json: "{\"analysis_kind\":\"trend\"}".to_owned(),
            result_summary_json: Some("{\"row_count\":1}".to_owned()),
            created_at: None,
        };
        let sql = AnalysisSql {
            analysis_id,
            sql: "select 1".to_owned(),
        };
        let row = AnalysisResultRow {
            analysis_id,
            row_index: 0,
            row_json: "{\"value\":1}".to_owned(),
        };
        let warning = AnalysisWarning {
            analysis_id,
            warning: "warn".to_owned(),
        };
        repository
            .save_analysis_run(&run, Some(&sql), &[row.clone()], &[warning.clone()])
            .expect("save analysis");
        repository
            .save_report_fragment(&ReportFragment {
                analysis_id,
                project_id: project.id,
                session_id: Some(session_id),
                analysis_type: app_core::TemplateAnalysisKind::Trend,
                issue: "issue".to_owned(),
                analysis_plan: "plan".to_owned(),
                metric_scope: "scope".to_owned(),
                sql: sql.sql.clone(),
                results: row.row_json.clone(),
                conclusion: "conclusion".to_owned(),
                facts: vec!["row_count=1".to_owned()],
                interpretations: vec!["returned 1 row".to_owned()],
                hypotheses: vec!["single row is expected".to_owned()],
                next_steps: vec!["review row".to_owned()],
                warnings: vec![warning.warning.clone()],
                sort_key: Some(format!("2026-05-22T10:00:00Z|{}", analysis_id)),
                created_at: None,
            })
            .expect("save fragment");

        let loaded_run = repository
            .list_analysis_runs(project.id)
            .expect("load analyses")
            .pop()
            .expect("analysis exists");
        assert_eq!(loaded_run.session_id, Some(session_id));

        let fragments = repository
            .list_report_fragments(project.id)
            .expect("load fragments");
        assert_eq!(fragments.len(), 1);
        assert_eq!(fragments[0].session_id, Some(session_id));
    }

    #[test]
    fn list_report_fragments_uses_stable_sort_key_before_created_at() {
        let temp_root = unique_test_dir("sqlite-report-fragment-sort");
        fs::create_dir_all(&temp_root).expect("create test root");
        let project = ProjectBootstrapper::build("demo", &temp_root);
        let mut repository = SqliteAppRepository::new(temp_root.join("app.db"));
        repository
            .initialize_workspace(&Workspace {
                root: temp_root.clone(),
            })
            .expect("init workspace");
        repository.save_project(&project).expect("save project");

        let first_analysis_id = AnalysisId::new();
        let second_analysis_id = AnalysisId::new();
        let first_run = AnalysisRun {
            id: first_analysis_id,
            project_id: project.id,
            session_id: None,
            analysis_type: TemplateAnalysisKind::Trend,
            question: Some("first".to_owned()),
            status: AnalysisStatus::Completed,
            plan_json: "{\"analysis_kind\":\"Trend\"}".to_owned(),
            result_summary_json: None,
            created_at: Some("2026-05-22T10:00:00Z".to_owned()),
        };
        let second_run = AnalysisRun {
            id: second_analysis_id,
            project_id: project.id,
            session_id: None,
            analysis_type: TemplateAnalysisKind::Trend,
            question: Some("second".to_owned()),
            status: AnalysisStatus::Completed,
            plan_json: "{\"analysis_kind\":\"Trend\"}".to_owned(),
            result_summary_json: None,
            created_at: Some("2026-05-22T10:00:00Z".to_owned()),
        };
        let sql = AnalysisSql {
            analysis_id: first_analysis_id,
            sql: "select 1".to_owned(),
        };
        let row = AnalysisResultRow {
            analysis_id: first_analysis_id,
            row_index: 0,
            row_json: "{\"value\":1}".to_owned(),
        };
        repository
            .save_analysis_run(&first_run, Some(&sql), std::slice::from_ref(&row), &[])
            .expect("save first run");
        repository
            .save_report_fragment(&ReportFragment {
                analysis_id: first_analysis_id,
                project_id: project.id,
                session_id: None,
                analysis_type: TemplateAnalysisKind::Trend,
                issue: "first".to_owned(),
                analysis_plan: "plan".to_owned(),
                metric_scope: "scope".to_owned(),
                sql: "select 1".to_owned(),
                results: "{\"value\":1}".to_owned(),
                conclusion: "c1".to_owned(),
                facts: vec!["first".to_owned()],
                interpretations: vec!["first".to_owned()],
                hypotheses: vec!["first".to_owned()],
                next_steps: vec!["first".to_owned()],
                warnings: Vec::new(),
                sort_key: Some("2026-05-22T10:00:00Z|a".to_owned()),
                created_at: Some("2026-05-22T10:00:00Z".to_owned()),
            })
            .expect("save first fragment");
        repository
            .save_analysis_run(
                &second_run,
                Some(&AnalysisSql {
                    analysis_id: second_analysis_id,
                    sql: "select 2".to_owned(),
                }),
                &[],
                &[],
            )
            .expect("save second run");
        repository
            .save_report_fragment(&ReportFragment {
                analysis_id: second_analysis_id,
                project_id: project.id,
                session_id: None,
                analysis_type: TemplateAnalysisKind::Trend,
                issue: "second".to_owned(),
                analysis_plan: "plan".to_owned(),
                metric_scope: "scope".to_owned(),
                sql: "select 2".to_owned(),
                results: "{\"value\":2}".to_owned(),
                conclusion: "c2".to_owned(),
                facts: vec!["second".to_owned()],
                interpretations: vec!["second".to_owned()],
                hypotheses: vec!["second".to_owned()],
                next_steps: vec!["second".to_owned()],
                warnings: Vec::new(),
                sort_key: Some("2026-05-22T10:00:00Z|z".to_owned()),
                created_at: Some("2026-05-22T10:00:00Z".to_owned()),
            })
            .expect("save second fragment");

        let fragments = repository
            .list_report_fragments(project.id)
            .expect("load fragments");
        assert_eq!(fragments.len(), 2);
        assert_eq!(fragments[0].analysis_id, second_analysis_id);
        assert_eq!(fragments[1].analysis_id, first_analysis_id);
    }

    #[test]
    fn initialize_seeds_industry_templates() {
        let temp_root = unique_test_dir("sqlite-repo-templates");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let mut repository = SqliteAppRepository::new(temp_root.join("app.db"));

        repository
            .initialize(&project)
            .expect("initialize repository");
        repository.save_project(&project).expect("save project");

        let templates = repository
            .list_templates(project.id)
            .expect("list templates");

        assert_eq!(templates.len(), 4);
        assert!(templates.iter().all(|template| !template.enabled));
    }

    #[test]
    fn save_project_updates_existing_row() {
        let temp_root = unique_test_dir("sqlite-repo-update");
        fs::create_dir_all(&temp_root).expect("create test root");

        let mut project = ProjectBootstrapper::build("demo", &temp_root);
        let mut repository = SqliteAppRepository::new(temp_root.join("app.db"));

        repository
            .initialize(&project)
            .expect("initialize repository");
        repository.save_project(&project).expect("save project");

        project.name = "demo-updated".to_owned();
        project.config.model =
            ModelConfig::qwen_default(temp_root.join("models").join("custom-model.gguf"));
        repository.save_project(&project).expect("update project");

        let loaded = repository
            .get_project(project.id)
            .expect("load project")
            .expect("project exists");

        assert_eq!(loaded.name, "demo-updated");
        assert_eq!(
            loaded.config.model.model_path,
            temp_root.join("models").join("custom-model.gguf")
        );
    }

    #[test]
    fn save_data_source_and_table_profile_round_trip_to_sqlite() {
        let temp_root = unique_test_dir("sqlite-repo-catalog");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository
            .initialize(&project)
            .expect("initialize repository");
        repository.save_project(&project).expect("save project");

        let source = DataSource {
            id: DataSourceId::new(),
            table_name: "orders".to_owned(),
            source_path: temp_root.join("imports").join("orders.csv"),
            status: ImportStatus::Completed,
            row_count: Some(42),
            source_kind: SourceKind::File,
            is_watched: false,
        };
        repository
            .save_data_source(project.id, &source)
            .expect("save data source");

        let profile = TableProfile {
            table_name: "orders".to_owned(),
            estimated_rows: Some(42),
            fields: vec![
                FieldProfile {
                    name: "user_id".to_owned(),
                    data_type: "TEXT".to_owned(),
                    null_ratio: Some(0.0),
                    estimated_distinct_count: Some(42),
                    top_values: vec!["u1".to_owned(), "u2".to_owned()],
                    semantic_role: Some(SemanticRoleKind::SubjectId),
                },
                FieldProfile {
                    name: "created_at".to_owned(),
                    data_type: "TIMESTAMP".to_owned(),
                    null_ratio: Some(0.1),
                    estimated_distinct_count: Some(41),
                    top_values: Vec::new(),
                    semantic_role: Some(SemanticRoleKind::Time),
                },
            ],
        };
        repository
            .save_table_profile(project.id, &profile)
            .expect("save table profile");

        let connection = Connection::open(&app_db).expect("open sqlite db");
        let data_source_row: (
            String,
            String,
            String,
            String,
            i64,
            Option<String>,
            Option<String>,
        ) = connection
            .query_row(
                "
                SELECT id, project_id, source_path, table_name, row_count, status, error_message
                FROM data_sources
                WHERE project_id = ?1 AND table_name = ?2
                ",
                params![project.id.to_string(), "orders"],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .expect("query data source");

        assert_eq!(data_source_row.1, project.id.to_string());
        assert_eq!(data_source_row.3, "orders");
        assert_eq!(data_source_row.4, 42);
        assert_eq!(data_source_row.5.as_deref(), Some("Completed"));
        assert!(data_source_row.6.is_none());

        let table_row: (String, Option<i64>, Option<String>) = connection
            .query_row(
                "
                SELECT name, estimated_rows, profile_updated_at
                FROM tables
                WHERE project_id = ?1 AND name = ?2
                ",
                params![project.id.to_string(), "orders"],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("query table");
        assert_eq!(table_row.0, "orders");
        assert_eq!(table_row.1, Some(42));
        assert!(table_row.2.is_some());

        let column_rows: Vec<(
            String,
            String,
            Option<f64>,
            Option<i64>,
            String,
            Option<String>,
            i64,
        )> = {
            let mut statement = connection
                .prepare(
                    "
                    SELECT name, data_type, null_ratio, estimated_distinct_count, top_values_json, semantic_role, semantic_confirmed
                    FROM columns
                    WHERE project_id = ?1 AND table_name = ?2
                    ORDER BY name
                    ",
                )
                .expect("prepare column query");
            let rows = statement
                .query_map(params![project.id.to_string(), "orders"], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                })
                .expect("query columns");
            rows.map(|row| row.expect("decode column row")).collect()
        };

        assert_eq!(column_rows.len(), 2);
        assert_eq!(column_rows[0].0, "created_at");
        assert_eq!(column_rows[0].1, "TIMESTAMP");
        assert_eq!(column_rows[0].5.as_deref(), Some("Time"));
        assert_eq!(column_rows[0].6, 0);
        assert_eq!(column_rows[1].0, "user_id");
        assert_eq!(column_rows[1].1, "TEXT");
        assert_eq!(column_rows[1].5.as_deref(), Some("SubjectId"));
        assert_eq!(column_rows[1].6, 0);
        assert_eq!(
            column_rows[1].4,
            serde_json::json!(["u1", "u2"]).to_string()
        );
    }

    #[test]
    fn list_table_profiles_round_trip_multiple_tables() {
        let temp_root = unique_test_dir("sqlite-repo-list-table-profiles");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository.initialize(&project).expect("initialize");
        repository.save_project(&project).expect("save project");

        repository
            .save_table_profile(
                project.id,
                &TableProfile {
                    table_name: "events".to_owned(),
                    estimated_rows: Some(10),
                    fields: vec![
                        FieldProfile {
                            name: "event_id".to_owned(),
                            data_type: "TEXT".to_owned(),
                            null_ratio: Some(0.0),
                            estimated_distinct_count: Some(10),
                            top_values: vec!["e1".to_owned(), "e2".to_owned()],
                            semantic_role: Some(SemanticRoleKind::SubjectId),
                        },
                        FieldProfile {
                            name: "created_at".to_owned(),
                            data_type: "TIMESTAMP".to_owned(),
                            null_ratio: Some(0.0),
                            estimated_distinct_count: Some(10),
                            top_values: vec!["2026-05-21T00:00:00Z".to_owned()],
                            semantic_role: Some(SemanticRoleKind::Time),
                        },
                    ],
                },
            )
            .expect("save events profile");

        repository
            .save_table_profile(
                project.id,
                &TableProfile {
                    table_name: "users".to_owned(),
                    estimated_rows: Some(2),
                    fields: vec![FieldProfile {
                        name: "user_id".to_owned(),
                        data_type: "TEXT".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(2),
                        top_values: vec!["u1".to_owned(), "u2".to_owned()],
                        semantic_role: Some(SemanticRoleKind::SubjectId),
                    }],
                },
            )
            .expect("save users profile");

        let profiles = repository
            .list_table_profiles(project.id)
            .expect("list table profiles");

        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].table_name, "events");
        assert_eq!(profiles[0].estimated_rows, Some(10));
        assert_eq!(profiles[0].fields.len(), 2);
        assert_eq!(profiles[0].fields[0].name, "created_at");
        assert_eq!(
            profiles[0].fields[0].semantic_role,
            Some(SemanticRoleKind::Time)
        );
        assert_eq!(
            profiles[0].fields[1].top_values,
            vec!["e1".to_owned(), "e2".to_owned()]
        );
        assert_eq!(
            profiles[0].fields[1].semantic_role,
            Some(SemanticRoleKind::SubjectId)
        );

        assert_eq!(profiles[1].table_name, "users");
        assert_eq!(profiles[1].estimated_rows, Some(2));
        assert_eq!(profiles[1].fields.len(), 1);
        assert_eq!(profiles[1].fields[0].name, "user_id");
        assert_eq!(
            profiles[1].fields[0].top_values,
            vec!["u1".to_owned(), "u2".to_owned()]
        );
        assert_eq!(
            profiles[1].fields[0].semantic_role,
            Some(SemanticRoleKind::SubjectId)
        );
    }

    #[test]
    fn semantic_role_confirmation_persists_to_sqlite() {
        let temp_root = unique_test_dir("sqlite-repo-semantic");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let app_db = temp_root.join("app.db");
        let mut repository = SqliteAppRepository::new(&app_db);

        repository.initialize(&project).expect("initialize");
        repository.save_project(&project).expect("save project");
        repository
            .save_table_profile(
                project.id,
                &TableProfile {
                    table_name: "events".to_owned(),
                    estimated_rows: Some(1),
                    fields: vec![FieldProfile {
                        name: "user_id".to_owned(),
                        data_type: "TEXT".to_owned(),
                        null_ratio: Some(0.0),
                        estimated_distinct_count: Some(1),
                        top_values: vec!["u1".to_owned()],
                        semantic_role: None,
                    }],
                },
            )
            .expect("save table profile");

        repository
            .upsert_semantic_role(
                project.id,
                &SemanticRole {
                    table_name: "events".to_owned(),
                    column_name: "user_id".to_owned(),
                    role: SemanticRoleKind::SubjectId,
                    confirmed_by_user: true,
                },
            )
            .expect("confirm semantic role");

        let roles = repository
            .list_semantic_roles(project.id, "events")
            .expect("list semantic roles");
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].role, SemanticRoleKind::SubjectId);
        assert!(roles[0].confirmed_by_user);

        let connection = Connection::open(&app_db).expect("open sqlite db");
        let row: (Option<String>, i64) = connection
            .query_row(
                "
                SELECT semantic_role, semantic_confirmed
                FROM columns
                WHERE project_id = ?1 AND table_name = ?2 AND name = ?3
                ",
                params![project.id.to_string(), "events", "user_id"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("query column");
        assert_eq!(row.0.as_deref(), Some("SubjectId"));
        assert_eq!(row.1, 1);

        repository
            .clear_semantic_role(project.id, "events", "user_id")
            .expect("clear semantic role");
        let roles = repository
            .list_semantic_roles(project.id, "events")
            .expect("list semantic roles after clear");
        assert!(roles.is_empty());
    }

    #[test]
    fn save_and_list_relationship_round_trip_to_sqlite() {
        let temp_root = unique_test_dir("sqlite-repo-relationships");
        fs::create_dir_all(&temp_root).expect("create test root");

        let project = ProjectBootstrapper::build("demo", &temp_root);
        let mut repository = SqliteAppRepository::new(temp_root.join("app.db"));

        repository
            .initialize(&project)
            .expect("initialize repository");
        repository.save_project(&project).expect("save project");

        let relationship = Relationship {
            id: RelationshipId::new(),
            name: "orders_users".to_owned(),
            left_table: "orders".to_owned(),
            left_column: "user_id".to_owned(),
            right_table: "users".to_owned(),
            right_column: "id".to_owned(),
            join_type: JoinType::Inner,
            cardinality: JoinCardinality::ManyToOne,
            confirmed_by_user: true,
        };

        repository
            .save_relationship(project.id, &relationship)
            .expect("save relationship");

        let relationships = repository
            .list_relationships(project.id)
            .expect("list relationships");

        assert_eq!(relationships.len(), 1);
        assert_eq!(relationships[0].name, "orders_users");
        assert!(relationships[0].confirmed_by_user);
        assert_eq!(relationships[0].cardinality, JoinCardinality::ManyToOne);
    }

    fn unique_test_dir(prefix: &str) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_millis();

        std::env::temp_dir().join(format!("{prefix}-{millis}"))
    }
}
