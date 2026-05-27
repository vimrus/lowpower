# Growthing Web 版本开发方案

基于竞品分析（WrenAI、Vanna AI、SQLRooms、PyDough-CE）优化后的 Web 版本开发计划。

状态: Implemented
日期: 2026-05-24
前身: 原始方案（plan mode 产出）

---

## 1. 整体架构

```
+---------------------------------------------------------------+
|  Frontend (web/)                                              |
|  React 19 + TypeScript + Tailwind CSS + Vite                  |
|  shadcn/ui + Zustand + TanStack Query + Recharts             |
|  SPA, client-side routing                                     |
+-------------------------------+-------------------------------+
        | REST (JSON) | SSE (streaming) | WebSocket (agent)
+-------------------------------+-------------------------------+
|  Backend (crates/server)     Axum HTTP server                 |
|  薄 REST/SSE/WS 层，直接调用 app_core 服务                      |
+-------------------------------+-------------------------------+
        | 进程内调用（无网络开销）
+-------------------------------+-------------------------------+
|  现有 Rust Core (crates/core)                                 |
|  AskService / ProjectService / SemanticService /              |
|  RelationshipService / ReportService / AgentSystem            |
|  端口 trait: AppRepository / AnalyticsEngine / LlmClient       |
+-------------------------------+-------------------------------+
        |
+-------+-------+-------+
| sqlite | duckdb | llm  |  (现有实现，无需修改)
+--------+--------+------+
```

**核心原则**:
- 后端只做薄封装，最大化复用 `crates/core` 的应用服务层
- 前端独立构建，通过 API 与后端通信（API-first 设计）
- Rust 单二进制部署（`growthing-server`），不引入多语言微服务
- 保留 CLI 和 TUI，Web 是第三入口

---

## 2. 技术栈

### 2.1 后端：Axum（Rust）

| 项目 | 选型 | 理由 |
|------|------|------|
| Web 框架 | **Axum 0.8** | 已有 tokio 依赖；原生 SSE/WS 支持；类型安全 |
| 序列化 | serde + serde_json | 与 core 统一 |
| CORS/中间件 | tower-http | Axum 生态标配 |
| 流式桥接 | `tokio::spawn_blocking` + `std::sync::mpsc` | 将同步 LlmStreamEvent 回调桥接到异步 SSE |
| 文件上传 | `axum::extract::Multipart` | 标准 multipart 处理 |

**与竞品的对比**:
- WrenAI 用 Python + Node + Go + Rust 四语言混合部署，Growthing 单 Rust 二进制是独特优势
- Vanna AI 用 Python FastAPI，Growthing 用 Rust 性能更好
- SQLRooms 无后端（WASM），不适合服务器端重计算场景

### 2.2 前端：React + TypeScript + Tailwind

| 层 | 选型 | 来源参考 | 理由 |
|---|------|---------|------|
| 框架 | **React 19** | - | 数据密集型 dashboard 最成熟生态 |
| 语言 | TypeScript 5.x | - | 与 Rust 域类型一一对应 |
| 样式 | **Tailwind CSS 4** | - | 快速开发、数据密集布局 |
| 构建 | **Vite 6** | - | 现代 HMR、高效打包 |
| UI 原语 | **shadcn/ui**（Radix + Tailwind） | SQLRooms | 轻量、可定制、无障碍 |
| 服务端状态 | **TanStack Query 5** | SQLRooms | REST 端点缓存、重取、乐观更新 |
| 客户端状态 | **Zustand 5** | SQLRooms | 轻量，当前项目/会话/UI 偏好 |
| 表格 | **TanStack Table** + `@tanstack/react-virtual` | - | 万行级虚拟滚动 |
| SQL 查看器 | **CodeMirror 6**（只读模式） | - | 比 Monaco 轻 80%，只读足够 |
| 图表 | **Recharts**（基础）+ **ECharts**（漏斗/留存） | SQLRooms | Recharts React 原生、ECharts 补充 |
| Schema 校验 | **Zod** | SQLRooms | 运行时校验 + TS 类型推导 |
| 路由 | **React Router 7** | - | SPA 路由标准方案 |

