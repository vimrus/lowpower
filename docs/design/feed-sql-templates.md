# Feed 卡片生成 SQL 模板设计

状态: Draft v1
日期: 2026-05-24

## 1. 设计原则

- **参数化，非字符串拼接**：所有 SQL 模板使用占位符，运行时绑定安全参数
- **标识符安全引用**：表名、列名使用 DuckDB 的双引号 `"` 转义，防止注入
- **优雅降级**：数据不足时返回空结果或降级结果，不报错
- **统计量前置**：SQL 内完成统计计算（z-score、回归、相关性），Rust 侧只做结果提取和文案生成
- **单一 SQL 语句**：每个卡片类型一条 SQL，不拆多条往返，减少 DuckDB 调用次数

## 2. Rust 接口设计

### 2.1 CardGenerator trait

```rust
use duckdb::Connection;
use std::sync::Arc;

/// 卡片生成器 trait，每个卡片类型实现一个生成器
#[async_trait::async_trait]
pub trait CardGenerator: Send + Sync {
    /// 生成器标识
    fn card_type(&self) -> CardType;

    /// 支持的时间粒度
    fn supported_granularities(&self) -> Vec<TimeGranularity>;

    /// 生成候选卡片。返回空 Vec 表示无新发现。
    async fn generate(
        &self,
        conn: &Connection,
        metric: &MetricDef,
        params: &GenerationParams,
    ) -> Result<Vec<CandidateCard>>;
}

/// 生成参数
pub struct GenerationParams {
    pub time_granularity: TimeGranularity,
    pub time_column: String,         // 已确认的时间字段
    pub time_range: TimeRange,       // 分析时间范围
    pub dimension_columns: Vec<String>, // 可选的维度列
    pub config: Arc<FeedConfig>,
}
```

### 2.2 SqlTemplate 基础设施

```rust
/// 参数化 SQL 模板
pub struct SqlTemplate {
    template: String,
    params: Vec<SqlParam>,
}

pub enum SqlParam {
    /// 标识符（表名、列名），需双引号转义
    Identifier(String),
    /// 标识符列表
    IdentifierList(Vec<String>),
    /// 数值（已校验，安全拼接）
    Number(f64),
    /// 整数值
    Int(i64),
}

impl SqlTemplate {
    /// 从模板文件加载，或使用内置 const
    pub fn new(template: impl Into<String>) -> Self { ... }

    /// 绑定一个标识符参数 {0}, {1}, ...
    pub fn bind_ident(mut self, ident: &str) -> Self { ... }

    /// 绑定数值参数
    pub fn bind_number(mut self, val: f64) -> Self { ... }

    /// 构建最终 SQL 字符串
    /// 标识符用双引号包裹并转义内部双引号
    /// 数值在绑定前已经过范围校验
    pub fn build(self) -> String { ... }
}
```

使用示例：

```rust
let sql = SqlTemplate::new(ANOMALY_DAILY_SQL)
    .bind_ident("sales")           // {0}: 表名
    .bind_ident("order_amount")    // {1}: 指标列
    .bind_ident("created_at")      // {2}: 时间列
    .bind_number(2.0)              // {3}: z-score 阈值
    .bind_int(30)                  // {4}: 基线天数
    .bind_int(7)                   // {5}: 最小样本量
    .build();
```

### 2.3 结果类型

每个卡片类型返回自己的强类型结果，不返回通用 `Vec<HashMap>`：

