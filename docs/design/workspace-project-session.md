# Workspace、Project 与 Session 设计

状态: Draft v1
日期: 2026-05-21

## 1. 目标

Growthing 的本地运行单元是应用工作区，不是单个项目目录。一个工作区用 `app.db` 保存应用状态和所有项目 metadata，用 `data/` 保存项目级 DuckDB 数据文件，用 session 记录 TUI 和未来 Web 的交互过程。`growthing` 本身是工作区校验和摘要入口，未来进入 web 服务模式也沿用同一工作区。

核心变化:

- `growthing init` 初始化应用工作区并选择模型后端（API 或本地）。
- `growthing create <project_key>` 创建具体项目。
- `growthing delete <project_key>` 默认软删除项目。
- `growthing delete <project_key> --purge` 真删除项目 metadata 和数据文件。
- `growthing` 只校验工作区并输出摘要。未来若进入 web 服务模式，也继续通过 `growthing` 主入口分发，不新增独立 `serve` 子命令。
- 每个项目有用户可读唯一 `project_key` 和内部 UUID `project_id`。
- 项目数据保存在 `data/<project_id>/` 下。
- 语义层、catalog、关系、指标、维度归属 project。
- TUI 和未来 Web 每次进入都创建 session，session 保存交互上下文和临时草稿。
- `tui` 必须显式指定 `--project`，不能省略。
- TUI 内用户输入统一记录为 `message`，不使用 `ask` 语义；`ask` 只是非交互式入口。

## 2. 应用工作区判定

执行 `growthing` 或任何非 `init` 命令时，当前目录必须是合法 Growthing 工作区。

合法条件:

1. 当前目录存在 `app.db`。
2. `app.db` 能被 SQLite 打开。
3. schema migration 表存在且版本兼容。
4. 应用 metadata 能对上 Growthing 格式。

建议使用两层校验:

- `PRAGMA application_id` 标识 Growthing 应用库。
- `app_metadata` 表保存 `schema_version`、`workspace_id`、`created_at`、`updated_at`。

空目录允许执行:

```text
growthing init
```

非空但没有合法 `app.db` 的目录不自动初始化，必须显式执行 `growthing init`。如果目录里已有不兼容 `app.db`，`init` 必须报错退出，避免覆盖用户数据。

## 3. 目录布局

```text
<workspace>/
  app.db
  data/
    <project_id>/
      project.duckdb
      imports/
      reports/
  models/
```

说明:

- `app.db` 是应用数据库，保存项目、catalog、语义、分析历史、session 和文件映射。
- `data/<project_id>/project.duckdb` 是项目分析库。
- `data/<project_id>/imports/` 保存导入源副本或导入记录需要的本地引用。
- `data/<project_id>/reports/` 保存项目导出的 Markdown 报告。
- `models/` 保存离线模型文件。

## 4. 项目模型

`project_key`:

- 用户输入和 CLI 引用使用的唯一 key。
- 格式建议为 `^[a-z][a-z0-9_\\-]{0,63}$`。
- 同一工作区内唯一。
- 软删除项目默认不释放 key，除非 `--purge`。

`project_id`:

- 内部 UUID。
- 用于 `data/<project_id>/` 隔离文件。
- 用于 SQLite 外键和 DuckDB 文件映射。

项目状态:

- `active`: 可导入、分析、进入 TUI。
- `deleted`: 软删除，只保留 metadata 和数据文件，不参与默认列表。

## 5. Project 与 DuckDB 文件映射

`app.db` 必须记录每个项目的数据文件，不能只依赖路径推断。

建议表:

```sql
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

`kind` 首版至少包含:

- `duckdb_main`

表级映射建议放在 `tables`:

```sql
ALTER TABLE tables ADD COLUMN data_file_id TEXT;
ALTER TABLE tables ADD COLUMN physical_table_name TEXT;
```

规则:

- 一个项目首版默认一个 DuckDB 文件。
- 后续可扩展为一个项目多个 DuckDB 文件，例如按导入批次、冷热数据或分片拆分。
- 分析执行前必须从 `app.db` 查询项目对应 DuckDB 文件。

## 6. CLI 命令

工作区:

```text
growthing
growthing init
```

项目:

```text
growthing create <project_key>
growthing list
growthing delete <project_key>
growthing delete <project_key> --purge
```

TUI:

```text
growthing tui --project <project_key>
```

数据导入:

```text
growthing import <file.csv> --project <project_key> [--table <table_name>]
```

分析:

```text
growthing analyze trend --project <project_key> [--table <table_name>] ...
growthing analyze breakdown --project <project_key> [--table <table_name>] ...
growthing analyze funnel --project <project_key> [--table <table_name>] ...
growthing analyze retention --project <project_key> [--table <table_name>] ...
growthing ask --project <project_key> "<question>"
```

默认作用域:

- 除非显式提供 `--table`，分析和语义操作默认面向整个项目。
- 如果项目内多表导致歧义，系统应要求澄清或使用已确认关系推导。

## 7. Import 表名推断

`growthing import xxx.csv --project demo` 默认不要求 `--table`。

流程:

1. 读取 CSV 文件名。
2. 调用 LLM（API 或本地模型）生成候选表名。
3. 表名必须满足 `^[a-z][a-z0-9_]*$`。
4. 如果 LLM 不可用或输出非法，使用 deterministic fallback: 文件名小写、非字母数字替换为下划线、连续下划线压缩、去掉首尾下划线。
5. 如果 fallback 后仍非法，报错要求用户传 `--table`。
6. 如果 `--table` 已提供，只校验格式，不调用 LLM 推断。

表名冲突策略:

- 默认拒绝覆盖。
- 后续可加 `--replace` 或 `--append`。

## 8. Session 模型

每次进入 TUI 都创建 session。未来 Web 页面也必须使用同一 session 模型。session 是交互事件流，不是 project 资产表。

Session 保存:

- 进入方式: `tui` 或 `web`。
- `tui` 必须显式指定 project。
- 用户 message、assistant message、系统输出、LLM 流式事件摘要。
- agent plan、纠偏摘要、工具调用状态、turn 中断和上下文压缩摘要。
- 临时分析计划、澄清问题、未发布草稿。

Session 不保存:

- 已确认字段语义。
- 已确认表关系。
- 指标和维度正式定义。
- 项目级 catalog。

这些长期资产仍归属 project。

建议表:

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

首版事件类型见 [tui.md](./tui.md)。其中 `message.user`、`message.assistant.*`、`message.system` 是 Web 复用的基础事件；工具和 agent 事件用于调试、回放和结论追溯。

分析历史可选记录 `session_id`，用于追溯某次分析来自哪个 TUI/Web 会话。

## 9. 错误处理

工作区错误:

- 当前目录不是 Growthing 工作区。
- `app.db` 不存在。
- `app.db` 不是合法 Growthing 应用数据库。
- schema version 不兼容。
- 当前目录已初始化，不能重复 `init`。

项目错误:

- project key 不合法。
- project key 已存在。
- project 不存在或已删除。
- 软删除项目不能导入或分析。
- `--purge` 删除文件失败时必须返回明确路径和原因。

导入错误:

- CSV 文件不存在。
- LLM 表名推断失败且 fallback 失败。
- 表名非法。
- 表名冲突。
- DuckDB 文件映射缺失。
- DuckDB 导入失败。

Session 错误:

- session 创建失败。
- 指定 project 不存在。
- session 状态异常，例如已结束 session 继续写入事件。

## 10. 测试

必须覆盖:

- 空目录执行 `growthing init` 成功。
- 已初始化目录再次 `growthing init` 失败。
- 非工作区执行 `growthing` 失败。
- 合法工作区执行 `growthing` 输出摘要。
- `create` 生成 project key、project id、data 目录和 DuckDB 文件映射。
- 重复 `create` 同 key 失败。
- `delete` 默认软删除，不删除 data 文件。
- `delete --purge` 删除 data 文件。
- `import csv --project key` 自动推断表名并写入 catalog。
- `import csv --project key --table name` 跳过 LLM 推断。
- 未传 `--table` 的分析按项目 catalog 执行。
- 多表歧义时要求澄清或报明确错误。
- `tui --project <project_key>` 创建 session，并进入真实 TUI。
- session message event 可追加并按 index 回放。
- TUI 中 `message.user`、assistant 流式输出和中断事件能回放。

## 11. 实施顺序

1. Workspace 初始化和检测: `app.db`、`app_metadata`、`growthing`、`growthing init`。
2. Project 管理: `create/list/delete --purge`、`projects`、`project_data_files`。
3. DuckDB 路径重构: `data/<project_id>/project.duckdb`。
4. Import 重构: `--project`、表名 LLM 推断、catalog 写入项目。
5. CLI 分析作用域重构: `--project` 必选、`--table` 可选。
6. Session/TUI 基础: `sessions`、`session_events`、真实 TUI、固定底部输入框。
7. TUI agent loop: message 事件、流式输出、中断、纠偏、预算和上下文压缩。
8. 语义和分析服务按 project/session 边界清理接口。
