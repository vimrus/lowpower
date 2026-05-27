# Growthing 产品需求与技术规格草案

状态: Draft v6 for discussion
日期: 2026-05-21

已确认决策:

- 首版产品形态: CLI-first，本地命令行工具。
- 界面范围: 初期不做 Web 页面，后续如需要再在 Rust core 之上增加界面。
- 语言范围: 支持中文和英文交互。
- 输入数据形态: 用户数据未知，不预设表结构。
- 示例数据策略: 不内置示例数据，优先做好通用导入能力。
- 目标数据规模: 单项目支持过亿行数据。
- 多表能力: 首版支持多表 join，但必须基于用户确认的表关系。
- Many-to-many join 策略: 不需要二次强确认，只提示指标膨胀风险并继续执行。
- 首版核心分析模板: 漏斗、留存、趋势、维度拆解全部进入 MVP。
- 运行模式: 支持 API（OpenAI 兼容）和本地模型两种后端；本地模式完全离线，不允许联网检索或数据上传。
- Chat 后端: API 通过 `async-openai` 对接；本地通过 `llama-cpp-2` 对接 GGUF 模型。通过 `ChatClient` 统一调用。
- Embedding 后端: API 通过 `/v1/embeddings`；本地通过 `llama-cpp-2` embedding API。通过 `SchemaRetriever` trait 统一调用。
- 推荐本地模型: Qwen3-4B-Instruct-2507 / Gemma 4 E4B GGUF `Q4_K_M`。
- 应用数据库: SQLite 作为应用自身数据库，保存配置、metadata、行业模板和分析历史；DuckDB 作为分析执行库。
- 行业模板: 需要支持，且模板可配置并存储在 SQLite。
- AI 输出: 首版要求流式输出。
- SQL 交互: 首版不允许用户手动编辑或输入任意 SQL，只能查看系统生成 SQL。
- 报告导出: 首版只导出 Markdown。
- 工程路线: 先做可测试 Rust core，再接 CLI 命令层。

## 1. 产品定位

Growthing 是一个本地 AI 驱动的数据产品，面向产品数据运营场景，帮助用户在本地数据上完成指标分析、归因探索和结论发现。

核心定位:

- 本地优先: 数据、分析过程默认在用户本机完成；模型推理支持本地和 API 两种方式。
- 灵活部署: 本地模式完全离线，不依赖联网能力；API 模式可对接兼容 OpenAI 协议的服务。
- 产品分析优先: 不是通用 BI 起步，而是优先服务产品运营的转化、留存、活跃、分群、异常和增长问题。
- Schema-agnostic: 首版不能假设用户一定有标准事件表、用户表或订单表，必须先通过数据画像和字段语义映射理解数据。
- AI 辅助但可验证: AI 负责理解问题、生成分析计划、辅助 SQL、解释结果和提出下一步假设；所有结论必须能追溯到数据查询和计算口径。
- 轻量 CLI: 使用 Rust + SQLite + DuckDB + 本地模型或 API 后端，通过命令行完成导入、语义确认、分析和报告导出，避免依赖复杂服务端基础设施。

一句话价值主张:

> 把本地产品数据变成可追溯的增长分析结论，而不是只生成一段看似合理的 SQL 或图表。

## 2. 背景与调研摘要

### 2.1 行业参照

成熟产品分析工具通常围绕以下分析对象组织能力:

- 事件、用户、会话和属性建模。
- Funnel 转化分析。
- Retention 留存分析。
- Cohort 用户分群。
- Segmentation 指标切片。
- Path/Journey 路径探索。
- Dashboard 和周期性监控。

AI 数据分析产品的机会在于降低问题到分析之间的操作成本，但主要风险是 SQL 生成错误、指标口径不透明、把相关性误写成因果性、以及对异常数据做过度解释。

### 2.2 技术参照

DuckDB 适合本地分析型产品的原因:

- 嵌入式 OLAP 数据库，适合进程内分析，不需要独立数据库服务。
- 对 CSV、Parquet 等文件格式支持成熟，适合本地数据导入和探索。
- SQL 能力强，便于把 AI 输出限制为可执行、可审计的查询。

