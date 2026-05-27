use app_core::CoreResult;

use crate::protocol_decoder;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlDraftRequest {
    pub question: String,
    pub minimal_catalog: String,
    pub confirmed_relationships: Vec<String>,
    pub sql_rules: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlRepairDraftRequest {
    pub question: String,
    pub previous_sql: String,
    pub validation_errors: Vec<String>,
    pub minimal_catalog: String,
    pub confirmed_relationships: Vec<String>,
    pub sql_rules: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryIntentVerificationRequest {
    pub question: String,
    pub sql: Option<String>,
    pub normalized_query_steps: Vec<String>,
    pub minimal_catalog_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryIntentVerificationResponse {
    pub match_intent: bool,
    pub needs_clarification: bool,
    pub clarification_question: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlDraftResponse {
    pub sql: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlRepairDraftResponse {
    pub sql: String,
}

pub fn build_sql_draft_prompt(request: &SqlDraftRequest) -> String {
    let confirmed_relationships = if request.confirmed_relationships.is_empty() {
        "[]".to_owned()
    } else {
        request.confirmed_relationships.join("\n")
    };
    let sql_rules = if request.sql_rules.is_empty() {
        "[]".to_owned()
    } else {
        request.sql_rules.join("\n")
    };
    format!(
        concat!(
            "你是 Growthing 的 SQL 草案生成器。只输出一条 SQL 语句，不要解释，不要输出代码块。\n",
            "只能使用已确认关系和最小 catalog，不要编造字段或表。\n",
            "如果无法生成可执行 SQL，仍然只输出最接近的单条 SQL。\n\n",
            "QUESTION:\n{question}\n\n",
            "MINIMAL_CATALOG:\n{minimal_catalog}\n\n",
            "CONFIRMED_RELATIONSHIPS:\n{confirmed_relationships}\n\n",
            "SQL_RULES:\n{sql_rules}\n"
        ),
        question = request.question,
        minimal_catalog = request.minimal_catalog,
        confirmed_relationships = confirmed_relationships,
        sql_rules = sql_rules
    )
}

pub fn build_sql_repair_prompt(request: &SqlRepairDraftRequest) -> String {
    let validation_errors = if request.validation_errors.is_empty() {
        "[]".to_owned()
    } else {
        request.validation_errors.join("\n")
    };
    let confirmed_relationships = if request.confirmed_relationships.is_empty() {
        "[]".to_owned()
    } else {
        request.confirmed_relationships.join("\n")
    };
    let sql_rules = if request.sql_rules.is_empty() {
        "[]".to_owned()
    } else {
        request.sql_rules.join("\n")
    };
    format!(
        concat!(
            "你是 Growthing 的 SQL 修复器。只输出一条修复后的 SQL 语句，不要解释，不要输出代码块。\n",
            "只能修复已有 SQL，不要改变用户意图。\n",
            "如果无法修复，仍然只输出最接近的单条 SQL。\n\n",
            "QUESTION:\n{question}\n\n",
            "PREVIOUS_SQL:\n{previous_sql}\n\n",
            "VALIDATION_ERRORS:\n{validation_errors}\n\n",
            "MINIMAL_CATALOG:\n{minimal_catalog}\n\n",
            "CONFIRMED_RELATIONSHIPS:\n{confirmed_relationships}\n\n",
            "SQL_RULES:\n{sql_rules}\n"
        ),
        question = request.question,
        previous_sql = request.previous_sql,
        validation_errors = validation_errors,
        minimal_catalog = request.minimal_catalog,
        confirmed_relationships = confirmed_relationships,
        sql_rules = sql_rules
    )
}

pub fn build_query_intent_verification_prompt(request: &QueryIntentVerificationRequest) -> String {
    let normalized_query_steps = if request.normalized_query_steps.is_empty() {
        "[]".to_owned()
    } else {
        request.normalized_query_steps.join("\n")
    };
    let sql = request.sql.as_deref().unwrap_or("(no sql available)");
    format!(
        concat!(
            "你是 Growthing 的意图复核器。只输出 JSON，不要输出额外解释。\n",
            "JSON schema:\n",
            "{{\"match\":true,\"reason\":\"\",\"needs_clarification\":false,\"question\":\"\"}}\n",
            "使用 SQL、用户原问题、查询步骤和 catalog 摘要来复核 SQL 是否正确回答了问题。\n",
            "SQL 已经通过了语法和 schema 校验，只需要判断是否正确回答了用户意图。\n\n",
            "QUESTION:\n{question}\n\n",
            "SQL:\n{sql}\n\n",
            "NORMALIZED_QUERY_STEPS:\n{normalized_query_steps}\n\n",
            "MINIMAL_CATALOG_SUMMARY:\n{minimal_catalog_summary}\n"
        ),
        question = request.question,
        sql = sql,
        normalized_query_steps = normalized_query_steps,
        minimal_catalog_summary = request.minimal_catalog_summary
    )
}

pub fn parse_sql_output(output: &str) -> CoreResult<String> {
    if let Ok(value) = protocol_decoder::parse_structured_output(output) {
        let sql = value
            .get("sql")
            .and_then(serde_json::Value::as_str)
            .or_else(|| value.get("payload").and_then(serde_json::Value::as_str))
            .unwrap_or_default()
            .trim()
            .to_owned();

        if !sql.is_empty() {
            return Ok(strip_code_fences(&sql));
        }
    }

    extract_sql_statement(output).ok_or_else(|| {
        app_core::CoreError::Llm("sql draft output did not contain a sql string".to_owned())
    })
}

pub fn parse_query_intent_verification_output(
    output: &str,
) -> CoreResult<QueryIntentVerificationResponse> {
    let value = protocol_decoder::parse_structured_output(output)?;
    Ok(QueryIntentVerificationResponse {
        match_intent: value
            .get("match")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        needs_clarification: value
            .get("needs_clarification")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        clarification_question: value
            .get("question")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        reason: value
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
    })
}

fn strip_code_fences(sql: &str) -> String {
    let trimmed = sql.trim();
    let mut stripped = trimmed;
    if let Some(inner) = trimmed.strip_prefix("```sql") {
        stripped = inner;
    } else if let Some(inner) = trimmed.strip_prefix("```") {
        stripped = inner;
    }
    if let Some(inner) = stripped.strip_suffix("```") {
        stripped = inner;
    }
    stripped.trim().trim_matches(';').to_owned()
}

fn extract_sql_statement(output: &str) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(fenced) = extract_fenced_sql(trimmed) {
        return Some(strip_code_fences(fenced));
    }

    let candidate = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let candidate = remove_prefix_noise(&candidate);
    if candidate.is_empty() {
        return None;
    }

    Some(candidate.trim().trim_matches(';').trim().to_owned())
}

fn extract_fenced_sql(output: &str) -> Option<&str> {
    let start = output.find("```")?;
    let after_start = &output[start + 3..];
    let after_language = after_start
        .strip_prefix("sql")
        .or_else(|| after_start.strip_prefix("SQL"))
        .unwrap_or(after_start);
    let body_start = after_language.find('\n').map(|idx| idx + 1).unwrap_or(0);
    let body = &after_language[body_start..];
    let end = body.rfind("```")?;
    Some(&body[..end])
}

fn remove_prefix_noise(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    for keyword in ["select", "with", "insert", "update", "delete", "explain"] {
        if let Some(index) = lower.find(keyword) {
            return &text[index..];
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_sql_draft_prompt_with_minimal_context() {
        let prompt = build_sql_draft_prompt(&SqlDraftRequest {
            question: "为什么转化下降".to_owned(),
            minimal_catalog: "table users".to_owned(),
            confirmed_relationships: vec!["users.id -> orders.user_id".to_owned()],
            sql_rules: vec!["no writes".to_owned()],
        });
        assert!(prompt.contains("只输出一条 SQL 语句"));
        assert!(prompt.contains("users.id -> orders.user_id"));
        assert!(prompt.contains("no writes"));
    }

    #[test]
    fn builds_sql_repair_prompt_with_errors() {
        let prompt = build_sql_repair_prompt(&SqlRepairDraftRequest {
            question: "为什么转化下降".to_owned(),
            previous_sql: "select * from x".to_owned(),
            validation_errors: vec!["table x not found".to_owned()],
            minimal_catalog: "table users".to_owned(),
            confirmed_relationships: vec![],
            sql_rules: vec!["read only".to_owned()],
        });
        assert!(prompt.contains("PREVIOUS_SQL"));
        assert!(prompt.contains("table x not found"));
        assert!(prompt.contains("read only"));
    }

    #[test]
    fn builds_intent_verification_prompt_with_new_context_instruction() {
        let prompt = build_query_intent_verification_prompt(&QueryIntentVerificationRequest {
            question: "为什么转化下降".to_owned(),
            sql: Some("SELECT * FROM users".to_owned()),
            normalized_query_steps: vec!["aggregate".to_owned(), "compare".to_owned()],
            minimal_catalog_summary: "users/orders".to_owned(),
        });
        assert!(prompt.contains("通过了语法和 schema 校验"));
        assert!(prompt.contains("\"match\""));
        assert!(prompt.contains("aggregate"));
    }

    #[test]
    fn parses_sql_output_from_code_fences_and_payload_fallback() {
        let sql = parse_sql_output("```sql\nSELECT 1;\n```").expect("sql");
        assert_eq!(sql, "SELECT 1");

        let payload = parse_sql_output("{\"payload\":\"SELECT * FROM users;\"}").expect("payload");
        assert_eq!(payload, "SELECT * FROM users");

        let noisy = parse_sql_output("Here is the SQL:\n```sql\nSELECT id FROM users;\n```")
            .expect("noisy sql");
        assert_eq!(noisy, "SELECT id FROM users");

        let plain = parse_sql_output("Answer: select count(*) from orders;").expect("plain sql");
        assert_eq!(plain, "select count(*) from orders");
    }

    #[test]
    fn parses_intent_verification_json() {
        let response = parse_query_intent_verification_output(
            "{\"match\":true,\"reason\":\"\",\"needs_clarification\":false,\"question\":\"\"}",
        )
        .expect("intent");
        assert!(response.match_intent);
        assert!(!response.needs_clarification);
        assert!(response.clarification_question.is_none());
    }
}
