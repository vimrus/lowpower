# 实施切片计划

状态: Draft v2
日期: 2026-05-21

本文档把设计拆成可直接执行的编码切片。顺序按应用工作区 -> 项目 -> 导入 -> 语义 -> 分析 -> SQL-first 查询计划 -> session/TUI -> 报告 -> ask。

## 1. Slice A: 应用工作区初始化

目标: `growthing init` 只负责初始化应用工作区，重复执行必须失败。

涉及文档:

- [workspace-project-session.md](./workspace-project-session.md)
- [sqlite.md](./sqlite.md)
- [cli.md](./cli.md)

任务:

- 创建 `app.db`。
- 写入 `app_metadata`。
- 校验 application_id 和 schema version。
- `growthing` 非工作区报错。
- `growthing init` 已初始化目录报错。

验收:

- 空目录可 init。
- 重复 init 报错。
- 普通命令在非工作区失败。

## 2. Slice B: 项目生命周期

目标: `growthing create/list/delete` 管理项目生命周期。

涉及文档:

- [workspace-project-session.md](./workspace-project-session.md)
- [sqlite.md](./sqlite.md)
- [core.md](./core.md)

任务:

- 增加 project key 和 project id。
- 增加 project 创建、软删除和 `--purge` 真删除。
- 增加 `project_data_files` 映射。
- CLI 接 `create/list/delete`。

验收:

- project key 唯一。
- delete 默认软删除。
- purge 删除数据文件。

## 3. Slice C: CSV 导入

目标: `growthing import <csv> --project <key>` 能导入项目级 DuckDB 表。

涉及文档:

- [workspace-project-session.md](./workspace-project-session.md)
- [duckdb.md](./duckdb.md)
- [sqlite.md](./sqlite.md)

任务:

- 导入目标 DuckDB 文件改为 `data/<project_id>/project.duckdb`。
- 默认表名由 LLM（API 或本地模型）根据 CSV 文件名推断。
- `--table` 时只校验格式。
- 写入 `data_sources`、`tables`、`columns`、文件映射。
- CLI 输出导入进度和结果。

验收:

- 小 CSV 导入成功。
- SQLite 能查到导入记录。
- 非法表名被拒绝。
- 缺文件返回明确错误。

## 4. Slice D: Schema Scan 和 Profile

目标: 导入后能生成表字段画像，并通过 CLI 查看。

涉及文档:

- [duckdb.md](./duckdb.md)
- [semantic-catalog.md](./semantic-catalog.md)
- [sqlite.md](./sqlite.md)

任务:

- DuckDB 查询 `information_schema.columns`。
- 实现 `profile_table` 的空值率、基数估计、Top values。
- SQLite 增加 `tables`、`columns`。
- `save_table_profile` 持久化画像。
- `profile --project <key> [--table <name>]` 输出画像。

验收:

- profile 包含字段名、类型、空值率、基数估计、Top values。
- 重启进程后仍能读取画像。
- 大字段默认限制 Top values 数量。

## 5. Slice E: 语义确认

目标: 用户能确认字段语义，分析前能读取确认结果。

涉及文档:

- [semantic-catalog.md](./semantic-catalog.md)
- [sqlite.md](./sqlite.md)
- [cli.md](./cli.md)

任务:

- 增加 `semantic_roles` 表。
- 增加 `SemanticService`。
- 实现语义建议。
- 实现 `semantic list`、`semantic confirm`。
- core 增加漏斗/留存前置校验。

验收:

- 用户确认的角色持久化。
- 缺主体 ID 阻断漏斗。
- 缺时间字段阻断留存。

## 6. Slice F: 表关系和 Join Path

目标: 跨表分析只能使用已确认关系。

涉及文档:

- [semantic-catalog.md](./semantic-catalog.md)
- [template-analysis.md](./template-analysis.md)

任务:

- 增加 `relationships` 表。
- 实现关系建议。
- 实现 `relation list`、`relation confirm`。
- 实现 join path resolver。
- many-to-many 输出 warning。

验收:

- 未确认关系阻断跨表分析。
- 已确认关系可被 SQL builder 使用。
- many-to-many 不阻断但记录 warning。

## 7. Slice G: 趋势和维度拆解

目标: 先交付两个低耦合模板，验证模板 SQL 框架。

涉及文档:

- [template-analysis.md](./template-analysis.md)
- [reporting.md](./reporting.md)

