use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use app_core::{
    AnalyticsEngine, CoreError, CoreResult, DataSource, DataSourceId, FieldProfile, ImportProgress,
    ImportStatus, ProjectPaths, QueryResult, SemanticRoleKind, SemanticSuggestion, SourceKind,
    SqlPreview, SqlPreviewColumn, TableProfile,
};
use duckdb_rs::{Connection, Error as DuckError, params};
use sha2::{Digest, Sha256};
use sqlparser::{
    ast::{
        Expr, FunctionArg, FunctionArgExpr, FunctionArgumentClause, FunctionArguments, GroupByExpr,
        JoinConstraint, JoinOperator, OrderBy, OrderByKind, Query, Select, SelectItem,
        SelectItemQualifiedWildcardKind, SetExpr, Statement, TableFactor, TableWithJoins,
    },
    dialect::DuckDbDialect,
    parser::Parser,
};

#[derive(Debug, Clone, Default)]
pub struct DuckDbAnalyticsEngine {
    database_path: Option<PathBuf>,
    geoip_reader: Option<geoip::GeoIpReader>,
}

impl DuckDbAnalyticsEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn database_path(&self) -> Option<&PathBuf> {
        self.database_path.as_ref()
    }

    pub fn init_geoip(&mut self, reader: geoip::GeoIpReader) {
        self.geoip_reader = Some(reader);
    }

    fn database_path_required(&self) -> CoreResult<&Path> {
        self.database_path
            .as_deref()
            .ok_or_else(|| CoreError::Analytics("duckdb engine is not initialized".to_owned()))
    }

    fn open_connection(&self) -> CoreResult<Connection> {
        let path = self.database_path_required()?;
        let conn = Connection::open(path).map_err(map_duck_error)?;
        if let Some(ref reader) = self.geoip_reader {
            geoip::register_udfs(&conn, reader)
                .map_err(|e| CoreError::Analytics(format!("geoip udf registration: {e}")))?;
        }
        Ok(conn)
    }

    fn validate_table_name(table_name: &str) -> CoreResult<()> {
        if table_name.is_empty() {
            return Err(CoreError::InvalidInput("table name is required".to_owned()));
        }

        let mut chars = table_name.chars();
        let first = chars
            .next()
            .ok_or_else(|| CoreError::InvalidInput("table name is required".to_owned()))?;
        if !(first.is_ascii_alphabetic() || first == '_') {
            return Err(CoreError::InvalidInput(
                "table name must start with a letter or underscore".to_owned(),
            ));
        }

        if chars.any(|ch| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            return Err(CoreError::InvalidInput(
                "table name may contain only letters, digits, and underscores".to_owned(),
            ));
        }

        Ok(())
    }

    fn quote_identifier(identifier: &str) -> String {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    }

    fn validate_readonly_sql_internal(sql: &str) -> CoreResult<()> {
        let statements = split_sql_statements(sql)?;
        if statements.len() != 1 {
            return Err(CoreError::Analytics(
                "only one SQL statement is allowed".to_owned(),
            ));
        }

        let statement = strip_sql_comments(&statements[0]);
        let statement = statement.trim();
        if statement.is_empty() {
            return Err(CoreError::Analytics("SQL is empty".to_owned()));
        }

        let dialect = DuckDbDialect {};
        let parsed = Parser::parse_sql(&dialect, statement)
            .map_err(|error| CoreError::Analytics(format!("sql parse error: {error}")))?;
        if parsed.len() != 1 {
            return Err(CoreError::Analytics(
                "only one SQL statement is allowed".to_owned(),
            ));
        }

        validate_statement(&parsed[0])?;

        Ok(())
    }

    fn ensure_analytics_dir(paths: &ProjectPaths) -> CoreResult<()> {
        if let Some(parent) = paths.project_duckdb.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::Analytics(error.to_string()))?;
        }
        let tables_dir = Self::tables_dir(paths);
        fs::create_dir_all(&tables_dir).map_err(|error| CoreError::Analytics(error.to_string()))?;
        let temp_dir = paths.root.join("tmp");
        fs::create_dir_all(&temp_dir).map_err(|error| CoreError::Analytics(error.to_string()))?;
        Ok(())
    }

    fn tables_dir(paths: &ProjectPaths) -> PathBuf {
        paths.project_dir.join("tables")
    }

    fn table_parquet_dir(paths: &ProjectPaths, table_name: &str) -> PathBuf {
        Self::tables_dir(paths).join(table_name)
    }

    fn parquet_glob(paths: &ProjectPaths, table_name: &str) -> String {
        let dir = Self::table_parquet_dir(paths, table_name);
        format!("{}/*.parquet", dir.display())
    }

    fn project_paths(&self) -> CoreResult<ProjectPaths> {
        let db_path = self
            .database_path
            .as_ref()
            .ok_or_else(|| CoreError::Analytics("duckdb engine is not initialized".to_owned()))?;
        let project_dir = db_path
            .parent()
            .ok_or_else(|| CoreError::Analytics("invalid duckdb path".to_owned()))?;
        let data_dir = project_dir
            .parent()
            .ok_or_else(|| CoreError::Analytics("invalid project dir".to_owned()))?;
        let root = data_dir
            .parent()
            .ok_or_else(|| CoreError::Analytics("invalid data dir".to_owned()))?;
        let project_id = project_dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::Analytics("invalid project id".to_owned()))?;
        let id = app_core::ProjectId::from_uuid(
            uuid::Uuid::parse_str(project_id)
                .map_err(|_| CoreError::Analytics("invalid project id uuid".to_owned()))?,
        );
        Ok(ProjectPaths::new(root, id))
    }

    fn compute_file_hash(path: &Path) -> CoreResult<String> {
        let mut file = std::fs::File::open(path)
            .map_err(|e| CoreError::Analytics(format!("cannot open file for hash: {e}")))?;
        let mut hasher = Sha256::new();
        std::io::copy(&mut file, &mut hasher)
            .map_err(|e| CoreError::Analytics(format!("hash file failed: {e}")))?;
        Ok(format!("{:x}", hasher.finalize()))
    }

    fn save_file_tracker_inner(
        connection: &Connection,
        table_name: &str,
        file_hash: &str,
        file_path: &str,
        file_size: u64,
    ) -> CoreResult<()> {
        connection
            .execute(
                "INSERT OR REPLACE INTO growthing_meta.file_tracker (table_name, file_hash, file_path, file_size)
                 VALUES (?1, ?2, ?3, ?4)",
                duckdb_rs::params![table_name, file_hash, file_path, file_size as i64],
            )
            .map_err(map_duck_error)?;
        Ok(())
    }

    fn count_rows(&self, table_name: &str) -> CoreResult<u64> {
        let connection = self.open_connection()?;
        let sql = format!(
            "SELECT count(*) FROM {}",
            Self::quote_identifier(table_name)
        );
        let mut statement = connection.prepare(&sql).map_err(map_duck_error)?;
        let count: i64 = statement
            .query_row([], |row| row.get(0))
            .map_err(map_duck_error)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    fn collect_supported_files(dir: &Path, recursive: bool) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let Ok(entries) = fs::read_dir(dir) else {
            return files;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    match ext.to_ascii_lowercase().as_str() {
                        "csv" | "tsv" | "parquet" | "json" | "jsonl" => {
                            files.push(path);
                        }
                        _ => {}
                    }
                }
            } else if path.is_dir() && recursive {
                files.extend(Self::collect_supported_files(&path, recursive));
            }
        }
        files
    }
}

impl AnalyticsEngine for DuckDbAnalyticsEngine {
    fn initialize(&mut self, paths: &ProjectPaths) -> CoreResult<()> {
        Self::ensure_analytics_dir(paths)?;
        let connection = Connection::open(&paths.project_duckdb).map_err(map_duck_error)?;
        let temp_dir = paths.root.join("tmp");
        let temp_dir_literal = escape_sql_string(&temp_dir.display().to_string());
        connection
            .execute_batch(&format!(
                r#"
                PRAGMA threads=4;
                PRAGMA memory_limit='1GB';
                PRAGMA temp_directory='{temp_dir_literal}';
                CREATE SCHEMA IF NOT EXISTS growthing_meta;
                CREATE TABLE IF NOT EXISTS growthing_meta.file_tracker (
                    table_name VARCHAR NOT NULL,
                    file_hash VARCHAR NOT NULL,
                    file_path VARCHAR NOT NULL,
                    file_size BIGINT NOT NULL,
                    imported_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                    PRIMARY KEY (table_name, file_hash)
                );
                "#
            ))
            .map_err(map_duck_error)?;

        // Pre-install scanner extensions so they are available at sync time
        // without network access. INSTALL is idempotent — if cached, it skips.
        for extension in &["postgres_scanner", "mysql_scanner"] {
            let _ = connection.execute_batch(&format!("INSTALL {extension};"));
        }

        self.database_path = Some(paths.project_duckdb.clone());
        Ok(())
    }

