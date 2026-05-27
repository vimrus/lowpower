# DuckDB 分析引擎设计

状态: Draft v2
日期: 2026-05-23

## 1. 目标

`crates/duckdb` 实现 `core::AnalyticsEngine`，负责管理项目级 DuckDB、将外部数据转换为 Parquet 存储、通过 VIEW 暴露只读表、扫描 schema、生成字段画像、校验只读 SQL、执行分析查询。

非目标:
- 不保存应用 metadata（那是 SQLite 的职责）。
- 不保存行业模板和分析历史。
- 不允许执行用户输入的任意写入 SQL。

## 2. 初始化

`initialize(project_data_file)`:

- 确保 `data/<project_id>/` 存在。
- 确保 `data/<project_id>/tables/` 目录存在。
- 创建或打开项目的 `project.duckdb`。
- 设置 DuckDB 基础参数: 内存限制、线程数、临时目录。
- 创建 `growthing_meta` schema 和 `file_tracker` 表。
- 安装必要的扩展（postgres_scanner, mysql_scanner）。

## 3. Parquet 存储架构

### 目录结构

```
data/<project_id>/
  project.duckdb          ← DuckDB 元数据 + VIEW 定义 + growthing_meta
  tables/                  ← Parquet 数据目录
    <table_name>/          ← 每个表一个子目录
      <sha256>.parquet     ← hash 命名，一个文件对应一次源文件导入
      ...
  imports/                 ← 原始导入文件（可选保留）
  reports/                 ← 导出的报告
```

### VIEW 模式

DuckDB 不直接存储数据。每个表以 VIEW 形式存在，底层指向 Parquet 文件目录：

```sql
CREATE OR REPLACE VIEW <table_name> AS
SELECT * FROM read_parquet('tables/<table_name>/*.parquet');
```

好处：
- 新增 Parquet 文件 → VIEW 自动包含新数据（glob 模式）
- 删除 Parquet 文件 → VIEW 自动排除
- 删除整个目录 → 数据彻底消失
- Parquet 文件可独立备份、迁移、被外部工具读取
- VIEW 天然只读，与 SQL 安全策略一致

### Parquet 文件命名

每个 Parquet 文件对应一次源文件导入。文件名 = 源文件的 SHA-256 hash：

```
源文件: /data/jan_orders.csv
SHA-256: a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6
Parquet: tables/orders/a1b2c3d4e5f6...parquet
```

同一文件重复导入 → hash 相同 → 覆盖写入，不产生重复数据。增量导入 → 新文件新 hash。

压缩默认 Snappy。

### VSS 向量表

DuckDB VSS 的 HNSW 索引只能建在普通 TABLE 上，不能建在 VIEW 上。因此：
- **分析数据** → VIEW over Parquet
- **向量数据**（embedding）→ 普通 TABLE，存在 `project.duckdb` 内

## 4. 导入

### 全量导入（新表或全量刷新）

```
import_file(source_path, table_name)
  → 校验表名和文件
  → 确保 tables/<table_name>/ 目录存在
  → 计算源文件 SHA-256 hash
  → 如果是全量刷新，删除 tables/<table_name>/ 下所有旧 Parquet
  → COPY (SELECT * FROM read_csv_auto(source_path))
    TO 'tables/<table_name>/<sha256>.parquet' (FORMAT PARQUET, COMPRESSION SNAPPY)
  → CREATE OR REPLACE VIEW <table_name> AS
    SELECT * FROM read_parquet('tables/<table_name>/*.parquet')
  → 写入 growthing_meta.file_tracker (table_name, sha256, source_path, file_size)
  → profile 表结构
  → 计算 schema embeddings
```

支持的源格式：CSV、TSV、Parquet、JSON/JSONL。通过文件扩展名判断。

### 增量导入

```
import_file(source_path, table_name)  -- 表已存在
  → COPY (SELECT * FROM read_csv_auto(source_path))
    TO 'tables/<table_name>/<sha256>.parquet' (FORMAT PARQUET, COMPRESSION SNAPPY)
  → VIEW 通过 glob 自动包含新文件，无需重建 VIEW
  → 写入 file_tracker 记录
```

