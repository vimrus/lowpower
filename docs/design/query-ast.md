# SQL-first 查询计划设计

状态: Draft v2
日期: 2026-05-22

## 1. 目标

`ask` 和 TUI 中的自然语言分析入口，第一版采用 SQL-first 路线:

- LLM 先根据用户问题和当前项目 catalog 生成只读 SQL 草案。
- Rust 程序解析 SQL、校验 schema 和语义、必要时回传错误让 LLM 修复。
- 程序把通过校验的 SQL AST 归一化为查询步骤摘要。
- 使用全新上下文让 LLM 只判断“查询步骤是否符合原始意图”。
- 通过复核后再执行 SQL。
- 模板只负责解释结果，不负责决定 SQL 结构。

本设计覆盖:

- 单表聚合。
- 多表 join。
- 常见分组统计。
- 漏斗和留存的 SQL 化表达。
- 只读 CTE。

本设计不做:

- 让 LLM 直接输出最终用户答案并绕过执行层。
- 让用户手写 SQL。
- 让 LLM 输出自定义 DSL 或业务 AST 再由程序翻译。
- 绕过 catalog、relationship、readonly 和语义校验。
- 支持窗口函数、集合操作或复杂嵌套子查询。

## 2. v1 SQL 子集

第一版只允许安全只读子集:

- `SELECT`
- `WITH`
- `FROM`
- `JOIN`
- `WHERE`
- `GROUP BY`
- `HAVING`
- `ORDER BY`
- `LIMIT`

第一版明确禁止:

- `INSERT` / `UPDATE` / `DELETE` / `CREATE` / `DROP` / `ALTER`
- `UNION` / `INTERSECT` / `EXCEPT`
- 窗口函数
- 相关子查询
- 深层嵌套子查询
- 数据库扩展调用和外部文件读写

限制原因:

- 减少 4B 级本地模型在 SQL 生成上的失控面。
- 把程序校验器控制在可实现范围内。
- 保证错误能稳定回传给 LLM 修复。

## 3. 核心原则

- SQL 是 LLM 输出给程序的候选草案，不是可直接执行的命令。
- 程序必须对每次 LLM 输出做解析、校验和只读保护。
- 校验错误要结构化回传给 LLM，而不是用自由文本重试。
- 意图复核必须使用新上下文，不带前面生成和修复历史。
- 结果解释和 SQL 规划严格解耦。

## 4. 顶层流程

```text
用户问题
  -> ContextReducer
  -> SqlDraftPrompt
  -> LLM 生成 SQL 草案
  -> SqlParser
  -> SqlSubsetGuard
  -> SchemaValidator
  -> RelationshipValidator
  -> DuckDbPrepareOrExplain
  -> RepairFeedbackBuilder
  -> LLM 修复 SQL
  -> 再校验
  -> AstNormalizer
  -> IntentVerificationPrompt(新上下文)
  -> LLM 意图复核
  -> ExecuteSql
  -> ResultInterpreter
  -> Renderer
```

## 5. 组件职责

### 5.1 `SqlDraftGenerator`

输入:

- 用户原问题。
- 最小化后的 catalog。
- 已确认关系。
- 必要的只读规则。

输出:

- 一段 SQL 字符串。

约束:

- 只能输出一个 SQL 语句。
- 默认鼓励使用 CTE，而不是深层子查询。
- 不输出解释，不输出 Markdown，不输出 JSON。

### 5.2 `SqlParser`

职责:

- 使用 SQL parser 把 SQL 字符串转成 AST。
- 在 parser 阶段直接阻断语法错误。

建议实现:

- `sqlparser-rs`

### 5.3 `SqlSubsetGuard`

职责:

- 校验 AST 是否落在允许的 SQL 子集内。
- 阻断非只读语句和不支持的节点。

典型阻断:

- 出现非 `SELECT` 语句。
- 出现窗口函数。
- 出现 `UNION`。
- 出现不允许的子查询深度。

### 5.4 `SchemaValidator`

职责:

- 校验表存在。
- 校验字段存在。
- 校验别名引用。
- 校验聚合和 `GROUP BY` 合法性。
- 校验比较运算两侧类型是否兼容。

### 5.5 `RelationshipValidator`

职责:

- 跨表查询只能走已确认 join path。
- 如果 SQL 中的 join 条件与已确认关系不一致，返回可修复错误。
- many-to-many 不阻断执行，但要记录 warning。

### 5.6 `DuckDbPrepareOrExplain`

职责:

- 使用 DuckDB 做最终语义兜底。
- 捕获 parser 之外的真实数据库报错。

用途:

- 类型不兼容。
- 函数不存在。
- SQL 方言细节不匹配。

### 5.7 `RepairFeedbackBuilder`

职责:

- 把程序校验结果压缩成短、机器友好的错误列表。
- 明确告诉 LLM 保持原意，只修 SQL。

示例:

```text
ERRORS:
- table `department` not found; candidates: departments, employee_departments
- column `blood_pressure` not found in table `checkups`; candidates: systolic_pressure, diastolic_pressure
- query uses UNION, which is not allowed in v1

TASK:
Return one SQL statement only. Keep the same user intent.
```

### 5.8 `AstNormalizer`

职责:

- 把通过校验的 SQL AST 转成标准化步骤摘要。
- 用于意图复核和后续 renderer 解释链路。

示例:

```text
scan 体检表
join 员工表 on 体检表.员工id = 员工表.id
join 部门表 on 员工表.部门id = 部门表.id
filter 收缩压 > 140
group by 部门名称
count rows
```