    fn import_csv(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        Self::validate_table_name(table_name)?;
        if !source.exists() {
            return Err(CoreError::InvalidInput(format!(
                "csv file does not exist: {}",
                source.display()
            )));
        }
        if !source.is_file() {
            return Err(CoreError::InvalidInput(format!(
                "csv source is not a file: {}",
                source.display()
            )));
        }

        progress(ImportProgress {
            stage: "prepare".to_owned(),
            message: "validated file path and table name".to_owned(),
            rows_processed: None,
        });
        progress(ImportProgress {
            stage: "infer".to_owned(),
            message: "duckdb is inferring csv schema".to_owned(),
            rows_processed: None,
        });

        let connection = self.open_connection()?;
        let table_ident = Self::quote_identifier(table_name);
        let source_literal = escape_sql_string(&source.display().to_string());
        let import_sql = format!(
            "CREATE OR REPLACE TABLE {table_ident} AS SELECT * FROM read_csv_auto('{source_literal}', header=true)"
        );
        progress(ImportProgress {
            stage: "load".to_owned(),
            message: "importing csv into duckdb".to_owned(),
            rows_processed: None,
        });
        connection
            .execute_batch(&import_sql)
            .map_err(map_duck_error)?;

        let row_count = self.count_rows(table_name)?;
        progress(ImportProgress {
            stage: "count".to_owned(),
            message: format!("imported {row_count} rows"),
            rows_processed: Some(row_count),
        });
        progress(ImportProgress {
            stage: "profile".to_owned(),
            message: "table is ready for profiling".to_owned(),
            rows_processed: Some(row_count),
        });
        progress(ImportProgress {
            stage: "complete".to_owned(),
            message: "csv import complete".to_owned(),
            rows_processed: Some(row_count),
        });

        Ok(DataSource {
            id: DataSourceId::new(),
            table_name: table_name.to_owned(),
            source_path: source.to_path_buf(),
            status: ImportStatus::Completed,
            row_count: Some(row_count),
            source_kind: SourceKind::File,
            is_watched: false,
        })
    }

