# Growthing Web 版本功能改进方案

基于竞品分析（WrenAI、Vanna AI、SQLRooms、PyDough-CE、Lightdash 等）提炼的功能增强方案，与 Web 开发同步推进。

状态: P0 已实现 / P1-P3 待执行
日期: 2026-05-24

---

## 1. P0 — 立即执行（与 Web 基础架构同步）

### 1.1 SSE 事件结构细化

**来源**: Vanna AI v2.0

**现状**: `LlmStreamEvent` 只有 `TextChunk(String)` 和 `Status(String)` 两种事件，前端无法区分"SQL 生成完成"和"解释文本生成中"。

**改进**: 新增结构化 SSE event type：

```
event: status     data: "正在理解问题..."
event: status     data: "正在生成 SQL..."
event: sql        data: "SELECT ..."          ← 新增：SQL 生成完成时独立推送
event: text       data: "根据查询结果..."
event: chart      data: {"type":"line",...}   ← 新增：图表推荐
event: result     data: {AskResult JSON}      ← 新增：结构化最终结果
event: done       data: ""
event: error      data: {"code":"...","message":"..."}
```

**变更范围**:
- `crates/core/src/ports.rs`: `LlmStreamEvent` 增加 `SqlReady(String)` 和 `ResultReady(String)` 变体
- `crates/server/src/streaming/ask_stream.rs`: SSE event 映射逻辑
- 前端 `useAskStream.ts`: 多事件监听器

### 1.2 前端组件组合确定

**来源**: SQLRooms

**决策**: 吸收 SQLRooms 的组件选型，结合 Growthing 需求：

| 层 | 选型 | 来源参考 | 理由 |
|---|------|---------|------|
| UI 原语 | shadcn/ui + Tailwind CSS | SQLRooms | 轻量、可定制、无障碍 |
| 状态管理 | Zustand（客户端）+ TanStack Query（服务端） | SQLRooms | 职责分明，学习成本低 |
| 表格 | TanStack Table + `@tanstack/react-virtual` | 自研 | 万行级虚拟滚动 |
| SQL 查看器 | CodeMirror 6（只读模式） | - | 比 Monaco 轻 80%，只读场景足够 |
| 图表 | Recharts（基础图表）+ ECharts（漏斗/留存） | SQLRooms | Recharts React 原生，ECharts 图表类型更全 |
| Schema 校验 | Zod | SQLRooms | 编译时类型 + 运行时校验 |

---

## 2. P1 — 尽快执行（Web 核心功能完成后）

### 2.1 Q-SQL 历史知识库（RAG 增强）

**来源**: Vanna AI 的"越用越聪明"机制

**现状**: Growthing 已有 `AnalysisRun` 存储每次分析的 question、plan、SQL、result summary，但仅用于"分析历史列表"和"历史解释回退"场景。

**改进**: 将历史成功的 Q-SQL 对作为 RAG 数据源，增强新问题的 SQL 生成准确率：

```
用户提问 → embedding(question)
         → 并行检索:
           1. Schema embedding（已有）→ 相关表/字段
           2. Q-SQL embedding（新增）→ 相似历史问题 + 对应 SQL
         → 合并上下文 → LLM 生成 SQL
```

**具体实现**:

1. `AnalysisRun` 成功执行后，自动计算 question+SQL 的 embedding，存入 SQLite（复用现有 `schema_embeddings` 表结构，增加 `embedding_type: "qsql"`）
2. `schema_retrieval.rs` 增加 `retrieve_similar_qsql(question, top_k)` 函数
3. `AskService` 在构建 prompt 时注入："以下是类似问题的 SQL 供参考：{qsql_examples}"
4. 用户标记"有用"的分析结果优先作为参考案例

**变更范围**:
- `crates/core/src/domain.rs`: `SchemaEmbeddingType` 增加 `QSql` 变体
- `crates/core/src/schema_retrieval.rs`: 新增 `retrieve_similar_qsql()`
- `crates/core/src/application/ask.rs`: prompt 模板增加 qsql 参考区块

### 2.2 指标表达式 DSL + 可复用宏

**来源**: WrenAI MDL（Metric + Macro）

**现状**: `MetricDefinition` 有 `name`、`description`、`sql_expression` 等字段，但缺少：
- 正式的表达式 DSL（聚合方式、过滤条件、时间窗口）
- 可复用的过滤片段（如 `active_user = status != 'deleted' AND last_login > now() - 30d`）