**关键决策**:
- 不用 Ant Design（WrenAI 的方案）——太重，与 Tailwind 集成差
- 不用 Apollo GraphQL（WrenAI 的方案）——Growthing API 是简单 REST + SSE，GraphQL 过度设计
- 不用 Monaco Editor——CodeMirror 6 对只读 SQL 查看场景足够，bundle 更小

### 2.3 开发工具

| 工具 | 用途 |
|------|------|
| `oxlint` | Rust 编写的 JS/TS linter（快） |
| `prettier` | 代码格式化 |
| `vitest` | 单元测试（与 Vite 原生集成） |
| `@playwright/test` | E2E 测试 |
| `Storybook`（可选） | 组件开发和文档 |

---

## 3. API 设计

### 3.1 传输方式

| 传输 | 场景 | 理由 |
|------|------|------|
| **REST** (JSON) | CRUD 操作 | 标准、可缓存（TanStack Query 天然支持） |
| **SSE** | Ask 流式、导入进度 | 单向流，EventSource API / fetch ReadableStream |
| **WebSocket** | Agent 交互会话 | 双向通信、取消支持 |

### 3.2 路由表

```
# 项目管理
GET    /api/projects                       # 列表
POST   /api/projects                       # 创建
GET    /api/projects/:project_id           # 详情
DELETE /api/projects/:project_id           # 删除

# 数据源 & 导入
GET    /api/projects/:project_id/tables                       # 表列表
GET    /api/projects/:project_id/tables/:table_name/profile    # 表 profile
POST   /api/projects/:project_id/import                        # 文件导入 (multipart)
POST   /api/projects/:project_id/import-local                  # 本地路径导入
  Body: { "path": "/data/events.csv", "table": "events" }

# 语义角色
GET    /api/projects/:project_id/tables/:table_name/semantic-roles       # 列表+建议
PUT    /api/projects/:project_id/tables/:table_name/semantic-roles       # 批量确认
DELETE /api/projects/:project_id/tables/:table_name/semantic-roles/:col  # 清除

# 表关系
GET    /api/projects/:project_id/relationships               # 列表
POST   /api/projects/:project_id/relationships               # 创建/确认
GET    /api/projects/:project_id/relationships/suggestions    # 自动建议
GET    /api/projects/:project_id/join-path                    # 解析 join path
  Query: ?from=orders&to=users

# 指标 & 维度 & 宏
GET    /api/projects/:project_id/metrics
POST   /api/projects/:project_id/metrics
GET    /api/projects/:project_id/dimensions
POST   /api/projects/:project_id/dimensions
GET    /api/projects/:project_id/macros                       # 可复用 SQL 片段
POST   /api/projects/:project_id/macros

# 语义配置
GET    /api/projects/:project_id/semantic/export               # 导出 YAML
POST   /api/projects/:project_id/semantic/import               # 导入 YAML

# 自然语言问答（SSE 流式）
POST   /api/projects/:project_id/ask
  Body: { "question": "最近 30 天新用户留存率？", "session_id": "..." }
  Response: text/event-stream
  Events: status | sql | text | chart | result | done | error

# 分析历史
GET    /api/projects/:project_id/analyses                     # 列表
GET    /api/projects/:project_id/analyses/:analysis_id        # 详情（SQL+结果+警告）

# 分析模板（非 LLM，确定性 SQL 生成）
POST   /api/projects/:project_id/template/funnel              # 漏斗分析
POST   /api/projects/:project_id/template/retention           # 留存分析
POST   /api/projects/:project_id/template/trend               # 趋势分析
POST   /api/projects/:project_id/template/breakdown           # 维度拆解

# 报告
POST   /api/projects/:project_id/reports/export               # 导出 Markdown
GET    /api/projects/:project_id/reports/fragments            # 报告片段列表

# Agent 会话
GET    /api/projects/:project_id/sessions                     # 会话列表
POST   /api/projects/:project_id/sessions                     # 创建会话
WS     /ws/projects/:project_id/sessions/:session_id          # Agent 实时会话

# 系统
GET    /api/health
GET    /api/config                                            # 服务器配置信息
```

