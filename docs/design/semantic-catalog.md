# Metadata Catalog 与语义层设计

状态: Draft v1
日期: 2026-05-21

## 1. 目标

语义层把未知结构的用户数据转为可验证的分析 catalog。它不假设用户一定有 `user_id`、`event_name`、`created_at`，而是通过画像建议和用户确认建立分析所需语义。

## 2. Catalog 内容

Catalog 包含:

- 项目内所有 DuckDB 表。
- 表字段、类型、画像。
- 用户确认的字段语义。
- 指标定义和版本。
- 维度定义。
- 表关系和 join path。
- 已启用行业模板和绑定配置。

Catalog 是 project 资产，不属于 session。TUI 或 Web session 中可以产生临时建议和草稿，但只有用户确认后才写入 project 级 catalog。

## 3. 字段语义

角色:

- `SubjectId`: 主体 ID，例如用户、账号、设备、订单。
- `Time`: 时间字段。
- `Behavior`: 行为字段，例如事件名、页面、功能、动作。
- `State`: 状态字段，例如订单状态、工单状态。
- `NumericMeasure`: 数值指标字段。
- `CategoricalDimension`: 分类维度。
- `Unknown`: 未确认。

语义建议依据:

- 字段名关键词。
- DuckDB 类型。
- 空值率。
- 估算基数。
- Top values。
- 时间范围。
- 行业模板字段提示。

规则:

- 建议不是事实，关键语义必须用户确认。
- LLM 可以辅助解释建议原因，但不能直接把建议标成确认。
- 漏斗和留存必须有确认的主体 ID 和时间字段。

## 4. 指标和维度

指标定义:

- `key`
- `display_name`
- `expression`
- `filters`
- `time_field`
- `default_grain`
- `version`
- `description`

维度定义:

- `key`
- `display_name`
- `source_table`
- `source_column`
- `description`

版本规则:

- 指标表达式变更创建新版本。
- 历史分析保存使用的指标版本。
- 报告展示指标口径。

## 5. 表关系与 Join Path

关系字段:

- 左表、左字段。
- 右表、右字段。
- join 类型: `inner`、`left`。
- 基数: `one_to_one`、`one_to_many`、`many_to_one`、`many_to_many`。
- 描述。
- 是否用户确认。

join 建议依据:

- 字段名相似度。
- 字段类型兼容。
- 基数估计。
- 样本值重合度。
- 行业模板提示。

join path 规则:

- 跨表分析只能使用已确认关系。
- 多条 path 可用时必须有选择原因。
- 无法自动选择时要求用户指定。
- many-to-many 只产生 warning，不阻断。

## 6. 数据流

导入后:

```text
DuckDB schema/profile
  -> SQLite tables/columns
  -> CatalogService.build
  -> Semantic suggestion
  -> CLI semantic list
  -> User confirm
  -> SQLite semantic_roles
```

关系确认:

```text
CatalogService.suggest_relationships
  -> CLI relation list
  -> User confirm
  -> SQLite relationships
  -> JoinPathResolver
```

分析前:

```text
AnalysisService
  -> resolve project_key
  -> load project confirmed catalog
  -> validate semantic roles
  -> resolve join path
  -> build SQL or block
```

Session 中的语义草稿:

```text
TUI/Web session
  -> LLM suggests semantic draft
  -> session_events records draft
  -> user confirms
  -> CatalogService writes project semantic_roles
```

## 7. 错误处理

- 缺主体 ID: `MissingSemanticRole(subject_id)`。
- 缺时间字段: `MissingSemanticRole(time)`。
- 跨表无关系: `UnconfirmedRelationship` 或 `NoJoinPath`。
- 多路径冲突: `AmbiguousJoinPath`。
- many-to-many: warning，不是 error。
- project 不存在或已软删除: 阻断语义和分析操作。
- session 草稿未确认: 不参与正式分析。

## 8. 测试

必须覆盖:

- 无标准字段名也能保存 catalog。
- 字段建议不会自动确认。
- 缺主体 ID 阻断漏斗。
- 缺时间字段阻断留存。
- 未确认关系阻断跨表 SQL。
- many-to-many 输出 warning。
- 多 join path 返回歧义错误。
- session 草稿不会自动影响 project catalog。
- 用户确认后 session 草稿可以发布为 project 语义。