```rust
/// 异常检测结果
pub struct AnomalyResult {
    pub current_value: f64,
    pub baseline_mean: f64,
    pub baseline_std: f64,
    pub z_score: f64,
    pub direction: AnomalyDirection,  // Spike / Drop
    pub sample_size: i64,
    pub dimension_value: Option<String>,  // 如果有维度钻取
}

/// 趋势检测结果
pub struct TrendResult {
    pub slope: f64,
    pub r_squared: f64,
    pub intercept: f64,
    pub direction: TrendDirection,  // Upward / Downward / Flat
    pub change_pct: f64,
    pub window_days: i64,
    pub p_value: Option<f64>,
}

/// 维度拆解结果
pub struct BreakdownResult {
    pub dimension_name: String,
    pub top_entries: Vec<BreakdownEntry>,
    pub others_total: Option<f64>,
    pub others_pct: Option<f64>,
    pub concentration_ratio: f64,  // Top 3 占比
}

pub struct BreakdownEntry {
    pub label: String,
    pub value: f64,
    pub percentage: f64,
}

/// 关联发现结果
pub struct CorrelationResult {
    pub metric_a: String,
    pub metric_b: String,
    pub correlation: f64,
    pub best_lag_days: i64,         // 最佳滞后天数（0 = 同期）
    pub lag_correlations: Vec<(i64, f64)>,  // (lag_days, corr)
    pub sample_size: i64,
}

// ... 其余类型类似
```

## 3. SQL 模板详情

### 3.1 异常检测 (Anomaly)

#### 日粒度 — 每小时执行

对比今天到当前时刻的累计 vs 过去 N 天同时段累计分布。

```sql
WITH baseline AS (
    SELECT
        AVG(daily_val) AS mean_val,
        STDDEV_SAMP(daily_val) AS std_val,
        COUNT(*) AS sample_n
    FROM (
        SELECT
            DATE_TRUNC('day', "{2}") AS dt,
            SUM("{1}") AS daily_val
        FROM "{0}"
        WHERE "{2}" >= CURRENT_DATE - INTERVAL '{4} days'
          AND "{2}" < DATE_TRUNC('day', CURRENT_TIMESTAMP)
          AND EXTRACT(HOUR FROM "{2}") <= EXTRACT(HOUR FROM CURRENT_TIMESTAMP)
        GROUP BY DATE_TRUNC('day', "{2}")
    ) sub
    HAVING COUNT(*) >= {5}
),
current_val AS (
    SELECT
        COALESCE(SUM("{1}"), 0) AS val
    FROM "{0}"
    WHERE "{2}" >= DATE_TRUNC('day', CURRENT_TIMESTAMP)
      AND EXTRACT(HOUR FROM "{2}") <= EXTRACT(HOUR FROM CURRENT_TIMESTAMP)
)
SELECT
    cv.val                                           AS current_value,
    ROUND(bl.mean_val, 4)                            AS baseline_mean,
    ROUND(bl.std_val, 4)                             AS baseline_std,
    ROUND((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0), 4) AS z_score,
    CASE WHEN cv.val > bl.mean_val THEN 'spike' ELSE 'drop' END AS direction,
    bl.sample_n                                      AS sample_size
FROM current_val cv, baseline bl
WHERE bl.sample_n IS NOT NULL
  AND ABS((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0)) >= {3};
```

参数绑定：
```
{0} = 表名（identifier 转义）
{1} = 指标列名（identifier 转义）
{2} = 时间列名（identifier 转义）
{3} = z_score_threshold（默认 2.0）
{4} = baseline_days（默认 30）
{5} = min_sample_size（默认 7）
```

#### 日粒度 — 多维下钻

在异常发现后，对维度值逐一下钻，找驱动因素：

```sql
WITH baseline AS (
    SELECT
        "{3}",
        AVG(daily_val) AS mean_val,
        STDDEV_SAMP(daily_val) AS std_val
    FROM (
        SELECT
            "{3}",
            DATE_TRUNC('day', "{2}") AS dt,
            SUM("{1}") AS daily_val
        FROM "{0}"
        WHERE "{2}" >= CURRENT_DATE - INTERVAL '{5} days'
          AND "{2}" < DATE_TRUNC('day', CURRENT_TIMESTAMP)
        GROUP BY "{3}", DATE_TRUNC('day', "{2}")
    ) sub
    GROUP BY "{3}"
    HAVING COUNT(*) >= {6}
),
current_val AS (
    SELECT
        "{3}",
        SUM("{1}") AS val
    FROM "{0}"
    WHERE "{2}" >= DATE_TRUNC('day', CURRENT_TIMESTAMP)
    GROUP BY "{3}"
)
SELECT
    cv."{3}"                                             AS dimension_value,
    ROUND(cv.val, 4)                                      AS current_value,
    ROUND(bl.mean_val, 4)                                 AS baseline_mean,
    ROUND((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0), 4) AS z_score
FROM current_val cv
JOIN baseline bl ON cv."{3}" = bl."{3}"
WHERE ABS((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0)) >= {4}
ORDER BY z_score DESC
LIMIT {7};
```