    fn profile_table(&self, table_name: &str, sample_rows: u64) -> CoreResult<TableProfile> {
        Self::validate_table_name(table_name)?;
        let connection = self.open_connection()?;
        let table_ident = Self::quote_identifier(table_name);

        let mut row_count_stmt = connection
            .prepare(&format!("SELECT count(*) FROM {table_ident}"))
            .map_err(map_duck_error)?;
        let estimated_rows: i64 = row_count_stmt
            .query_row([], |row| row.get(0))
            .map_err(map_duck_error)?;

        let mut columns_stmt = connection
            .prepare(&format!(
                "
                SELECT column_name, data_type
                FROM information_schema.columns
                WHERE table_name = ?
                ORDER BY ordinal_position
                ",
            ))
            .map_err(map_duck_error)?;
        let columns = columns_stmt
            .query_map(params![table_name], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(map_duck_error)?;

        let mut fields = Vec::new();
        for column in columns {
            let (name, data_type) = column.map_err(map_duck_error)?;
            let null_ratio = query_null_ratio(&connection, &table_ident, &name, estimated_rows)?;
            let estimated_distinct_count =
                query_distinct_count(&connection, &table_ident, &name, sample_rows)?;
            let top_values = query_top_values(&connection, &table_ident, &name, sample_rows)?;

            fields.push(FieldProfile {
                name,
                data_type,
                null_ratio: Some(null_ratio),
                estimated_distinct_count,
                top_values,
                semantic_role: None,
            });
        }

        Ok(TableProfile {
            table_name: table_name.to_owned(),
            estimated_rows: Some(u64::try_from(estimated_rows).unwrap_or(0)),
            fields,
        })
    }

    fn suggest_semantic_roles(&self, table_name: &str) -> CoreResult<Vec<SemanticSuggestion>> {
        let connection = self.open_connection()?;
        let mut statement = connection
            .prepare(
                "
                SELECT column_name, data_type
                FROM information_schema.columns
                WHERE table_name = ?
                ORDER BY ordinal_position
                ",
            )
            .map_err(map_duck_error)?;

        let columns = statement
            .query_map(params![table_name], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(map_duck_error)?;

        let mut suggestions = Vec::new();
        for column in columns {
            let (column_name, data_type) = column.map_err(map_duck_error)?;
            let (suggested_role, reason) = suggest_role_for_column(&column_name, &data_type);
            suggestions.push(SemanticSuggestion {
                table_name: table_name.to_owned(),
                column_name,
                data_type,
                suggested_role,
                confirmed_role: None,
                confirmed_by_user: false,
                reason,
            });
        }

        Ok(suggestions)
    }

    fn validate_readonly_sql(&self, sql: &str) -> CoreResult<()> {
        Self::validate_readonly_sql_internal(sql)
    }

    fn execute_readonly_sql(&self, sql: &str) -> CoreResult<QueryResult> {
        self.validate_readonly_sql(sql)?;
        let connection = self.open_connection()?;
        let mut statement = connection.prepare(sql).map_err(map_duck_error)?;
        let mut result = statement.query([]).map_err(map_duck_error)?;
        let column_names = result
            .as_ref()
            .ok_or_else(|| CoreError::Analytics("query did not produce metadata".to_owned()))?
            .column_names();

        let mut rows = Vec::new();
        while let Some(row) = result.next().map_err(map_duck_error)? {
            let mut values = Vec::with_capacity(column_names.len());
            for index in 0..column_names.len() {
                values.push(value_to_string(row.get_ref(index).map_err(map_duck_error)?));
            }
            rows.push(values);
        }

        Ok(QueryResult {
            columns: column_names,
            rows,
        })
    }

    fn preview_sql(&self, sql: &str, limit: usize) -> CoreResult<SqlPreview> {
        validate_preview_sql(sql)?;
        if limit == 0 {
            return Err(CoreError::InvalidInput(
                "sql preview limit must be greater than zero".to_owned(),
            ));
        }

        let trimmed = strip_sql_comments(sql).trim().to_owned();
        let explain = trimmed.to_ascii_uppercase().starts_with("EXPLAIN");
        let preview_sql = if explain {
            trimmed
        } else {
            format!(
                "SELECT * FROM ({trimmed}) AS _growthing_sql_preview LIMIT {}",
                limit + 1
            )
        };

        let connection = self.open_connection()?;
        let started_at = Instant::now();
        let mut statement = connection.prepare(&preview_sql).map_err(map_duck_error)?;
        let mut result = statement.query([]).map_err(map_duck_error)?;
        let metadata = result
            .as_ref()
            .ok_or_else(|| CoreError::Analytics("query did not produce metadata".to_owned()))?;
        let column_count = metadata.column_count();
        let columns = metadata
            .column_names()
            .into_iter()
            .map(|name| SqlPreviewColumn {
                name,
                duckdb_type: "UNKNOWN".to_owned(),
            })
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        while let Some(row) = result.next().map_err(map_duck_error)? {
            let mut values = Vec::with_capacity(column_count);
            for index in 0..column_count {
                values.push(value_to_string(row.get_ref(index).map_err(map_duck_error)?));
            }
            rows.push(values);
        }

        let truncated = !explain && rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        let displayed_rows = rows.len();

        Ok(SqlPreview {
            columns,
            rows,
            displayed_rows,
            total_rows: if truncated {
                None
            } else {
                Some(displayed_rows)
            },
            truncated,
            elapsed_ms: started_at.elapsed().as_millis(),
        })
    }

    fn import_file(
        &mut self,
        table_name: &str,
        source: &Path,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        Self::validate_table_name(table_name)?;
        if !source.exists() {
            return Err(CoreError::InvalidInput(format!(
                "file does not exist: {}",
                source.display()
            )));
        }
        if !source.is_file() {
            return Err(CoreError::InvalidInput(format!(
                "source is not a file: {}",
                source.display()
            )));
        }

        let extension = source
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let source_literal = escape_sql_string(&source.display().to_string());

        let read_func = match extension.as_str() {
            "csv" | "tsv" => format!("read_csv_auto('{source_literal}', header=true)"),
            "parquet" => format!("read_parquet('{source_literal}')"),
            "json" | "jsonl" => format!("read_json_auto('{source_literal}')"),
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unsupported file extension: .{other}"
                )));
            }
        };

        progress(ImportProgress {
            stage: "load".to_owned(),
            message: format!("copying .{extension} to parquet"),
            rows_processed: None,
        });

        let file_hash = Self::compute_file_hash(source)?;
        let paths = self.project_paths()?;
        let parquet_dir = Self::table_parquet_dir(&paths, table_name);
        fs::create_dir_all(&parquet_dir)
            .map_err(|error| CoreError::Analytics(error.to_string()))?;
        let parquet_path = parquet_dir.join(format!("{file_hash}.parquet"));
        let parquet_literal = escape_sql_string(&parquet_path.display().to_string());

        let connection = self.open_connection()?;
        let copy_sql = format!(
            "COPY (SELECT * FROM {read_func}) TO '{parquet_literal}' (FORMAT PARQUET, COMPRESSION SNAPPY)"
        );
        connection
            .execute_batch(&copy_sql)
            .map_err(map_duck_error)?;

        let table_ident = Self::quote_identifier(table_name);
        let glob = Self::parquet_glob(&paths, table_name);
        let glob_literal = escape_sql_string(&glob);
        let view_sql = format!(
            "CREATE OR REPLACE VIEW {table_ident} AS SELECT * FROM read_parquet('{glob_literal}')"
        );
        connection
            .execute_batch(&view_sql)
            .map_err(map_duck_error)?;

        let file_size = source.metadata().map(|m| m.len()).unwrap_or(0);
        Self::save_file_tracker_inner(
            &connection,
            table_name,
            &file_hash,
            &source.display().to_string(),
            file_size,
        )?;

        let row_count = self.count_rows(table_name)?;
        progress(ImportProgress {
            stage: "complete".to_owned(),
            message: format!("imported {row_count} rows as parquet"),
            rows_processed: Some(row_count),
        });

        Ok(DataSource {
            id: DataSourceId::new(),
            table_name: table_name.to_owned(),
            source_path: source.to_path_buf(),
            status: ImportStatus::Completed,
            row_count: Some(row_count),
            source_kind: SourceKind::File,
            is_watched: false,
        })
    }

    fn import_directory(
        &mut self,
        table_name: &str,
        dir: &Path,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        Self::validate_table_name(table_name)?;
        if !dir.exists() {
            return Err(CoreError::InvalidInput(format!(
                "directory does not exist: {}",
                dir.display()
            )));
        }
        if !dir.is_dir() {
            return Err(CoreError::InvalidInput(format!(
                "path is not a directory: {}",
                dir.display()
            )));
        }

        let files = Self::collect_supported_files(dir, recursive);
        if files.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "no supported files (csv/parquet/json) found in directory: {}",
                dir.display()
            )));
        }

        progress(ImportProgress {
            stage: "discover".to_owned(),
            message: format!("found {} files in directory", files.len()),
            rows_processed: None,
        });

        let paths = self.project_paths()?;
        let parquet_dir = Self::table_parquet_dir(&paths, table_name);
        fs::create_dir_all(&parquet_dir)
            .map_err(|error| CoreError::Analytics(error.to_string()))?;

        let connection = self.open_connection()?;

        for file_path in &files {
            let ext = file_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let path_literal = escape_sql_string(&file_path.display().to_string());
            let read_func = match ext.as_str() {
                "csv" | "tsv" => format!("read_csv_auto('{path_literal}', header=true)"),
                "parquet" => format!("read_parquet('{path_literal}')"),
                "json" | "jsonl" => format!("read_json_auto('{path_literal}')"),
                _ => continue,
            };
            let file_hash = Self::compute_file_hash(file_path)?;
            let parquet_path = parquet_dir.join(format!("{file_hash}.parquet"));
            let parquet_literal = escape_sql_string(&parquet_path.display().to_string());
            let copy_sql = format!(
                "COPY (SELECT * FROM {read_func}) TO '{parquet_literal}' (FORMAT PARQUET, COMPRESSION SNAPPY)"
            );
            connection
                .execute_batch(&copy_sql)
                .map_err(map_duck_error)?;
            let file_size = file_path.metadata().map(|m| m.len()).unwrap_or(0);
            Self::save_file_tracker_inner(
                &connection,
                table_name,
                &file_hash,
                &file_path.display().to_string(),
                file_size,
            )?;
        }

        let table_ident = Self::quote_identifier(table_name);
        let glob = Self::parquet_glob(&paths, table_name);
        let glob_literal = escape_sql_string(&glob);
        let view_sql = format!(
            "CREATE OR REPLACE VIEW {table_ident} AS SELECT * FROM read_parquet('{glob_literal}')"
        );
        connection
            .execute_batch(&view_sql)
            .map_err(map_duck_error)?;

        let row_count = self.count_rows(table_name)?;
        progress(ImportProgress {
            stage: "complete".to_owned(),
            message: format!(
                "imported {row_count} rows from {} files as parquet",
                files.len()
            ),
            rows_processed: Some(row_count),
        });

        Ok(DataSource {
            id: DataSourceId::new(),
            table_name: table_name.to_owned(),
            source_path: dir.to_path_buf(),
            status: ImportStatus::Completed,
            row_count: Some(row_count),
            source_kind: SourceKind::Directory,
            is_watched: false,
        })
    }

    fn sync_database(
        &mut self,
        table_name: &str,
        config: &app_core::DbConnectionConfig,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<DataSource> {
        Self::validate_table_name(table_name)?;
        let connection = self.open_connection()?;
        let table_ident = Self::quote_identifier(table_name);

        let (extension, attach_type) = match config.db_type.as_str() {
            "postgresql" | "postgres" => ("postgres_scanner", "postgres"),
            "mysql" => ("mysql_scanner", "mysql"),
            other => {
                return Err(CoreError::Analytics(format!(
                    "unsupported database type: {other}"
                )));
            }
        };

        progress(ImportProgress {
            stage: "extension".to_owned(),
            message: format!("installing {extension}"),
            rows_processed: None,
        });

        // Load pre-installed scanner extension
        connection
            .execute_batch(&format!("LOAD {extension};"))
            .map_err(|e| {
                CoreError::Analytics(format!(
                    "failed to load {extension}: {e}. \
                     the extension should be pre-installed during project init. \
                     try running the project setup again"
                ))
            })?;

        // Build connection string
        let conn_str = match config.db_type.as_str() {
            "postgresql" | "postgres" => format!(
                "host={} port={} dbname={} user={} password={}",
                config.host,
                config.port,
                config.database_name,
                config.username,
                app_core::decrypt(&config.password_encrypted)
                    .map_err(|e| CoreError::Analytics(format!("decrypt password: {e}")))?,
            ),
            "mysql" => format!(
                "host={} port={} database={} user={} password={}",
                config.host,
                config.port,
                config.database_name,
                config.username,
                app_core::decrypt(&config.password_encrypted)
                    .map_err(|e| CoreError::Analytics(format!("decrypt password: {e}")))?,
            ),
            _ => unreachable!(),
        };

        progress(ImportProgress {
            stage: "attach".to_owned(),
            message: format!("attaching remote {attach_type} database"),
            rows_processed: None,
        });

        let attach_sql = format!(
            "ATTACH '{}' AS growthing_remote (TYPE {})",
            escape_sql_string(&conn_str),
            attach_type,
        );
        connection
            .execute_batch(&attach_sql)
            .map_err(map_duck_error)?;

        progress(ImportProgress {
            stage: "sync".to_owned(),
            message: format!("syncing table {table_name} from remote"),
            rows_processed: None,
        });

        // Copy table data
        let remote_table = if config.table_name.is_empty() {
            table_name
        } else {
            &config.table_name
        };
        let sync_sql = format!(
            "CREATE OR REPLACE TABLE {table_ident} AS SELECT * FROM growthing_remote.{remote}",
            remote = Self::quote_identifier(remote_table),
        );
        connection.execute_batch(&sync_sql).map_err(|e| {
            // Try to detach on failure
            let _ = connection.execute_batch("DETACH growthing_remote");
            map_duck_error(e)
        })?;

        // Detach
        connection
            .execute_batch("DETACH growthing_remote")
            .map_err(map_duck_error)?;

        let row_count = self.count_rows(table_name)?;
        progress(ImportProgress {
            stage: "complete".to_owned(),
            message: format!("synced {row_count} rows from {attach_type}"),
            rows_processed: Some(row_count),
        });

        Ok(DataSource {
            id: app_core::DataSourceId::new(),
            table_name: table_name.to_owned(),
            source_path: std::path::PathBuf::from(format!(
                "{attach_type}://{}/{}/{}",
                config.host, config.database_name, remote_table
            )),
            status: app_core::ImportStatus::Completed,
            row_count: Some(row_count),
            source_kind: app_core::SourceKind::Database,
            is_watched: false,
        })
    }

    fn check_for_updates(
        &mut self,
        table_name: &str,
        source_path: &Path,
        source_kind: app_core::SourceKind,
        recursive: bool,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> CoreResult<app_core::CheckUpdatesResult> {
        progress(ImportProgress {
            stage: "check".to_owned(),
            message: format!("checking {table_name} for updates"),
            rows_processed: None,
        });

        match source_kind {
            app_core::SourceKind::File => {
                let tracked = self.list_file_trackers(table_name)?;
                let current_hash = app_core::sha256_file(source_path)?;
                if tracked.iter().any(|r| r.file_hash == current_hash) {
                    return Ok(app_core::CheckUpdatesResult {
                        table_name: table_name.to_owned(),
                        source_kind,
                        added_files: Vec::new(),
                        removed_files: Vec::new(),
                    });
                }
                // Hash changed: re-import
                progress(ImportProgress {
                    stage: "update".to_owned(),
                    message: "file content changed, re-importing".to_owned(),
                    rows_processed: None,
                });
                let source = self.import_file(table_name, source_path, progress)?;
                Ok(app_core::CheckUpdatesResult {
                    table_name: table_name.to_owned(),
                    source_kind,
                    added_files: vec![source.source_path.display().to_string()],
                    removed_files: Vec::new(),
                })
            }
            app_core::SourceKind::Directory => {
                let tracked = self.list_file_trackers(table_name)?;
                let current_files = Self::collect_supported_files(source_path, recursive);

                // Build sets: tracked hashes vs current hashes
                let mut current_hashes = Vec::new();
                let mut added_files = Vec::new();
                let mut removed_files = Vec::new();
                let tracked_hashes: std::collections::HashSet<String> =
                    tracked.iter().map(|r| r.file_hash.clone()).collect();

                for file_path in &current_files {
                    let hash = app_core::sha256_file(file_path)?;
                    if !tracked_hashes.contains(&hash) {
                        added_files.push(file_path.display().to_string());
                    }
                    current_hashes.push((hash, file_path.clone()));
                }

                let current_hash_set: std::collections::HashSet<String> =
                    current_hashes.iter().map(|(h, _)| h.clone()).collect();
                for record in &tracked {
                    if !current_hash_set.contains(&record.file_hash) {
                        removed_files.push(record.file_path.clone());
                    }
                }

                if added_files.is_empty() && removed_files.is_empty() {
                    return Ok(app_core::CheckUpdatesResult {
                        table_name: table_name.to_owned(),
                        source_kind,
                        added_files: Vec::new(),
                        removed_files: Vec::new(),
                    });
                }

                // Apply changes: rebuild table from current files
                progress(ImportProgress {
                    stage: "rebuild".to_owned(),
                    message: format!(
                        "{} new, {} removed files, rebuilding table",
                        added_files.len(),
                        removed_files.len()
                    ),
                    rows_processed: None,
                });
                let connection = self.open_connection()?;
                let table_ident = Self::quote_identifier(table_name);

                let parts: Vec<String> = current_files
                    .iter()
                    .filter_map(|path| {
                        let ext = path
                            .extension()
                            .and_then(|e| e.to_str())?
                            .to_ascii_lowercase();
                        let path_literal = escape_sql_string(&path.display().to_string());
                        match ext.as_str() {
                            "csv" | "tsv" => Some(format!(
                                "SELECT * FROM read_csv_auto('{path_literal}', header=true)"
                            )),
                            "parquet" => {
                                Some(format!("SELECT * FROM read_parquet('{path_literal}')"))
                            }
                            "json" | "jsonl" => {
                                Some(format!("SELECT * FROM read_json_auto('{path_literal}')"))
                            }
                            _ => None,
                        }
                    })
                    .collect();

                if parts.is_empty() {
                    return Ok(app_core::CheckUpdatesResult {
                        table_name: table_name.to_owned(),
                        source_kind,
                        added_files,
                        removed_files,
                    });
                }

                let union_sql = parts.join(" UNION ALL ");
                connection
                    .execute_batch(&format!(
                        "CREATE OR REPLACE TABLE {table_ident} AS {union_sql}"
                    ))
                    .map_err(map_duck_error)?;

                // Update tracker: remove gone, add new
                for record in &tracked {
                    if !current_hash_set.contains(&record.file_hash) {
                        self.remove_file_tracker(table_name, &record.file_hash)?;
                    }
                }
                let new_records: Vec<app_core::FileTrackerRecord> = current_hashes
                    .iter()
                    .filter(|(hash, _)| !tracked_hashes.contains(hash))
                    .map(|(hash, path)| app_core::FileTrackerRecord {
                        table_name: table_name.to_owned(),
                        file_hash: hash.clone(),
                        file_path: path.display().to_string(),
                        file_size: path.metadata().map(|m| m.len()).unwrap_or(0),
                        imported_at: String::new(),
                    })
                    .collect();
                if !new_records.is_empty() {
                    self.save_file_tracker(table_name, &new_records)?;
                }

                Ok(app_core::CheckUpdatesResult {
                    table_name: table_name.to_owned(),
                    source_kind,
                    added_files,
                    removed_files,
                })
            }
            app_core::SourceKind::Database => Err(CoreError::Analytics(
                "database incremental sync not yet implemented".to_owned(),
            )),
        }
    }

    fn save_file_tracker(
        &mut self,
        _table_name: &str,
        records: &[app_core::FileTrackerRecord],
    ) -> CoreResult<()> {
        let connection = self.open_connection()?;
        for record in records {
            connection
                .execute(
                    "INSERT OR REPLACE INTO growthing_meta.file_tracker (table_name, file_hash, file_path, file_size) VALUES (?, ?, ?, ?)",
                    params![record.table_name, record.file_hash, record.file_path, record.file_size as i64],
                )
                .map_err(map_duck_error)?;
        }
        Ok(())
    }

    fn list_file_trackers(&self, table_name: &str) -> CoreResult<Vec<app_core::FileTrackerRecord>> {
        let connection = self.open_connection()?;
        let mut stmt = connection
            .prepare(
                "SELECT table_name, file_hash, file_path, file_size, imported_at FROM growthing_meta.file_tracker WHERE table_name = ? ORDER BY file_path",
            )
            .map_err(map_duck_error)?;
        let records = stmt
            .query_map(params![table_name], |row| {
                Ok(app_core::FileTrackerRecord {
                    table_name: row.get(0)?,
                    file_hash: row.get(1)?,
                    file_path: row.get(2)?,
                    file_size: row.get::<_, i64>(3)? as u64,
                    imported_at: row.get::<_, String>(4)?,
                })
            })
            .map_err(map_duck_error)?;
        let mut result = Vec::new();
        for record in records {
            result.push(record.map_err(map_duck_error)?);
        }
        Ok(result)
    }

    fn remove_file_tracker(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()> {
        let connection = self.open_connection()?;
        connection
            .execute(
                "DELETE FROM growthing_meta.file_tracker WHERE table_name = ? AND file_hash = ?",
                params![table_name, file_hash],
            )
            .map_err(map_duck_error)?;
        Ok(())
    }

    fn clear_file_trackers(&mut self, table_name: &str) -> CoreResult<()> {
        let connection = self.open_connection()?;
        connection
            .execute(
                "DELETE FROM growthing_meta.file_tracker WHERE table_name = ?",
                params![table_name],
            )
            .map_err(map_duck_error)?;
        Ok(())
    }

    fn drop_table(&mut self, table_name: &str) -> CoreResult<()> {
        Self::validate_table_name(table_name)?;
        let paths = self.project_paths()?;
        let connection = self.open_connection()?;
        let table_ident = Self::quote_identifier(table_name);
        let drop_sql = format!("DROP VIEW IF EXISTS {table_ident}");
        connection
            .execute_batch(&drop_sql)
            .map_err(map_duck_error)?;

        let parquet_dir = Self::table_parquet_dir(&paths, table_name);
        if parquet_dir.exists() {
            fs::remove_dir_all(&parquet_dir)
                .map_err(|error| CoreError::Analytics(error.to_string()))?;
        }

        connection
            .execute(
                "DELETE FROM growthing_meta.file_tracker WHERE table_name = ?",
                params![table_name],
            )
            .map_err(map_duck_error)?;
        Ok(())
    }

    fn remove_source_file(&mut self, table_name: &str, file_hash: &str) -> CoreResult<()> {
        let paths = self.project_paths()?;
        let parquet_path =
            Self::table_parquet_dir(&paths, table_name).join(format!("{file_hash}.parquet"));
        if parquet_path.exists() {
            fs::remove_file(&parquet_path)
                .map_err(|error| CoreError::Analytics(error.to_string()))?;
        }
        let connection = self.open_connection()?;
        connection
            .execute(
                "DELETE FROM growthing_meta.file_tracker WHERE table_name = ? AND file_hash = ?",
                params![table_name, file_hash],
            )
            .map_err(map_duck_error)?;
        Ok(())
    }

    fn check_value_overlap(
        &self,
        left_table: &str,
        left_column: &str,
        right_table: &str,
        right_column: &str,
    ) -> CoreResult<Option<f64>> {
        let connection = self.open_connection()?;
        let left_ident = Self::quote_identifier(left_table);
        let right_ident = Self::quote_identifier(right_table);
        let left_col = Self::quote_identifier(left_column);
        let right_col = Self::quote_identifier(right_column);

        let sql = format!(
            "SELECT count(*) FILTER (WHERE r.{right_col} IS NOT NULL) * 1.0 / nullif(count(*), 0) \
             FROM (SELECT {left_col} FROM {left_ident} USING SAMPLE 1000) l \
             LEFT JOIN (SELECT {right_col} FROM {right_ident} USING SAMPLE 1000) r \
             ON l.{left_col} = r.{right_col}"
        );
        let mut stmt = connection.prepare(&sql).map_err(map_duck_error)?;
        let overlap: Option<f64> = stmt
            .query_row([], |row| row.get(0))
            .map_err(map_duck_error)?;
        Ok(overlap)
    }
}

fn validate_preview_sql(sql: &str) -> CoreResult<()> {
    let statements = split_sql_statements(sql)?;
    if statements.len() != 1 {
        return Err(CoreError::InvalidInput(
            "/sql only accepts a single SQL statement".to_owned(),
        ));
    }

    let statement = strip_sql_comments(&statements[0]);
    let statement = statement.trim();
    if statement.is_empty() {
        return Err(CoreError::InvalidInput(
            "/sql requires a SQL statement".to_owned(),
        ));
    }

    if statement.to_ascii_uppercase().contains("GROWTHING_META.") {
        return Err(CoreError::Analytics(
            "SQL preview cannot access internal schemas".to_owned(),
        ));
    }

    let dialect = DuckDbDialect {};
    let parsed = Parser::parse_sql(&dialect, statement)
        .map_err(|error| CoreError::Analytics(format!("Parser Error: {error}")))?;
    if parsed.len() != 1 {
        return Err(CoreError::InvalidInput(
            "/sql only accepts a single SQL statement".to_owned(),
        ));
    }

    match &parsed[0] {
        Statement::Query(_) => Ok(()),
        Statement::Explain { statement, .. } => match statement.as_ref() {
            Statement::Query(_) => Ok(()),
            _ => Err(CoreError::Analytics(
                "/sql only allows readonly SELECT/WITH/EXPLAIN queries".to_owned(),
            )),
        },
        _ => Err(CoreError::Analytics(
            "/sql only allows readonly SELECT/WITH/EXPLAIN queries".to_owned(),
        )),
    }
}

fn query_null_ratio(
    connection: &Connection,
    table_ident: &str,
    column_name: &str,
    estimated_rows: i64,
) -> CoreResult<f64> {
    if estimated_rows <= 0 {
        return Ok(0.0);
    }

    let sql = format!(
        "SELECT count(*) FROM {table_ident} WHERE {} IS NULL",
        DuckDbAnalyticsEngine::quote_identifier(column_name)
    );
    let mut stmt = connection.prepare(&sql).map_err(map_duck_error)?;
    let null_count: i64 = stmt
        .query_row([], |row| row.get(0))
        .map_err(map_duck_error)?;
    Ok((null_count as f64) / (estimated_rows as f64))
}

fn query_distinct_count(
    connection: &Connection,
    table_ident: &str,
    column_name: &str,
    sample_rows: u64,
) -> CoreResult<Option<u64>> {
    if sample_rows == 0 {
        return Ok(None);
    }

    let sql = format!(
        "SELECT approx_count_distinct({}) FROM (SELECT {} FROM {table_ident} LIMIT {sample_rows})",
        DuckDbAnalyticsEngine::quote_identifier(column_name),
        DuckDbAnalyticsEngine::quote_identifier(column_name),
    );
    let mut stmt = connection.prepare(&sql).map_err(map_duck_error)?;
    let distinct_count: Option<i64> = stmt
        .query_row([], |row| row.get(0))
        .map_err(map_duck_error)?;
    Ok(distinct_count.and_then(|value| u64::try_from(value).ok()))
}

fn query_top_values(
    connection: &Connection,
    table_ident: &str,
    column_name: &str,
    sample_rows: u64,
) -> CoreResult<Vec<String>> {
    if sample_rows == 0 {
        return Ok(Vec::new());
    }

    let sql = format!(
        "
        SELECT CAST({column} AS VARCHAR) AS value
        FROM {table_ident}
        WHERE {column} IS NOT NULL
        GROUP BY 1
        ORDER BY count(*) DESC, value ASC
        LIMIT 5
        ",
        column = DuckDbAnalyticsEngine::quote_identifier(column_name),
    );

    let mut stmt = connection.prepare(&sql).map_err(map_duck_error)?;
    let values = stmt
        .query_map([], |row| row.get::<_, Option<String>>(0))
        .map_err(map_duck_error)?;

    let mut top_values = Vec::new();
    for value in values {
        if let Some(value) = value.map_err(map_duck_error)? {
            top_values.push(value);
        }
    }
    Ok(top_values)
}

fn suggest_role_for_column(column_name: &str, data_type: &str) -> (SemanticRoleKind, String) {
    let lowered = column_name.to_ascii_lowercase();
    if lowered.contains("time") || lowered.contains("date") || lowered.ends_with("_at") {
        return (
            SemanticRoleKind::Time,
            "column name suggests temporal meaning".to_owned(),
        );
    }
    if lowered.contains("user_id")
        || lowered == "id"
        || lowered.ends_with("_id")
        || lowered.contains("account_id")
        || lowered.contains("device_id")
    {
        return (
            SemanticRoleKind::SubjectId,
            "column name suggests an entity identifier".to_owned(),
        );
    }
    if lowered.contains("status") || lowered.contains("state") {
        return (
            SemanticRoleKind::State,
            "column name suggests a status or state".to_owned(),
        );
    }
    if lowered.contains("event") || lowered.contains("action") || lowered.contains("behavior") {
        return (
            SemanticRoleKind::Behavior,
            "column name suggests behavior or event semantics".to_owned(),
        );
    }
    if matches!(
        data_type.to_ascii_uppercase().as_str(),
        "INTEGER"
            | "INT"
            | "BIGINT"
            | "SMALLINT"
            | "TINYINT"
            | "DOUBLE"
            | "FLOAT"
            | "REAL"
            | "DECIMAL"
            | "NUMERIC"
    ) {
        return (
            SemanticRoleKind::NumericMeasure,
            "numeric type suggests a measure".to_owned(),
        );
    }
    if matches!(
        data_type.to_ascii_uppercase().as_str(),
        "BOOLEAN" | "VARCHAR" | "TEXT" | "STRING"
    ) {
        return (
            SemanticRoleKind::CategoricalDimension,
            "text-like type suggests a categorical dimension".to_owned(),
        );
    }

    (
        SemanticRoleKind::Unknown,
        "no strong semantic signal found".to_owned(),
    )
}

fn value_to_string(value: duckdb_rs::types::ValueRef<'_>) -> String {
    use duckdb_rs::types::ValueRef;

    match value {
        ValueRef::Null => String::new(),
        ValueRef::Boolean(v) => v.to_string(),
        ValueRef::TinyInt(v) => v.to_string(),
        ValueRef::SmallInt(v) => v.to_string(),
        ValueRef::Int(v) => v.to_string(),
        ValueRef::BigInt(v) => v.to_string(),
        ValueRef::UTinyInt(v) => v.to_string(),
        ValueRef::USmallInt(v) => v.to_string(),
        ValueRef::UInt(v) => v.to_string(),
        ValueRef::UBigInt(v) => v.to_string(),
        ValueRef::HugeInt(v) => v.to_string(),
        ValueRef::Float(v) => v.to_string(),
        ValueRef::Double(v) => v.to_string(),
        ValueRef::Decimal(v) => v.to_string(),
        ValueRef::Text(v) => String::from_utf8_lossy(v).into_owned(),
        ValueRef::Blob(v) => format!("{v:?}"),
        ValueRef::Timestamp(_, v) => v.to_string(),
        ValueRef::Date32(v) => v.to_string(),
        ValueRef::Time64(_, v) => v.to_string(),
        ValueRef::Interval {
            months,
            days,
            nanos,
        } => format!("months={months},days={days},nanos={nanos}"),
        ValueRef::List(_, _) => "<list>".to_owned(),
        ValueRef::Enum(_, _) => "<enum>".to_owned(),
        ValueRef::Struct(_, _) => "<struct>".to_owned(),
        ValueRef::Array(_, _) => "<array>".to_owned(),
        ValueRef::Map(_, _) => "<map>".to_owned(),
        ValueRef::Union(_, _) => "<union>".to_owned(),
    }
}

fn map_duck_error(error: DuckError) -> CoreError {
    CoreError::Analytics(error.to_string())
}

fn escape_sql_string(value: &str) -> String {
    value.replace('\'', "''")
}

fn split_sql_statements(sql: &str) -> CoreResult<Vec<String>> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;

    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                current.push(ch);
                if in_single && chars.peek() == Some(&'\'') {
                    current.push(chars.next().unwrap());
                } else {
                    in_single = !in_single;
                }
            }
            '"' if !in_single => {
                current.push(ch);
                in_double = !in_double;
            }
            ';' if !in_single && !in_double => {
                if !current.trim().is_empty() {
                    statements.push(current.trim().to_owned());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }

    if !current.trim().is_empty() {
        statements.push(current.trim().to_owned());
    }

    Ok(statements)
}

fn validate_statement(statement: &Statement) -> CoreResult<()> {
    match statement {
        Statement::Query(query) => validate_query(query, 0),
        Statement::Explain { statement, .. } => match statement.as_ref() {
            Statement::Query(query) => validate_query(query, 0),
            other => Err(CoreError::Analytics(format!(
                "SQL_VALIDATION_ERROR: only EXPLAIN SELECT/WITH is allowed, found `{other}`"
            ))),
        },
        _ => Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: only readonly SELECT/WITH/EXPLAIN SQL is allowed".to_owned(),
        )),
    }
}

