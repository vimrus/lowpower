# SQLite 应用数据库设计

状态: Draft v1
日期: 2026-05-21

## 1. 目标

`crates/sqlite` 实现 `core` 定义的 repository ports，负责保存应用工作区状态、项目 registry、DuckDB 文件映射、metadata、语义配置、行业模板、session、分析历史和报告索引。

非目标:

- 不保存导入后的原始大表数据。
- 不执行产品分析查询。
- 不直接调用 DuckDB 或 LLM。

## 2. 当前状态

已实现:

- 使用 `rusqlite`。
- `schema_migrations`、`projects`、`industry_templates`。
- `growthing init` 当前可创建 SQLite 文件，后续文件名改为 `app.db`。
- 默认行业模板: `ecommerce`、`content`、`saas`、`gaming`。

待实现:

- `app_metadata`、`project_data_files`、`sessions`、`session_events`。
- `data_sources`、`tables`、`columns` 的项目级文件映射。
- `semantic_roles`、`relationships`。
- `metrics`、`metric_versions`、`dimensions`。
- `template_bindings`。
- `analyses`、`analysis_sql`、`analysis_results`、`analysis_warnings`。
- `reports`、`report_fragments`、`report_exports`。

## 3. Schema

基础表:

```sql
CREATE TABLE schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE app_metadata (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  key TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  status TEXT NOT NULL,
  deleted_at TEXT,
  default_language TEXT NOT NULL,
  offline INTEGER NOT NULL,
  model_name TEXT NOT NULL,
  model_path TEXT NOT NULL,         -- deprecated: model config moved to app_metadata
  quantization TEXT NOT NULL,       -- deprecated: model config moved to app_metadata
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE project_data_files (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  relative_path TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE(project_id, kind),
  FOREIGN KEY(project_id) REFERENCES projects(id)
);
```

导入和 catalog:

```sql
CREATE TABLE data_sources (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  data_file_id TEXT NOT NULL,
  source_path TEXT NOT NULL,
  table_name TEXT NOT NULL,
  status TEXT NOT NULL,
  row_count INTEGER,
  error_message TEXT,
  imported_at TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE(project_id, table_name),
  FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE,
  FOREIGN KEY(data_file_id) REFERENCES project_data_files(id)
);

CREATE TABLE tables (
  project_id TEXT NOT NULL,
  name TEXT NOT NULL,
  data_file_id TEXT NOT NULL,
  physical_table_name TEXT NOT NULL,
  description TEXT,
  estimated_rows INTEGER,
  profile_updated_at TEXT,
  PRIMARY KEY(project_id, name),
  FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE,
  FOREIGN KEY(data_file_id) REFERENCES project_data_files(id)
);

CREATE TABLE columns (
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
  PRIMARY KEY(project_id, table_name, name)
);
```

语义和关系:

```sql
CREATE TABLE semantic_roles (
  project_id TEXT NOT NULL,
  table_name TEXT NOT NULL,
  column_name TEXT NOT NULL,
  role TEXT NOT NULL,
  subject_type TEXT,
  confidence REAL,
  confirmed_by_user INTEGER NOT NULL,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY(project_id, table_name, column_name, role)
);

CREATE TABLE relationships (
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
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
```

指标、模板、分析、报告:

```sql
CREATE TABLE metrics (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  key TEXT NOT NULL,
  display_name TEXT NOT NULL,
  current_version INTEGER NOT NULL,
  UNIQUE(project_id, key)
);

CREATE TABLE metric_versions (
  metric_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  expression_json TEXT NOT NULL,
  filters_json TEXT NOT NULL DEFAULT '[]',
  time_field_json TEXT,
  description TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY(metric_id, version)
);

CREATE TABLE dimensions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  key TEXT NOT NULL,
  display_name TEXT NOT NULL,
  source_table TEXT NOT NULL,
  source_column TEXT NOT NULL,
  description TEXT,
  UNIQUE(project_id, key)
);

CREATE TABLE industry_templates (
  project_id TEXT NOT NULL,
  key TEXT NOT NULL,
  display_name TEXT NOT NULL,
  enabled INTEGER NOT NULL,
  PRIMARY KEY(project_id, key)
);

CREATE TABLE analyses (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  session_id TEXT,
  question TEXT,
  analysis_type TEXT NOT NULL,
  status TEXT NOT NULL,
  plan_json TEXT NOT NULL,
  result_summary_json TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
```

Session:

```sql
CREATE TABLE sessions (
  id TEXT PRIMARY KEY,
  project_id TEXT,
  mode TEXT NOT NULL,
  status TEXT NOT NULL,
  started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  ended_at TEXT,
  FOREIGN KEY(project_id) REFERENCES projects(id)
);

CREATE TABLE session_events (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  event_index INTEGER NOT NULL,
  event_type TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE(session_id, event_index),
  FOREIGN KEY(session_id) REFERENCES sessions(id)
);
```

## 4. Repository 接口

建议拆分:

- `ProjectRepository`
- `WorkspaceRepository`
- `CatalogRepository`
- `ProjectDataFileRepository`
- `SessionRepository`
- `SemanticRepository`
- `RelationshipRepository`
- `MetricRepository`
- `TemplateRepository`
- `AnalysisRepository`
- `ReportRepository`

每个接口只做持久化，不做业务判断。业务判断留在 `core` service。

## 5. 事务边界

必须使用事务:

- 初始化应用工作区: migration、`app_metadata`、默认配置同一事务。
- 创建项目: `projects`、`project_data_files`、默认模板同一事务。
- 保存导入结果: `data_sources`、`tables`、`columns` 同一事务。
- 确认语义: `semantic_roles` 和 `columns.semantic_role` 同一事务。
- 确认关系: `relationships` 和 join path cache 同一事务。
- 保存分析: `analyses`、`analysis_sql`、`analysis_results`、`analysis_warnings` 同一事务。
- 导出报告: `reports`、`report_fragments`、`report_exports` 同一事务。
- 删除项目: 软删除只更新 `projects`；`--purge` 先标记删除，再删除文件，最后删除 metadata 或记录 purge 状态。

## 6. 错误处理

- migration 失败返回 `CoreError::Repository`，包含 version 和 SQL 阶段。
- `app.db` 格式校验失败必须区分文件不存在、不是 SQLite、不是 Growthing 应用库、schema version 不兼容。
- 反序列化 JSON 失败必须指出表和字段。
- 外键失败要转成业务可读错误，例如项目不存在。
- 不允许静默忽略保存失败。
- 迁移必须幂等。

## 7. 测试

必须覆盖:

- 空数据库 initialize 后 schema version 正确。
- migration 重复执行不报错。
- application_id 和 `app_metadata` 校验。
- workspace init 重复执行失败。
- project round-trip。
- project create/delete/purge round-trip。
- project data file mapping round-trip。
- session 和 session events round-trip。
- data source + table + columns round-trip。
- semantic roles round-trip。
- relationships round-trip。
- metrics version round-trip。
- analyses 和 report fragments round-trip。
- 删除 project 时关联数据级联删除。
