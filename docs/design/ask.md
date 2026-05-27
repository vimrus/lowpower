# Ask 与 LLM 接入设计

状态: Draft v3
日期: 2026-05-23

## 1. 目标

`ask` 是 Growthing 的非交互式自然语言分析入口。支持 API（OpenAI 兼容）和本地模型（llama-cpp-2 GGUF）两种后端，通过 `ChatClient` enum 统一调用。

## 2. SQL-first 流程

1. `classify_question()` — LLM 分类问题类型
2. `reduce_catalog_for_question()` — schema 裁剪（如 embedding 可用）
3. `generate_sql_draft()` — LLM 生成只读 SQL 草案
4. `SqlQueryInspector::inspect()` — Rust 程序解析 SQL、校验
5. `repair_sql_draft()`（如需要）— 结构化错误回传 LLM 修复
6. `verify_query_intent()` — 新开上下文复核 SQL 是否匹配用户意图
7. DuckDB 执行 → renderer 格式化输出

## 3. Schema 裁剪

当 embedding 可用时（见 llm.md 第 5 节），在步骤 2 自动启用:

- Embedding 编码用户问题
- SQLite 向量表 cosine top-K 检索相关表和字段
- Column-First + Table-First 双路径构建 ReducedCatalog
- FK 扩展保证 join 列完整

未启用时全量 catalog 传入 LLM。

## 2. 范围

第一版 `ask` 做:

- 读取当前项目的 catalog、confirmed relationships 和 `analysis run`。
- 生成只读 SQL 草案。
- 对 SQL 草案执行 parse、子集校验、schema 校验、relationship 校验和 DuckDB 语义兜底。
- 对校验错误执行有限次 repair。
- 对业务歧义返回澄清。
- 读取每条分析的 `plan_json`、`analysis_sql`、`analysis_results`、`analysis_warnings`。
- 把历史分析压缩成解释层上下文。
- 输出自然语言答复和结构化结论块。

第一版不做:

- 自然语言直接转任意 SQL 执行。
- 自动创建指标、维度或关系。
- 自动修改语义确认结果。
- 联网检索。
- 云端模型调用。
- 窗口函数、`UNION`、复杂嵌套子查询。

## 3. 用户体验

CLI 非交互形式:

```text
growthing ask --project demo "为什么 1 月份转化下降了？"
```

输出要求:

- 先显示模型状态和流式 token。
- 如果需要澄清，显示原因和澄清问题，不伪造结论。
- 如果 SQL 生成或修复失败，显示明确阻断原因。
- 如果执行成功，显示最终答复和结构化结论块。
- 如上下文不足，明确提示缺少哪些语义、关系或业务定义。

## 4. 架构

```text
CLI ask
  -> AskService
  -> CatalogContextBuilder
  -> SQLite repository
  -> PromptComposer
  -> LlmClient
  -> SqlParser
  -> SqlValidator
  -> IntentVerifier
  -> QueryExecutor
  -> ResultFormatter
```

职责划分:

- `CLI ask`: 解析参数、调用服务、打印结果。
- `AskService`: 组装 catalog 和上下文、调用 LLM、控制 SQL 生成/修复/复核循环、决定澄清/执行/失败。
- `CatalogContextBuilder`: 从 SQLite 读取项目 catalog、语义、关系和分析历史并压缩为上下文。
- `PromptComposer`: 生成 SQL 草案、SQL 修复和意图复核三类 prompt。
- `LlmClient`: 负责本地推理和流式事件。
- `SqlParser`: 把 SQL 字符串转成 AST。
- `SqlValidator`: 做 SQL 子集、schema、relationship 和 DuckDB 语义校验。
- `IntentVerifier`: 把 AST 摘要成步骤，并在新上下文中复核是否符合原意。
- `QueryExecutor`: 执行最终 SQL。
- `ResultFormatter`: 输出澄清、执行结果或失败信息。

详细设计见 [query-ast.md](./query-ast.md)。

## 5. 输入与上下文

默认上下文粒度:

- 当前项目 catalog。
- 当前项目已确认语义。
- 当前项目已确认关系。
- 当前项目最近的分析历史。
- 当前 project session 的临时上下文可作为补充，但不覆盖 project 语义资产；TUI 的实时上下文规则以 [tui.md](./tui.md) 为准。

上下文内容:

- 表名和字段名。
- DuckDB 类型。
- 已确认 join path。
- analysis id。
- analysis type。
- plan JSON。
- SQL。
- result summary。
- warnings。

