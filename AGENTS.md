# Growthing

本地 AI 驱动的数据产品，面向产品数据运营场景，帮助用户在本地数据上完成指标分析、归因探索和结论发现。

## 技术栈

- **语言**: Rust (edition 2024)
- **应用数据库**: SQLite（`rusqlite` bundled），存储 workspace 元数据、项目配置、schema 画像、语义角色、表关系、分析历史、session 事件
- **分析引擎**: DuckDB（`duckdb-rs`），数据以 Parquet 格式存储在 `data/<project_id>/tables/<table>/*.parquet`，DuckDB 表为 VIEW over Parquet glob
- **AI 模型**: 支持 API（OpenAI 兼容，`async-openai`）和本地模型（`llama-server` + GGUF），所有后端通过 `OpenAiChatClient` 统一调用。本地模型推荐 Qwen3-4B-Instruct-2507 / Gemma 4 E4B GGUF
- **向量存储**: Schema embedding 存 SQLite blob，Rust 端 cosine 检索；未来数据分析向量走 DuckDB VSS

## 目录结构

```
growthing/
  AGENTS.md
  Cargo.toml              # workspace
  crates/
    core/                 # 领域模型、trait 定义、应用服务（不依赖任何 adapter）
    sqlite/               # SQLite 实现 AppRepository
    duckdb/               # DuckDB 实现 AnalyticsEngine
    llm/                  # LLM adapter（API client + llama-server 管理 + embedding）
    cli/                  # CLI 入口、命令、测试
    tui/                  # TUI 交互界面
    server/               # Web 后端（Axum REST/SSE/WS API）
  web/                    # Web 前端（React + TypeScript + Tailwind CSS）
  docs/
    design/               # 设计文档
    product-spec-draft.md # 产品规格
```

## 关键架构决策

- **Core 不依赖 adapter**: `crates/core` 只定义 trait，`sqlite`/`duckdb`/`llm` 实现，`cli` 组装
- **SQL-first**: 自然语言 → LLM 生成 SQL → 校验 → 执行 → 解释，不是 LLM 直接分析数据
- **Parquet 存储**: DuckDB 数据落地为 Parquet 文件，删除数据只需删除目录
- **Schema 裁剪**: Embedding → cosine top-K → Column-First + FK 扩展 → 精简 DDL prompt
- **双后端统一**: Chat 和 Embedding 统一通过 `OpenAiChatClient` + `ApiEmbeddingProvider`，对接远程 API 或本地 `llama-server`
- **llama-server 管理**: 自动检测启动，`growthing server start|stop|restart` 手动管理
- **Web 入口**: `crates/server`（Axum + SSE/WebSocket）复用 core 应用服务；`web/`（React SPA）通过 REST/SSE 通信
- **三入口统一**: CLI、TUI、Web 共享同一套 core 服务（ProjectService / AskService / SemanticService / ReportService）