fn validate_query(query: &Query, depth: usize) -> CoreResult<()> {
    if depth > 1 {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: nested subqueries deeper than 1 level are not allowed in v1"
                .to_owned(),
        ));
    }

    if query.with.is_some() && depth > 0 {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: nested WITH is not allowed in v1".to_owned(),
        ));
    }

    validate_set_expr(&query.body, depth)?;

    if let Some(order_by) = &query.order_by {
        validate_order_by(order_by, depth)?;
    }

    if query.fetch.is_some() {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: FETCH is not allowed in v1".to_owned(),
        ));
    }

    if !query.locks.is_empty() || query.for_clause.is_some() || query.settings.is_some() {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: advanced query clauses are not allowed in v1".to_owned(),
        ));
    }

    if query.format_clause.is_some() || !query.pipe_operators.is_empty() {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: advanced query clauses are not allowed in v1".to_owned(),
        ));
    }

    Ok(())
}

fn validate_set_expr(set_expr: &SetExpr, depth: usize) -> CoreResult<()> {
    match set_expr {
        SetExpr::Select(select) => validate_select(select, depth),
        SetExpr::Query(query) => validate_query(query, depth + 1),
        SetExpr::SetOperation { op, .. } => {
            let op_name = match op {
                sqlparser::ast::SetOperator::Union => "UNION",
                sqlparser::ast::SetOperator::Intersect => "INTERSECT",
                sqlparser::ast::SetOperator::Except => "EXCEPT",
                sqlparser::ast::SetOperator::Minus => "MINUS",
            };
            return Err(CoreError::Analytics(format!(
                "SQL_VALIDATION_ERROR: {op_name} is not allowed in v1"
            )));
        }
        SetExpr::Values(_) => Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: VALUES is not allowed in v1".to_owned(),
        )),
        SetExpr::Insert(_)
        | SetExpr::Update(_)
        | SetExpr::Delete(_)
        | SetExpr::Merge(_)
        | SetExpr::Table(_) => Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: unsupported statement body".to_owned(),
        )),
    }
}