SQLite 适合作为应用数据库的原因:

- 嵌入式、稳定、部署简单，适合保存应用配置和元数据。
- 与 DuckDB 职责分离: SQLite 管应用状态，DuckDB 管分析执行。
- 便于把行业模板、指标模板、字段语义、表关系和分析历史做成可迁移的本地资产。

本地小模型适合承担:

- 自然语言问题理解。
- 指标/维度候选识别。
- SQL 草案生成。
- 结果摘要和后续分析建议。

本地小模型不适合直接承担:

- 无校验的最终事实判断。
- 长链复杂归因。
- 缺少数据字典时的业务语义猜测。
- 高风险自动决策。

## 3. 目标用户与场景

### 3.1 目标用户

首批用户:

- 产品运营: 关心活跃、转化、留存、用户分层和活动效果。
- 增长产品经理: 关心漏斗瓶颈、关键路径、功能使用和实验结果。
- 数据能力有限的业务负责人: 有本地数据文件，但缺少 SQL/BI 使用能力。

非首批用户:

- 专业数据团队的大规模企业级 BI 治理。
- 实时风控、实时推荐、实时埋点分析。
- 多租户 SaaS 数据平台。

### 3.2 典型任务

- “最近 30 天新用户激活率为什么下降？”
- “注册到首单的漏斗哪一步流失最大？”
- “哪些渠道用户 7 日留存最好？”
- “活动上线后核心功能使用频次有没有变化？”
- “找出 DAU 异常波动的日期和可能相关维度。”
- “把本周产品运营数据生成一份结论摘要。”

## 4. MVP 范围

### 4.1 MVP 必须支持

数据接入:

- 导入 CSV 文件。
- 自动识别字段名、字段类型、样例值、空值比例、基数。
- 不预设表结构，支持任意表名、字段名和字段组合。
- 支持用户补充业务语义: 表说明、字段说明、时间字段、主体 ID 字段、事件/行为字段、数值指标字段、分类维度字段。
- 支持多表导入，并允许用户确认表间关联字段和 join 类型。

语义建模:

- 建立一个轻量 metadata catalog。
- 支持定义主体实体: 用户、账号、设备、订单、内容、商品等，由用户从实际字段中映射。
- 支持定义行为字段: 事件名、状态流转、订单状态、页面/功能行为等，不要求必须存在标准 event_name。
- 支持定义表关系: 一对一、一对多、多对一，并记录 join key、join type 和关系说明。
- 支持定义指标: DAU、WAU、MAU、转化率、留存率、事件次数、用户数。
- 支持定义维度: 渠道、版本、地区、设备、用户分群等。

AI 分析:

- 用户用中文或英文自然语言提出分析问题。
- 系统生成分析计划，列出需要查询的表、指标、维度、时间范围和假设。
- 系统生成 DuckDB SQL，并在执行前展示。
- 用户不能手动编辑 SQL 或输入任意 SQL。
- SQL 只允许只读查询。
- 执行后生成结论摘要、关键数据点和后续建议。
- 每条结论必须关联 SQL 和结果片段。

产品分析模板:

- 指标趋势分析。
- 维度拆解。
- 漏斗分析。
- 留存分析。
- 异常检测的基础版本。
- 模板必须通过字段绑定配置工作，不能依赖固定 schema。
- 行业模板必须可配置，并存储在 SQLite 应用数据库。

输出:

- 表格结果。
- CLI 表格、CSV/JSON 结果和 Markdown 报告片段。
- Markdown 报告导出，不支持 HTML/PDF 导出。
- 可选在 Markdown 中嵌入 Mermaid 或 ASCII 简图；首版不要求生成 PNG/SVG/HTML 图表文件。
- CLI 命令: 优先提供项目管理、导入、字段语义确认、关系确认、模板分析、自然语言问答、SQL 查看和报告导出。

本地化:

- 数据存储在本地 DuckDB。
- 应用配置、metadata、行业模板和分析历史存储在本地 SQLite。
- 模型推理支持本地（推荐 Qwen3-4B-Instruct-2507 / Gemma 4 E4B）和 API 两种后端。
- 本地模式下可完全离线完成核心分析；API 模式下依赖用户配置的 API 端点。

### 4.2 MVP 暂不支持

- 实时数据流。
- 企业级权限和审计。
- 多人协作。
- 自动写回业务系统。
- 自动埋点 SDK。
- 任意数据库直连。
- 复杂 causal inference。
- 大规模分布式计算。

## 5. 用户流程

### 5.1 CLI 初始化

1. 用户安装或构建 `growthing` 命令。
2. 用户通过 `growthing init` 初始化应用工作区，选择 API 或本地模型后端。
3. 用户通过 `growthing create <project_key>` 创建项目。
4. 用户通过 `growthing open` 或指定 `--project` 使用已有项目。
5. 所有数据和 metadata 默认保存在本地项目目录。

### 5.2 首次使用

1. 用户运行 `growthing import <file.csv> --table <name>` 导入一个或多个 CSV 文件。
2. 系统扫描 schema 和数据质量。
3. 用户通过交互式命令或配置文件确认关键字段语义。
4. 如存在多表，系统建议潜在关联字段，用户确认 join 关系。
5. 系统生成数据概览和可用分析模板。
6. 用户运行 `growthing ask "<question>"` 提出第一个自然语言问题。

### 5.3 问答分析流程

1. 用户运行 `growthing ask "<question>"`。
2. 系统解析问题，补全默认时间范围和目标指标。
3. 系统在终端展示分析计划。
4. 用户确认或修改分析计划，但不能手动编辑 SQL。
5. 系统生成 SQL。
6. 系统执行 SQL 并返回 CLI 表格或结果文件。
7. 系统生成结论，标注证据来源和 SQL。
8. 用户继续追问或运行 `growthing report export` 导出报告。

### 5.4 模板分析流程

1. 用户运行 `growthing analyze trend|breakdown|funnel|retention`。
2. 用户通过参数、交互式提示或配置文件绑定时间字段、主体 ID、步骤条件、指标字段和维度。
3. 如分析跨多表，用户选择或确认 join path。
4. 系统生成 SQL 和分析结果。
5. AI 解释主要变化和异常点。
6. 用户保存为报告片段。

## 6. 功能需求

### 6.1 项目与数据管理

需求:

- 支持本地项目目录。
- 每个项目包含 DuckDB 分析数据库、SQLite 应用数据库、报告草稿和原始导入记录。
- 支持导入 CSV 到 DuckDB 表。
- 支持一个项目内导入多张表。
- 支持过亿行数据导入，导入过程必须展示进度和阶段状态。
- 支持导入后基于抽样和统计信息生成字段画像，不要求全量扫描所有高基数字段。
- 支持重新扫描数据 schema。
- 支持删除数据源。

验收标准:

- 小型 CSV 可在 5 分钟内导入并完成第一轮概览分析。
- 过亿行数据导入允许长时间运行，但必须有进度、可恢复错误信息和导入结果摘要。
- 导入失败时显示具体错误行、字段和原因。
- 数据表和字段语义可编辑并持久保存。
- 多表项目中，未确认表关系前，AI 不得自行猜测 join 条件执行跨表分析。

### 6.2 数据概览

需求:

- 展示表列表、字段列表、记录数、时间范围。
- 展示字段类型、空值率、估算唯一值数量、Top values。
- 给出潜在主键、时间字段、主体 ID 字段、行为/状态字段、数值指标字段和分类维度字段建议。
- 不把字段名推断当成事实，所有关键语义都需要用户确认。
- 过亿行数据默认使用抽样画像和 DuckDB 统计能力，避免无必要全量 profile。

验收标准:

- 系统能基于样本数据和统计信息生成字段画像。
- 用户能接受、修改或拒绝系统建议。
- AI 只能基于已有画像和用户确认语义生成业务解释。
- 在没有确认主体 ID 和时间字段时，系统不能直接执行漏斗或留存分析。

### 6.3 表关系与 Join 管理

