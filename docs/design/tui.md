# TUI 与 Agent Loop 设计

状态: Draft v2
日期: 2026-05-22

## 1. 目标

`growthing tui --project <project_key>` 是 Growthing 的主要交互入口。它进入一个项目级的数据分析会话: 上方展示 session 会话历史，下方固定输入框，用户每次提交都是一条 `message`。系统通过 API 或本地模型配合确定性工具和可验证状态机完成分类、规划、纠偏、工具执行、结果解释和报告沉淀。

首版按完整 agent loop 规划，但实现必须拆成可测试单元，避免 TUI、模型推理、DuckDB 查询和持久化强耦合。

核心要求:

- TUI 样式参考 Codex/Claude Code: 历史区在上，输入框固定在底部。
- 每次进入 TUI 创建新的 `session`。
- TUI 必须显式指定 `--project`。
- TUI 内所有用户输入都是 `message`，不使用 `ask` 语义。
- 输出必须支持流式展示，但不能直接展示原始模型 token。
- agent loop 必须有方向约束、预算、中断、纠偏和防死循环机制。
- 用户不能通过自然语言触发任意 SQL 执行，但允许通过正式 `/sql ...` 命令执行单条只读 SQL 预览。
- 所有可执行动作必须通过确定性工具和安全校验。

## 2. 参考与取舍

Codex TUI 的可借鉴点:

- `App` 负责事件循环和全局状态。
- `ChatWidget` 负责会话历史、活动回合和渲染组合。
- `BottomPane` 负责底部输入、快捷键提示和临时弹层。
- 协议事件和渲染历史分离，避免模型流式事件直接驱动 UI 结构。
- 每个 turn 有生命周期、可中断状态和预算状态。

Growthing 不照搬的部分:

- 不引入云端模型、远程 app server、MCP、联网搜索和代码执行审批模型。
- 不做复杂多 agent UI。
- 不允许 shell 工具、文件编辑工具或网络工具进入分析 agent loop。
- 不把用户输入解释为 SQL 命令。

首版推荐 Rust UI 依赖:

- `ratatui`: 布局、组件渲染、滚动历史区。
- `crossterm`: raw mode、键盘事件、终端恢复。
- `tui-textarea` 或 `ratatui-textarea`: 多行输入框。

## 3. 用户体验

启动:

```text
growthing tui --project demo
```

启动流程:

1. 校验当前目录是合法 Growthing workspace。
2. 通过 `project_key` 加载 active project。
3. 创建 `session(mode=tui, project_id=...)`。
4. 加载项目 catalog、语义、关系、模板和最近分析历史摘要。
5. 进入 TUI 主界面。

界面结构:

```text
┌ Growthing · demo · session <short-id> ─────────────────────────────┐
│ user                                                              │
│   这个月新用户留存为什么下降？                                     │
│                                                                   │
│ assistant                                                         │
│   正在读取项目 catalog...                                          │
│   需要确认: 当前项目有 users/events/orders 三张表...               │
│                                                                   │
│ tool                                                              │
│   profile events: 估算 128,000,000 行                              │
│                                                                   │
├───────────────────────────────────────────────────────────────────┤
│ > 输入 message，Enter 发送，Shift+Enter 换行，Ctrl+C 中断/退出       │
└───────────────────────────────────────────────────────────────────┘
```

键盘规则:

- `Enter`: 发送当前 message。
- `Shift+Enter`: 插入换行。
- `Ctrl+C`: turn 运行中时中断；空闲时退出并结束 session。
- `Esc`: 关闭当前弹层或取消输入辅助状态。
- `PageUp/PageDown`: 滚动历史。
- `Ctrl+L`: 重新绘制屏幕。

## 4. Crate 与模块布局

建议新增独立 crate:

```text
crates/tui/
  src/lib.rs
  src/app.rs
  src/event.rs
  src/render.rs
  src/history.rs
  src/input.rs
  src/terminal.rs
  src/agent_bridge.rs
```

依赖方向:

```text
cli
  -> tui
  -> core
  -> sqlite / duckdb / llm adapters

tui -> core domain/application/ports
tui 不直接依赖 SQLite schema 细节
tui 不直接拼 SQL
```

职责:

- `terminal`: 进入 raw mode、alternate screen、panic/drop 恢复终端。
- `app`: TUI 状态机、事件循环、turn 生命周期。
- `event`: UI 事件、agent 事件、repository 事件的统一枚举。
- `render`: 历史区、活动输出、底部输入框和状态栏。
- `history`: 将 session events 转换为可渲染 message cell。
- `input`: 多行输入、提交、快捷键、滚动。
- `agent_bridge`: 将用户 message 转为 `AgentTurnRequest`，接收流式 `AgentEvent`。

## 5. Session Message 模型

`sessions` 表继续表示一次 TUI/Web 进入。`session_events` 存 append-only 事件流。

事件类型建议稳定为:

- `session.started`: session 创建。
- `message.user`: 用户提交的 message。
- `message.assistant.started`: assistant turn 开始。
- `message.assistant.delta`: assistant 渲染后的流式文本片段。
- `message.assistant.completed`: assistant 完整回答。
- `message.system`: 系统提示、错误、状态摘要。
- `tool.started`: 工具开始执行。
- `tool.completed`: 工具完成和摘要。
- `tool.failed`: 工具失败。
- `agent.plan`: agent 当前计划。
- `agent.correction`: 纠偏器输出。
- `agent.compacted`: 历史压缩结果。
- `turn.interrupted`: 用户中断。
- `session.ended`: session 结束。

payload 必须是 JSON。文本内容字段统一使用 `content`，便于 Web 复用。

示例:

```json
{
  "role": "user",
  "content": "分析这个月新用户留存为什么下降",
  "language": "zh"
}
```

规则:

- TUI 内不写 `ask_requested`、`ask_answered` 等事件。
- session event 是回放来源，不是 project 资产。
- 已确认语义、关系、指标、维度、行业模板仍写 project 级表。
- 分析执行产生的 `analysis_run` 可记录 `session_id`，用于追溯。
- `message.assistant.delta` 只能来自已校验通过后的 renderer，不得直接透传原始 LLM token。
- running turn 的 `Ctrl+C` 必须由 runner 真实感知并中断，不允许仅由 UI 伪造中断事件。

## 6. UI 状态机

TUI 主状态:

- `Booting`: 校验 workspace/project，创建 session。
- `Idle`: 等待用户输入。
- `RunningTurn`: agent 正在处理一个 message。
- `WaitingUser`: agent 需要用户澄清或确认。
- `Interrupted`: turn 被中断，等待落库和 UI 收口。
- `Exiting`: 结束 session 并恢复终端。

每个 turn 状态:

- `Queued`: 用户 message 已提交，等待 agent。
- `Planning`: 模型或确定性 planner 正在生成计划。
- `Correcting`: 语义纠偏状态机运行。
- `ToolRunning`: 正在读取 catalog、profile、执行模板分析或导出草稿。
- `Summarizing`: 正在解释结果。
- `Completed`: 已完成。
- `Failed`: 失败并写入错误事件。
- `Interrupted`: 被用户中断。

UI 事件和 agent 事件必须通过队列串行归并到 `AppState`，避免并发直接修改历史区。

## 7. Agent Loop

首版 agent loop 是项目级数据分析 agent，不是通用执行 agent。

输入:

- 当前 `session_id`。
- 当前 `project_id`。
- 用户 message。
- 最近 session messages 的压缩摘要。
- project catalog、语义角色、关系、指标、维度、模板配置。
- 最近 analysis history 摘要。

输出:

- 阶段事件和安全流式 assistant message。
- 计划、工具调用、SQL 摘要、结果摘要和 warning。
- 澄清问题或等待用户输入状态。
- 可落库的 analysis run/report fragment。

循环步骤:

1. `Observe`: 加载 project context 和 session tail。
2. `Classify`: 判断 message 类型: 分析请求、澄清回复、报告请求、项目状态问题、无法处理问题。
3. `Plan`: 生成结构化 `AgentPlan`，包含目标、所需数据、候选工具和风险。
4. `Critique`: 检查计划是否偏离用户问题、是否引用不存在字段、是否缺少语义或关系。
5. `Correct`: 低风险问题内部修正，高风险问题进入 `WaitingUser`。
6. `Act`: 执行一个确定性工具。
7. `ObserveResult`: 收集工具输出、SQL、结果摘要和 warning。
8. `Decide`: 判断是否完成、继续执行、需要澄清或失败。
9. `Respond`: 程序生成结构化回答草稿，通过模型生成回答候选。
10. `Render`: 将 `AnswerJson` 转换为用户可见文案，并以受控流式方式输出。
11. `Persist`: 保存 session events、analysis run、report fragment。