fn validate_select(select: &Select, depth: usize) -> CoreResult<()> {
    for table in &select.from {
        validate_table_with_joins(table, depth)?;
    }
    for item in &select.projection {
        validate_select_item(item, depth)?;
    }
    if let Some(selection) = &select.selection {
        validate_expr(selection, depth, false)?;
    }
    match &select.group_by {
        GroupByExpr::Expressions(exprs, _) => {
            for expr in exprs {
                validate_expr(expr, depth, false)?;
            }
        }
        GroupByExpr::All(_) => {
            return Err(CoreError::Analytics(
                "SQL_VALIDATION_ERROR: GROUP BY ALL is not allowed in v1".to_owned(),
            ));
        }
    }
    if let Some(having) = &select.having {
        validate_expr(having, depth, false)?;
    }
    if !select.lateral_views.is_empty()
        || !select.cluster_by.is_empty()
        || !select.distribute_by.is_empty()
        || !select.sort_by.is_empty()
        || select.prewhere.is_some()
        || select.qualify.is_some()
        || !select.connect_by.is_empty()
        || select.value_table_mode.is_some()
        || select.into.is_some()
        || select.exclude.is_some()
        || select
            .select_modifiers
            .as_ref()
            .is_some_and(|m| m.is_any_set())
        || select.top.is_some()
    {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: advanced SELECT clauses are not allowed in v1".to_owned(),
        ));
    }
    Ok(())
}