#### 周粒度 — 每日凌晨执行

```sql
WITH baseline AS (
    SELECT
        AVG(weekly_val) AS mean_val,
        STDDEV_SAMP(weekly_val) AS std_val,
        COUNT(*) AS sample_n
    FROM (
        SELECT
            DATE_TRUNC('week', "{2}") AS wk,
            SUM("{1}") AS weekly_val
        FROM "{0}"
        WHERE "{2}" >= CURRENT_DATE - INTERVAL '{4} weeks'
          AND "{2}" < DATE_TRUNC('week', CURRENT_DATE)
        GROUP BY DATE_TRUNC('week', "{2}")
    ) sub
    HAVING COUNT(*) >= {5}
),
current_val AS (
    SELECT
        COALESCE(SUM("{1}"), 0) AS val
    FROM "{0}"
    WHERE "{2}" >= DATE_TRUNC('week', CURRENT_DATE)
)
SELECT
    cv.val        AS current_value,
    bl.mean_val   AS baseline_mean,
    bl.std_val    AS baseline_std,
    ROUND((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0), 4) AS z_score,
    CASE WHEN cv.val > bl.mean_val THEN 'spike' ELSE 'drop' END AS direction,
    bl.sample_n   AS sample_size
FROM current_val cv, baseline bl
WHERE bl.sample_n IS NOT NULL
  AND ABS((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0)) >= {3};
```

月粒度、年粒度结构与周粒度相同，仅 `DATE_TRUNC` 粒度和 INTERVAL 单位不同。通过模板参数 `{granularity}` 统一生成：

```rust
fn build_anomaly_sql(granularity: TimeGranularity) -> &'static str {
    match granularity {
        TimeGranularity::Daily => ANOMALY_DAILY_SQL,
        TimeGranularity::Weekly => ANOMALY_WEEKLY_SQL,
        TimeGranularity::Monthly => ANOMALY_MONTHLY_SQL,
        TimeGranularity::Yearly => ANOMALY_YEARLY_SQL,
        TimeGranularity::Natural(_) => ANOMALY_NATURAL_SQL,
    }
}
```

---

### 3.2 趋势检测 (Trend)

使用 DuckDB 内置的 `REGR_SLOPE` 和 `REGR_R2`：

```sql
WITH time_series AS (
    SELECT
        DATEDIFF('day', MIN("{2}") OVER (), "{2}") AS day_idx,
        "{2}" AS dt,
        SUM("{1}") AS metric_daily
    FROM "{0}"
    WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} days'
      AND "{2}" <= CURRENT_DATE
    GROUP BY "{2}"
)
SELECT
    ROUND(REGR_SLOPE(metric_daily, day_idx), 6)  AS slope,
    ROUND(REGR_R2(metric_daily, day_idx), 4)     AS r_squared,
    ROUND(REGR_INTERCEPT(metric_daily, day_idx), 4) AS intercept,
    COUNT(*)                                      AS n_days,
    ROUND(
        (MAX(metric_daily) - MIN(metric_daily))
        / NULLIF(AVG(metric_daily), 0) * 100, 2
    )                                             AS change_pct,
    CASE
        WHEN REGR_SLOPE(metric_daily, day_idx) > 0
         AND REGR_R2(metric_daily, day_idx) >= {5} THEN 'upward'
        WHEN REGR_SLOPE(metric_daily, day_idx) < 0
         AND REGR_R2(metric_daily, day_idx) >= {5} THEN 'downward'
        ELSE 'no_significant_trend'
    END                                           AS direction
FROM time_series
HAVING COUNT(*) >= {4}
   AND REGR_R2(metric_daily, day_idx) >= {5};
```

