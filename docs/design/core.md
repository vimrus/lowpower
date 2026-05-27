# Core 模块设计

状态: Draft v2
日期: 2026-05-21

## 1. 目标

`crates/core` 是 Growthing 的领域层和应用服务层。它负责定义产品概念、业务规则、接口契约和可测试的流程编排。CLI、SQLite、DuckDB、LLM 都只能通过 `core` 暴露的 trait 和数据结构参与业务流程。

非目标:

- 不直接依赖 `rusqlite`、DuckDB crate、`llama-cpp-2` 或 CLI 框架。
- 不处理终端渲染、文件下载、真实模型加载和数据库连接细节。
- 不保存全量数据。

## 2. 模块边界

建议文件结构:

```text
crates/core/src/
  lib.rs
  domain.rs
  ports.rs
  application.rs
  catalog.rs
  analysis/
    mod.rs
    trend.rs
    breakdown.rs
    funnel.rs
    retention.rs
  report.rs
```

当前已有 `domain.rs`、`ports.rs`、`application.rs`，后续按功能拆分，避免单文件过大。

## 3. 核心领域对象

项目:

- `Workspace`: 当前应用工作区，包含根目录、`app.db`、`data/`、`models/`。
- `Project`: 项目 ID、唯一 key、显示名、状态、配置。
- `ProjectConfig`: 默认语言、离线开关、模型配置。
- `ModelConfig`: 模型名、模型路径、量化类型。
- `WorkspacePaths`: `app.db`、`data/`、`models/`。
- `ProjectPaths`: `data/<project_id>/project.duckdb`、`imports/`、`reports/`。
- `ProjectDataFile`: project 到 DuckDB 文件的映射。
- `Session`: TUI/Web/CLI 交互会话。
- `SessionEvent`: session 内的用户输入、系统输出和临时草稿事件。

数据接入:

- `DataSource`: 导入源、目标表名、状态、行数、错误摘要。
- `ImportStatus`: `Pending`、`Running`、`Completed`、`Failed`。
- `ImportProgress`: 导入阶段、消息、已处理行数。

Catalog:

- `TableProfile`: 表名、估算行数、字段画像。
- `FieldProfile`: 字段名、类型、空值率、估算基数、Top values、语义角色。
- `SemanticRole`: 表、字段、角色、是否用户确认。
- `Relationship`: 左右表字段、join 类型、基数、确认状态。

分析:

- `MetricDefinition`: 指标名、表达式、过滤条件、时间字段、版本。
- `DimensionDefinition`: 维度名、来源表字段、说明。
- `AnalysisPlan`: 问题、分析类型、输入、join path、warnings、SQL。
- `AnalysisRun`: 计划、执行状态、结果摘要、结论。
- `QueryResult`: 列名、行、截断状态、执行统计。

报告:

- `ReportFragment`: 问题、计划、SQL、结果、结论、warning。
- `ReportDraft`: 片段列表和排序。
- `ReportExport`: 输出路径、格式、时间。

## 4. Ports

`AppRepository` 后续应拆成更细 trait，避免一个 trait 过胖:

```rust
pub trait WorkspaceRepository {
    fn initialize_workspace(&mut self, workspace: &Workspace) -> CoreResult<()>;
    fn validate_workspace(&self) -> CoreResult<Workspace>;
}

pub trait ProjectRepository {
    fn create_project(&mut self, project: &Project, data_file: &ProjectDataFile) -> CoreResult<()>;
    fn get_project_by_key(&self, key: &str) -> CoreResult<Option<Project>>;
    fn soft_delete_project(&mut self, key: &str) -> CoreResult<()>;
    fn purge_project(&mut self, key: &str) -> CoreResult<ProjectPurgePlan>;
}

pub trait CatalogRepository {
    fn save_data_source(&mut self, project_id: ProjectId, source: &DataSource) -> CoreResult<()>;
    fn save_table_profile(&mut self, project_id: ProjectId, profile: &TableProfile) -> CoreResult<()>;
    fn list_table_profiles(&self, project_id: ProjectId) -> CoreResult<Vec<TableProfile>>;
}
```

`AnalyticsEngine` 负责 DuckDB 能力:

- `initialize(project_data_file)`
- `import_file(table_name, source, progress)` — 导入到 Parquet + VIEW
- `import_directory(table_name, dir, recursive, progress)`
- `drop_table(table_name)` — 删除 VIEW + Parquet 文件
- `list_tables()`
- `profile_table(table_name, sample_rows)`
- `validate_readonly_sql(sql)`
- `execute_readonly_sql(sql)`

`LlmClient` 负责模型能力（支持 API 和本地两种后端）:

- `classify(request, events)`
- `plan(request, events)`
- `summarize(request, events)`
- `name_table(request, events)`

## 5. 应用服务

`ProjectService`:

- 创建、列出、软删除和 purge 项目。
- 生成 project id 和项目数据文件映射。
- 提供 project key 到 project id 的解析。

`WorkspaceService`:

- 初始化应用工作区。
- 校验当前目录是否是合法 Growthing 工作区。
- 加载 `app.db` metadata。
- 拒绝重复 init。

`ImportService`:

- 解析 project key。
- 读取项目 DuckDB 文件映射。
- 未传 `--table` 时调用 LLM 或 fallback 推断表名。
- 校验表名和文件路径。
- 调用 DuckDB 导入。
- 写入 `data_sources`。
- 扫描 schema 和 profile。
- 写入 catalog。

`CatalogService`:

- 重建 catalog。
- 建议字段语义。
- 确认字段语义。
- 建议和确认表关系。
- 解析 join path。

`AnalysisService`:

- 校验模板输入。
- 生成确定性 SQL。
- 校验 readonly SQL 和 schema。
- 执行查询。
- 保存分析历史。

`AskService`:

- 构建 LLM 上下文。
- 执行程序主导的 SQL-first 查询循环。
- 生成 SQL 草案并完成 parse、validate、repair 和意图复核。
- 根据最终 SQL 校验结果进入执行、追问或拒绝。
- 必要时提出澄清问题。
- 执行安全校验后的 SQL。
- 将结构化结论交给 renderer 生成用户可见文案。

`SessionService`:

- 创建 TUI/Web session。
- 追加 session events。
- 结束 session。
- 读取 session 历史用于后续恢复。

## 6. 数据流

导入:

```text
CLI import
  -> WorkspaceService.validate_workspace
  -> ProjectService.resolve_project_key
  -> ImportService.infer_or_validate_table_name
  -> ImportService
  -> AnalyticsEngine.import_file → Parquet + VIEW
  -> AnalyticsEngine.profile_table
  -> CatalogRepository.save_data_source
  -> CatalogRepository.save_table_profile
```

模板分析:

```text
CLI analyze
  -> WorkspaceService.validate_workspace
  -> ProjectService.resolve_project_key
  -> CatalogService.load_confirmed_catalog
  -> TemplateAnalysis.validate_input
  -> TemplateSqlBuilder.build
  -> AnalyticsEngine.validate_readonly_sql
  -> AnalyticsEngine.execute_readonly_sql
  -> AnalysisRepository.save_run
```

自然语言问答:

```text
CLI ask
  -> WorkspaceService.validate_workspace
  -> ProjectService.resolve_project_key
  -> AskService.build_context
  -> LlmClient.classify(stream)
  -> LlmClient.plan(stream)
  -> AnalysisService.validate_plan
  -> SQL generation or template SQL
  -> SQL validation
  -> query execution
  -> LlmClient.summarize(stream)
  -> AnswerRenderer.render
  -> persist analysis and report fragment
```

TUI session:

```text
CLI tui
  -> WorkspaceService.validate_workspace
  -> ProjectService.resolve_project_key
  -> SessionService.start(mode=tui)
  -> append session events
  -> SessionService.end
```

## 7. 业务规则

- 没有确认主体 ID 和时间字段时，漏斗和留存必须阻断。
- 跨表 SQL 只能使用已确认关系。
- many-to-many join 生成 warning，但不阻断。
- SQL 执行必须通过 readonly 校验。
- LLM 输出必须被解析为结构化对象，解析失败不能继续执行。
- 用户可见正文必须来自已校验结构化结果，不能直接透传原始模型文本。
- facts 必须能回溯到执行结果、schema 或已确认 catalog。
- 历史分析必须保存当时的指标口径和 SQL。
- project key 是 CLI 稳定引用，project id 是数据隔离标识。
- 语义确认、关系、指标和维度归属 project，不归属 session。
- session 只保存交互上下文和临时草稿。
- 已软删除项目不能导入、分析或进入 TUI，除非命令显式支持查看 deleted。

## 8. LLM 编排状态机

面向 TUI/Web session 的自然语言分析固定走以下编排:

1. `Classify`
2. `Plan`
3. `Execute`
4. `Summarize`
5. `Render`

规则:

- `Classify` 失败时降级为 `unsupported` 或要求用户重述。
- `Plan` 失败或风险过高时进入 clarification。
- `Execute` 只调用确定性工具，不由 LLM 直接执行 SQL。
- `Summarize` 只能基于已验证结果构造 `AnswerJson`。
- `Render` 由程序生成用户可见文本。

## 9. 降级矩阵

- 模型加载失败: 终止本轮，写入系统消息，回到 `Idle`。
- 生成超时: 中断本轮，提示用户缩小问题范围或重试。
- JSON 解析失败: 最多重试一次，第二次失败直接降级。
- grounding 失败: 丢弃模型 summary，仅展示程序 fallback 和结果摘要。
- 计划不可执行: 不执行 SQL，进入 clarification。

## 10. 错误处理

`CoreError` 建议细分:

- `InvalidInput`: 用户输入不合法。
- `WorkspaceNotFound`: 当前目录不是合法 Growthing 工作区。
- `WorkspaceAlreadyInitialized`: 重复 init。
- `ProjectNotFound`: 项目不存在或路径不完整。
- `ProjectDeleted`: 项目已软删除。
- `MissingSemanticRole`: 缺少必需字段语义。
- `UnconfirmedRelationship`: 使用了未确认关系。
- `AmbiguousJoinPath`: 多条 join path 且无法自动选择。
- `UnsafeSql`: SQL 不符合只读策略。
- `Repository`: SQLite 或持久化错误。
- `Analytics`: DuckDB 错误。
- `LlmParse`: LLM 输出不符合结构化协议。
- `GroundingFailed`: LLM 结论无法回溯到已验证事实。
- `LlmTimeout`: LLM 调用超时或被中断。
- `Llm`: 模型加载、推理或解析错误。

错误应保留机器可读 code 和人类可读 message，CLI 负责格式化展示。

## 9. 测试

Core 测试不依赖真实 SQLite、DuckDB、模型文件。

必须覆盖:

- 项目初始化调用 repository 和 analytics。
- workspace 初始化和重复 init。
- project create/delete/purge。
- project key 解析。
- session 创建和事件追加。
- 空表名、非法表名、缺文件路径被拒绝。
- 漏斗缺主体 ID 阻断。
- 留存缺时间字段阻断。
- 跨表分析使用未确认关系阻断。
- many-to-many join 只产生 warning。
- LLM JSON parse failure 不生成分析结果。
- SQL 未通过 readonly 校验不执行。