### 5.9 `IntentVerifier`

职责:

- 使用全新上下文，只输入“原始问题 + 标准化步骤摘要 + 必要 catalog 摘要”。
- 判断 SQL 是否与用户意图一致。

输出建议:

```json
{"match":true,"reason":"","needs_clarification":false,"question":""}
```

复核失败时:

- 返回澄清问题。
- 或返回“查询跑偏”并进入新一轮 SQL 生成。

## 6. LLM 协议

第一版 LLM 调用分三类:

### 6.1 SQL 草案生成

输入:

- 用户问题。
- 表和字段清单。
- 已确认关系。
- v1 SQL 子集规则。

输出:

- 单条 SQL 字符串。

### 6.2 SQL 修复

输入:

- 用户问题。
- 上一版 SQL。
- 程序结构化错误。
- 同一套 catalog 和 SQL 子集规则。

输出:

- 单条修复后的 SQL 字符串。

规则:

- 只能修 SQL，不改问题目标。
- 不能引入 catalog 中不存在的表和字段。

### 6.3 意图复核

输入:

- 用户原问题。
- 标准化步骤摘要。
- 最小 catalog 摘要。

输出:

```json
{"match":true,"reason":"","needs_clarification":false,"question":""}
```

注意:

- 必须新开上下文。
- 不带入 SQL 草案和 repair 历史。

## 7. 校验与修复循环

固定循环:

```text
LLM SQL 草案
  -> Parse
  -> SQL 子集校验
  -> Schema 校验
  -> Relationship 校验
  -> DuckDB 语义兜底
  -> 如果失败则构造修复反馈
  -> LLM 修复 SQL
  -> 再校验
```

建议预算:

- `max_sql_draft_rounds`: 1
- `max_sql_repair_rounds`: 2
- `max_total_sql_attempts`: 3

超过预算后:

- 如果是语法或 schema 错误，直接返回失败和阻断原因。
- 如果是业务歧义，例如“血压高”阈值不明，返回澄清。

## 8. “血压高人数” 例子

用户问题:

```text
每个部门血压高的人数
```

catalog:

- `departments`
- `employees`
- `checkups`

confirmed relationships:

- `employees.department_id = departments.id`
- `checkups.employee_id = employees.id`

LLM 可能先给出:

```sql
SELECT d.name, COUNT(*) AS high_bp_count
FROM checkups c
JOIN employees e ON c.employee_id = e.id
JOIN departments d ON e.department_id = d.id
WHERE c.systolic_pressure > 140
GROUP BY d.name
ORDER BY high_bp_count DESC
LIMIT 50
```

程序如何处理:

- parser 校验语法。
- schema 校验表和字段。
- relationship 校验 join 是否走已确认关系。
- 如果 `systolic_pressure > 140` 属于模型自行假设，意图复核阶段会识别“血压高阈值未在问题中明确”。

此时程序应优先返回澄清，而不是偷偷执行:

```text
你说的“血压高”是指收缩压大于 140、舒张压大于 90，还是使用你们项目已有的高血压判定字段？
```

关键点:

- “人数” 不需要模板匹配，SQL 里的 `COUNT(*)` 已经表达了意图。
- “血压高”的阈值问题不是 AST 槽位问题，而是业务定义缺失，应该由复核器或规则层触发澄清。

## 9. Rust 内部表示

第一版不需要先定义业务 AST，再把自然语言翻译进去。内部只需要三种表示:

- `SqlQueryText`
- `ValidatedSqlAst`
- `NormalizedQueryPlan`

### 9.1 `ValidatedSqlAst`

用途:

- 保存 parser 成功且通过子集校验后的 AST。
- 供 schema 校验、relationship 校验和执行使用。

### 9.2 `NormalizedQueryPlan`

用途:

- 把 AST 降维为可读、可比较、可测试的步骤表示。

建议字段:

- `scans`
- `joins`
- `filters`
- `aggregations`
- `groupings`
- `orderings`
- `limit`

这里允许 Rust 内部嵌套结构，但不要求 LLM 直接生成。

## 10. 实现建议

建议组合:

- `sqlparser-rs`: 负责 parse 和 AST 遍历。
- Growthing 自己的 validator: 负责 SQL 子集、catalog 和 relationship 校验。
- DuckDB `EXPLAIN` 或 prepare: 负责数据库真实语义兜底。

不建议第一版引入:

- 自定义查询 DSL。
- 通用 SQL 优化器。
- 让 LLM 生成嵌套 JSON AST。

## 11. 错误处理

必须区分:

- `SyntaxError`: SQL 语法不合法。
- `UnsupportedSql`: 超出 v1 SQL 子集。
- `UnknownTable`
- `UnknownColumn`
- `InvalidJoinPath`
- `InvalidAggregation`
- `TypeMismatch`
- `IntentMismatch`
- `ClarificationRequired`

原则:

- 程序错误要返回结构化代码和短文本。
- 不把数据库原始长报错直接暴露给用户。
- 调试模式可保留原始 SQL 和原始错误。

## 12. 测试

必须覆盖:

- 合法单表聚合 SQL。
- 合法多表 join SQL。
- 非法语法。
- 非法表名和字段名。
- 非法 `GROUP BY`。
- 未确认 join path。
- many-to-many warning。
- 不允许的 SQL 节点，例如 `UNION`、窗口函数。
- SQL 修复成功。
- SQL 修复失败。
- 意图复核命中。
- 意图复核要求澄清。

真实模型测试:

- 默认不跑。
- 通过 `#[ignore]` 或环境变量单独开启。