参数绑定：
```
{0} = 表名
{1} = 指标列名
{2} = 时间列名
{3} = 趋势窗口天数（日=7, 周=56, 月=180, 年=1095）
{4} = 最小数据点数
{5} = 最小 R²（默认 0.5）
```

#### 拐点检测（可选增强）

如果数据周期足够长（≥ 30 个点），检测趋势方向变化：

```sql
WITH time_series AS (
    SELECT
        DATEDIFF('day', MIN("{2}") OVER (), "{2}") AS day_idx,
        "{2}" AS dt,
        SUM("{1}") AS metric_daily
    FROM "{0}"
    WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} days'
    GROUP BY "{2}"
),
-- 前半段趋势
first_half AS (
    SELECT
        REGR_SLOPE(metric_daily, day_idx) AS slope_1,
        REGR_R2(metric_daily, day_idx) AS r2_1
    FROM time_series
    WHERE day_idx <= (SELECT AVG(day_idx) FROM time_series)
),
-- 后半段趋势
second_half AS (
    SELECT
        REGR_SLOPE(metric_daily, day_idx) AS slope_2,
        REGR_R2(metric_daily, day_idx) AS r2_2
    FROM time_series
    WHERE day_idx >= (SELECT AVG(day_idx) FROM time_series)
)
SELECT
    fh.slope_1, fh.r2_1,
    sh.slope_2, sh.r2_2,
    CASE
        WHEN fh.slope_1 > 0 AND sh.slope_2 < 0
         AND fh.r2_1 >= {5} AND sh.r2_2 >= {5}
        THEN 'peak_then_decline'
        WHEN fh.slope_1 < 0 AND sh.slope_2 > 0
         AND fh.r2_1 >= {5} AND sh.r2_2 >= {5}
        THEN 'dip_then_recover'
        ELSE 'no_inflection'
    END AS inflection_type
FROM first_half fh, second_half sh;
```

---

### 3.3 维度拆解 (Breakdown)

```sql
WITH ranked AS (
    SELECT
        "{3}" AS dim_value,
        SUM("{1}") AS total,
        ROUND(SUM("{1}") * 100.0 / NULLIF(SUM(SUM("{1}")) OVER (), 0), 2) AS pct,
        ROW_NUMBER() OVER (ORDER BY SUM("{1}") DESC) AS rn
    FROM "{0}"
    WHERE "{2}" >= {start_date}
      AND "{2}" <= {end_date}
    GROUP BY "{3}"
),
top_n AS (
    SELECT dim_value, total, pct, rn
    FROM ranked
    WHERE rn <= {4}
),
others AS (
    SELECT
        'Others' AS dim_value,
        SUM(total) AS total,
        SUM(pct) AS pct,
        {4} + 1 AS rn
    FROM ranked
    WHERE rn > {4}
),
total_count AS (
    SELECT COUNT(*) AS cnt FROM ranked
)
SELECT dim_value, total, pct, rn
FROM top_n
UNION ALL
SELECT dim_value, total, pct, rn
FROM others, total_count
WHERE total_count.cnt > {4}
ORDER BY rn;
```

参数绑定：
```
{0} = 表名
{1} = 指标列名
{2} = 时间列名
{3} = 维度列名（identifier 转义）
{4} = Top N（默认 10）
```

附加统计（在 Rust 侧从结果计算）：
- Top 3 集中度 = Top 3 占比之和
- 长尾占比 = Others 占比

---

### 3.4 关联发现 (Correlation)

#### 同期相关性

```sql
WITH metric_a AS (
    SELECT
        DATE_TRUNC('{granularity}', "{time_col}") AS period,
        SUM("{metric_a}") AS a_val
    FROM "{table}"
    WHERE "{time_col}" >= {start_date} AND "{time_col}" <= {end_date}
    GROUP BY DATE_TRUNC('{granularity}', "{time_col}")
),
metric_b AS (
    SELECT
        DATE_TRUNC('{granularity}', "{time_col}") AS period,
        SUM("{metric_b}") AS b_val
    FROM "{table}"
    WHERE "{time_col}" >= {start_date} AND "{time_col}" <= {end_date}
    GROUP BY DATE_TRUNC('{granularity}', "{time_col}")
),
joined AS (
    SELECT a.period, a.a_val, b.b_val
    FROM metric_a a
    JOIN metric_b b ON a.period = b.period
)
SELECT
    ROUND(CORR(a_val, b_val), 4) AS correlation,
    ROUND(REGR_SLOPE(b_val, a_val), 6) AS slope,
    COUNT(*) AS sample_size
FROM joined
HAVING COUNT(*) >= {min_overlap}
   AND ABS(CORR(a_val, b_val)) >= {min_corr};
```