### 3.3 SSE 事件规范

借鉴 Vanna AI v2.0 的多事件类型设计：

```
event: status
data: 正在理解问题...

event: status
data: 正在生成 SQL...

event: sql
data: {"sql":"SELECT ...","plan":{"template":"retention",...}}

event: text
data: 根据查询结果，最近 30 天新用户次日留存率为 45.2%...

event: chart
data: {"type":"line","title":"新用户留存趋势","config":{...}}

event: result
data: {"analysis_id":"...","columns":[...],"rows":[[...]],"warnings":[...]}

event: done
data: {}
```

**前端消费**:

```typescript
// useAskStream.ts
function useAskStream(projectId: string) {
  const [status, setStatus] = useState<string>('');
  const [sql, setSql] = useState<string | null>(null);
  const [text, setText] = useState<string>('');
  const [chart, setChart] = useState<ChartSuggestion | null>(null);
  const [result, setResult] = useState<AskResult | null>(null);
  const [isDone, setIsDone] = useState(false);

  async function ask(question: string, signal?: AbortSignal) {
    const response = await fetch(`/api/projects/${projectId}/ask`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ question }),
      signal,
    });

    const reader = response.body!.getReader();
    const decoder = new TextDecoder();
    let buffer = '';

    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      // 解析 SSE 事件并更新对应状态
      for (const event of parseSSE(buffer)) {
        switch (event.type) {
          case 'status': setStatus(event.data); break;
          case 'sql': setSql(JSON.parse(event.data).sql); break;
          case 'text': setText(prev => prev + event.data); break;
          case 'chart': setChart(JSON.parse(event.data)); break;
          case 'result': setResult(JSON.parse(event.data)); break;
          case 'done': setIsDone(true); break;
        }
      }
    }
  }

  return { status, sql, text, chart, result, isDone, ask };
}
```

---

## 4. 目录结构

### 4.1 后端 `crates/server/`

```
crates/server/
  Cargo.toml
  src/
    main.rs               # 入口，CLI 参数解析，启动服务
    lib.rs                # Re-exports
    config.rs             # 端口、工作区路径、模型配置
    state.rs              # AppState（共享状态：repo、duckdb、llm）
    error.rs              # 统一错误类型 → HTTP 响应

    routes/
      mod.rs              # Router 组装
      projects.rs         # 项目 CRUD
      imports.rs          # 导入（multipart + 本地路径 + SSE 进度）
      tables.rs           # 表列表、表 profile
      semantic.rs         # 语义角色 GET/PUT/DELETE + YAML 导入导出
      relationships.rs    # 表关系 CRUD + 建议 + join path
      metrics.rs          # 指标/维度/宏 CRUD
      analyze.rs          # Ask 问答（SSE）
      analyses.rs         # 分析历史
      templates.rs        # 模板分析（漏斗/留存/趋势/拆解）
      reports.rs          # 报告导出
      sessions.rs         # 会话管理
      system.rs           # 健康检查、配置

    ws/
      mod.rs
      agent.rs            # WebSocket agent 会话处理

    streaming/
      mod.rs
      ask_stream.rs       # LlmStreamEvent → SSE 桥接
      import_stream.rs    # ImportProgress → SSE 桥接
```

### 4.2 前端 `web/`