### 目录导入

```
import_directory(dir_path, table_name, recursive)
  → 扫描目录，收集所有支持的源文件
  → 为每个文件生成 Parquet（并行或串行）
  → 创建一个 VIEW 指向所有 Parquet
  → 写入 file_tracker 批量记录
```

### 进度事件

- `prepare`: 校验路径、表名、权限
- `infer`: DuckDB 推断源文件 schema
- `load`: COPY 到 Parquet
- `count`: 统计行数
- `profile`: 生成画像
- `complete`: 完成
- `failed`: 失败

## 5. 删除

### 删除表

```
drop_table(table_name)
  → DROP VIEW IF EXISTS <table_name>           -- DuckDB
  → 删除 tables/<table_name>/ 整个目录          -- 文件系统
  → 删除 growthing_meta.file_tracker 相关记录
  → 删除 SQLite 中的 DataSource + TableProfile
```

### 删除单个源文件

```
remove_source(table_name, file_hash)
  → 删除 tables/<table_name>/<file_hash>.parquet   -- 单文件
  → VIEW 通过 glob 自动排除
  → 删除对应的 file_tracker 记录
```

## 6. File Tracker

`growthing_meta.file_tracker` 追踪每个 Parquet 文件的来源：

| 列名 | 类型 | 说明 |
|------|------|------|
| table_name | VARCHAR | 所属表名 |
| file_hash | VARCHAR | 源文件 SHA-256（= Parquet 文件名） |
| file_path | VARCHAR | 原始源文件路径 |
| file_size | BIGINT | 源文件大小（字节） |
| imported_at | TIMESTAMP | 导入时间 |

### 变更检测

```
check_for_updates(table_name)
  → 对每个被追踪的源文件，重新计算 SHA-256
  → 对比 file_tracker 中存储的 hash
  → hash 变化 → 重新 COPY 生成 Parquet，覆盖旧文件
  → 源文件不存在 → 可选删除对应 Parquet
  → 新文件出现 → 新增 Parquet
```

## 7. Schema Scan

- 查询 `information_schema.tables` 和 `information_schema.columns`
- 只返回用户导入的表（VIEW 形式的表），不返回系统表或 `growthing_meta`

## 8. 字段画像

`profile_table(table_name, sample_rows)` 输出 `TableProfile`：

- `data_type`
- `null_ratio`
- `estimated_distinct_count`
- `top_values`
- 数值/时间字段 `min/max`

策略：
- 低成本统计优先：`count(*)`、`count(col)`、`approx_count_distinct(col)`
- 高基数字符串字段只估算，不做全量 top values
- profile 结果写入 SQLite，避免重复扫描

## 9. SQL 安全

允许: `SELECT`、`WITH ... SELECT`、受限 `EXPLAIN SELECT`

禁止: `DROP`、`DELETE`、`UPDATE`、`INSERT`、`CREATE`、`ALTER`、`COPY TO`、`ATTACH`、`INSTALL`、`LOAD`、多语句、写外部路径

VIEW 天然只读，进一步降低了意外写入的风险。

## 10. 查询执行

输出: 列名、行数据字符串化、是否截断、执行耗时、扫描行数或估算统计。CLI 表格最多返回 100 行，完整结果必须显式导出。

## 11. 测试

- 创建 tables/ 目录正确
- Parquet 文件写入正确（命名、压缩、完整性）
- VIEW 创建正确（glob 模式生效）
- 增量导入：新增 Parquet 后 VIEW 自动包含新数据
- 删除表：VIEW 删除 + 目录删除 + file_tracker 清理
- 删除源文件：单 Parquet 删除 + VIEW 自动排除
- 变更检测：hash 对比 + 重新 COPY
- 非法表名被拒绝
- profile 包含类型、空值率、基数和 top values
- `DROP`、`INSERT`、`COPY TO`、多语句被拒绝