任务:

- 增加指标和维度基础模型。
- 实现 trend SQL builder。
- 实现 breakdown SQL builder。
- 保存 analysis run。
- CLI 接 `analyze trend` 和 `analyze breakdown`。

验收:

- 两个模板能在小 CSV 上执行。
- SQL 和结果保存到 SQLite。
- unsafe SQL 校验仍生效。

## 8. Slice H: 漏斗和留存

目标: 交付产品分析 MVP 的核心模板。

涉及文档:

- [template-analysis.md](./template-analysis.md)

任务:

- 实现 funnel SQL builder。
- 实现 retention SQL builder。
- 支持步骤条件和 cohort/return 条件。
- 支持可选维度。
- 支持 join path。

验收:

- 缺主体 ID 或时间字段阻断。
- 2 步以上漏斗能执行。
- N 日留存矩阵能输出。

## 9. Slice I: SQL-first 查询计划

目标: 自然语言问题先生成 SQL 草案，再经过程序校验、修复和意图复核后执行。

涉及文档:

- [query-ast.md](./query-ast.md)
- [ask.md](./ask.md)
- [duckdb.md](./duckdb.md)

任务:

- 引入 SQL parser。
- 实现 SQL 子集校验器。
- 实现 schema、聚合和 join path 校验。
- 接入 DuckDB 语义兜底。
- 实现 repair feedback builder。
- 实现标准化查询步骤和意图复核。

验收:

- 合法 SQL 草案可通过校验并执行。
- 非法表、字段和 join path 可触发 repair。
- 超出 v1 SQL 子集的草案被明确阻断。
- 意图复核失败时不会执行 SQL。

## 10. Slice J: Session、TUI 与 Agent Loop

目标: 每次进入 TUI 创建 session，进入真实交互界面，并用受约束 agent loop 驱动项目级数据分析。

涉及文档:

- [workspace-project-session.md](./workspace-project-session.md)
- [tui.md](./tui.md)
- [core.md](./core.md)
- [cli.md](./cli.md)

任务:

- 增加 `sessions`、`session_events`。
- 新增 `crates/tui`，实现 raw mode、历史区和底部固定输入框。
- session message 事件追加和回放。
- 增加 `AgentRunner` trait、fake agent、流式事件和中断。
- 在 core 中实现 agent loop 状态机、budget、guard 和上下文压缩。
- 接入项目上下文读取、profile、模板分析、历史读取和 Markdown 草稿工具。
- session 与 project 的边界清晰化。

验收:

- `tui --project <key>` 进入真实 TUI 并创建 session。
- 输入框固定在底部，历史区可滚动。
- TUI 内用户输入落为 `message.user`。
- assistant 流式输出可显示并落库回放。
- Ctrl+C 可真实中断 running turn，并落 `turn.interrupted`。
- agent loop 超预算、重复工具调用或高风险纠偏时能收口。
- session 不覆盖 project 语义资产。

## 11. Slice K: 报告导出

目标: 分析结果能导出 Markdown。

涉及文档:

- [reporting.md](./reporting.md)
- [cli.md](./cli.md)

任务:

- 增加 report tables。
- 保存 report fragment。
- 实现 Markdown renderer。
- 实现 `report export`。

验收:

- Markdown 包含问题、计划、SQL、指标口径、结果和 warning。
- report fragment 字段命名与实现一致: `analysis_plan`、`metric_scope`、`sql`、`results`、`conclusion`，并包含 `facts`、`interpretations`、`hypotheses`、`next_steps`、`warnings`、`sort_key`。
- snapshot test 稳定。

## 12. Slice L: LLM、TUI Agent 与 Ask

目标: 本地模型接入 TUI agent loop，`ask` 复用同一套 SQL-first 非交互 message 流程。

涉及文档:

- [llm.md](./llm.md)
- [tui.md](./tui.md)
- [ask.md](./ask.md)
- [core.md](./core.md)

任务:

- 实现 API（async-openai）和本地（llama-cpp-2）双后端 chat + embedding。
- 实现 SQL 草案、repair 和意图复核 prompt。
- 模型输出进入 SQL parser、validator 和纠偏器后才允许执行。
- 实现结果解释。
- `ask` 命令接入。

验收:

- fake LLM 默认测试通过。
- 真实模型测试通过环境变量手动开启。
- SQL parse 或校验失败不执行 SQL。