```
web/
  package.json
  vite.config.ts
  tsconfig.json
  tailwind.config.ts
  index.html

  public/
    favicon.svg

  src/
    main.tsx                        # 入口
    App.tsx                         # 路由 + Provider

    # API 客户端层（类型安全的 fetch 封装）
    api/
      client.ts                     # 基础 HTTP 客户端（base URL、错误处理）
      projects.ts                   # 项目 CRUD
      imports.ts                    # 导入（multipart 上传 + SSE 进度）
      tables.ts                     # 表列表、profile
      semantic.ts                   # 语义角色
      relationships.ts              # 表关系
      metrics.ts                    # 指标/维度/宏
      analyze.ts                    # Ask 问答（POST SSE 消费）
      templates.ts                  # 模板分析
      analyses.ts                   # 分析历史
      reports.ts                    # 报告导出
      agent.ts                      # WebSocket 会话
      config.ts                     # 服务器配置

    # TypeScript 类型（对应 Rust 域模型）
    types/
      project.ts                    # Project, ProjectConfig, Workspace
      table.ts                      # TableProfile, FieldProfile, DataSource
      analysis.ts                   # AskResult, AnalysisRun, AnalysisSql, AnalysisWarning
      semantic.ts                   # SemanticRole, SemanticSuggestion
      relationship.ts               # Relationship, RelationshipSuggestion, JoinPath
      metric.ts                     # MetricDefinition, DimensionDefinition, MacroDefinition
      template.ts                   # FunnelParams, RetentionParams, TrendParams, BreakdownParams
      streaming.ts                  # SSE event types, AgentEvent types
      config.ts                     # ServerConfig

    # React Hooks
    hooks/
      useProjects.ts                # TanStack Query: project list/CRUD
      useProject.ts                 # 当前项目详情
      useTables.ts                  # 表列表 + profile
      useSemanticRoles.ts           # 语义角色查询/更新
      useRelationships.ts           # 表关系查询/确认
      useMetrics.ts                 # 指标/维度/宏 CRUD
      useAskStream.ts               # SSE Ask 流式消费
      useTemplateAnalysis.ts        # 模板分析请求
      useAnalyses.ts                # 分析历史查询
      useSession.ts                 # WebSocket 会话管理
      useFileUpload.ts              # 文件上传 + 进度
      useConfig.ts                  # 服务器配置

    # 可复用 UI 组件
    components/
      ui/                           # shadcn/ui 组件（自动生成 + 自定义）
        button.tsx
        input.tsx
        dialog.tsx
        dropdown-menu.tsx
        ...

      layout/
        AppShell.tsx                # 应用外壳（侧边栏 + 顶栏 + 内容区）
        Sidebar.tsx                 # 项目导航
        TopBar.tsx                  # 项目切换、设置

      project/
        ProjectList.tsx             # 项目卡片列表
        ProjectCreateDialog.tsx     # 创建项目弹窗
        ProjectSettings.tsx         # 项目设置

      import/
        ImportDialog.tsx            # 导入弹窗（文件上传 / 本地路径）
        FileUpload.tsx              # 拖拽上传组件
        ImportProgress.tsx          # 导入进度条（SSE 进度消费）
        TableList.tsx               # 已导入表列表

      schema/
        TableProfileView.tsx        # 表 profile（字段列表 + 统计）
        FieldCard.tsx               # 单字段卡片（类型、空值率、基数、样例值）
        SemanticRoleEditor.tsx      # 语义角色编辑（下拉选择 + 确认/拒绝）
        SemanticRoleBadge.tsx       # 语义角色标签（时间/主体/行为/数值/维度）
        RelationshipList.tsx        # 关系列表
        RelationshipEditor.tsx      # 关系编辑器（左表/右表/字段/cardinality）
        RelationshipGraph.tsx       # 关系图（可视化表关系网）

      metric/
        MetricList.tsx              # 指标列表
        MetricEditor.tsx            # 指标编辑器（名称+表达式+过滤条件）
        MacroList.tsx               # 宏列表
        MacroEditor.tsx             # 宏编辑器（名称+SQL片段）
        DimensionEditor.tsx         # 维度编辑器

      analysis/
        AskInput.tsx                # 问题输入框（textarea + 发送按钮）
        AskStreamView.tsx           # 流式响应视图（status → sql → text → chart → result）
        SqlViewer.tsx               # SQL 代码查看器（CodeMirror 6，只读，语法高亮）
        ResultTable.tsx             # 结果表格（TanStack Table + 虚拟滚动）
        ChartView.tsx               # 图表渲染（Recharts / ECharts）
        TemplateForm.tsx            # 模板参数表单（漏斗步骤、留存周期等）
        AnalysisHistoryList.tsx     # 分析历史列表
        AnalysisDetail.tsx          # 分析详情（SQL + 结果 + 警告 + 结论）

      session/
        SessionView.tsx             # 会话视图
        MessageList.tsx             # 消息列表（用户/助手/工具/系统）
        MessageBubble.tsx           # 单条消息气泡
        MessageInput.tsx            # 消息输入框
        ToolCallIndicator.tsx       # 工具调用状态指示器

      report/
        ReportExportButton.tsx      # 报告导出按钮
        ReportFragments.tsx         # 报告片段列表

      common/
        EmptyState.tsx              # 空态组件
        ErrorState.tsx              # 错误态组件
        LoadingSpinner.tsx          # 加载态
        Pagination.tsx              # 分页
        ConfirmDialog.tsx           # 确认弹窗

    # 页面组件（路由对应）
    pages/
      DashboardPage.tsx             # /dashboard — 项目总览
      ProjectPage.tsx               # /projects/:id — 项目详情
      ImportPage.tsx                # /projects/:id/import — 数据导入
      SchemaPage.tsx                # /projects/:id/schema — 表结构 & 语义配置
      RelationshipsPage.tsx         # /projects/:id/relationships — 表关系
      MetricsPage.tsx               # /projects/:id/metrics — 指标/维度/宏
      AnalysisPage.tsx              # /projects/:id/analysis — 自然语言问答
      TemplatePage.tsx              # /projects/:id/templates — 模板分析
      HistoryPage.tsx               # /projects/:id/history — 分析历史
      SessionPage.tsx               # /projects/:id/session — Agent 会话
      ReportPage.tsx                # /projects/:id/report — 报告管理
      SettingsPage.tsx              # /settings — 全局设置

    # 工具函数
    lib/
      sse.ts                        # SSE 事件解析器
      format.ts                     # 数字/日期格式化
      sql.ts                        # SQL 工具（关键字提取、简化显示）
      cn.ts                         # Tailwind className 合并（clsx + tailwind-merge）
```