#### 滞后相关性

检测指标 B 是否在 N 天后跟随指标 A 变化：

```sql
WITH metric_a AS (
    SELECT
        DATE_TRUNC('day', "{time_col}") AS dt,
        SUM("{metric_a}") AS a_val
    FROM "{table}"
    WHERE "{time_col}" >= {start_date} AND "{time_col}" <= {end_date}
    GROUP BY DATE_TRUNC('day', "{time_col}")
),
metric_b AS (
    SELECT
        DATE_TRUNC('day', "{time_col}") AS dt,
        SUM("{metric_b}") AS b_val
    FROM "{table}"
    WHERE "{time_col}" >= {start_date} AND "{time_col}" <= {end_date}
    GROUP BY DATE_TRUNC('day', "{time_col}")
),
joined AS (
    SELECT
        a.dt,
        a.a_val,
        b.b_val AS b_lag0,
        LAG(b.b_val, 1) OVER (ORDER BY a.dt) AS b_lag1,
        LAG(b.b_val, 2) OVER (ORDER BY a.dt) AS b_lag2,
        LAG(b.b_val, 3) OVER (ORDER BY a.dt) AS b_lag3,
        LAG(b.b_val, 4) OVER (ORDER BY a.dt) AS b_lag4,
        LAG(b.b_val, 5) OVER (ORDER BY a.dt) AS b_lag5,
        LAG(b.b_val, 6) OVER (ORDER BY a.dt) AS b_lag6,
        LAG(b.b_val, 7) OVER (ORDER BY a.dt) AS b_lag7
    FROM metric_a a
    JOIN metric_b b ON a.dt = b.dt
)
SELECT
    ROUND(CORR(a_val, b_lag0), 4) AS corr_lag0,
    ROUND(CORR(a_val, b_lag1), 4) AS corr_lag1,
    ROUND(CORR(a_val, b_lag2), 4) AS corr_lag2,
    ROUND(CORR(a_val, b_lag3), 4) AS corr_lag3,
    ROUND(CORR(a_val, b_lag4), 4) AS corr_lag4,
    ROUND(CORR(a_val, b_lag5), 4) AS corr_lag5,
    ROUND(CORR(a_val, b_lag6), 4) AS corr_lag6,
    ROUND(CORR(a_val, b_lag7), 4) AS corr_lag7,
    COUNT(*) AS sample_size
FROM joined
HAVING COUNT(*) >= {min_overlap};
```

Rust 侧从 lag0-lag7 中找出绝对值最大的相关系数及其对应的 lag 天数。

---

### 3.5 周期模式 (Cycle)

#### 小时分布

```sql
SELECT
    EXTRACT(HOUR FROM "{2}") AS hour,
    ROUND(AVG("{1}"), 4) AS avg_value,
    ROUND(AVG("{1}") / NULLIF(AVG(AVG("{1}")) OVER (), 0), 4) AS relative_index,
    COUNT(*) AS sample_n
FROM "{0}"
WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} days'
GROUP BY EXTRACT(HOUR FROM "{2}")
HAVING COUNT(DISTINCT DATE_TRUNC('day', "{2}")) >= 7
ORDER BY hour;
```

#### 星期效应

