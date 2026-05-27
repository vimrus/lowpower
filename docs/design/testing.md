# 测试策略

状态: Draft v2
日期: 2026-05-21

## 1. 目标

测试要保证 core 业务规则、SQLite 持久化、DuckDB 查询安全、CLI 主流程和报告输出稳定。默认测试不能依赖网络或真实模型。

## 2. 默认门禁

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
```

## 3. Core 单元测试

使用 fake repository、fake analytics、fake llm。

覆盖:

- workspace 初始化和重复 init 阻断。
- project create/list/delete/purge。
- project key 到 project id 解析。
- session 创建、事件追加和结束。
- 导入请求校验。
- 语义缺失阻断。
- 未确认关系阻断。
- many-to-many warning。
- SQL 安全校验失败不执行。
- LLM parse 失败不生成结果。

## 4. SQLite 测试

使用临时目录和真实 SQLite 文件。

覆盖:

- migration 幂等。
- `app.db` application id 和 metadata 校验。
- workspace init round-trip。
- project round-trip。
- project soft delete 和 purge 状态。
- project data file mapping round-trip。
- session/session_events round-trip。
- data source round-trip。
- table/column/profile round-trip。
- semantic role round-trip。
- relationship round-trip。
- analysis/report round-trip。

## 5. DuckDB 测试

使用测试 fixture CSV。

覆盖:

- 初始化。
- CSV 导入。
- schema scan。
- profile。
- readonly SELECT。
- unsafe SQL 拒绝。
- 返回行数限制。

## 6. CLI Smoke Test

每条主链至少一个 smoke:

- `init`
- `growthing` 工作区校验。
- `create`
- `list`
- `delete`
- `import`
- `profile`
- `semantic confirm`
- `relation confirm`
- `analyze trend`
- `report export`

`ask` smoke 默认使用 fake LLM，不加载真实模型。

新增 CLI 行为必须覆盖:

- 空目录 `growthing init` 成功。
- 已初始化目录重复 `growthing init` 失败。
- 非工作区执行普通命令失败。
- `import <csv> --project <key>` 未传 `--table` 时能推断表名。
- `tui --project <key>` 创建 session。

## 7. LLM 测试

默认:

- fake LLM。
- 单 JSON 提取。
- JSON 外噪声失败。
- prompt input 压缩。
- 意图分析循环。
- 程序评分覆盖模型自评。
- 修复失败后的追问或降级。
- grounding validator。
- timeout/cancel。
- 错误路径。

真实模型:

- `#[ignore]`。
- 需要 `GROWTHING_TEST_MODEL_PATH`。
- 不进入默认 CI。
- 至少保留两条 smoke:
  - 推荐本地模型（Qwen3-4B-Instruct-2507 / Gemma 4 E4B GGUF）

## 8. TUI 测试

覆盖:

- system error 不再卡死。
- 失败 turn 能回到 `Idle`。
- 输入框固定底部。
- staged event 顺序稳定。
- `message.assistant.delta` 只来自 renderer。

## 9. 场景评测

新增离线评测集，用于评估本地小模型在程序辅助架构下的稳定性。

至少覆盖:

- 表名判断
- 趋势
- 维度拆解
- 漏斗
- 留存
- 开放式问题
- 信息不足
- 高风险追问

评测指标:

- JSON 合法率
- repair 成功率
- 程序降级率
- grounding 命中率
- 平均耗时
- token 数
- 降级率
- 用户可见错误率

## 10. 性能测试

不放进默认单测。

脚本:

- CSV 导入耗时。
- profile 耗时。
- 常见聚合查询耗时。
- 100M+ 行模拟或外部数据集基准。

输出:

- 导入速度。
- profile 阶段耗时。
- 查询耗时。
- 峰值内存。