**改进**:

```json
{
  "metric": {
    "name": "dau",
    "label": "日活用户",
    "expression": {
      "aggregation": "COUNT_DISTINCT",
      "column": "user_id",
      "filters": ["${active_user_filter}"],
      "time_column": "login_date"
    },
    "default_time_range": "last_30_days",
    "default_granularity": "day"
  }
}
```

新增 `Macro` 概念：

```json
{
  "macro": {
    "name": "active_user_filter",
    "label": "活跃用户过滤条件",
    "sql": "status != 'deleted' AND last_login > CURRENT_DATE - INTERVAL '30 days'",
    "depends_on": ["users.status", "users.last_login"]
  }
}
```

**变更范围**:
- `crates/core/src/domain.rs`: `MetricDefinition` 增加 `expression_json` 和 `macro_refs` 字段；新增 `MacroDefinition` 类型
- `crates/sqlite`: 新增 `macros` 表和 CRUD
- `crates/core/src/ports.rs`: `AppRepository` 增加 `save_macro`/`list_macros` 方法
- SQL 生成 prompt 中解析 macro 引用并展开

### 2.3 语义配置导出/导入（YAML）

**来源**: Lightdash（dbt YAML 管理）+ WrenAI（MDL 文件化）

**现状**: 所有语义配置（semantic role、relationship、metric、dimension）仅在 SQLite 中，不可版本控制、不可迁移。

**改进**: 支持 YAML 格式导出和导入：

```yaml
# project_semantic.yaml
project: my_project
version: 1

tables:
  - name: orders
    description: "订单表"
    columns:
      - name: buyer_id
        role: subject_id
        subject_type: user
        confirmed: true
      - name: paid_at
        role: time
        time_role: event_time
        confirmed: true
      - name: order_status
        role: behavior_condition_source
        confirmed: true

relationships:
  - name: orders_to_users
    left_table: orders
    left_column: buyer_id
    right_table: users
    right_column: id
    join_type: left
    cardinality: many_to_one
    confirmed: true

metrics:
  - name: total_orders
    label: "总订单数"
    aggregation: COUNT
    column: id
    table: orders

macros:
  - name: active_user
    label: "活跃用户"
    sql: "status != 'deleted' AND last_login > CURRENT_DATE - INTERVAL '30 days'"
```

**CLI 命令**:
```
growthing semantic export --project <key> --output project_semantic.yaml
growthing semantic import --project <key> --file project_semantic.yaml
```

**变更范围**:
- `crates/cli/src/commands/`: 新增 `semantic_export`、`semantic_import` 命令
- `crates/core/src/application/`: 新增 `SemanticExportService` / `SemanticImportService`
- 依赖 `serde_yaml`

---

## 3. P2 — 规划执行（Web 版本上线后）

### 3.1 前端 DuckDB-WASM 增强

**来源**: SQLRooms

**场景**:

| 场景 | 说明 | 优先级 |
|------|------|--------|
| CSV 预览 | 用户上传 CSV 前，浏览器本地解析前 1000 行预览 | 高 |
| 客户端排序/过滤 | 分析结果返回后，前端二次排序、过滤、搜索 | 中 |
| 离线分析 | PWA 缓存结果，离线浏览和导出 | 低 |

**实现**: 使用 `@duckdb/duckdb-wasm` NPM 包，仅在需要时动态加载（lazy import），不影响主 bundle 大小。

### 3.2 AI 图表推荐

**来源**: SQLRooms（AI 根据结果类型自动推荐图表）

**改进**: AskService 执行 SQL 后，增加一步轻量判断：

| SQL 结果特征 | 推荐图表 |
|-------------|---------|
| 时间列 + 数值列 + 无维度 | 折线图（趋势） |
| 1 个分类列 + 1 个数值列 | 柱状图/饼图 |
| 多列数值（比率） | 漏斗图 |
| 日期列 + 分组列 + 数值列 | 分组折线图 |
| 矩阵结构（行=cohort，列=周期） | 热力图（留存） |

由规则引擎（非 LLM）完成，避免额外 LLM 调用开销。

**变更范围**:
- `crates/core/src/application/ask.rs`: `chart_recommend()` 函数
- `AskResult::ExecutionSuccess` 增加 `chart_suggestion: Option<ChartSuggestion>`