```sql
SELECT
    DAYOFWEEK("{2}") AS dow,
    CASE DAYOFWEEK("{2}")
        WHEN 1 THEN 'Sunday'
        WHEN 2 THEN 'Monday'
        WHEN 3 THEN 'Tuesday'
        WHEN 4 THEN 'Wednesday'
        WHEN 5 THEN 'Thursday'
        WHEN 6 THEN 'Friday'
        WHEN 7 THEN 'Saturday'
    END AS day_name,
    CASE WHEN DAYOFWEEK("{2}") IN (1, 7) THEN 'weekend' ELSE 'weekday' END AS day_type,
    ROUND(AVG("{1}"), 4) AS avg_value,
    ROUND(AVG("{1}") / NULLIF(AVG(AVG("{1}")) OVER (), 0), 4) AS relative_index
FROM "{0}"
WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} weeks'
GROUP BY DAYOFWEEK("{2}")
HAVING COUNT(DISTINCT DATE_TRUNC('week', "{2}")) >= 4
ORDER BY dow;
```

#### 月初月末效应

```sql
SELECT
    CASE
        WHEN EXTRACT(DAY FROM "{2}") <= 5 THEN 'early_month'
        WHEN EXTRACT(DAY FROM "{2}") >= 25 THEN 'late_month'
        ELSE 'mid_month'
    END AS month_phase,
    ROUND(AVG("{1}"), 4) AS avg_value,
    ROUND(STDDEV_SAMP("{1}"), 4) AS std_value,
    COUNT(*) AS sample_n
FROM "{0}"
WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} months'
GROUP BY month_phase
ORDER BY month_phase;
```

#### 季度/季节性（需要 ≥ 2 年数据）

```sql
SELECT
    EXTRACT(MONTH FROM "{2}") AS month,
    ROUND(AVG("{1}"), 4) AS avg_value,
    ROUND(AVG("{1}") / NULLIF(AVG(AVG("{1}")) OVER (), 0), 4) AS seasonal_index
FROM "{0}"
WHERE "{2}" >= CURRENT_DATE - INTERVAL '{3} years'
GROUP BY EXTRACT(MONTH FROM "{2}")
HAVING COUNT(DISTINCT EXTRACT(YEAR FROM "{2}")) >= 2
ORDER BY month;
```

---

### 3.6 漏斗转化 (Funnel)

```sql
WITH steps AS (
    SELECT
        "{user_col}" AS uid,
        "{time_col}" AS event_time,
        "{step_col}" AS step
    FROM "{0}"
    WHERE "{time_col}" BETWEEN {start_date} AND {end_date}
      AND "{step_col}" IN ({step_list})
),
step_users AS (
    SELECT
        step,
        COUNT(DISTINCT uid) AS user_count
    FROM steps
    GROUP BY step
),
-- 严格漏斗：上一步的用户必须在下一步出现
funnel AS (
    SELECT
        s1.step AS from_step,
        s2.step AS to_step,
        s1.user_count AS from_count,
        s2.user_count AS to_count,
        ROUND(s2.user_count * 100.0 / NULLIF(s1.user_count, 0), 2) AS conversion_rate
    FROM step_users s1
    LEFT JOIN step_users s2 ON {step_ordering}  -- 按步骤序号自连接
)
SELECT
    from_step,
    to_step,
    from_count,
    to_count,
    conversion_rate,
    -- 最大流失步骤
    RANK() OVER (ORDER BY (100 - conversion_rate) DESC) AS dropoff_rank
FROM funnel
WHERE to_step IS NOT NULL
ORDER BY from_step;

-- 按维度分组的漏斗对比
-- ...
```

漏斗的步骤排序在 Rust 侧处理——步骤由用户定义的有序列表给出，SQL 中通过子查询编号。

简化版漏斗（适用于步骤已按时间顺序排列的数据）：

