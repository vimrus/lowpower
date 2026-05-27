# CLI 设计

状态: Draft v1
日期: 2026-05-21

## 1. 目标

`crates/cli` 是薄命令层，负责解析参数、加载项目、调用 core service、展示进度和结果。业务规则不放在 CLI 中。

## 2. 全局参数

- `--project <project_key>`: 项目 key，用于导入、分析、问答和报告。
- 后续可加 `--output json|table`。
- 后续可加 `--language zh|en|bilingual`。

`growthing` 默认以当前目录作为应用工作区。除 `init` 外，所有命令都必须先校验当前目录存在合法 `app.db`。

## 3. 命令

项目:

- `growthing`
- `growthing init`: 初始化工作区，交互式选择 API 或本地模型后端
- `growthing create <project_key>`
- `growthing list`
- `growthing delete <project_key>`
- `growthing delete <project_key> --purge`

导入:

- `growthing import <file.csv> --project <project_key> [--table <name>]`
- 后续参数: `--delimiter`、`--header`、`--sample-size`、`--replace`。

默认表名由 LLM（API 或本地模型）根据 CSV 文件名推断并规范化为小写字母、数字和下划线。传入 `--table` 时跳过推断，只做格式校验。

画像:

- `growthing profile --project <project_key>`
- `growthing profile --project <project_key> --table <name>`

语义:

- `growthing semantic list --project <project_key> [--table <name>]`
- `growthing semantic confirm --project <project_key> --table <t> --column <c> --role <role>`
- `growthing semantic reject --project <project_key> --table <t> --column <c>`

关系:

- `growthing relation suggest`
- `growthing relation list --project <project_key>`
- `growthing relation confirm --project <project_key> --name <name> ...`

模板:

- `growthing template list`
- `growthing template enable <key>`
- `growthing template disable <key>`

分析:

- `growthing analyze trend ...`
- `growthing analyze breakdown ...`
- `growthing analyze funnel ...`
- `growthing analyze retention ...`

分析命令必须有 `--project <project_key>`。除非传入 `--table`，分析默认对整个项目 catalog 生效。

问答:

- `growthing ask --project <project_key> "<question>"`
- `ask` 是非交互式入口，语义上等价于提交一条一次性 `message` 并等待结果，不创建完整 TUI 会话界面。

TUI:

- `growthing tui --project <project_key>`
- `tui` 进入完整交互会话，必须创建 session。会话内用户每次提交都是 `message`，不使用 `ask` 事件语义。

SQL 查看:

- `growthing sql list --project <project_key>`
- `growthing sql show --project <project_key> <analysis-id>`

报告:

- `growthing report export --project <project_key> --output report.md`

## 4. 输出策略

- 长任务输出进度事件。
- 表格结果默认限制行数。
- 错误输出包含原因和下一步建议。
- AI 输出必须流式展示。
- SQL 不提供独立编辑入口；TUI 底部输入框允许使用正式 `/sql ...` 命令执行只读 SQL 预览。
- TUI 输出按 session message 和 tool/agent event 渲染，底部输入框固定在终端底部。

## 5. 项目加载

每条命令执行前:

```text
current dir
  -> open app.db
  -> validate Growthing application metadata
  -> resolve project_key when command needs project
  -> open data/<project_id>/project.duckdb if command needs analytics
```

`init` 是例外，它创建应用工作区。已初始化目录重复执行 `init` 必须失败。

## 6. 错误消息

错误要稳定，便于测试:

- 项目不存在。
- `app.db` 缺失。
- `app.db` 格式不兼容。
- 项目已软删除。
- 项目 DuckDB 文件映射缺失。
- 模型文件缺失。
- 表不存在。
- 字段不存在。
- 缺少语义确认。
- 未确认 join path。
- SQL 不安全。

## 7. 测试

必须覆盖:

- `init` 创建目录和 SQLite。
- 非工作区执行普通命令失败。
- 重复 `init` 失败。
- `create/delete/list` 项目生命周期。
- `import` 小 CSV 成功。
- `import` 缺 `--table` 时能推断合法表名。
- `profile` 输出字段画像。
- 缺项目 key 失败。
- 缺表失败。
- `ask` 在模型缺失时返回明确错误。
- `tui --project <key>` 能进入真实 TUI，创建 session，并在模型缺失时显示可恢复错误。
- TUI 中提交 message 会追加 `message.user` 事件。
- SQL 命令不能执行用户输入的写入 SQL；`/sql ...` 仅允许单条只读查询。
