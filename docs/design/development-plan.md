# Growthing MVP 开发主计划

状态: Draft v2
日期: 2026-05-22

本文档是 `docs/design` 的入口文档，只描述开发范围、阶段、模块依赖和质量门禁。模块内部的数据结构、接口、数据流、错误处理和测试策略拆到独立文档中维护。

## 1. 目标

Growthing MVP 要交付一个 CLI 产品数据分析工具，支持 API 和本地模型两种后端。用户先初始化本地应用工作区，再在工作区内创建多个项目；每个项目可以导入未知结构的数据，建立可验证的语义层，执行趋势、维度拆解、漏斗、留存分析，并用模型辅助生成分析计划、解释结果和输出 Markdown 报告。

当前确认约束:

- 首版只做 CLI，不做 Web 页面。
- 首版支持 API（OpenAI 兼容）和本地模型两种后端；本地模式完全离线，不上传数据，不做联网检索。
- 支持中文和英文交互。
- 用户输入数据结构未知，不预设事件表、用户表、订单表。
- MVP 支持 CSV 导入，不内置示例数据。
- 单项目目标支持 100M+ 行数据。
- SQLite `app.db` 是应用数据库，保存工作区、项目、metadata、行业模板、session、分析历史和报告索引。
- DuckDB 是项目级分析执行库，项目数据文件保存在 `data/<project_id>/` 下。
- 本地模型推荐 Qwen3-4B-Instruct-2507 或 Gemma 4 E4B GGUF，通过 `llama-cpp-2` adapter 隔离；同时支持 API（OpenAI 兼容）后端。
- 模型通过 `AgentPlanner` trait 负责分类、规划、纠偏和回答生成；执行控制、安全校验和最终裁决由 Rust 程序主导。
- AI 输出必须支持流式展示。
- 用户默认查看系统生成 SQL；TUI 允许通过正式 `/sql ...` 命令执行单条只读 SQL 预览，不允许写入 SQL。
- MVP 包含趋势、维度拆解、漏斗、留存四类分析能力；长期执行层以 SQL-first 生成、校验、修复和意图复核为主，模板退化为解释层。
- 行业模板可配置，并存储在 SQLite。
- many-to-many join 只提示指标膨胀风险，不做二次强确认。
- 报告只导出 Markdown。

## 2. 设计文档索引

- [workspace-project-session.md](./workspace-project-session.md): 应用工作区、项目、数据目录、session 和新 CLI 生命周期。
- [core.md](./core.md): 领域模型、ports、应用服务、业务规则、测试 fake。
- [sqlite.md](./sqlite.md): SQLite schema、migration、repository、事务边界。
- [duckdb.md](./duckdb.md): DuckDB 初始化、CSV 导入、画像、只读查询和大数据策略。
- [semantic-catalog.md](./semantic-catalog.md): metadata catalog、字段语义、指标维度、表关系和 join path。
- [template-analysis.md](./template-analysis.md): 趋势、拆解、漏斗、留存模板的输入、SQL、输出和阻断条件。
- [query-ast.md](./query-ast.md): SQL-first 查询计划、SQL 校验与修复循环、标准化查询步骤和意图复核设计。
- [llm.md](./llm.md): API 和本地双后端架构、AgentPlanner 协议、流式输出、prompt 和失败处理。
- [cli.md](./cli.md): CLI 命令、参数、输出、交互和错误消息。
- [reporting.md](./reporting.md): 报告片段、Markdown renderer、证据链和导出。
- [ask.md](./ask.md): 非交互式自然语言分析入口、本地模型接入和结构化结论输出。
- [tui.md](./tui.md): TUI 交互、session message、agent loop、纠偏、防死循环和流式输出。
- [testing.md](./testing.md): 测试分层、fixture、smoke、性能基准和模型测试隔离。
- [implementation-slices.md](./implementation-slices.md): 可直接执行的编码切片、改动范围和验收标准。

## 3. 当前实现状态

已完成:

- Rust workspace 已建立，包含 `core`、`sqlite`、`duckdb`、`llm`、`cli`。
- `core` 已有基础领域模型、项目初始化服务、导入服务接口、确定性分析和 fake 测试。
- `sqlite` 已接入 `rusqlite`，应用级 `app.db`、项目 registry、文件映射和 session 表已有基础实现。
- DuckDB、CSV 导入、profile、语义确认、关系确认、确定性分析、Markdown 导出已有可运行基础链路，并已迁移到 workspace/project 基础路径语义。
- `llm` 已接入 API（async-openai）和本地（llama-cpp-2）双后端，默认测试不依赖真实模型。
- 模型文件放在 `models/`，并加入 `.gitignore`。
- `ProjectConfig` 已包含默认模型路径。
- `growthing tui --project <key>` 已创建 session，但仍未进入真实交互界面。

需要补齐:

- 新增真实 TUI crate、message 事件模型和受约束 agent loop。
- 分析类命令继续对齐 `--project` 和项目级默认分析作用域。
- 导入表名推断接入 LLM（API 或本地模型），保留 deterministic fallback。
- 旧 SQLite schema 的兼容迁移和命令级 smoke test。

## 4. 模块依赖

运行时依赖方向:

```text
cli
  -> core application services
  -> sqlite repository
  -> duckdb analytics engine
  -> llm adapter

sqlite -> core traits/domain
duckdb -> core traits/domain
llm -> core traits/domain
core -> no adapter dependency
```

实现顺序依赖:

1. `core` 先定义稳定的领域模型、ports 和业务规则。
2. `sqlite` 落地项目、catalog、语义、关系、模板、分析和报告持久化。
3. `duckdb` 落地 CSV 导入、schema scan、profile、只读 SQL 校验和查询执行。
4. `semantic-catalog` 在 `core` 中建服务，依赖 `sqlite` 和 `duckdb` 的数据。
5. `template-analysis` 先保留现有能力，同时为 SQL-first 迁移提供解释层验证基线。
6. `query-ast` 在 `core` 中建立 SQL parser 接口、校验器、标准化查询步骤和意图复核流程。
7. `cli` 逐步把命令接到 core service。
8. `tui` 接入 session message、固定底部输入和 agent loop。
9. `ask` 保留为非交互式 message 入口，复用 agent/LLM 能力。
10. `reporting` 接分析历史和报告导出。

## 5. 阶段计划

### Alpha 0: 应用工作区和项目生命周期

目标: `growthing init -> create -> delete` 建立应用级工作区和多项目管理基础。

交付:

- `growthing` 判断当前目录是否为合法应用工作区。
- `growthing init` 创建 `app.db`、`data/`、`models/`，且重复 init 报错。
- `growthing create <project_key>` 创建项目、生成 `project_id`、创建 `data/<project_id>/project.duckdb` 映射。
- `growthing delete <project_key>` 默认软删除。
- `growthing delete <project_key> --purge` 删除项目数据文件。
- `growthing list` 展示 active 项目。

验收:

- 空目录可 init。
- 非工作区执行普通命令失败。
- 已初始化目录重复 init 失败。
- project key 唯一。
- 软删除不删文件，purge 删除文件。

### Alpha 1: 导入主链

目标: `init -> create -> import -> profile` 形成真实可运行链路。

交付:

- `growthing import <csv> --project <project_key>` 导入 CSV 到项目级 DuckDB。
- 表名默认由 LLM 根据 CSV 文件名推断，`--table` 可覆盖。
- 导入记录写入 SQLite `data_sources`。
- DuckDB schema scan 写入 SQLite `tables`、`columns`。
- profile 生成字段类型、空值率、基数估计、Top values。
- `growthing profile --project <project_key> [--table <name>]` 展示项目或表画像。

验收:

- 小 CSV 能完成导入、profile 和持久化。
- 失败时能说明文件、阶段和错误。
- `cargo test --workspace` 通过。
- CLI smoke test 覆盖 `init/import/profile`。

### Alpha 2: 语义和关系主链

目标: 未确认语义和关系时，分析不会越权猜测。

交付:

- 字段语义建议和确认。
- 主体实体、时间字段、行为字段、数值字段、维度字段映射。
- join key 建议、关系确认和 join path 查询。
- many-to-many join 风险提示。
- `semantic`、`relation` CLI 子命令接入真实持久化。
- 命令默认以 project 为作用域，`--table` 只用于收窄到单表。

验收:

- 漏斗和留存在缺少主体 ID 或时间字段时被阻断。
- 跨表分析只允许使用已确认关系。
- 多条 join path 时能输出选择原因或要求用户指定。

### Beta 1: 确定性模板分析

目标: 四类 MVP 模板不依赖 LLM 也能运行。

交付:

- 指标定义、维度定义和版本化基础能力。
- 趋势分析 SQL builder。
- 维度拆解 SQL builder。
- 漏斗分析 SQL builder。
- 留存分析 SQL builder。
- SQL 只读校验和 schema 校验。
- 模板分析在未显式定义 metric/dimension 时仍可执行；存在定义时写入对应 snapshot。
- 分析计划、SQL、结果摘要、warnings 写入 SQLite。

验收:

- `analyze trend|breakdown|funnel|retention` 有可执行最小版本。
- 除非传入 `--table`，分析默认基于整个项目 catalog。
- 生成 SQL 只引用已知表、字段、指标、维度和已确认 join path。
- many-to-many 风险进入分析输出和报告片段。

### Beta 2: 报告和导出

目标: 分析结果可以保存为可读 Markdown。

交付:

- 报告片段模型。
- 报告草稿和片段排序。
- Markdown renderer。
- `report export --output <file>`。
- 报告包含问题、计划、SQL、指标口径、结果表、事实、解释、假设、下一步和警告。

验收:

- 不依赖 Growthing 应用也能阅读导出的核心结论。
- 历史报告不因指标口径变更静默改变。

### MVP: 本地 AI TUI 分析

目标: `growthing tui --project <key>` 完成流式 AI 分析闭环，`ask` 作为非交互式入口复用同一套分析能力。

交付:

- `llama-cpp-2` adapter 加载本地 GGUF 模型。
- 流式 token 和状态事件。
- 真实 TUI: 历史区、固定底部输入框、滚动和中断。
- session message 持久化和回放。
- 受约束 agent loop: observe、plan、critique、correct、act、respond。
- step/tool/sql budget、上下文压缩和防重复调用。
- 自然语言问题转结构化分析计划。
- 不明确问题先澄清。
- SQL 草案生成、只读校验、schema 校验、join path 校验、repair loop 和意图复核。
- SQL 执行失败后自动修复一次。
- 结果解释区分事实、解释、假设和下一步。

验收:

- TUI 内每条用户输入都是 `message`，不是 `ask`。
- TUI 可以流式输出计划、SQL 摘要、执行状态和结论。
- `tui` 每次进入创建 session，后续 Web 与同一 session 模型对齐。
- agent loop 超过预算、重复调用或高风险纠偏时能收口。
- LLM JSON 解析失败不会生成伪结果。
- 所有结论能回溯到 SQL、结果片段或 warning。

## 6. 质量门禁

每个实现阶段完成前必须通过:

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
```

模块额外门禁:

- `core`: 不依赖 SQLite、DuckDB、llama.cpp 即可完成单测。
- `sqlite`: migration 可重复执行，repository round-trip 测试覆盖核心表。
- `duckdb`: 导入、profile、只读 SQL、安全拦截有集成测试。
- `template-analysis`: 每个模板至少有 SQL builder 单测和 DuckDB 小数据执行测试。
- `llm`: 默认测试不需要模型文件，真实模型测试必须 `#[ignore]` 或环境变量显式开启。
- `cli`: 每条主命令至少一个 smoke test。
- `tui`: 默认测试使用 fake terminal/fake agent，不加载真实模型。

## 7. 决策记录

- SQLite 和 DuckDB 暂不合并到同一个 crate，保持职责分离。
- crate 目录去掉 `growthing-` 前缀，`core` 包名保持 `app_core`，避免与 Rust `core` 冲突。
- 大文件模型放在 `models/` 并加入 `.gitignore`。
- 当前优先级调整为在已完成 workspace/project/session 生命周期后，按 [tui.md](./tui.md) 建立真实 TUI 和 agent loop，再把导入、语义、模板分析、报告逐步接入交互会话。

## 8. 实施索引

编码执行以 [implementation-slices.md](./implementation-slices.md) 为准；TUI 和 agent loop 的详细切片以 [tui.md](./tui.md) 第 13 节为准。