```sql
WITH funnel_data AS (
    SELECT
        "{user_col}" AS uid,
        MIN(CASE WHEN "{condition_1}" THEN "{time_col}" END) AS step1_time,
        MIN(CASE WHEN "{condition_2}" THEN "{time_col}" END) AS step2_time,
        MIN(CASE WHEN "{condition_3}" THEN "{time_col}" END) AS step3_time
    FROM "{0}"
    WHERE "{time_col}" BETWEEN {start_date} AND {end_date}
    GROUP BY "{user_col}"
),
counts AS (
    SELECT
        COUNT(*) FILTER (WHERE step1_time IS NOT NULL) AS step1_users,
        COUNT(*) FILTER (WHERE step1_time IS NOT NULL AND step2_time IS NOT NULL) AS step2_users,
        COUNT(*) FILTER (WHERE step1_time IS NOT NULL AND step2_time IS NOT NULL AND step3_time IS NOT NULL) AS step3_users
    FROM funnel_data
)
SELECT
    step1_users,
    step2_users,
    step3_users,
    ROUND(step2_users * 100.0 / NULLIF(step1_users, 0), 2) AS step1_to_2_rate,
    ROUND(step3_users * 100.0 / NULLIF(step2_users, 0), 2) AS step2_to_3_rate,
    ROUND(step3_users * 100.0 / NULLIF(step1_users, 0), 2) AS overall_rate
FROM counts;
```

---

### 3.7 群体画像 (Cohort)

```sql
WITH segmented AS (
    SELECT
        *,
        NTILE({segments}) OVER (ORDER BY "{metric_col}") AS segment
    FROM "{0}"
    WHERE "{metric_col}" IS NOT NULL
),
profile AS (
    SELECT
        segment,
        COUNT(*) AS segment_size,
        ROUND(AVG("{metric_col}"), 4) AS avg_metric,
        ROUND(MIN("{metric_col}"), 4) AS min_metric,
        ROUND(MAX("{metric_col}"), 4) AS max_metric
        -- 维度特征的聚合（在 Rust 侧按配置动态拼接）
        {dimension_agg_clauses}
    FROM segmented
    GROUP BY segment
    HAVING COUNT(*) >= {min_segment_size}
)
SELECT * FROM profile
ORDER BY segment;

-- 维度聚合子句示例（Rust 侧动态拼接）：
-- ROUND(AVG("{dim_col}"), 4) AS avg_{dim_col},
-- ROUND(COUNT(*) FILTER (WHERE "{dim_col}" = 'value') * 100.0 / COUNT(*), 2) AS pct_{dim_col}_value,
```

群体画像的维度特征部分（`{dimension_agg_clauses}`）由 Rust 侧根据用户选定的维度动态构建。每种维度类型（数值型/分类型）有不同的聚合方式：

| 维度类型 | 聚合方式 |
|---------|---------|
| 数值型 | `AVG`, `MEDIAN`, `MIN`, `MAX` |
| 分类型（低基数） | 每个类别的占比 |
| 分类型（高基数） | Top 3 + Others |

---

## 4. 安全校验

### 4.1 SQL 执行前校验

所有 SQL 必须先通过验证才能执行：

```rust
pub struct SqlValidator {
    allowed_tables: HashSet<String>,     // 从 catalog 加载
    allowed_columns: HashSet<String>,    // 从 catalog 加载
    max_limit: usize,                    // 防止大查询
    timeout: Duration,                   // 执行超时
}

impl SqlValidator {
    /// 校验模板构建后的 SQL 只引用了已知的表和列
    pub fn validate(&self, sql: &str) -> Result<()> {
        // 1. 解析 SQL，提取所有表引用和列引用
        // 2. 逐一检查是否在 allowed_tables / allowed_columns 中
        // 3. 拒绝包含 DDL / DML（只有 SELECT 和 WITH 合法）
        // 4. 检查 LIMIT 不超过 max_limit（兜底保护）
    }
}
```

### 4.2 标识符转义

```rust
fn quote_ident(ident: &str) -> String {
    // DuckDB 使用双引号转义标识符
    // 内部双引号翻倍转义
    format!("\"{}\"", ident.replace('"', "\"\""))
}
```

### 4.3 数值参数校验

```rust
fn validate_threshold(val: f64, min: f64, max: f64, name: &str) -> Result<f64> {
    if val < min || val > max {
        return Err(anyhow!("{name} must be in [{min}, {max}], got {val}"));
    }
    Ok(val)
}

// 使用
let z_score = validate_threshold(config.anomaly.z_score_threshold, 1.0, 5.0, "z_score")?;
```

