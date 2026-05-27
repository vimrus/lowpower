# LLM Adapter 设计

状态: Draft v5
日期: 2026-05-24

## 1. 目标

`crates/llm` 提供统一的 chat 和 embedding 接口。所有后端通过 OpenAI 兼容协议统一：**远程 API** 或 **本地 llama-server**。

## 2. 统一调用架构

```
用户请求
  │
  ├─ Chat  ────────────────────────────────────────
  │   └─ OpenAiChatClient  → async-openai  → POST /v1/chat/completions
  │        ├─ 远程: https://api.openai.com/v1
  │        └─ 本地: http://127.0.0.1:8080/v1 (llama-server)
  │       Agent: OpenAiAgentPlanner
  │
  └─ Embedding（schema 裁剪）───────────────────────
      └─ ApiEmbeddingProvider → async-openai → POST /v1/embeddings
           ├─ 远程: https://api.openai.com/v1
           └─ 本地: http://127.0.0.1:8080/v1 (llama-server)
```

**关键简化**：不再有 `LocalChatClient`、`LocalEmbeddingProvider`、`ChatClient` enum、`Planner` enum。所有后端统一用 `OpenAiChatClient` + `ApiEmbeddingProvider`，配置不同 URL 即切换。

## 3. 自动检测策略

### Chat 后端选择

`detect_chat_provider()`:
1. API 配置存在 → `OpenAiChatClient(api_url, api_key, model)`
2. `localhost:8080` 可达 → `OpenAiChatClient("http://127.0.0.1:8080/v1", ...)`
3. `models/` 有 GGUF → `spawn_llama_server()` → 等待就绪 → `OpenAiChatClient(...)`
4. 都没有 → 报错

### Embedding 后端选择

`detect_embedding_provider()`:
1. `localhost:8080` 可达 → `ApiEmbeddingProvider(...)`
2. `models/` 有 GGUF → `spawn_llama_server()` → `ApiEmbeddingProvider(...)`
3. 都没有 → 不做 schema 裁剪

## 4. llama-server 管理

`llama-server` 是 llama.cpp 自带的 HTTP 服务，暴露 OpenAI 兼容端点。Growthing 对其生命周期管理：

- **自动启动**：首次调用 `detect_chat_provider` 时，若检测到 GGUF 且无运行中 server，自动 spawn
- **独立运行**：server 进程独立于 Growthing，TUI 退出后继续服务
- **手动管理**：`growthing server start|stop|restart`

```bash
growthing server start     # 启动（自动检测 models/ 下的 GGUF）
growthing server stop      # 停止（POST /v1/shutdown）
growthing server restart   # 重启
```

## 4. Chat 协议

所有 chat 调用共享：
- System prompt: "只输出 JSON，不要输出额外解释。"
- Chat template: ChatML (`<|im_start|>` / `<|im_end|>`)，本地模型未内嵌时自动 fallback
- 输出解析: `protocol_decoder::parse_structured_output` → JSON 优先 → key=value fallback

API chat 调用链路:
```
chat(prompt)
  → 构造 CreateChatCompletionRequest { model, messages, max_tokens }
  → runtime.block_on(client.chat().create(request))
  → POST {api_url}/chat/completions
  → 取 choices[0].message.content
```

本地 chat 调用链路:
```
generate_text(prompt)
  → 加载模型 (OnceLock)
  → 创建 LlamaContext (n_ctx=4096)
  → apply_chat_template_oaicompat
  → tokenize → decode → sample 循环
  → stop 序列检测 (<think>, generation_prompt)
```

## 5. Schema 裁剪

### 流程

```
用户问题
  → EmbeddingProvider.embed_text(question)  → Vec<f32>
  → SQLite schema_embeddings 表加载预存向量
  → cosine top-K 检索
  → build_reduced_schema()
      ├─ Table-First:  表级命中 → 整表全列
      ├─ Column-First: 字段级命中 → 只保留匹配列 + FK 列
      └─ FK 扩展:      补全 join 路径所需列
  → render_catalog_text()  → DDL 格式 prompt
```

### Embedding 预计算

CSV import 成功后自动触发:
```
compute_and_save_embeddings()
  → detect_embedding_provider()
  → provider.compute_schema_embeddings(catalog, relationships)
  → SqliteAppRepository.save_schema_embeddings()
  → 存入 SQLite schema_embeddings 表 (blob 格式)
```

### 向量检索

SQLite blob 存储 + Rust 端暴力 cosine。几百个 schema 元素时 <1ms，不引入外部向量库。