需求:

- 支持用户定义表关系名称、左表、右表、左字段、右字段、join 类型和关系说明。
- 支持系统基于字段名、类型、基数、样例值重合度，建议潜在 join key。
- 支持记录关系基数: one_to_one、one_to_many、many_to_one、many_to_many。
- 支持为每个关系标记是否已由用户确认。
- 支持在分析计划中展示将使用的 join path。
- 支持对多表 SQL 做 join path 校验。

验收标准:

- AI 只能使用用户已确认的表关系生成跨表 SQL。
- 多条 join path 同时可用时，系统必须展示选择原因，必要时要求用户确认。
- 检测到 many_to_many join 时，系统必须提示可能造成指标膨胀，但不要求二次强确认。
- 报告中必须展示跨表分析使用的 join 关系。

### 6.4 指标与语义层

需求:

- 支持用户定义指标名称、SQL 表达式、过滤条件、时间字段、默认聚合粒度。
- 支持用户定义常用维度。
- 支持把任意字段映射为分析角色: 时间、主体 ID、行为、状态、数值、分类维度。
- 支持指标口径版本化的基础能力。
- 内置常见产品指标模板。

内置指标建议:

- 活跃主体数: count distinct `<subject_id>`。
- 行为次数: count rows matching `<behavior_condition>`。
- 新主体数: first seen `<subject_id>` by `<time_field>`。
- 转化率: 完成目标步骤用户数 / 进入起始步骤用户数。
- N 日留存: 第 0 日 cohort 用户在第 N 日再次活跃比例。

说明:

- 上述指标只是模板，不要求原始数据必须存在 `user_id`、`event_name` 等固定字段。
- 用户需要先把实际字段绑定到主体 ID、行为条件、时间字段等分析角色后，模板才能生成 SQL。

验收标准:

- AI 生成 SQL 时优先引用已定义指标，不重新发明口径。
- 报告中必须展示指标口径。
- 指标定义变更不会静默影响历史报告。

### 6.5 自然语言分析

需求:

- 支持中文和英文自然语言问题。
- 识别时间范围、指标、维度、过滤条件和分析意图。
- 问题不明确时提出澄清，而不是直接猜测。
- 生成可编辑分析计划。
- 生成 DuckDB SQL。
- SQL 只可查看，不允许用户手动编辑或直接输入任意 SQL。
- 流式输出分析计划、执行状态和结论摘要。

验收标准:

- 每次分析保存 question、plan、SQL、result summary、conclusion。
- SQL 执行失败时，系统自动尝试一次基于错误信息的修复，并保留修复记录。
- 结论必须包含“数据支持”和“可能原因/假设”的区分。
- CLI 必须支持流式展示 AI 输出，不能等完整结论生成后一次性返回。

### 6.6 SQL 安全与校验

需求:

- 只允许 SELECT、WITH、EXPLAIN 等只读语句。
- 禁止 DROP、DELETE、UPDATE、INSERT、COPY TO 外部路径、ATTACH 未授权数据库等操作。
- SQL 执行前做解析和拦截。
- 设置最大执行时间、最大返回行数和内存限制。
- 对生成 SQL 做 schema 校验。
- 对跨表 SQL 做 join key、join type 和 join path 校验。

验收标准:

- 恶意或误生成的写操作不会执行。
- 超时查询可被中止。
- 返回结果默认限制行数，完整结果需用户明确导出。

### 6.7 分析模板

#### 6.7.1 趋势分析

输入:

- 指标。
- 时间范围。
- 粒度: 天、周、月。
- 可选维度拆分。

输出:

- 趋势图。
- 环比/同比或前后周期对比。
- 异常点标记。
- AI 解释。

#### 6.7.2 维度拆解

输入:

- 指标。
- 时间范围。
- 维度。
- 排序方式。

输出:

- Top/Bottom 维度贡献。
- 占比和变化量。
- AI 识别主要贡献项。

#### 6.7.3 漏斗分析

输入:

- 主体 ID 字段。
- 时间字段。
- 漏斗步骤条件: 可以是事件名匹配、状态值匹配、页面/功能字段匹配或自定义过滤条件。
- 时间窗口。
- 可选维度。

输出:

- 每步人数。
- 每步转化率。
- 总转化率。
- 最大流失步骤。

#### 6.7.4 留存分析

输入:

- cohort 定义。
- 回访条件: 可以是事件、状态、访问、下单、使用功能等任意已绑定行为条件。
- 主体 ID 字段。
- 时间字段。
- 时间窗口。
- 留存周期。
- 可选维度。

输出:

- 留存矩阵。
- cohort size。
- N 日留存趋势。
- 高/低留存 cohort 对比。

### 6.8 报告与导出

需求:

- 支持把分析结论保存为报告片段。
- 支持 Markdown 导出。
- 不支持 HTML/PDF 导出。
- 报告包含图表、表格、结论、SQL、指标口径。

验收标准:

- 用户能从一次问答或模板分析生成报告片段。
- 导出的 Markdown 不依赖应用才能阅读核心结论。

### 6.9 行业模板管理

需求:

- 支持内置和用户自定义行业模板。
- 行业模板存储在 SQLite 应用数据库中。
- 模板可以定义推荐字段角色、常见指标、常见分析问题、模板化分析计划和报告结构。
- 模板必须 schema-agnostic，不能假设用户原始表结构固定。
- 首版模板至少覆盖可配置框架，不要求内置完整示例数据。

建议行业模板:

- 电商: 订单、支付、复购、客单价、渠道转化。
- 内容: 浏览、互动、发布、留存、内容消费深度。
- SaaS: 注册、激活、功能使用、续费、流失。
- 游戏: 新手引导、关卡进度、付费、留存。

验收标准:

- 用户可通过 CLI 查看、启用、禁用和配置行业模板。
- 模板配置变更持久化到 SQLite。
- AI 生成分析计划时可以引用已启用行业模板，但仍必须基于用户确认字段和表关系。

## 7. 非功能需求

性能:

- 单项目目标支持过亿行数据。
- 小型 CSV 在普通笔记本上可完成快速导入和基础概览。
- 过亿行 CSV 导入必须支持进度输出、阶段摘要和失败定位。
- 字段画像默认使用抽样、统计信息和分阶段 profile，避免无必要全量扫描。
- 常见聚合查询在过亿行级别数据上应优先依赖 DuckDB 执行能力、合理过滤和预聚合策略。
- AI 生成计划和 SQL 的交互等待时间目标小于 15 秒。
- AI 输出必须流式展示。

可靠性:

- 项目文件损坏时应能给出恢复或重建 metadata 的路径。
- 分析历史保存失败不能影响原始数据。

可解释性:

- 所有 AI 结论都必须展示证据来源。
- 高不确定性结论必须显式标注。

隐私:

- 本地模式完全离线，不上传数据，不自动检查远程更新。
- API 模式下数据仅发送到用户配置的 API 端点。

可移植性:

- 项目目录可整体复制迁移。
- 导出报告不绑定本机绝对路径。

## 8. 技术规格

### 8.1 建议架构

```text
CLI (Rust)
  |
Application Core (Rust)
  |
  +-- Project Manager
  +-- Importer
  +-- App Repository (SQLite)
  +-- Metadata Catalog
  +-- Template Manager
  +-- Analysis Planner
  +-- SQL Generator
  +-- SQL Validator
  +-- Query Executor (DuckDB)
  +-- Result Summarizer
  +-- Report Builder
  +-- LLM Adapter (async-openai + llama-cpp-2 dual backend)
  |
SQLite app database (metadata + embedding vectors)
DuckDB analytics database (user data + VSS vectors)
  |
Local chat/embedding: Qwen3-4B / Gemma 4 E4B GGUF Q4_K_M
```

首版运行约束:

- 仅提供本地 CLI，不启动 HTTP 服务。
- 不提供多用户登录、公网部署和 Web 页面。
- 所有数据、应用数据库、分析数据库、分析历史和报告默认保存在本地项目目录。
- 后续如增加 Web UI，必须复用 Application Core，避免重写分析逻辑。
- Rust core 必须先具备可测试 API，CLI 只是薄命令层。