fn validate_table_with_joins(table: &TableWithJoins, depth: usize) -> CoreResult<()> {
    validate_table_factor(&table.relation, depth)?;
    for join in &table.joins {
        validate_table_factor(&join.relation, depth)?;
        match &join.join_operator {
            JoinOperator::Join(constraint)
            | JoinOperator::Inner(constraint)
            | JoinOperator::Left(constraint)
            | JoinOperator::LeftOuter(constraint)
            | JoinOperator::Right(constraint)
            | JoinOperator::RightOuter(constraint)
            | JoinOperator::FullOuter(constraint)
            | JoinOperator::CrossJoin(constraint)
            | JoinOperator::Semi(constraint)
            | JoinOperator::LeftSemi(constraint)
            | JoinOperator::RightSemi(constraint)
            | JoinOperator::Anti(constraint)
            | JoinOperator::LeftAnti(constraint)
            | JoinOperator::RightAnti(constraint)
            | JoinOperator::StraightJoin(constraint) => {
                validate_join_constraint(constraint, depth)?
            }
            JoinOperator::CrossApply | JoinOperator::OuterApply => {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: APPLY joins are not allowed in v1".to_owned(),
                ));
            }
            JoinOperator::AsOf {
                match_condition,
                constraint,
            } => {
                validate_expr(match_condition, depth, false)?;
                validate_join_constraint(constraint, depth)?;
            }
            JoinOperator::ArrayJoin
            | JoinOperator::LeftArrayJoin
            | JoinOperator::InnerArrayJoin => {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: array join is not allowed in v1".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn validate_table_factor(factor: &TableFactor, depth: usize) -> CoreResult<()> {
    match factor {
        TableFactor::Table { args, .. } => {
            if let Some(args) = args {
                for arg in &args.args {
                    validate_function_arg(arg, depth)?;
                }
            }
            Ok(())
        }
        TableFactor::Derived { subquery, .. } => validate_query(subquery, depth + 1),
        TableFactor::NestedJoin {
            table_with_joins, ..
        } => validate_table_with_joins(table_with_joins, depth),
        _ => Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: unsupported table expression in v1".to_owned(),
        )),
    }
}

fn validate_join_constraint(constraint: &JoinConstraint, depth: usize) -> CoreResult<()> {
    match constraint {
        JoinConstraint::On(expr) => validate_expr(expr, depth, false),
        JoinConstraint::Using(_) | JoinConstraint::Natural | JoinConstraint::None => Ok(()),
    }
}

