# TUI `/sql` 命令设计

状态: Draft v1
日期: 2026-05-22

## 1. 目标

在现有 `growthing tui --project <project_key>` 界面中增加正式可见的 `/sql` 命令，用于对当前 session 绑定项目的 DuckDB 数据执行只读 SQL 预览，并以接近 DuckDB CLI `duckbox` 的样式在历史区展示结果。

核心要求:

- 不新增独立 SQL editor，复用现有 TUI 底部输入框。
- `/sql ...` 不进入 LLM / agent loop。
- 只能查询当前项目 `data/<project_id>/project.duckdb`。
- 不能查询工作区 `app.db`。
- 只允许单条只读 SQL。
- 结果只做预览，最多显示 20 行。
- 历史区保留用户原始 `/sql ...` 命令和对应结果。

非目标:

- 不提供通用数据库 shell。
- 不支持分页命令。
- 不支持写操作、跨项目访问或外部路径访问。
- 不调用 DuckDB CLI 子进程直接捕获 stdout。

## 2. 用户体验

支持命令:

```text
/sql SELECT 1
/sql WITH t AS (...) SELECT * FROM t
/sql EXPLAIN SELECT * FROM events
```

不支持:

```text
/sql
/sql SELECT 1; SELECT 2
/sql INSERT INTO ...
/sql ATTACH ...
```

历史区展示:

```text
user
  /sql SELECT user_id, count(*) AS cnt FROM events GROUP BY 1 ORDER BY 2 DESC

sql
  ┌─────────┬───────┐
  │ user_id │ cnt   │
  │ varchar │ int64 │
  ├─────────┼───────┤
  │ u_001   │ 128   │
  │ u_002   │ 117   │
  └─────────┴───────┘
  showing 20 rows (38 ms)
```

失败时:

```text
user
  /sql SELECT * FROM missing_table

sql
  Catalog Error: Table with name missing_table does not exist
```

展示原则:

- 结果样式借鉴 DuckDB CLI 默认 `duckbox`。
- 使用 Unicode 边框。
- 表头下方显示类型行。
- 底部显示行数和耗时。
- 单元格长文本截断。
- 最多显示 20 行预览。

参考:

- https://duckdb.org/docs/current/clients/cli/overview.html
- https://duckdb.org/docs/lts/clients/cli/output_formats.html

## 3. 架构与组件

分层:

- `crates/tui`: 识别 `/sql` 命令、驱动执行、更新历史区。
- `crates/duckdb`: 校验只读 SQL、执行查询、返回结构化结果。
- `crates/core`: 放通用 SQL 结果模型。

建议新增单元:

```text
crates/tui/src/sql_command.rs
crates/tui/src/sql_render.rs
```

职责:

- `sql_command.rs`: 将输入解析为 `SlashCommand::Sql { sql }`。
- `sql_render.rs`: 将结构化结果渲染成 duckbox 风格文本。
- `app.rs`: 在用户提交后分流 `/sql` 和普通 message。
- `history.rs`: 新增 `HistoryCellKind::Sql`。

`crates/duckdb` 建议新增接口:

```rust
fn preview_sql(&self, sql: &str, limit: usize) -> CoreResult<SqlPreview>
```

建议结果模型:

```rust
pub struct SqlPreview {
    pub columns: Vec<SqlColumn>,
    pub rows: Vec<Vec<String>>,
    pub displayed_rows: usize,
    pub total_rows: Option<usize>,
    pub truncated: bool,
    pub elapsed_ms: u128,
}

pub struct SqlColumn {
    pub name: String,
    pub duckdb_type: String,
}
```

## 4. 数据流与事件模型

执行流:

```text
用户输入 /sql ...
-> 记录 message.user
-> 识别为 SlashCommand::Sql
-> 调用项目级 DuckDB preview_sql(sql, 20)
-> 成功: 渲染 duckbox 文本并追加 sql.result
-> 失败: 追加 sql.error
```

`/sql` 不经过:

- `AgentTurnRequest`
- LLM classify / plan / critique
- tool 事件流
- assistant delta 流

建议 session event:

- `message.user`
- `sql.result`
- `sql.error`

成功事件示例:

```json
{
  "sql": "SELECT 1 AS x",
  "limit": 20,
  "columns": [
    { "name": "x", "type": "INTEGER" }
  ],
  "rows": [
    ["1"]
  ],
  "displayed_rows": 1,
  "total_rows": 1,
  "truncated": false,
  "elapsed_ms": 3,
  "rendered": "┌───────┐\n│ x     │\n│ int32 │\n├───────┤\n│ 1     │\n└───────┘\n1 row (3 ms)"
}
```

失败事件示例:

```json
{
  "sql": "SELECT * FROM missing_table",
  "limit": 20,
  "error_kind": "catalog",
  "message": "Catalog Error: Table with name missing_table does not exist"
}
```

规则:

- 保留用户原始 `/sql ...` 作为 `message.user`。
- `sql.result` / `sql.error` 不是 `message.assistant`。
- session event 只保存预览结果，不保存完整未截断结果。
- 同时保存结构化结果和已渲染文本，便于回放和后续 Web 复用。

## 5. 安全约束

允许:

- `SELECT`
- `WITH ... SELECT`
- `EXPLAIN SELECT`
- `EXPLAIN WITH ... SELECT`

禁止:

- 多语句
- `INSERT`
- `UPDATE`
- `DELETE`
- `CREATE`
- `DROP`
- `ALTER`
- `COPY`
- `ATTACH`
- `DETACH`
- `INSTALL`
- `LOAD`
- 跨项目访问
- 工作区 `app.db` 访问

校验必须在 `crates/duckdb` 执行前完成，不能只放在 TUI。

普通查询执行建议自动包裹:

```sql
SELECT * FROM (
  <user_sql>
) AS _growthing_sql_preview
LIMIT 21
```

规则:

- 最多显示前 20 行。
- 若取到第 21 行，则标记 `truncated = true`。
- `EXPLAIN` 查询不再额外包裹 `LIMIT`。

错误分层:

- 输入错误
- 安全校验错误
- 查询执行错误
- 系统错误

错误文案策略:

- 产品边界错误使用稳定文案，例如只读限制、多语句限制、空命令。
- 用户 SQL 执行错误尽量保留 DuckDB 原始错误。

建议默认禁止明显访问内部 schema，例如 `growthing_meta.`。

## 6. 测试与验收

命令解析测试:

- `/sql SELECT 1` 识别成功。
- `/sql` 被拒绝。
- 普通文本不误判。
- `/sqlx` 不误判。

SQL 校验测试:

- `SELECT` / `WITH` / `EXPLAIN SELECT` 通过。
- 多语句、写操作、`ATTACH`、`COPY` 被拒绝。

结果预览测试:

- 简单查询返回列名、类型和行值。
- 超过 20 行时只返回前 20 行。
- 第 21 行触发 `truncated = true`。
- 不存在表时返回执行错误。

formatter 测试:

- 单列表、多列表宽度对齐。
- 长文本截断。
- 空结果集渲染合法。
- summary 正确显示 `1 row` / `N rows` / `showing 20 rows`。

TUI 集成测试:

- 普通文本仍然走 agent。
- `/sql` 不触发 agent runner。
- `/sql` 成功写入 `sql.result`。
- `/sql` 失败写入 `sql.error`。

完成定义:

- TUI 支持 `/sql ...`
- 查询严格绑定当前项目 DuckDB
- 只允许单条只读 SQL
- 结果以 DuckDB CLI 风格文本显示
- 最多显示 20 行
- SQL 命令和结果都写入 session events
- 现有 agent/TUI 行为不回归