首版 CLI 命令范围:

- `growthing init`: 初始化工作区，配置模型后端（API 或本地）。
- `growthing import`: 导入 CSV 到 DuckDB。
- `growthing profile`: 扫描 schema 和字段画像。
- `growthing semantic`: 确认字段语义。
- `growthing relation`: 确认多表 join 关系。
- `growthing template`: 查看、启用、禁用和配置行业模板。
- `growthing analyze`: 执行趋势、维度拆解、漏斗、留存模板分析。
- `growthing ask`: 自然语言问答分析。
- `growthing sql`: 查看系统生成的只读 SQL，不支持用户输入任意 SQL。
- `growthing report`: 管理和导出 Markdown 报告。

### 8.2 本地项目结构

```text
growthing-project/
  app.sqlite
  analytics.duckdb
  analyses/
    analysis-history.jsonl
  reports/
    report-drafts/
  imports/
    raw/
```

说明:

- `app.sqlite`: 应用数据库，保存项目配置、metadata、字段语义、表关系、指标定义、行业模板、分析历史索引。
- `analytics.duckdb`: 分析数据库，保存导入后的分析表和执行查询。
- `analysis-history.jsonl`: 可选追加日志，便于调试和人工审计；权威索引仍以 SQLite 为准。

### 8.3 Metadata Catalog

Metadata Catalog 存储在 SQLite 中，以下 JSON 结构用于说明逻辑模型。

建议字段:

```json
{
  "tables": [
    {
      "name": "imported_table",
      "description": "User-provided source table",
      "row_count": 1000000,
      "columns": [
        {
          "name": "source_column",
          "data_type": "VARCHAR",
          "semantic_type": "unconfirmed",
          "description": "User-provided column",
          "null_ratio": 0.0,
          "distinct_count": 120000
        }
      ]
    }
  ]
}
```

### 8.4 SQLite 应用数据库

SQLite 是应用自身数据库，不承载大规模分析查询。

建议表:

- `projects`: 项目配置和版本信息。
- `data_sources`: 导入文件、导入状态、行数、错误摘要。
- `tables`: DuckDB 表元信息。
- `columns`: 字段类型、画像、样例和语义状态。
- `semantic_roles`: 字段角色映射。
- `relationships`: 表关系和 join 配置。
- `metrics`: 指标定义和版本。
- `dimensions`: 维度定义。
- `industry_templates`: 行业模板定义。
- `template_bindings`: 项目启用的模板和配置。
- `analyses`: 分析问题、计划、SQL、状态和结果摘要。
- `reports`: Markdown 报告草稿和导出记录。

约束:

- SQLite 中只保存应用状态、配置和轻量摘要。
- 过亿行原始数据和分析表只进入 DuckDB，不进入 SQLite。
- SQLite schema 需要版本化迁移。

字段语义建议使用通用角色，而不是预设业务表结构:

```json
{
  "semantic_roles": [
    {
      "table": "raw_orders",
      "column": "buyer_no",
      "role": "subject_id",
      "subject_type": "user",
      "confidence": 0.92,
      "confirmed_by_user": true
    },
    {
      "table": "raw_orders",
      "column": "paid_at",
      "role": "time",
      "time_role": "event_time",
      "confirmed_by_user": true
    },
    {
      "table": "raw_orders",
      "column": "order_status",
      "role": "behavior_condition_source",
      "confirmed_by_user": true
    }
  ]
}
```

表关系建议独立持久化:

```json
{
  "relationships": [
    {
      "name": "orders_to_users",
      "left_table": "raw_orders",
      "left_column": "buyer_no",
      "right_table": "raw_users",
      "right_column": "user_no",
      "join_type": "left",
      "cardinality": "many_to_one",
      "description": "Attach user attributes to each order.",
      "confirmed_by_user": true
    }
  ]
}
```

### 8.5 AI 调用边界

AI 输入应包含:

- 用户问题。
- 已确认的表和字段语义。
- 可用指标定义。
- 数据画像摘要。
- 允许的分析模板。
- SQL 生成规则。
- 已确认字段角色和未确认字段提示。
- 已确认表关系和可用 join path。
- 已启用行业模板及其配置。

AI 输出应拆成结构化对象:

```json
{
  "intent": "funnel_analysis",
  "clarifying_questions": [],
  "analysis_plan": {
    "metric": "configured_conversion_metric",
    "time_range": "last_30_days",
    "dimensions": ["configured_dimension"],
    "steps": ["configured_start_condition", "configured_target_condition"],
    "join_path": ["orders_to_users"]
  },
  "sql": "SELECT ...",
  "expected_chart": "funnel",
  "risk_notes": ["Uses only user-confirmed field roles and configured step conditions."]
}
```

### 8.6 LLM 运行时

首版支持两种模型后端：本地通过 `llama-cpp-2` 对接 `llama.cpp` / GGUF 模型；API 通过 OpenAI 兼容协议对接远程服务。

设计要求:

- 业务层不直接调用具体后端，统一通过 `LlmAdapter` trait。
- 本地后端支持加载 Qwen3-4B-Instruct-2507 / Gemma 4 E4B GGUF 模型文件，默认量化版本为 `Q4_K_M`。
- 支持配置模型路径、上下文长度、线程数、GPU offload 层数、温度、最大输出 token。
- 支持流式输出，CLI 必须流式展示分析计划、执行状态和结论。
- 所有需要机器消费的输出必须要求 JSON schema，并在业务层做解析和校验。
- 推理失败、JSON 解析失败或上下文超限时，返回结构化错误，不生成伪结果。

`LlmAdapter` 建议接口:

```rust
pub trait LlmAdapter {
    fn generate(&self, request: LlmRequest) -> Result<LlmResponse, LlmError>;
    fn generate_stream(&self, request: LlmRequest) -> Result<LlmStream, LlmError>;
}
```

注意:

- `llama-cpp-2` 是偏底层的 `llama.cpp` Rust 绑定，API 可能随上游变化；需要隔离在 adapter 内部，降低后续替换成本。
- prompt 模板、JSON schema、重试策略不能散落在业务代码中，应集中管理。

### 8.7 SQL 生成策略

优先级:

1. 使用内置模板生成 SQL。
2. 使用已定义指标和维度拼装 SQL。
3. 让 LLM 生成 SQL 草案。
4. 对 SQL 做 AST 校验和 schema 校验。
5. 执行失败后允许一次自动修复。

原则:

- 不让 LLM 直接决定是否执行高风险 SQL。
- 不让 LLM 隐式修改指标口径。
- 不让 LLM 在缺少字段语义时编造业务含义。
- 不允许用户绕过分析计划直接输入或编辑 SQL。

### 8.8 结论生成策略

结论分层:

- Fact: 查询结果中直接可见的事实。
- Interpretation: 基于事实的解释。
- Hypothesis: 需要进一步验证的可能原因。
- Next step: 推荐的下一步查询或实验。

报告中必须避免:

- 把相关性写成因果性。
- 在样本量过小时给出强结论。
- 隐藏过滤条件或时间范围。
- 省略指标口径。

## 9. 成功指标

产品成功指标:

- 小型数据首次导入到首次有效结论时间小于 10 分钟。
- 过亿行数据首次导入必须提供可见进度、阶段摘要和失败定位。
- 80% 常见产品分析问题能生成可执行 SQL。
- 70% 以上 AI 结论能被用户标记为有帮助。
- SQL 自动修复后成功率可持续追踪。
- 用户每周生成至少 1 份可复用报告。

质量指标:

- SQL 执行错误率。
- 指标口径误用率。
- 澄清问题触发率。
- 查询超时率。
- 过亿行导入成功率和失败定位有效率。
- 流式输出首 token 延迟。
- 用户修改分析计划的比例。
- 用户查看 SQL 后取消执行的比例。

## 10. 主要风险与对策