fn validate_select_item(item: &SelectItem, depth: usize) -> CoreResult<()> {
    match item {
        SelectItem::UnnamedExpr(expr) => validate_expr(expr, depth, false),
        SelectItem::ExprWithAlias { expr, .. } => validate_expr(expr, depth, false),
        SelectItem::ExprWithAliases { expr, .. } => validate_expr(expr, depth, false),
        SelectItem::QualifiedWildcard(kind, _) => match kind {
            SelectItemQualifiedWildcardKind::ObjectName(_) => Ok(()),
            SelectItemQualifiedWildcardKind::Expr(expr) => validate_expr(expr, depth, false),
        },
        SelectItem::Wildcard(_) => Ok(()),
    }
}

fn validate_order_by(order_by: &OrderBy, depth: usize) -> CoreResult<()> {
    match &order_by.kind {
        OrderByKind::Expressions(exprs) => {
            for expr in exprs {
                validate_expr(&expr.expr, depth, false)?;
            }
        }
        OrderByKind::All(_) => {
            return Err(CoreError::Analytics(
                "SQL_VALIDATION_ERROR: ORDER BY ALL is not allowed in v1".to_owned(),
            ));
        }
    }

    if order_by.interpolate.is_some() {
        return Err(CoreError::Analytics(
            "SQL_VALIDATION_ERROR: INTERPOLATE is not allowed in v1".to_owned(),
        ));
    }

    Ok(())
}

fn validate_function_arg(arg: &FunctionArg, depth: usize) -> CoreResult<()> {
    match arg {
        FunctionArg::Named { arg, .. }
        | FunctionArg::ExprNamed { arg, .. }
        | FunctionArg::Unnamed(arg) => match arg {
            FunctionArgExpr::Expr(expr) => validate_expr(expr, depth, false),
            FunctionArgExpr::QualifiedWildcard(_) | FunctionArgExpr::Wildcard => Ok(()),
            FunctionArgExpr::WildcardWithOptions(options) => {
                if options.opt_exclude.is_some()
                    || options.opt_except.is_some()
                    || options.opt_replace.is_some()
                    || options.opt_rename.is_some()
                    || options.opt_alias.is_some()
                {
                    Err(CoreError::Analytics(
                        "SQL_VALIDATION_ERROR: wildcard options are not allowed in v1".to_owned(),
                    ))
                } else {
                    Ok(())
                }
            }
        },
    }
}

fn validate_expr(expr: &Expr, depth: usize, correlated: bool) -> CoreResult<()> {
    match expr {
        Expr::Function(function) => {
            if function.over.is_some() {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: window functions are not allowed in v1".to_owned(),
                ));
            }
            if let FunctionArguments::Subquery(_query) = &function.args {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: subqueries in function arguments are not allowed in v1"
                        .to_owned(),
                ));
            }
            if let FunctionArguments::List(list) = &function.args {
                for arg in &list.args {
                    validate_function_arg(arg, depth)?;
                }
                for clause in &list.clauses {
                    match clause {
                        FunctionArgumentClause::OrderBy(order_by) => {
                            for expr in order_by {
                                validate_expr(&expr.expr, depth, false)?;
                            }
                        }
                        FunctionArgumentClause::IgnoreOrRespectNulls(_)
                        | FunctionArgumentClause::OnOverflow(_)
                        | FunctionArgumentClause::Separator(_)
                        | FunctionArgumentClause::JsonNullClause(_)
                        | FunctionArgumentClause::JsonReturningClause(_) => {}
                        FunctionArgumentClause::Limit(expr) => {
                            validate_expr(expr, depth, false)?;
                        }
                        FunctionArgumentClause::Having(bound) => {
                            validate_expr(&bound.1, depth, false)?;
                        }
                    }
                }
            }
            Ok(())
        }
        Expr::Nested(inner)
        | Expr::UnaryOp { expr: inner, .. }
        | Expr::IsFalse(inner)
        | Expr::IsNotFalse(inner)
        | Expr::IsTrue(inner)
        | Expr::IsNotTrue(inner)
        | Expr::IsNull(inner)
        | Expr::IsNotNull(inner)
        | Expr::IsUnknown(inner)
        | Expr::IsNotUnknown(inner)
        | Expr::IsNormalized { expr: inner, .. }
        | Expr::Convert { expr: inner, .. }
        | Expr::AtTimeZone {
            timestamp: inner, ..
        }
        | Expr::Extract { expr: inner, .. }
        | Expr::Ceil { expr: inner, .. }
        | Expr::Floor { expr: inner, .. }
        | Expr::Position { expr: inner, .. }
        | Expr::Substring { expr: inner, .. }
        | Expr::Trim { expr: inner, .. }
        | Expr::Overlay { expr: inner, .. }
        | Expr::Collate { expr: inner, .. }
        | Expr::Prefixed { value: inner, .. } => validate_expr(inner, depth, correlated),
        Expr::BinaryOp { left, right, .. } => {
            validate_expr(left, depth, correlated)?;
            validate_expr(right, depth, correlated)
        }
        Expr::Cast { expr, .. } => validate_expr(expr, depth, correlated),
        Expr::Between {
            expr, low, high, ..
        } => {
            validate_expr(expr, depth, correlated)?;
            validate_expr(low, depth, correlated)?;
            validate_expr(high, depth, correlated)
        }
        Expr::InList { expr, list, .. } => {
            validate_expr(expr, depth, correlated)?;
            for item in list {
                validate_expr(item, depth, correlated)?;
            }
            Ok(())
        }
        Expr::InSubquery { expr, subquery, .. } => {
            validate_expr(expr, depth, correlated)?;
            if correlated {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: correlated subqueries are not allowed in v1".to_owned(),
                ));
            }
            if depth > 0 {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: nested subqueries deeper than 1 level are not allowed in v1"
                        .to_owned(),
                ));
            }
            let _ = subquery;
            Err(CoreError::Analytics(
                "SQL_VALIDATION_ERROR: subqueries are not allowed in v1".to_owned(),
            ))
        }
        Expr::InUnnest {
            expr, array_expr, ..
        } => {
            validate_expr(expr, depth, correlated)?;
            validate_expr(array_expr, depth, correlated)
        }
        Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. } => {
            validate_expr(left, depth, correlated)?;
            validate_expr(right, depth, correlated)
        }
        Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } => {
            if let Some(operand) = operand {
                validate_expr(operand, depth, correlated)?;
            }
            for expr in conditions {
                validate_expr(&expr.condition, depth, correlated)?;
                validate_expr(&expr.result, depth, correlated)?;
            }
            if let Some(expr) = else_result {
                validate_expr(expr, depth, correlated)?;
            }
            Ok(())
        }
        Expr::Exists { subquery, .. } => {
            if correlated {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: correlated subqueries are not allowed in v1".to_owned(),
                ));
            }
            if depth > 0 {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: nested subqueries deeper than 1 level are not allowed in v1"
                        .to_owned(),
                ));
            }
            let _ = subquery;
            Err(CoreError::Analytics(
                "SQL_VALIDATION_ERROR: subqueries are not allowed in v1".to_owned(),
            ))
        }
        Expr::Subquery(subquery) => {
            if correlated {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: correlated subqueries are not allowed in v1".to_owned(),
                ));
            }
            if depth > 0 {
                return Err(CoreError::Analytics(
                    "SQL_VALIDATION_ERROR: nested subqueries deeper than 1 level are not allowed in v1"
                        .to_owned(),
                ));
            }
            let _ = subquery;
            Err(CoreError::Analytics(
                "SQL_VALIDATION_ERROR: subqueries are not allowed in v1".to_owned(),
            ))
        }
        Expr::CompoundIdentifier(_)
        | Expr::Identifier(_)
        | Expr::Value(_)
        | Expr::TypedString(_)
        | Expr::Wildcard(_)
        | Expr::QualifiedWildcard(_, _)
        | Expr::Named { .. }
        | Expr::Map(_)
        | Expr::Array(_)
        | Expr::Struct { .. }
        | Expr::Lambda(_)
        | Expr::Interval(_)
        | Expr::CompoundFieldAccess { .. }
        | Expr::JsonAccess { .. }
        | Expr::GroupingSets(_)
        | Expr::Cube(_)
        | Expr::Rollup(_)
        | Expr::Tuple(_)
        | Expr::MatchAgainst { .. }
        | Expr::OuterJoin(_)
        | Expr::Prior(_)
        | Expr::Dictionary(_)
        | Expr::MemberOf(_) => Ok(()),
        _ => Ok(()),
    }
}