---

## 5. 流式策略

### 5.1 Ask 流式（SSE）

```rust
// crates/server/src/streaming/ask_stream.rs

use std::sync::mpsc;
use tokio::sync::oneshot;
use axum::response::sse::{Event, Sse};

pub fn ask_sse_handler(
    state: Arc<AppState>,
    project_id: ProjectId,
    question: String,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::channel::<StreamEvent>();

    // 同步 LLM 调用必须在独立线程执行
    tokio::task::spawn_blocking(move || {
        let repo = state.repo.lock().unwrap();
        let mut ask = AskService::with_analytics(
            &*repo,
            &*state.llm,
            &*state.duckdb,
        );

        ask.ask_project_question_stream(
            project_id,
            &question,
            &mut |event| {
                match event {
                    LlmStreamEvent::Status(s) => {
                        let _ = tx.send(StreamEvent::Status(s));
                    }
                    LlmStreamEvent::TextChunk(t) => {
                        let _ = tx.send(StreamEvent::Text(t));
                    }
                    LlmStreamEvent::SqlReady(sql) => {
                        let _ = tx.send(StreamEvent::Sql(sql));
                    }
                    LlmStreamEvent::ChartSuggestion(chart) => {
                        let _ = tx.send(StreamEvent::Chart(chart));
                    }
                    LlmStreamEvent::ResultReady(result) => {
                        let _ = tx.send(StreamEvent::Result(result));
                    }
                }
            },
        );
        let _ = tx.send(StreamEvent::Done);
    });

    // 同步 channel → 异步 stream → SSE
    Sse::new(stream_from_channel(rx))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
```

### 5.2 导入进度（SSE）