| 风险 | 影响 | 对策 |
| --- | --- | --- |
| 小模型 SQL 能力不足 | 查询失败或结果错误 | 模板优先、语义层优先、执行校验、失败修复 |
| 用户数据字段语义不清 | 分析结论不可信 | 首次导入强制确认关键字段 |
| AI 编造结论 | 损害信任 | 结论必须绑定查询证据，区分事实和假设 |
| 多表 join 关系错误 | 指标重复计算或错误归因 | 只允许使用用户确认关系，many-to-many 提示风险但不二次确认 |
| 过亿行数据导入和查询慢 | 体验差 | 流式进度、抽样画像、DuckDB 优化、必要时预聚合 |
| 产品范围过大 | 无法落地 | MVP 聚焦 CSV、DuckDB、四类分析模板 |
| 指标口径混乱 | 报告不可复用 | 指标定义持久化和版本化 |
| SQLite 与 DuckDB 职责混淆 | 性能和一致性问题 | SQLite 只存应用状态，DuckDB 只做分析数据和查询 |

## 11. 待确认问题

产品形态:

- 首版已确定为 CLI-first，不做 Web 页面。
- 首版已确定支持中文和英文。
- 首版已确定支持 API 和本地两种模型后端；本地模式完全离线，不做联网检索或自动远程更新。

数据形态:

- 已确定不预设输入表结构，并支持多表 join。
- 不需要内置示例数据，优先增加通用导入功能。
- 单项目目标数据规模已确定为过亿行。
- many-to-many join 已确定不需要二次强确认，只提示风险。

AI 能力:

- 本地推理运行时已确定使用 `llama-cpp-2`，推荐模型为 Qwen3-4B-Instruct-2507 / Gemma 4 E4B GGUF `Q4_K_M`。
- AI 输出已确定流式展示。
- 首版已确定不允许用户手动编辑 SQL。

分析能力:

- 漏斗、留存、趋势、维度拆解已确定进入首版；需要确认优先级和最小可用版本。
- 需要行业模板，模板可配置并存储在 SQLite 应用数据库。
- 报告导出已确定只支持 Markdown。

工程边界:

- 首版不做 Web UI。
- 已确定先做可测试 Rust core，再接 CLI 命令层。
- 是否使用小型合成数据作为自动化测试夹具？该测试数据不作为产品示例数据交付。

## 12. 建议迭代路线

### Milestone 0: 可运行骨架

- Rust 项目初始化。
- 可测试 Rust core。
- SQLite 应用数据库连接和迁移。
- DuckDB 连接。
- CSV 导入。
- metadata catalog 读写。
- CLI 命令框架薄封装。

### Milestone 1: 数据概览与语义确认

- 过亿行导入进度和错误报告。
- schema 扫描。
- 抽样字段画像。
- 关键字段建议。
- 多表关系建议和用户确认。
- 用户确认语义。
- SQLite 持久化字段语义和关系。

### Milestone 2: 模板化分析

- SQLite 行业模板管理。
- 趋势分析。
- 维度拆解。
- 漏斗分析。
- 留存分析。
- CLI 表格和 CSV/JSON 结果输出。

### Milestone 3: AI 问答分析

- 基于 `llama-cpp-2` 的本地 LLM Adapter 和 API LLM Adapter。
- 流式输出。
- 自然语言到分析计划。
- SQL 生成和校验。
- 结果解释。
- 分析历史。

### Milestone 4: 报告与产品化

- 报告片段。
- Markdown 导出。
- 项目打包迁移。
- 错误处理和性能优化。

## 13. 调研来源

- DuckDB 官方文档: https://duckdb.org/docs/
- SQLite 官方文档: https://www.sqlite.org/docs.html
- llama-cpp-2 Rust 文档: https://docs.rs/llama-cpp-2/
- Qwen 官方模型信息与模型卡: https://huggingface.co/Qwen
- Amplitude 产品分析文档: https://amplitude.com/docs/analytics
- Mixpanel 文档: https://docs.mixpanel.com/
- PostHog 产品分析文档: https://posthog.com/docs/product-analytics
- BIRD Text-to-SQL Benchmark: https://bird-bench.github.io/
