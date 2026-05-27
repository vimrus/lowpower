# 报告与 Markdown 导出设计

状态: Draft v1
日期: 2026-05-21

## 1. 目标

报告模块把分析结果保存为可复用片段，并导出为 Markdown。报告必须保留问题、口径、SQL、结果和结论证据。

## 2. 报告片段

字段:

- `id`
- `analysis_id`
- `project_id`
- `session_id`
- `analysis_type`
- `issue`
- `analysis_plan`
- `metric_scope`
- `sql`
- `results`
- `conclusion`
- `facts`
- `interpretations`
- `hypotheses`
- `next_steps`
- `warnings`
- `sort_key`
- `created_at`

## 3. Markdown 结构

```markdown
# 报告标题

## 问题

## 分析计划

## 指标口径

## SQL

## 结果

## 结论

### 数据支持

### 解释

### 假设

### 下一步

## 警告
```

## 4. 规则

- Markdown 不依赖应用也能阅读核心结论。
- 不写本机绝对路径，除非用户显式要求。
- SQL 必须包含。
- `metric_scope` 在存在 metric/dimension definition 时包含对应 snapshot；未定义时允许为空字符串或仅保留当前分析口径摘要。
- many-to-many 风险必须包含。
- 样本量不足或结果截断必须标注。

## 5. 数据流

```text
AnalysisService completed
  -> ReportService.create_fragment
  -> SQLite report_fragments
  -> CLI report export
  -> MarkdownRenderer
```

## 6. 测试

必须覆盖:

- 单片段 Markdown 渲染。
- 多片段排序。
- SQL 存在，且有 definition 时指标口径 snapshot 可回放。
- warning 渲染。
- snapshot test。