```rust
// crates/server/src/streaming/import_stream.rs

pub fn import_sse_handler(
    state: Arc<AppState>,
    project_id: ProjectId,
    source: ImportSource,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::channel::<ImportProgress>();

    tokio::task::spawn_blocking(move || {
        let repo = state.repo.lock().unwrap();
        let mut service = ProjectService::new(&*repo, &*state.duckdb);

        let result = match source {
            ImportSource::Upload { file_path, table_name } => {
                service.import_file(&table_name, &file_path, &mut |p| {
                    let _ = tx.send(p);
                })
            }
            ImportSource::LocalPath { path, table_name } => {
                service.import_file(&table_name, &path, &mut |p| {
                    let _ = tx.send(p);
                })
            }
        };
        let _ = tx.send(ImportProgress::Done(result));
    });

    Sse::new(stream_from_channel(rx))
}
```

### 5.3 Agent 会话（WebSocket）

复用 `DeterministicAgentRunner::run_turn()`，`Vec<AgentEvent>` 逐条序列化为 JSON 推送：

```json
{"type":"status","step":"classify","message":"正在分析问题..."}
{"type":"status","step":"plan","message":"正在制定计划..."}
{"type":"plan","plan":{...}}
{"type":"tool_started","tool":{"name":"ask_question","args":{...}}}
{"type":"delta","kind":"response","content":"根据分析结果..."}
{"type":"completed","response":{...}}
```

取消通过 `Arc<AtomicBool>` + WebSocket `__cancel__` 消息实现。

---

## 6. 前端路由设计

```
/                                    → DashboardPage（项目列表）
/projects/:id                        → ProjectPage（项目详情/表列表）
/projects/:id/import                 → ImportPage（数据导入）
/projects/:id/schema/:table          → SchemaPage（表结构 + 语义编辑）
/projects/:id/relationships          → RelationshipsPage（表关系）
/projects/:id/metrics                → MetricsPage（指标/维度/宏管理）
/projects/:id/analysis               → AnalysisPage（自然语言问答）
/projects/:id/templates              → TemplatePage（模板分析：漏斗/留存/趋势/拆解）
/projects/:id/history                → HistoryPage（分析历史）
/projects/:id/session/:sessionId     → SessionPage（Agent 会话）
/projects/:id/report                 → ReportPage（报告管理）
/settings                            → SettingsPage（全局设置/模型配置）
```

---

## 7. 多用户/隔离策略

- **v1 本地模式**：单用户，`127.0.0.1:PORT`，无需登录
- **项目隔离**：每个项目独立 DuckDB 文件 + Parquet 目录
- **并发控制**：
  - 读操作（查询/profile）可并发
  - 写操作（import/sync）按项目加 `tokio::sync::Mutex` 串行化
  - `AppRepository` 访问通过全局 `Mutex` 串行化（单用户场景可接受）
- **工作区路径**：`--workspace` CLI 参数或 `GROWTHING_WORKSPACE` 环境变量

---

## 8. 关键数据流

### 8.1 导入 CSV

```
用户操作 → multipart POST /import 或 POST /import-local
→ spawn_blocking 执行 ProjectService.import_file()
→ ImportProgress 回调 → SSE event: progress
→ 完成 → SSE event: done → 前端跳转 Schema 页面
```

**大文件策略**: HTTP upload 适合 <500MB；本地路径输入适合大文件。

### 8.2 自然语言问答

```
用户输入问题 → POST /ask (Accept: text/event-stream)
→ spawn_blocking 执行 AskService.ask_project_question_stream()
→ SSE events:
   status: "正在理解问题..."
   status: "正在生成 SQL..."
   sql: {sql, plan}          → SqlViewer 渲染
   text: "根据结果..."        → 逐字流式展示
   chart: {type, config}     → ChartView 渲染
   result: {AskResult}       → ResultTable 渲染
   done: {}                  → 流结束
```

### 8.3 模板分析