上下文压缩规则:

- SQL 生成阶段只给最小 catalog 和关系信息。
- 结果解释阶段才引入必要历史分析摘要。
- 如果单次结果太大，只保留前 N 行和聚合摘要。

## 6. 输出结构

`ask` 输出结果分四类:

1. `Clarification`: 澄清问题和原因。
2. `SqlValidationFailure`: SQL 生成或修复失败，返回阻断原因。
3. `ExecutionSuccess`: 最终 SQL、自然语言答复和结构化结论块。
4. `HistoricalExplanation`: 当用户明显在追问已有分析结论时，基于历史结果做解释层回答。

结构化结论块建议字段:

```json
{
  "answer_type": "analysis_summary",
  "facts": [],
  "interpretations": [],
  "hypotheses": [],
  "next_steps": [],
  "warnings": []
}
```

规则:

- 事实必须能回溯到执行结果或已确认分析历史。
- 解释和假设必须区分。
- warnings 继续保留 many-to-many、阈值假设和数据不足提示。

## 7. LLM 接口

第一版需要三类能力:

- `generate_sql_draft`
- `repair_sql_draft`
- `verify_query_intent`

### 7.1 SQL 草案生成

输入只包含:

- 用户问题。
- 最小 catalog。
- 已确认关系。
- v1 SQL 子集规则。

输出:

- 单条 SQL 字符串。

### 7.2 SQL 修复

输入:

- 用户问题。
- 上一版 SQL。
- 结构化校验错误。
- 同一套 catalog 和只读规则。

输出:

- 单条修复后的 SQL 字符串。

### 7.3 意图复核

输入:

- 用户原问题。
- 标准化查询步骤。
- 最小 catalog 摘要。

输出:

```json
{"match":true,"reason":"","needs_clarification":false,"question":""}
```

规则:

- 必须新开上下文。
- 不带 SQL 生成和修复历史，避免模型被中间错误路径污染。

## 8. 错误处理

必须显式处理:

- 模型文件不存在。
- 模型加载失败。
- catalog 为空。
- confirmed relationships 缺失导致无法跨表。
- 业务定义缺失，例如“血压高”阈值未确认。
- 上下文过长。
- SQL 语法错误。
- SQL 超出允许子集。
- 表、字段或 join path 不存在。
- DuckDB 语义校验失败。
- 意图复核不通过。
- SQLite 读取失败。
- LLM 运行失败。

处理策略:

- 模型错误直接失败，不伪造答复。
- 上下文过长则自动裁剪最近记录。
- SQL 校验错误优先 repair，再决定澄清或失败。
- 意图复核失败时，不直接执行 SQL。

## 9. 与现有模块的关系

- `core`: 定义 `AskService`、SQL 校验器和意图复核 DTO。
- `sqlite`: 提供 catalog、语义、关系和 analysis history 读取。
- `llm`: 提供本地模型加载和流式生成。
- `duckdb`: 提供只读语义兜底和 SQL 执行。
- `cli`: 负责命令入口和输出格式。

## 10. 测试

必须覆盖:

- 空 catalog。
- 缺失 confirmed relationships。
- 澄清路径。
- SQL 语法修复路径。
- SQL schema 修复路径。
- SQL 子集阻断路径。
- 意图复核通过路径。
- 意图复核失败路径。
- 历史解释路径。
- 上下文压缩。
- LLM 流式事件顺序。
- CLI `ask` 主路径。

真实模型测试:

- 默认不跑。
- 通过环境变量或 `#[ignore]` 单独开启。

## 11. 实施顺序

推荐顺序:

1. 在 `core` 中增加 `AskService` 与相关 DTO。
2. 引入 SQL parser，并实现 SQL 子集校验器。
3. 在 `core` 中实现 schema、relationship 和 DuckDB 语义校验器。
4. 在 `llm` 中实现 SQL 草案、repair 和意图复核接口。
5. 在 `cli` 中接通 `ask` 主路径。
6. 补测试和错误提示。

## 12. 验收标准

- `growthing ask --project <key>` 可读当前项目 catalog、关系和分析历史并生成 SQL 草案。
- 不明确问题返回澄清。
- SQL 语法、schema、关系错误可在预算内修复。
- 超出 v1 SQL 子集的输出被明确阻断。
- 通过意图复核后才执行 SQL。
- 输出包含自然语言答复和结构化结论块。
- 本地模式下不依赖云端服务。
- 不执行用户自定义 SQL。