---

## 5. 文件组织

```
crates/feed/src/sql/
├── mod.rs              # SqlTemplate, SqlParam, 转义函数
├── anomaly.rs          # ANOMALY_DAILY_SQL, ANOMALY_WEEKLY_SQL, ...
├── trend.rs            # TREND_SQL, INFLECTION_SQL
├── breakdown.rs        # BREAKDOWN_SQL
├── correlation.rs      # CORRELATION_SQL, LAG_CORRELATION_SQL
├── cycle.rs            # HOUR_DIST_SQL, DOW_SQL, MONTH_PHASE_SQL, SEASONAL_SQL
├── funnel.rs           # FUNNEL_SIMPLE_SQL, FUNNEL_DIM_COMPARE_SQL
└── cohort.rs           # COHORT_SEGMENT_SQL, COHORT_PROFILE_SQL
```

SQL 常量定义示例：

```rust
// crates/feed/src/sql/anomaly.rs

pub const ANOMALY_DAILY_SQL: &str = r#"
WITH baseline AS (
    SELECT
        AVG(daily_val) AS mean_val,
        STDDEV_SAMP(daily_val) AS std_val,
        COUNT(*) AS sample_n
    FROM (
        SELECT
            DATE_TRUNC('day', {time_col}) AS dt,
            SUM({metric_col}) AS daily_val
        FROM {table_name}
        WHERE {time_col} >= CURRENT_DATE - INTERVAL '{baseline_days} days'
          AND {time_col} < DATE_TRUNC('day', CURRENT_TIMESTAMP)
          AND EXTRACT(HOUR FROM {time_col}) <= EXTRACT(HOUR FROM CURRENT_TIMESTAMP)
        GROUP BY DATE_TRUNC('day', {time_col})
    ) sub
    HAVING COUNT(*) >= {min_sample}
),
current_val AS (
    SELECT COALESCE(SUM({metric_col}), 0) AS val
    FROM {table_name}
    WHERE {time_col} >= DATE_TRUNC('day', CURRENT_TIMESTAMP)
      AND EXTRACT(HOUR FROM {time_col}) <= EXTRACT(HOUR FROM CURRENT_TIMESTAMP)
)
SELECT
    cv.val        AS current_value,
    bl.mean_val   AS baseline_mean,
    bl.std_val    AS baseline_std,
    ROUND((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0), 4) AS z_score,
    CASE WHEN cv.val > bl.mean_val THEN 'spike' ELSE 'drop' END AS direction,
    bl.sample_n   AS sample_size
FROM current_val cv, baseline bl
WHERE bl.sample_n IS NOT NULL
  AND ABS((cv.val - bl.mean_val) / NULLIF(bl.std_val, 0)) >= {z_threshold}
"#;
```

注意：SQL 常量使用 `{name}` 占位符而非 `{0}`, `{1}` —— 可读性更好，`SqlTemplate` 的 `bind` 方法按名称替换。

---

## 6. 测试策略

每个 SQL 模板至少覆盖：

- **空数据集**：目标表有结构无数据 → 返回 0 行，不 panic
- **数据不足**：少于 min_sample_size → 返回 0 行
- **所有 NULL**：指标列全部为 NULL → 返回 0 行（NULLIF 保护）
- **正常路径**：构造小数据集（30 行日数据，12 行周数据），验证 SQL 正确执行
- **阈值边界**：z-score 恰好等于阈值 → 返回 1 行（`>=` 包含边界）
- **DuckDB 方言兼容**：所有 SQL 在 DuckDB 上执行通过

测试辅助函数：

```rust
/// 创建 DuckDB 内存数据库并导入测试数据
fn setup_test_db(rows: &[TestRow]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("
        CREATE TABLE test_metrics (
            dt TIMESTAMP,
            amount DOUBLE,
            category VARCHAR
        );
    ").unwrap();
    // 批量插入 rows
    conn
}

/// 执行 SQL 模板并反序列化为强类型结果
fn run_template<T: FromRow>(sql: &str, conn: &Connection) -> Vec<T> {
    // ...
}
```