## 8. 安全流式

TUI 保留流式响应，但分为两层:

1. `阶段事件流`

- `classifying`
- `planning`
- `executing analysis`
- `summarizing`
- `rendering answer`

2. `安全正文流`

- 只有在 `AnswerJson` 完整通过 schema 和 grounding 校验后，renderer 才开始输出 `message.assistant.delta`
- 首版推荐按句子或短段落流出，而不是边收 token 边显示

用户感知仍然是流式，但不会看到模型未校验的自由文本。

## 9. 模型防偏和防死循环

本地模型默认只作为辅助解析器和短文本生成器使用，agent loop 必须由确定性状态机约束，不能把控制权交给模型。

硬约束:

- 每个 turn 最大 step 数: 默认 8。
- 每个 turn 最大工具调用数: 默认 4。
- 每个 turn 最大 SQL 执行次数: 默认 2。
- SQL 修复最多 1 次。
- 同一工具同一参数不能连续重复执行。
- 连续两次 `Critique` 判定高风险时必须询问用户。
- 连续两次模型 JSON 解析失败时终止 turn。
- 上下文超过预算时必须先压缩，不允许继续堆 prompt。

纠偏器:

- `IntentGuard`: 检查计划是否回答用户原问题。
- `SchemaGuard`: 检查表、字段、指标、维度是否存在。
- `SemanticGuard`: 检查漏斗/留存所需主体、时间、行为语义。
- `JoinGuard`: 检查跨表路径是否使用已确认关系。
- `SqlGuard`: 检查只读、limit、危险函数和 schema 引用。
- `LoopGuard`: 检查重复工具调用、重复计划和 step budget。
- `EvidenceGuard`: 检查最终回答中的事实是否来自结果或历史。

风险策略:

- `low`: 内部修正并记录 `agent.correction`。
- `medium`: 可继续执行，但最终回答必须显示假设和 warning。
- `high`: 进入 `WaitingUser`，不执行工具。

## 10. 工具边界

agent 首版允许的工具:

- `load_project_context`: 读取 catalog、语义、关系、模板。
- `profile_table`: 对一个表读取或刷新画像。
- `run_template_analysis`: 执行趋势、拆解、漏斗、留存模板。
- `list_analysis_history`: 读取最近分析历史。
- `export_markdown_draft`: 生成 Markdown 草稿或片段。

禁止工具:

- 任意写入 SQL 执行工具。
- shell 命令工具。
- 文件编辑工具。
- 网络搜索工具。
- 自动确认语义、关系、指标或维度的工具。

工具调用规则:

- 工具参数必须来自结构化计划。
- 工具执行前必须经过 guard 校验。
- 工具输出必须落为 `tool.completed` 或 `tool.failed`。
- many-to-many join 只产生 warning，不阻断。

## 10. 上下文压缩

session 上下文分三层:

- `tail`: 最近 N 条 message 原文。
- `summary`: 较早 session 的压缩摘要。
- `project_context`: 当前项目 catalog 和已确认资产摘要。

压缩触发:

- message 数超过阈值。
- prompt 估算超过 context budget。
- 单条工具结果过大。

压缩规则:

- 保留用户目标、澄清结论、已执行 analysis id、关键事实、warning 和未解决问题。
- 丢弃冗余 token、重复状态日志和完整大结果表。
- 压缩结果写入 `agent.compacted`。
- 压缩不能覆盖 project 资产。

## 11. 错误处理

终端错误:

- raw mode 初始化失败: 不创建交互 UI，返回 CLI 错误。
- panic 或异常退出: Drop 必须恢复终端模式。
- resize: 重新计算历史区和底部输入框高度。

workspace/project 错误:

- 非 workspace: 启动前失败。
- project 不存在或已删除: 启动前失败。
- session 创建失败: 启动前失败。

agent 错误:

- 模型文件缺失: 在 TUI 中写 `message.system`，turn failed。
- 模型加载失败: 写入错误并允许用户继续输入。
- JSON 解析失败: 最多重试一次；仍失败则终止 turn。
- schema guard 失败: 输出缺失字段或关系，不执行分析。
- SQL guard 失败: 不执行 SQL，输出原因。
- 工具失败: 保存 `tool.failed`，agent 可决定修复一次或失败。

## 12. 测试

默认测试不加载真实模型，不进入真实终端 raw mode。

core 测试:

- agent loop step budget。
- 重复工具调用被阻断。
- 高风险纠偏进入 `WaitingUser`。
- schema guard 阻断不存在字段。
- evidence guard 阻断无来源事实。
- context compaction 保留关键 facts。

tui 测试:

- 输入提交生成 `message.user`。
- 流式 delta 合并为 assistant message。
- 底部输入框高度固定在底部。
- PageUp/PageDown 滚动历史。
- Ctrl+C 在 running turn 中触发真实 interrupt，并落 `turn.interrupted`。
- Ctrl+C 在 idle 中结束 session。
- resize 后输入框仍在底部。

repository 测试:

- session event append-only 顺序。
- session replay 还原 message history。
- interrupted/failed/completed turn 均可回放。

集成测试:

- `growthing tui --project <key>` 能创建 session。
- fake agent 可流式输出并落库。
- 模型缺失时 TUI 不崩溃并显示错误。
- agent 执行模板分析后生成 analysis run 和 report fragment。

真实模型测试:

- 默认忽略。
- 通过 `GROWTHING_MODEL_PATH` 显式开启。

## 13. 实施计划

### Slice T1: TUI Crate 和终端骨架

交付:

- 新增 `crates/tui`。
- `growthing tui --project <key>` 进入真实 TUI。
- raw mode、alternate screen、panic/drop 恢复。
- 历史区和底部输入框完成最小渲染。

验收:

- 输入框固定在底部。
- 空 session 可退出并恢复终端。
- `cargo test --workspace` 通过。

### Slice T2: Session Message 持久化和回放

交付:

- `message.user`、`message.assistant.*`、`message.system` 事件。
- TUI 启动写 `session.started`，退出写 `session.ended`。
- session event 回放为历史区。

验收:

- 用户输入落库。
- 重启后可按 session events 还原历史。
- TUI 内不出现 ask 语义事件。

### Slice T3: Fake Agent 流式回合

交付:

- `AgentTurnRequest`、`AgentEvent`、`AgentRunner` trait。
- fake agent 产生 status、delta、completed。
- UI 支持 running/idle/interrupted。

验收:

- 流式 delta 实时显示。
- Ctrl+C 可中断 fake turn。
- interrupted turn 落库可回放。

### Slice T4: Agent Loop Core

交付:

- `Observe -> Classify -> Plan -> Critique -> Correct -> Act -> Respond` 状态机。
- step/tool/sql budget。
- guard 框架。
- context compaction。

验收:

- 单测覆盖预算、重复调用、风险升级和压缩。
- 不依赖真实模型即可测试。

### Slice T5: 数据分析工具接入

交付:

- `load_project_context`。
- `profile_table`。
- `run_template_analysis`。
- `list_analysis_history`。
- `export_markdown_draft`。

验收:

- 工具只能通过结构化参数调用。
- SQL 仍走只读和 schema 校验。
- many-to-many warning 能进入 assistant 输出和报告片段。

### Slice T6: 本地模型 Agent 接入

交付:

- 本地模型负责 SQL 草案生成、SQL 修复和意图复核。
- 纠偏器负责验收 SQL 和复核结果。
- 流式输出进入 TUI。
- 模型错误在 TUI 内显示并落库。

验收:

- 模型缺失错误可恢复。
- SQL parse 或校验失败不会执行查询。
- 上下文过长先压缩再推理。

### Slice T7: 端到端验收

交付:

- 从导入后的项目进入 TUI。
- 用户发送分析 message。
- agent 完成规划、模板执行、流式解释、分析历史保存。
- 报告片段可导出 Markdown。

验收:

- 所有结论可追溯到 SQL、结果或 warning。
- 不允许用户手写 SQL。
- 本地模式下不联网。
- TUI session 与未来 Web session 语义一致。