fn strip_sql_comments(sql: &str) -> String {
    let mut result = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;

    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                result.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                result.push(ch);
            }
            '-' if !in_single && !in_double && chars.peek() == Some(&'-') => {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\n' {
                        result.push('\n');
                        break;
                    }
                }
            }
            _ => result.push(ch),
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;

    use app_core::ProjectId;
    use tempfile::TempDir;

    use super::*;

    fn create_csv(dir: &TempDir) -> PathBuf {
        let file_path = dir.path().join("events.csv");
        let mut file = File::create(&file_path).expect("create csv");
        writeln!(file, "user_id,event_type,amount").expect("write csv header");
        writeln!(file, "u1,signup,10").expect("write csv row");
        writeln!(file, "u2,purchase,20").expect("write csv row");
        writeln!(file, "u2,purchase,30").expect("write csv row");
        file_path
    }

    fn init_engine(dir: &TempDir) -> DuckDbAnalyticsEngine {
        let mut engine = DuckDbAnalyticsEngine::new();
        let paths = ProjectPaths::new(dir.path(), ProjectId::new());
        engine.initialize(&paths).expect("initialize duckdb");
        engine
    }

    #[test]
    fn initialize_creates_database_file_and_is_idempotent() {
        let dir = TempDir::new().expect("tempdir");
        let paths = ProjectPaths::new(dir.path(), ProjectId::new());
        let mut engine = DuckDbAnalyticsEngine::new();

        engine.initialize(&paths).expect("first init");
        assert!(paths.project_duckdb.exists());
        engine.initialize(&paths).expect("second init");
        assert!(paths.project_duckdb.exists());
    }

    #[test]
    fn import_csv_creates_table_and_returns_row_count() {
        let dir = TempDir::new().expect("tempdir");
        let csv = create_csv(&dir);
        let mut engine = init_engine(&dir);
        let mut stages = Vec::new();

        let source = engine
            .import_csv("events", &csv, &mut |event| stages.push(event.stage))
            .expect("import csv");

        assert_eq!(source.table_name, "events");
        assert_eq!(source.status, ImportStatus::Completed);
        assert_eq!(source.row_count, Some(3));
        assert!(stages.contains(&"prepare".to_owned()));
        assert!(stages.contains(&"complete".to_owned()));
    }

    #[test]
    fn import_csv_rejects_invalid_table_name() {
        let dir = TempDir::new().expect("tempdir");
        let csv = create_csv(&dir);
        let mut engine = init_engine(&dir);

        let error = engine
            .import_csv("bad-name", &csv, &mut |_| {})
            .expect_err("invalid table name rejected");

        assert!(matches!(error, CoreError::InvalidInput(_)));
    }

    #[test]
    fn profile_table_returns_fields_and_statistics() {
        let dir = TempDir::new().expect("tempdir");
        let csv = create_csv(&dir);
        let mut engine = init_engine(&dir);
        engine
            .import_csv("events", &csv, &mut |_| {})
            .expect("import csv");

        let profile = engine.profile_table("events", 100).expect("profile table");

        assert_eq!(profile.table_name, "events");
        assert_eq!(profile.estimated_rows, Some(3));
        assert_eq!(profile.fields.len(), 3);
        assert_eq!(profile.fields[0].name, "user_id");
        assert!((profile.fields[0].null_ratio.unwrap() - 0.0).abs() < f64::EPSILON);
        assert!(profile.fields[0].estimated_distinct_count.is_some());
        assert!(!profile.fields[0].top_values.is_empty());
    }

    #[test]
    fn validate_readonly_sql_blocks_writes_and_multistatement() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        assert!(engine.validate_readonly_sql("SELECT 1").is_ok());
        assert!(
            engine
                .validate_readonly_sql("WITH x AS (SELECT 1) SELECT * FROM x")
                .is_ok()
        );
        assert!(engine.validate_readonly_sql("EXPLAIN SELECT 1").is_ok());
        assert!(engine.validate_readonly_sql("DROP TABLE events").is_err());
        assert!(engine.validate_readonly_sql("SELECT 1; SELECT 2").is_err());
        assert!(
            engine
                .validate_readonly_sql("COPY events TO 'out.csv'")
                .is_err()
        );
    }

    #[test]
    fn validate_readonly_sql_allows_explain_select_and_with() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        assert!(engine.validate_readonly_sql("EXPLAIN SELECT 1").is_ok());
        assert!(
            engine
                .validate_readonly_sql("WITH cte AS (SELECT 1) SELECT * FROM cte")
                .is_ok()
        );
    }

    #[test]
    fn validate_readonly_sql_blocks_union_and_window_functions() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        let union_error = engine
            .validate_readonly_sql("SELECT 1 UNION SELECT 2")
            .expect_err("union should be blocked");
        assert!(
            union_error
                .to_string()
                .to_ascii_uppercase()
                .contains("UNION")
        );

        let window_error = engine
            .validate_readonly_sql("SELECT row_number() OVER (ORDER BY amount) FROM events")
            .expect_err("window should be blocked");
        assert!(
            window_error
                .to_string()
                .to_ascii_lowercase()
                .contains("window")
        );
    }

    #[test]
    fn validate_readonly_sql_blocks_write_statements() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        for sql in [
            "INSERT INTO events VALUES (1)",
            "UPDATE events SET amount = 1",
            "DELETE FROM events",
            "CREATE TABLE t(id int)",
            "DROP TABLE events",
            "ALTER TABLE events ADD COLUMN name TEXT",
        ] {
            let error = engine
                .validate_readonly_sql(sql)
                .expect_err("write statement should be blocked");
            assert!(
                error.to_string().contains("readonly")
                    || error.to_string().contains("only readonly"),
                "unexpected error: {}",
                error
            );
        }
    }

    #[test]
    fn validate_readonly_sql_allows_single_level_subquery_but_blocks_deeper_nesting() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        assert!(
            engine
                .validate_readonly_sql("SELECT * FROM (SELECT 1 AS v) t")
                .is_ok()
        );

        let error = engine
            .validate_readonly_sql("SELECT * FROM (SELECT * FROM (SELECT 1) t2) t1")
            .expect_err("deep subquery should be blocked");
        assert!(
            error
                .to_string()
                .to_ascii_lowercase()
                .contains("nested subqueries")
        );
    }

    #[test]
    fn preview_sql_limits_results_and_sets_truncated() {
        let dir = TempDir::new().expect("tempdir");
        let csv = create_csv(&dir);
        let mut engine = init_engine(&dir);
        engine
            .import_csv("events", &csv, &mut |_| {})
            .expect("import csv");

        let preview = engine
            .preview_sql("SELECT user_id, amount FROM events ORDER BY amount DESC", 2)
            .expect("preview sql");

        assert_eq!(preview.columns.len(), 2);
        assert_eq!(preview.displayed_rows, 2);
        assert_eq!(preview.rows.len(), 2);
        assert!(preview.truncated);
    }

    #[test]
    fn preview_sql_rejects_write_and_multistatement_queries() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        let write_error = engine
            .preview_sql("INSERT INTO events VALUES (1)", 20)
            .expect_err("write query should be rejected");
        assert!(
            write_error
                .to_string()
                .contains("/sql only allows readonly")
        );

        let multi_error = engine
            .preview_sql("SELECT 1; SELECT 2", 20)
            .expect_err("multi statement should be rejected");
        assert!(multi_error.to_string().contains("single SQL statement"));
    }

    #[test]
    fn preview_sql_allows_union_queries() {
        let dir = TempDir::new().expect("tempdir");
        let engine = init_engine(&dir);

        let preview = engine
            .preview_sql("SELECT 1 AS value UNION ALL SELECT 2", 20)
            .expect("union preview");
        assert_eq!(preview.rows.len(), 2);
    }

    #[test]
    fn execute_readonly_sql_returns_rows() {
        let dir = TempDir::new().expect("tempdir");
        let csv = create_csv(&dir);
        let mut engine = init_engine(&dir);
        engine
            .import_csv("events", &csv, &mut |_| {})
            .expect("import csv");

        let result = engine
            .execute_readonly_sql("SELECT user_id, amount FROM events ORDER BY amount DESC LIMIT 2")
            .expect("execute sql");

        assert_eq!(result.columns, vec!["user_id", "amount"]);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[0][0], "u2");
        assert_eq!(result.rows[0][1], "30");
    }
}