```
用户填写模板参数 → POST /template/funnel
→ 确定性的 Rust 模板引擎生成 SQL（无需 LLM）
→ DuckDB 执行 → 返回结果 + AI 解释
→ 前端渲染：图表 + 表格 + 文字总结
```

### 8.4 Agent 会话

```
用户打开会话页 → WebSocket 连接 ws://.../sessions/:id
→ 用户发送消息 → JSON: {type:"user_message", content:"..."}
→ spawn_blocking 执行 DeterministicAgentRunner::run_turn()
→ AgentEvent 逐条推送 JSON
→ 前端实时渲染：状态、工具调用、回复文本、完成通知
→ 用户可发送 {type:"cancel"} 取消
```

---

## 9. 实施阶段

### Phase 1: 后端基础

- [x] 创建 `crates/server` crate，Cargo.toml 依赖
- [x] `config.rs`：端口、workspace 路径、模型路径
- [x] `state.rs`：`AppState`（Arc 共享）
- [x] `error.rs`：统一错误 → HTTP 响应
- [x] 项目 CRUD 路由（`projects.rs`）
- [x] 表列表 + profile 路由（`tables.rs`）
- [x] 导入路由（`imports.rs`）：multipart + 本地路径，非流式先

### Phase 2: 前端基础

- [x] Vite + React + TypeScript + Tailwind 脚手架
- [x] shadcn/ui 初始化 + 基础组件
- [x] 路由配置（React Router）
- [x] API 客户端层（`api/client.ts` + 各模块）
- [x] TypeScript 类型定义（`types/`）
- [x] 项目列表/创建/删除页面
- [x] 导入页面（文件上传 + 本地路径输入）

### Phase 3: 核心功能集成

- [x] SSE 流式 Ask（后端 `ask_stream.rs` + 前端 `useAskStream.ts`）
- [x] SqlViewer（CodeMirror 6 只读模式）
- [x] ResultTable（TanStack Table + 虚拟滚动）
- [x] ChartView（Recharts 基础图表）
- [x] Schema 页面（表 profile + 语义角色编辑）
- [x] 表关系页面（列表 + 确认 + join path）
- [x] 指标/维度/宏管理页面
- [x] 模板分析（漏斗/留存/趋势/拆解）
- [x] 分析历史页面
- [x] WebSocket Agent 会话
- [x] 报告导出

### Phase 4: 打磨

- [x] 全局错误处理 + 加载态 + 空态
- [x] 响应式布局 + 暗色模式
- [x] 大文件导入 SSE 进度
- [x] 前端 DuckDB-WASM CSV 预览（P2）
- [x] AI 图表推荐（P2）
- [x] 虚拟滚动优化
- [x] PWA 离线支持（可选）

---

## 10. 风险与对策

| 风险 | 对策 |
|------|------|
| `AppRepository` 需要 `&mut self`，共享访问需串行化 | v1 接受 Mutex 串行化；后续可改为连接池 |
| DuckDB `Connection` 非 `Send` | 每次请求新建连接（`open_connection()` 已支持） |
| LLM 推理阻塞 OS 线程 | `spawn_blocking` + 有界线程池；API 模式改为异步 |
| `rusqlite::Connection` 跨线程共享 | 放在 `Arc<Mutex<>>` 中，每次 handler 内临时加锁创建 service |
| 超大 CSV 浏览器上传困难 | 支持本地路径导入作为主路径 |
| SSE EventSource 只支持 GET | 使用 POST + fetch ReadableStream 消费 SSE |
| CodeMirror bundle 较大 | 按需加载（React.lazy），仅加载 SQL 语言包 |

---

## 11. 验证方式

1. **后端单元测试**：`axum::test` 模拟 HTTP 请求
2. **集成测试**：测试 fixture（小型 CSV + 已知 question）走通 import → profile → ask → result
3. **前端组件测试**：Vitest + React Testing Library
4. **E2E 测试**：Playwright 验证完整用户流程
5. **手动验证**：`growthing-server --workspace ./test-workspace` → 浏览器打开 → 走通全流程