### 3.3 Token 预算自适应 Schema 压缩

**来源**: WrenAI 自适应上下文压缩

**现状**: schema 裁剪只通过 embedding top-K 控制表/列数量，不考虑最终 prompt token 数。

**改进**: 增加 token 估算 + 自动降级策略：

```
Level 0: 完整 DDL（表名、列名、类型、注释、Top5 样例值）
Level 1: 简化 DDL（去掉样例值，缩短注释）  ← token 超限时降级
Level 2: 摘要（只保留列名和类型，无注释）   ← 进一步超限
Level 3: 关键字（仅表名 + 列名列表）        ← 极端情况
```

**实现**: 在 `build_reduced_schema()` 中增加 token 估算逻辑（简单按字符数/4 估算），超限时自动降级。模型上下文长度从 `ModelConfig` 读取。

---

## 4. P3 — 探索性（长期方向）

### 4.1 中间表示（DSL）替代 LLM 直接生成 SQL

**来源**: PyDough-CE（LLM → PyDough DSL → 确定性 SQL）

**思路**: 对于模板化分析（漏斗/留存/趋势/拆解），LLM 不直接生成 SQL，而是输出结构化参数：

```json
{
  "template": "funnel",
  "params": {
    "subject_column": "user_id",
    "time_column": "event_time",
    "steps": [
      {"condition": "event = 'register'", "label": "注册"},
      {"condition": "event = 'add_payment'", "label": "绑卡"},
      {"condition": "event = 'place_order'", "label": "下单"}
    ],
    "window_days": 7,
    "dimension": "channel"
  }
}
```

然后由确定性的 Rust 代码（非 LLM）编译为 DuckDB SQL。**这消除了模板分析中 LLM 生成 SQL 的风险**，只让 LLM 负责参数提取。

**优先级**: 低（当前模板分析和 LLM 生成 SQL 两阶段策略已可工作，先验证产品市场匹配再优化）

### 4.2 Vanna 式训练数据体系

**来源**: Vanna AI

完整的三类训练数据 + 用户反馈闭环：

```
DDL 知识库    +    业务文档知识库    +    Q-SQL 知识库
(已有)             (部分已有: UserHint)    (P1 新增)

              ↓ 用户反馈闭环
    用户纠错 → 录入正确 SQL → 重新入库 → 系统进化
```

**优先级**: 低（需要足够用户量才能验证效果，先通过 P1 的 Q-SQL RAG 验证向量检索增强的有效性）

---

## 5. 功能优先级总览

| 优先级 | 功能 | 来源 | 投入 | 收益 |
|--------|------|------|------|------|
| **P0** | SSE 事件结构细化 | Vanna v2.0 | 小 | 前端架构清晰 |
| **P0** | 前端组件选型确定 | SQLRooms | 中 | 开发效率 |
| **P1** | Q-SQL 历史 RAG | Vanna | 小 | SQL 准确率提升 |
| **P1** | 指标表达式 DSL + 宏 | WrenAI | 中 | 分析能力提升 |
| **P1** | 语义配置 YAML 导出/导入 | Lightdash | 小 | 可迁移性、版本化 |
| **P2** | 前端 DuckDB-WASM 预览 | SQLRooms | 中 | 大文件体验 |
| **P2** | AI 图表推荐（规则引擎） | SQLRooms | 小 | 分析体验 |
| **P2** | 自适应 Schema 压缩 | WrenAI | 小 | LLM 兼容性 |
| **P3** | DSL 中间表示 | PyDough-CE | 大 | 安全性 |
| **P3** | 完整训练数据体系 | Vanna | 中 | 长期准确率 |

---

## 6. 与竞品的关键差异保持

在吸收竞品优点的同时，以下 Growthing 独有的优势不应被削弱：

| 差异点 | 说明 | 保护措施 |
|--------|------|---------|
| **产品分析模板内建** | 漏斗/留存/趋势/拆解无人同时提供 | 模板引擎继续强化，不做通用 BI |
| **Rust 全栈单二进制** | 竞品多是 Python/Node/多语言混合 | 坚持 Rust 后端，不引入微服务 |
| **语义建模 + 分析模板深度集成** | SemanticRole 直接绑定到模板参数 | 指标 DSL 设计与语义角色联动 |
| **本地离线优先** | 离线能力是核心，不是附加功能 | DuckDB + 本地 LLM 为首要路径 |