## 6. 语义分析与置信度沟通

### 分层沟通策略

语义分析结果按置信度分层处理，设计给 Web UI 浮动确认组件使用：

| 置信度 | 策略 | 存储状态 |
|--------|------|----------|
| >0.9 | 直接采用，记录依据 | `confirmed` |
| 0.6-0.9 | 采用但标注"推测" | `pending` + evidence |
| <0.6 | 阻断提问，给出 2-3 个候选 | `pending` |

### 存储设计

分析结果存入 `table_insights` 表：

```sql
CREATE TABLE table_insights (
    id              TEXT PRIMARY KEY,
    project_id      TEXT NOT NULL,
    table_name      TEXT NOT NULL,
    column_name     TEXT,           -- 可空，表级洞察
    insight_type    TEXT NOT NULL,  -- 'semantic_role', 'relationship', 'data_quality', 'trend', 'anomaly'
    confidence      REAL NOT NULL,  -- 0.0 ~ 1.0
    content         TEXT NOT NULL,  -- 人类可读洞察文本
    evidence        TEXT NOT NULL,  -- 推断依据
    status          TEXT NOT NULL DEFAULT 'pending'  -- 'confirmed', 'pending', 'dismissed'
);
```

### Web UI 使用方式

```
SELECT * FROM table_insights
WHERE project_id = ? AND table_name = ? AND status = 'pending'
ORDER BY confidence DESC
```

高置信度（>0.9）的自动 `confirmed`，中低置信度的以浮动组件展示给用户确认。

### 用户反馈沉淀

用户确认或纠正的结果存入 `user_hints` 表，作为跨会话复用的上下文：

```sql
CREATE TABLE user_hints (
    id                TEXT PRIMARY KEY,
    table_name        TEXT,
    column_name       TEXT,
    hint_type         TEXT,     -- 'semantic_override', 'data_caveat', 'relationship', 'preference'
    content           TEXT,     -- 用户原话或系统归纳
    evidence_strength TEXT,     -- 'confirmed', 'user_stated', 'inferred_from_correction'
);
```

每次分析前，先查询 `user_hints` 注入 LLM 上下文，用户的纠正持续生效。

## 7. 模型能力边界

LLM 可做:
- 理解自然语言 message，分类问题类型
- 生成结构化分析计划（目标、数据、工具、风险）
- 对计划做 self-critique 和纠偏
- 抽取候选指标、维度、时间范围和过滤条件
- 发现明显歧义和缺失槽位
- 将错误格式重写为指定协议
- 推断导入表名和字段语义候选
- 基于已验证结果生成回答候选

LLM 不可做:
- 直接生成最终用户可见答案并绕过渲染器
- 绕过 SQL 校验
- 隐式确认字段语义 / 创建 join 关系 / 修改指标口径
- 在 JSON 解析失败后继续执行
- 控制 agent loop 的终止条件、预算或工具权限

## 8. ask 调用序列

单次 ask 触发的 LLM 调用:

| 步骤 | 调用 | 说明 |
|------|------|------|
| classify_question | 1 次 | 分类问题类型 (analysis / catalog_request / ...) |
| generate_sql_draft | 1 次 | 生成候选 SQL |
| repair_sql_draft（如需要） | 0-2 次 | SQL 校验失败时修复 |
| verify_query_intent | 1 次 | 复核 SQL 是否匹配用户意图 |
| **总计** | **3-5 次** | |

## 9. 错误处理

- API 不可达: 返回 `CoreError::Llm("API error: ...")`
- 本地模型文件不存在: 返回 `CoreError::Llm("model file not found: ...")`
- Chat template 缺失: 自动 fallback 到硬编码 ChatML 模板
- JSON 解析失败: 先 repair，仍失败则程序降级或追问
- Schema embedding 未计算: ask 时降级为全量 catalog

## 10. 配置存储

workspace 级 `app_metadata` 表:

| key | 说明 |
|-----|------|
| `api_url` | OpenAI 兼容 API base URL |
| `api_key` | 加密存储（XOR + base64） |
| `chat_model` | chat 模型名 |
| `embedding_model` | embedding 模型名 |

`growthing init` 时交互式填写，所有 project 共用。

## 11. 测试

- 解析测试: 不加载模型，测试 prompt 构建、输出解析、协议容错
- 本地模型测试: `#[ignore]`，`GROWTHING_TEST_MODEL_PATH` 环境变量启用
- API 测试: `#[ignore]`，需要有效 API 配置
