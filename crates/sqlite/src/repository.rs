use std::convert::TryFrom;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use app_core::domain::ReportFragment;
use app_core::{
    AnalysisId, AnalysisResultRow, AnalysisRun, AnalysisSql, AnalysisWarning, AppRepository,
    CoreError, CoreResult, DataSource, DataSourceId, DbConnectionConfig, DimensionDefinition,
    IndustryTemplate, MetricDefinition, MetricVersion, Project, ProjectDataFile, ProjectId,
    Relationship, RelationshipId, SchemaEmbedding, SemanticRole, Session, SessionEvent,
    SessionMode, SessionStatus, SourceKind, TableInsight, TableProfile, UserHint, Workspace,
};

use super::{
    APPLICATION_ID, MIN_COMPATIBLE_SCHEMA_VERSION, SCHEMA_VERSION, SqliteAppRepository,
    map_insight_row,
};

impl AppRepository for SqliteAppRepository {
    fn initialize_workspace(&mut self, workspace: &Workspace) -> CoreResult<()> {
        let expected = workspace.root.join("app.db");
        if self.database_path != expected {
            return Err(CoreError::Repository(format!(
                "workspace app database must be {}, got {}",
                expected.display(),
                self.database_path.display()
            )));
        }
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute_batch(&format!(
                "
                PRAGMA application_id = {APPLICATION_ID};
                PRAGMA user_version = {SCHEMA_VERSION};
                "
            ))
            .map_err(|error| {
                CoreError::Repository(format!("failed to initialize sqlite pragmas: {error}"))
            })?;
        connection
            .execute(
                "
                INSERT INTO app_metadata (key, value, updated_at)
                VALUES ('workspace_root', ?1, CURRENT_TIMESTAMP)
                ON CONFLICT(key) DO UPDATE SET
                    value = excluded.value,
                    updated_at = CURRENT_TIMESTAMP
                ",
                params![workspace.root.display().to_string()],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to save workspace metadata: {error}"))
            })?;
        connection
            .execute(
                "
                INSERT INTO app_metadata (key, value, updated_at)
                VALUES ('schema_version', ?1, CURRENT_TIMESTAMP)
                ON CONFLICT(key) DO UPDATE SET
                    value = excluded.value,
                    updated_at = CURRENT_TIMESTAMP
                ",
                params![SCHEMA_VERSION.to_string()],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to save schema metadata: {error}"))
            })?;
        Ok(())
    }

    fn validate_workspace(&self, workspace: &Workspace) -> CoreResult<()> {
        if !self.database_path.exists() {
            return Err(CoreError::Repository(format!(
                "app.db missing: {}",
                self.database_path.display()
            )));
        }
        let expected = workspace.root.join("app.db");
        if self.database_path != expected {
            return Err(CoreError::Repository(format!(
                "workspace app database must be {}, got {}",
                expected.display(),
                self.database_path.display()
            )));
        }
        let connection = self.open_connection()?;
        let application_id: i64 = connection
            .query_row("PRAGMA application_id", [], |row| row.get(0))
            .map_err(|error| {
                CoreError::Repository(format!("failed to read sqlite application_id: {error}"))
            })?;
        if application_id != APPLICATION_ID {
            return Err(CoreError::Repository(format!(
                "app.db is not a Growthing workspace database (application_id={}, expected {})",
                application_id, APPLICATION_ID
            )));
        }
        let user_version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|error| {
                CoreError::Repository(format!("failed to read sqlite schema version: {error}"))
            })?;
        if user_version < MIN_COMPATIBLE_SCHEMA_VERSION || user_version > SCHEMA_VERSION {
            return Err(CoreError::Repository(format!(
                "app.db schema version {} is not compatible with supported {}..={}",
                user_version, MIN_COMPATIBLE_SCHEMA_VERSION, SCHEMA_VERSION
            )));
        }
        let stored_schema_version: Option<String> = connection
            .query_row(
                "SELECT value FROM app_metadata WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!("failed to read schema metadata: {error}"))
            })?;
        match stored_schema_version {
            Some(value) if value == SCHEMA_VERSION.to_string() => {}
            Some(value) => {
                return Err(CoreError::Repository(format!(
                    "app.db schema metadata version {} is not compatible with expected {}",
                    value, SCHEMA_VERSION
                )));
            }
            None => {
                return Err(CoreError::Repository(
                    "app.db is missing schema version metadata".to_owned(),
                ));
            }
        }
        let value: Option<String> = connection
            .query_row(
                "SELECT value FROM app_metadata WHERE key = 'workspace_root'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!("failed to read workspace metadata: {error}"))
            })?;
        match value {
            Some(root) if root == workspace.root.display().to_string() => Ok(()),
            Some(root) => Err(CoreError::Repository(format!(
                "app.db belongs to workspace {}, not {}",
                root,
                workspace.root.display()
            ))),
            None => Err(CoreError::Repository(
                "app.db is missing workspace metadata".to_owned(),
            )),
        }
    }

    fn initialize_project(
        &mut self,
        project: &Project,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        self.save_project_data_file(project.id, data_file)
    }

    fn save_project(&mut self, project: &Project) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;

        connection
            .execute(
                "
                INSERT INTO projects (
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
                    quantization,
                    updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, CURRENT_TIMESTAMP)
                ON CONFLICT(id) DO UPDATE SET
                    key = excluded.key,
                    display_name = excluded.display_name,
                    root = excluded.root,
                    status = excluded.status,
                    deleted_at = excluded.deleted_at,
                    default_language = excluded.default_language,
                    offline = excluded.offline,
                    model_name = excluded.model_name,
                    model_path = excluded.model_path,
                    quantization = excluded.quantization,
                    updated_at = CURRENT_TIMESTAMP
                ",
                params![
                    project.id.to_string(),
                    project.key.clone(),
                    project.name,
                    project.root.display().to_string(),
                    format!("{:?}", project.status),
                    project.deleted_at.clone(),
                    format!("{:?}", project.config.default_language),
                    if project.config.offline { 1 } else { 0 },
                    project.config.model.model_name,
                    project.config.model.model_path.display().to_string(),
                    project.config.model.quantization,
                ],
            )
            .map_err(|error| CoreError::Repository(format!("failed to save project: {error}")))?;

        Self::seed_templates(&connection, project.id)?;

        Ok(())
    }

    fn list_projects(&self) -> CoreResult<Vec<Project>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let sql =
            Self::project_select_sql("WHERE status != 'Deleted' ORDER BY key COLLATE NOCASE ASC");
        let mut statement = connection.prepare(&sql).map_err(|error| {
            CoreError::Repository(format!("failed to prepare project list query: {error}"))
        })?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query project list: {error}"))
            })?;

        let mut projects = Vec::new();
        for row in rows {
            let (
                project_id,
                key,
                name,
                root,
                status,
                deleted_at,
                language,
                offline,
                model_name,
                model_path,
                quantization,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode project list row: {error}"))
            })?;
            projects.push(Self::decode_project_row(
                project_id,
                key,
                name,
                root,
                status,
                deleted_at,
                language,
                offline,
                model_name,
                model_path,
                quantization,
            )?);
        }

        Ok(projects)
    }

    fn get_project(&self, id: ProjectId) -> CoreResult<Option<Project>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;

        connection
            .query_row(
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
                WHERE id = ?1
                ",
                params![id.to_string()],
                |row| {
                    let project_id = row.get::<_, String>(0)?;
                    let language = row.get::<_, String>(6)?;

                    Ok((
                        project_id,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        language,
                        row.get::<_, i64>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| CoreError::Repository(format!("failed to load project: {error}")))?
            .map(
                |(
                    project_id,
                    key,
                    name,
                    root,
                    status,
                    deleted_at,
                    language,
                    offline,
                    model_name,
                    model_path,
                    quantization,
                )| {
                    Self::decode_project_row(
                        project_id,
                        key,
                        name,
                        root,
                        status,
                        deleted_at,
                        language,
                        offline,
                        model_name,
                        model_path,
                        quantization,
                    )
                },
            )
            .transpose()
    }

    fn get_project_by_key(&self, key: &str) -> CoreResult<Option<Project>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let sql = Self::project_select_sql("WHERE key = ?1 LIMIT 1");

        connection
            .query_row(&sql, params![key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!("failed to load project by key `{key}`: {error}"))
            })?
            .map(
                |(
                    project_id,
                    key,
                    name,
                    root,
                    status,
                    deleted_at,
                    language,
                    offline,
                    model_name,
                    model_path,
                    quantization,
                )| {
                    Self::decode_project_row(
                        project_id,
                        key,
                        name,
                        root,
                        status,
                        deleted_at,
                        language,
                        offline,
                        model_name,
                        model_path,
                        quantization,
                    )
                },
            )
            .transpose()
    }

    fn delete_project(&mut self, key: &str) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let changed = connection
            .execute(
                "
                UPDATE projects
                SET status = 'Deleted',
                    deleted_at = CURRENT_TIMESTAMP,
                    updated_at = CURRENT_TIMESTAMP
                WHERE key = ?1 AND status != 'Deleted'
                ",
                params![key],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to soft delete project `{key}`: {error}"))
            })?;
        if changed == 0 {
            return Err(CoreError::ProjectNotFound(key.to_owned()));
        }
        Ok(())
    }

    fn purge_project(&mut self, key: &str) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let changed = connection
            .execute("DELETE FROM projects WHERE key = ?1", params![key])
            .map_err(|error| {
                CoreError::Repository(format!("failed to purge project `{key}`: {error}"))
            })?;
        if changed == 0 {
            return Err(CoreError::ProjectNotFound(key.to_owned()));
        }
        Ok(())
    }

    fn save_project_data_file(
        &mut self,
        project_id: ProjectId,
        data_file: &ProjectDataFile,
    ) -> CoreResult<()> {
        if project_id != data_file.project_id {
            return Err(CoreError::InvalidInput(
                "project data file belongs to a different project".to_owned(),
            ));
        }
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "
                INSERT INTO project_data_files (
                    id,
                    project_id,
                    kind,
                    relative_path,
                    updated_at
                ) VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP)
                ON CONFLICT(project_id, kind) DO UPDATE SET
                    id = excluded.id,
                    relative_path = excluded.relative_path,
                    updated_at = CURRENT_TIMESTAMP
                ",
                params![
                    data_file.id.to_string(),
                    project_id.to_string(),
                    data_file.kind,
                    data_file.relative_path,
                ],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to save project data file: {error}"))
            })?;
        Ok(())
    }

    fn list_project_data_files(&self, project_id: ProjectId) -> CoreResult<Vec<ProjectDataFile>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT id, kind, relative_path
                FROM project_data_files
                WHERE project_id = ?1
                ORDER BY kind
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare project data file query: {error}"
                ))
            })?;
        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query project data files: {error}"))
            })?;

        let mut data_files = Vec::new();
        for row in rows {
            let (id, kind, relative_path) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode project data file row: {error}"))
            })?;
            let id = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid project data file id stored in sqlite `{id}`: {error}"
                ))
            })?;
            data_files.push(ProjectDataFile {
                id: app_core::DataSourceId::from_uuid(id),
                project_id,
                kind,
                relative_path,
            });
        }
        Ok(data_files)
    }

    fn get_project_by_root(&self, root: &std::path::Path) -> CoreResult<Option<Project>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let root = root.display().to_string();

        connection
            .query_row(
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
                WHERE root = ?1
                ORDER BY updated_at DESC
                LIMIT 1
                ",
                params![root],
                |row| {
                    let project_id = row.get::<_, String>(0)?;
                    let language = row.get::<_, String>(6)?;

                    Ok((
                        project_id,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        language,
                        row.get::<_, i64>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| CoreError::Repository(format!("failed to load project: {error}")))?
            .map(
                |(
                    project_id,
                    key,
                    name,
                    root,
                    status,
                    deleted_at,
                    language,
                    offline,
                    model_name,
                    model_path,
                    quantization,
                )| {
                    Self::decode_project_row(
                        project_id,
                        key,
                        name,
                        root,
                        status,
                        deleted_at,
                        language,
                        offline,
                        model_name,
                        model_path,
                        quantization,
                    )
                },
            )
            .transpose()
    }

    fn save_data_source(&mut self, _project_id: ProjectId, _source: &DataSource) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;

        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        let (status, error_message, imported_at) = match &_source.status {
            app_core::ImportStatus::Pending => {
                ("Pending", Option::<String>::None, Option::<String>::None)
            }
            app_core::ImportStatus::Running => {
                ("Running", Option::<String>::None, Option::<String>::None)
            }
            app_core::ImportStatus::Completed => {
                ("Completed", Option::<String>::None, Some(String::from("1")))
            }
            app_core::ImportStatus::Failed { message } => {
                ("Failed", Some(message.clone()), Option::<String>::None)
            }
        };

        let kind = match &_source.source_kind {
            SourceKind::File => "file",
            SourceKind::Directory => "directory",
            SourceKind::Database => "database",
        };
        let watched = if _source.is_watched { 1 } else { 0 };

        tx.execute(
            "
            INSERT INTO data_sources (
                id,
                project_id,
                source_path,
                table_name,
                status,
                row_count,
                error_message,
                source_kind,
                is_watched,
                imported_at,
                updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, CASE WHEN ?10 = '1' THEN CURRENT_TIMESTAMP ELSE NULL END, CURRENT_TIMESTAMP)
            ON CONFLICT(project_id, table_name) DO UPDATE SET
                id = excluded.id,
                source_path = excluded.source_path,
                status = excluded.status,
                row_count = excluded.row_count,
                error_message = excluded.error_message,
                source_kind = excluded.source_kind,
                is_watched = excluded.is_watched,
                imported_at = excluded.imported_at,
                updated_at = CURRENT_TIMESTAMP
            ",
            params![
                _source.id.to_string(),
                _project_id.to_string(),
                _source.source_path.display().to_string(),
                _source.table_name.clone(),
                status,
                _source.row_count.map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
                error_message,
                kind,
                watched,
                imported_at,
            ],
        )
        .map_err(|error| CoreError::Repository(format!("failed to save data source: {error}")))?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!("failed to commit data source transaction: {error}"))
        })?;

        Ok(())
    }

    fn save_db_connection(
        &mut self,
        project_id: ProjectId,
        config: &DbConnectionConfig,
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "INSERT OR REPLACE INTO db_connections
                (id, project_id, table_name, db_type, host, port, database_name, username, password_encrypted, ssl, remote_table, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, CURRENT_TIMESTAMP)",
                params![
                    config.id.to_string(),
                    project_id.to_string(),
                    config.table_name,
                    config.db_type,
                    config.host,
                    config.port as i64,
                    config.database_name,
                    config.username,
                    config.password_encrypted,
                    config.ssl as i64,
                    config.table_name,
                ],
            )
            .map_err(|error| CoreError::Repository(format!("failed to save db connection: {error}")))?;
        Ok(())
    }

    fn list_db_connections(&self, project_id: ProjectId) -> CoreResult<Vec<DbConnectionConfig>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut stmt = connection
            .prepare(
                "SELECT id, table_name, db_type, host, port, database_name, username, password_encrypted, ssl, created_at, updated_at
                FROM db_connections WHERE project_id = ? ORDER BY table_name",
            )
            .map_err(|error| CoreError::Repository(format!("failed to query db connections: {error}")))?;
        let rows = stmt
            .query_map(params![project_id.to_string()], |row| {
                Ok(DbConnectionConfig {
                    id: DataSourceId::from_uuid(
                        uuid::Uuid::parse_str(&row.get::<_, String>(0)?).unwrap_or_default(),
                    ),
                    table_name: row.get(1)?,
                    db_type: row.get(2)?,
                    host: row.get(3)?,
                    port: row.get::<_, i64>(4)? as u16,
                    database_name: row.get(5)?,
                    username: row.get(6)?,
                    password_encrypted: row.get(7)?,
                    ssl: row.get::<_, i64>(8)? != 0,
                    created_at: row.get(9)?,
                    updated_at: row.get(10)?,
                })
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to map db connections: {error}"))
            })?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row.map_err(|error| {
                CoreError::Repository(format!("failed to read db connection: {error}"))
            })?);
        }
        Ok(result)
    }

    fn delete_db_connection(
        &mut self,
        _project_id: ProjectId,
        connection_id: DataSourceId,
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "DELETE FROM db_connections WHERE id = ?",
                params![connection_id.to_string()],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to delete db connection: {error}"))
            })?;
        Ok(())
    }

    fn save_user_hint(&mut self, project_id: ProjectId, hint: &UserHint) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "INSERT OR REPLACE INTO user_hints
                (id, project_id, table_name, column_name, hint_type, content, evidence_strength, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, CURRENT_TIMESTAMP)",
                params![
                    hint.id,
                    project_id.to_string(),
                    hint.table_name.as_deref().unwrap_or(""),
                    hint.column_name.as_deref().unwrap_or(""),
                    hint.hint_type,
                    hint.content,
                    hint.evidence_strength,
                ],
            )
            .map_err(|e| CoreError::Repository(format!("save user hint: {e}")))?;
        Ok(())
    }

    fn list_user_hints(
        &self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<UserHint>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut stmt = connection
            .prepare(
                "SELECT id, table_name, column_name, hint_type, content, evidence_strength, created_at, updated_at
                FROM user_hints WHERE project_id = ? AND (table_name = ? OR table_name IS NULL)
                ORDER BY table_name, column_name, hint_type",
            )
            .map_err(|e| CoreError::Repository(format!("list user hints: {e}")))?;
        let rows = stmt
            .query_map(params![project_id.to_string(), table_name], |row| {
                let table: String = row.get(1)?;
                let column: String = row.get(2)?;
                Ok(UserHint {
                    id: row.get(0)?,
                    table_name: if table.is_empty() { None } else { Some(table) },
                    column_name: if column.is_empty() {
                        None
                    } else {
                        Some(column)
                    },
                    hint_type: row.get(3)?,
                    content: row.get(4)?,
                    evidence_strength: row.get(5)?,
                    created_at: row.get(6)?,
                    updated_at: row.get(7)?,
                })
            })
            .map_err(|e| CoreError::Repository(format!("map user hints: {e}")))?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row.map_err(|e| CoreError::Repository(format!("read user hint: {e}")))?);
        }
        Ok(result)
    }

    fn delete_user_hint(&mut self, _project_id: ProjectId, hint_id: &str) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute("DELETE FROM user_hints WHERE id = ?", params![hint_id])
            .map_err(|e| CoreError::Repository(format!("delete user hint: {e}")))?;
        Ok(())
    }

    fn save_table_insight(
        &mut self,
        project_id: ProjectId,
        insight: &TableInsight,
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "INSERT OR REPLACE INTO table_insights
                 (id, project_id, table_name, column_name, insight_type, confidence, content, evidence, status, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, CURRENT_TIMESTAMP)",
                params![
                    insight.id,
                    project_id.to_string(),
                    insight.table_name,
                    insight.column_name,
                    insight.insight_type,
                    insight.confidence,
                    insight.content,
                    insight.evidence,
                    insight.status,
                ],
            )
            .map_err(|e| CoreError::Repository(format!("save table insight: {e}")))?;
        Ok(())
    }

    fn list_table_insights(
        &self,
        project_id: ProjectId,
        table_name: &str,
        status_filter: Option<&str>,
    ) -> CoreResult<Vec<TableInsight>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let query = if let Some(_s) = status_filter {
            format!(
                "SELECT id, table_name, column_name, insight_type, confidence, content, evidence, status, created_at, updated_at
                 FROM table_insights WHERE project_id = ?1 AND table_name = ?2 AND status = ?3
                 ORDER BY confidence DESC"
            )
        } else {
            "SELECT id, table_name, column_name, insight_type, confidence, content, evidence, status, created_at, updated_at
             FROM table_insights WHERE project_id = ?1 AND table_name = ?2
             ORDER BY confidence DESC"
                .to_owned()
        };
        let mut stmt = connection
            .prepare(&query)
            .map_err(|e| CoreError::Repository(format!("prepare list insights: {e}")))?;
        let rows = if status_filter.is_some() {
            stmt.query_map(
                params![project_id.to_string(), table_name, status_filter.unwrap()],
                map_insight_row,
            )
        } else {
            stmt.query_map(params![project_id.to_string(), table_name], map_insight_row)
        }
        .map_err(|e| CoreError::Repository(format!("query insights: {e}")))?;
        let mut insights = Vec::new();
        for row in rows {
            insights.push(row.map_err(|e| CoreError::Repository(format!("read insight: {e}")))?);
        }
        Ok(insights)
    }

    fn save_table_profile(
        &mut self,
        project_id: ProjectId,
        profile: &TableProfile,
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        tx.execute(
            "
            INSERT INTO tables (
                project_id,
                name,
                description,
                estimated_rows,
                profile_updated_at
            ) VALUES (?1, ?2, NULL, ?3, CURRENT_TIMESTAMP)
            ON CONFLICT(project_id, name) DO UPDATE SET
                estimated_rows = excluded.estimated_rows,
                profile_updated_at = CURRENT_TIMESTAMP
            ",
            params![
                project_id.to_string(),
                profile.table_name,
                profile
                    .estimated_rows
                    .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
            ],
        )
        .map_err(|error| CoreError::Repository(format!("failed to save table profile: {error}")))?;

        let mut statement = tx
            .prepare(
                "
                INSERT INTO columns (
                    project_id,
                    table_name,
                    name,
                    data_type,
                    null_ratio,
                    estimated_distinct_count,
                    top_values_json,
                    min_value,
                    max_value,
                    description,
                    semantic_role,
                    semantic_confirmed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, NULL, ?8, 0)
                ON CONFLICT(project_id, table_name, name) DO UPDATE SET
                    data_type = excluded.data_type,
                    null_ratio = excluded.null_ratio,
                    estimated_distinct_count = excluded.estimated_distinct_count,
                    top_values_json = excluded.top_values_json,
                    semantic_role = excluded.semantic_role,
                    semantic_confirmed = 0
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare column profile statement: {error}"
                ))
            })?;

        for field in &profile.fields {
            let top_values_json = serde_json::to_string(&field.top_values).map_err(|error| {
                CoreError::Repository(format!(
                    "failed to serialize top values for {}.{}: {error}",
                    profile.table_name, field.name
                ))
            })?;

            let semantic_role = field.semantic_role.as_ref().map(|role| role.to_string());

            statement
                .execute(params![
                    project_id.to_string(),
                    profile.table_name,
                    field.name,
                    field.data_type,
                    field.null_ratio,
                    field
                        .estimated_distinct_count
                        .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
                    top_values_json,
                    semantic_role,
                ])
                .map_err(|error| {
                    CoreError::Repository(format!(
                        "failed to save column profile for {}.{}: {error}",
                        profile.table_name, field.name
                    ))
                })?;
        }

        drop(statement);
        tx.commit().map_err(|error| {
            CoreError::Repository(format!(
                "failed to commit table profile transaction: {error}"
            ))
        })?;

        Ok(())
    }

    fn list_table_profiles(&self, project_id: ProjectId) -> CoreResult<Vec<TableProfile>> {
        SqliteAppRepository::list_table_profiles(self, project_id)
    }

    fn list_semantic_roles(
        &self,
        project_id: ProjectId,
        table_name: &str,
    ) -> CoreResult<Vec<SemanticRole>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT column_name, role, confirmed_by_user
                FROM semantic_roles
                WHERE project_id = ?1 AND table_name = ?2
                ORDER BY column_name, role
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to prepare semantic role query: {error}"))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string(), table_name], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query semantic roles: {error}"))
            })?;

        let mut roles = Vec::new();
        for row in rows {
            let (column_name, role, confirmed_by_user) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode semantic role row: {error}"))
            })?;
            roles.push(SemanticRole {
                table_name: table_name.to_owned(),
                column_name,
                role: Self::parse_semantic_role(&role)?,
                confirmed_by_user: confirmed_by_user != 0,
            });
        }

        Ok(roles)
    }

    fn list_semantic_roles_for_project(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<SemanticRole>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT table_name, column_name, role, confirmed_by_user
                FROM semantic_roles
                WHERE project_id = ?1
                ORDER BY table_name, column_name, role
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare project semantic role query: {error}"
                ))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query project semantic roles: {error}"))
            })?;

        let mut roles = Vec::new();
        for row in rows {
            let (table_name, column_name, role, confirmed_by_user) = row.map_err(|error| {
                CoreError::Repository(format!(
                    "failed to decode project semantic role row: {error}"
                ))
            })?;
            roles.push(SemanticRole {
                table_name,
                column_name,
                role: Self::parse_semantic_role(&role)?,
                confirmed_by_user: confirmed_by_user != 0,
            });
        }

        Ok(roles)
    }

    fn upsert_semantic_role(
        &mut self,
        project_id: ProjectId,
        role: &SemanticRole,
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        tx.execute(
            "
            INSERT INTO semantic_roles (
                project_id,
                table_name,
                column_name,
                role,
                subject_type,
                confidence,
                confirmed_by_user,
                updated_at
            ) VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?5, CURRENT_TIMESTAMP)
            ON CONFLICT(project_id, table_name, column_name, role) DO UPDATE SET
                confirmed_by_user = excluded.confirmed_by_user,
                updated_at = CURRENT_TIMESTAMP
            ",
            params![
                project_id.to_string(),
                role.table_name,
                role.column_name,
                role.role.to_string(),
                if role.confirmed_by_user { 1 } else { 0 },
            ],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to upsert semantic role: {error}"))
        })?;

        tx.execute(
            "
            UPDATE columns
            SET semantic_role = ?4,
                semantic_confirmed = ?5
            WHERE project_id = ?1 AND table_name = ?2 AND name = ?3
            ",
            params![
                project_id.to_string(),
                role.table_name,
                role.column_name,
                role.role.to_string(),
                if role.confirmed_by_user { 1 } else { 0 },
            ],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to update semantic role snapshot: {error}"))
        })?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!(
                "failed to commit semantic role transaction: {error}"
            ))
        })?;

        Ok(())
    }

    fn clear_semantic_role(
        &mut self,
        project_id: ProjectId,
        table_name: &str,
        column_name: &str,
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        tx.execute(
            "
            DELETE FROM semantic_roles
            WHERE project_id = ?1 AND table_name = ?2 AND column_name = ?3
            ",
            params![project_id.to_string(), table_name, column_name],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to delete semantic role: {error}"))
        })?;

        tx.execute(
            "
            UPDATE columns
            SET semantic_role = NULL,
                semantic_confirmed = 0
            WHERE project_id = ?1 AND table_name = ?2 AND name = ?3
            ",
            params![project_id.to_string(), table_name, column_name],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to clear semantic role snapshot: {error}"))
        })?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!(
                "failed to commit semantic role transaction: {error}"
            ))
        })?;

        Ok(())
    }

    fn save_relationship(
        &mut self,
        project_id: ProjectId,
        relationship: &Relationship,
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        tx.execute(
            "
            INSERT INTO relationships (
                id,
                project_id,
                name,
                left_table,
                left_column,
                right_table,
                right_column,
                join_type,
                cardinality,
                description,
                confirmed_by_user
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10)
            ON CONFLICT(project_id, name) DO UPDATE SET
                left_table = excluded.left_table,
                left_column = excluded.left_column,
                right_table = excluded.right_table,
                right_column = excluded.right_column,
                join_type = excluded.join_type,
                cardinality = excluded.cardinality,
                confirmed_by_user = excluded.confirmed_by_user
            ",
            params![
                relationship.id.to_string(),
                project_id.to_string(),
                relationship.name.clone(),
                relationship.left_table.clone(),
                relationship.left_column.clone(),
                relationship.right_table.clone(),
                relationship.right_column.clone(),
                format!("{:?}", relationship.join_type),
                format!("{:?}", relationship.cardinality),
                if relationship.confirmed_by_user { 1 } else { 0 },
            ],
        )
        .map_err(|error| CoreError::Repository(format!("failed to save relationship: {error}")))?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!(
                "failed to commit relationship transaction: {error}"
            ))
        })?;

        Ok(())
    }

    fn list_relationships(&self, project_id: ProjectId) -> CoreResult<Vec<Relationship>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT id, name, left_table, left_column, right_table, right_column, join_type, cardinality, confirmed_by_user
                FROM relationships
                WHERE project_id = ?1
                ORDER BY name
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!(
                    "failed to prepare relationship query: {error}"
                ))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query relationships: {error}"))
            })?;

        let mut relationships = Vec::new();
        for row in rows {
            let (
                id,
                name,
                left_table,
                left_column,
                right_table,
                right_column,
                join_type,
                cardinality,
                confirmed_by_user,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode relationship row: {error}"))
            })?;
            let parsed_id = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid relationship id stored in sqlite `{id}`: {error}"
                ))
            })?;

            relationships.push(Relationship {
                id: RelationshipId::from_uuid(parsed_id),
                name,
                left_table,
                left_column,
                right_table,
                right_column,
                join_type: Self::parse_join_type(&join_type)?,
                cardinality: Self::parse_join_cardinality(&cardinality)?,
                confirmed_by_user: confirmed_by_user != 0,
            });
        }

        Ok(relationships)
    }

    fn save_schema_embeddings(
        &mut self,
        project_id: ProjectId,
        embeddings: &[SchemaEmbedding],
    ) -> CoreResult<()> {
        SqliteAppRepository::save_schema_embeddings(self, project_id, embeddings)
    }

    fn list_schema_embeddings(&self, project_id: ProjectId) -> CoreResult<Vec<SchemaEmbedding>> {
        SqliteAppRepository::list_schema_embeddings(self, project_id)
    }

    fn clear_schema_embeddings(&mut self, project_id: ProjectId) -> CoreResult<()> {
        SqliteAppRepository::clear_schema_embeddings(self, project_id)
    }

    fn list_templates(&self, project_id: ProjectId) -> CoreResult<Vec<IndustryTemplate>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT key, display_name, enabled
                FROM industry_templates
                WHERE project_id = ?1
                ORDER BY key
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to prepare template query: {error}"))
            })?;

        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok(IndustryTemplate {
                    key: row.get(0)?,
                    display_name: row.get(1)?,
                    enabled: row.get::<_, i64>(2)? != 0,
                })
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query templates: {error}"))
            })?;

        let mut templates = Vec::new();
        for row in rows {
            templates.push(row.map_err(|error| {
                CoreError::Repository(format!("failed to decode template row: {error}"))
            })?);
        }

        Ok(templates)
    }

    fn save_metric_definition(
        &mut self,
        project_id: ProjectId,
        metric: &MetricDefinition,
        version: &MetricVersion,
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;

        tx.execute(
            "
            INSERT INTO metrics (
                id, project_id, key, display_name, current_version, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
            ON CONFLICT(project_id, key) DO UPDATE SET
                display_name = excluded.display_name,
                current_version = excluded.current_version,
                updated_at = CURRENT_TIMESTAMP
            ",
            params![
                metric.id.to_string(),
                project_id.to_string(),
                metric.key,
                metric.display_name,
                metric.current_version,
            ],
        )
        .map_err(|error| CoreError::Repository(format!("failed to save metric: {error}")))?;

        tx.execute(
            "
            INSERT INTO metric_versions (
                metric_id, version, expression_json, filters_json, time_field_json, description
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(metric_id, version) DO UPDATE SET
                expression_json = excluded.expression_json,
                filters_json = excluded.filters_json,
                time_field_json = excluded.time_field_json,
                description = excluded.description
            ",
            params![
                metric.id.to_string(),
                version.version,
                version.expression_json,
                version.filters_json,
                version.time_field_json,
                version.description,
            ],
        )
        .map_err(|error| {
            CoreError::Repository(format!("failed to save metric version: {error}"))
        })?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!("failed to commit metric transaction: {error}"))
        })?;
        Ok(())
    }

    fn list_metric_definitions(&self, project_id: ProjectId) -> CoreResult<Vec<MetricDefinition>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare("SELECT id, key, display_name, current_version, created_at, updated_at FROM metrics WHERE project_id = ?1 ORDER BY key")
            .map_err(|error| CoreError::Repository(format!("failed to prepare metrics query: {error}")))?;
        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(|error| CoreError::Repository(format!("failed to query metrics: {error}")))?;
        let mut metrics = Vec::new();
        for row in rows {
            let (id, key, display_name, current_version, created_at, updated_at) =
                row.map_err(|error| {
                    CoreError::Repository(format!("failed to decode metric row: {error}"))
                })?;
            let parsed = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid metric id stored in sqlite `{id}`: {error}"
                ))
            })?;
            metrics.push(MetricDefinition {
                id: app_core::MetricId::from_uuid(parsed),
                project_id,
                key,
                display_name,
                current_version,
                current_expression_json: None,
                current_filters_json: None,
                current_time_field_json: None,
                current_description: None,
                current_version_created_at: None,
                created_at,
                updated_at,
            });
        }
        Ok(metrics)
    }

    fn save_dimension_definition(
        &mut self,
        project_id: ProjectId,
        dimension: &DimensionDefinition,
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "INSERT INTO dimensions (id, project_id, key, display_name, source_table, source_column, description, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, CURRENT_TIMESTAMP) ON CONFLICT(project_id, key) DO UPDATE SET display_name = excluded.display_name, source_table = excluded.source_table, source_column = excluded.source_column, description = excluded.description, updated_at = CURRENT_TIMESTAMP",
                params![dimension.id.to_string(), project_id.to_string(), dimension.key, dimension.display_name, dimension.source_table, dimension.source_column, dimension.description],
            )
            .map_err(|error| CoreError::Repository(format!("failed to save dimension: {error}")))?;
        Ok(())
    }

    fn list_dimension_definitions(
        &self,
        project_id: ProjectId,
    ) -> CoreResult<Vec<DimensionDefinition>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare("SELECT id, key, display_name, source_table, source_column, description, created_at, updated_at FROM dimensions WHERE project_id = ?1 ORDER BY key")
            .map_err(|error| CoreError::Repository(format!("failed to prepare dimensions query: {error}")))?;
        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query dimensions: {error}"))
            })?;
        let mut dimensions = Vec::new();
        for row in rows {
            let (
                id,
                key,
                display_name,
                source_table,
                source_column,
                description,
                created_at,
                updated_at,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode dimension row: {error}"))
            })?;
            let parsed = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid dimension id stored in sqlite `{id}`: {error}"
                ))
            })?;
            dimensions.push(DimensionDefinition {
                id: app_core::DimensionId::from_uuid(parsed),
                project_id,
                key,
                display_name,
                source_table,
                source_column,
                description,
                current_version: None,
                created_at,
                updated_at,
            });
        }
        Ok(dimensions)
    }

    fn save_analysis_run(
        &mut self,
        run: &AnalysisRun,
        sql: Option<&AnalysisSql>,
        results: &[AnalysisResultRow],
        warnings: &[AnalysisWarning],
    ) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;
        tx.execute(
            "
            INSERT INTO analyses (
                id,
                project_id,
                session_id,
                question,
                analysis_type,
                status,
                plan_json,
                result_summary_json,
                created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, CURRENT_TIMESTAMP)
            ON CONFLICT(id) DO UPDATE SET
                session_id = excluded.session_id,
                question = excluded.question,
                analysis_type = excluded.analysis_type,
                status = excluded.status,
                plan_json = excluded.plan_json,
                result_summary_json = excluded.result_summary_json
            ",
            params![
                run.id.to_string(),
                run.project_id.to_string(),
                run.session_id.map(|session_id| session_id.to_string()),
                run.question,
                run.analysis_type.to_string(),
                format!("{:?}", run.status),
                run.plan_json,
                run.result_summary_json,
            ],
        )
        .map_err(|error| CoreError::Repository(format!("failed to save analysis run: {error}")))?;

        Self::save_analysis_sql(&tx, run.id, sql)?;
        Self::save_analysis_results(&tx, run.id, results)?;
        Self::save_analysis_warnings(&tx, run.id, warnings)?;

        tx.commit().map_err(|error| {
            CoreError::Repository(format!("failed to commit analysis transaction: {error}"))
        })?;
        Ok(())
    }

    fn save_report_fragment(&mut self, fragment: &ReportFragment) -> CoreResult<()> {
        let mut connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let tx = connection.transaction().map_err(|error| {
            CoreError::Repository(format!("failed to open sqlite transaction: {error}"))
        })?;
        Self::save_report_fragment_row(&tx, fragment)?;
        tx.commit().map_err(|error| {
            CoreError::Repository(format!(
                "failed to commit report fragment transaction: {error}"
            ))
        })?;
        Ok(())
    }

    fn list_report_fragments(&self, project_id: ProjectId) -> CoreResult<Vec<ReportFragment>> {
        Self::fetch_report_fragments(self, project_id)
    }

    fn list_analysis_runs(&self, project_id: ProjectId) -> CoreResult<Vec<AnalysisRun>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare("SELECT id, session_id, question, analysis_type, status, plan_json, result_summary_json, created_at FROM analyses WHERE project_id = ?1 ORDER BY created_at DESC")
            .map_err(|error| CoreError::Repository(format!("failed to prepare analysis query: {error}")))?;
        let rows = statement
            .query_map(params![project_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|error| CoreError::Repository(format!("failed to query analyses: {error}")))?;
        let mut analyses = Vec::new();
        for row in rows {
            let (
                id,
                session_id,
                question,
                analysis_type,
                status,
                plan_json,
                result_summary_json,
                created_at,
            ) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode analysis row: {error}"))
            })?;
            let parsed = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid analysis id stored in sqlite `{id}`: {error}"
                ))
            })?;
            analyses.push(AnalysisRun {
                id: AnalysisId::from_uuid(parsed),
                project_id,
                session_id: session_id
                    .map(|value| {
                        Uuid::parse_str(&value)
                            .map_err(|error| {
                                CoreError::Repository(format!(
                                    "invalid analysis session id stored in sqlite `{value}`: {error}"
                                ))
                            })
                            .map(Some)
                    })
                    .transpose()?
                    .flatten(),
                analysis_type: Self::parse_template_analysis_kind(&analysis_type)?,
                question,
                status: Self::parse_analysis_status(&status)?,
                plan_json,
                result_summary_json,
                created_at,
            });
        }
        Ok(analyses)
    }

    fn list_analysis_results(&self, analysis_id: AnalysisId) -> CoreResult<Vec<AnalysisResultRow>> {
        self.fetch_analysis_results(analysis_id)
    }

    fn get_analysis_sql(&self, analysis_id: AnalysisId) -> CoreResult<Option<AnalysisSql>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let sql = connection
            .query_row(
                "SELECT sql FROM analysis_sql WHERE analysis_id = ?1",
                params![analysis_id.to_string()],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!("failed to query analysis sql: {error}"))
            })?;

        Ok(sql.map(|sql| AnalysisSql { analysis_id, sql }))
    }

    fn list_analysis_warnings(&self, analysis_id: AnalysisId) -> CoreResult<Vec<AnalysisWarning>> {
        self.fetch_analysis_warnings(analysis_id)
    }

    fn create_session(
        &mut self,
        project_id: Option<ProjectId>,
        mode: SessionMode,
    ) -> CoreResult<Session> {
        let id = Uuid::new_v4();
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        connection
            .execute(
                "
                INSERT INTO sessions (id, project_id, mode, status)
                VALUES (?1, ?2, ?3, 'Active')
                ",
                params![
                    id.to_string(),
                    project_id.map(|value| value.to_string()),
                    format!("{:?}", mode),
                ],
            )
            .map_err(|error| CoreError::Repository(format!("failed to create session: {error}")))?;
        let (started_at,): (String,) = connection
            .query_row(
                "SELECT started_at FROM sessions WHERE id = ?1",
                params![id.to_string()],
                |row| Ok((row.get(0)?,)),
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to read created session: {error}"))
            })?;
        Ok(Session {
            id,
            project_id,
            mode,
            status: SessionStatus::Active,
            started_at: Some(started_at),
            ended_at: None,
        })
    }

    fn append_session_event(&mut self, event: &SessionEvent) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let status: Option<String> = connection
            .query_row(
                "SELECT status FROM sessions WHERE id = ?1",
                params![event.session_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| {
                CoreError::Repository(format!("failed to read session status: {error}"))
            })?;
        if matches!(status.as_deref(), Some("Ended")) {
            return Err(CoreError::Repository(format!(
                "cannot append event to ended session: {}",
                event.session_id
            )));
        }
        connection
            .execute(
                "
                INSERT INTO session_events (
                    id,
                    session_id,
                    event_index,
                    event_type,
                    payload_json
                ) VALUES (?1, ?2, ?3, ?4, ?5)
                ",
                params![
                    event.id.to_string(),
                    event.session_id.to_string(),
                    event.event_index,
                    event.event_type,
                    event.payload_json,
                ],
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to append session event: {error}"))
            })?;
        Ok(())
    }

    fn list_session_events(&self, session_id: Uuid) -> CoreResult<Vec<SessionEvent>> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let mut statement = connection
            .prepare(
                "
                SELECT id, event_index, event_type, payload_json, created_at
                FROM session_events
                WHERE session_id = ?1
                ORDER BY event_index
                ",
            )
            .map_err(|error| {
                CoreError::Repository(format!("failed to prepare session event query: {error}"))
            })?;
        let rows = statement
            .query_map(params![session_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|error| {
                CoreError::Repository(format!("failed to query session events: {error}"))
            })?;

        let mut events = Vec::new();
        for row in rows {
            let (id, event_index, event_type, payload_json, created_at) = row.map_err(|error| {
                CoreError::Repository(format!("failed to decode session event row: {error}"))
            })?;
            let id = Uuid::parse_str(&id).map_err(|error| {
                CoreError::Repository(format!(
                    "invalid session event id stored in sqlite `{id}`: {error}"
                ))
            })?;
            events.push(SessionEvent {
                id,
                session_id,
                event_index,
                event_type,
                payload_json,
                created_at,
            });
        }
        Ok(events)
    }

    fn end_session(&mut self, session_id: Uuid) -> CoreResult<()> {
        let connection = self.open_connection()?;
        Self::run_migrations(&connection)?;
        let changed = connection
            .execute(
                "
                UPDATE sessions
                SET status = 'Ended',
                    ended_at = CURRENT_TIMESTAMP
                WHERE id = ?1
                ",
                params![session_id.to_string()],
            )
            .map_err(|error| CoreError::Repository(format!("failed to end session: {error}")))?;
        if changed == 0 {
            return Err(CoreError::Repository(format!(
                "session not found: {session_id}"
            )));
        }
        Ok(())
    }
}
